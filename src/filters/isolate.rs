//! Voice isolation with DPDFNet-2 (Ceva, Apache-2.0), run on the CPU. See models/README.md.
use super::resample::resample;
use crate::audio::{Audio, Res};
use realfft::{RealFftPlanner, num_complex::Complex};
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;
use tract_onnx::prelude::*;

#[derive(Deserialize, Serialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Model {
    /// For recordings with sound above 4 kHz.
    Full,
    /// For phone-quality recordings, which have nothing above 4 kHz.
    Phone,
}

impl Model {
    fn load(self) -> (u32, &'static [u8]) {
        match self {
            Model::Full => (48000, include_bytes!("../../models/full.onnx")),
            Model::Phone => (8000, include_bytes!("../../models/phone.onnx")),
        }
    }
}

/// Keeps the voice and turns everything else down by `reduce_db`.
pub fn isolate(a: &mut Audio, which: Model, reduce_db: f64) -> Res<()> {
    let (rate, file) = which.load();
    let onnx = tract_onnx::onnx();
    let proto = onnx.proto_model_for_read(&mut &file[..])?;
    let note = |key: &str| {
        proto.metadata_props.iter().find(|p| p.key == key).map(|p| p.value.as_str()).ok_or("the model file is damaged")
    };
    let mut start: Vec<f32> = vec![];
    for key in ["erb_norm_init", "spec_norm_init"] {
        for v in note(key)?.split(',') {
            start.push(v.trim().parse()?);
        }
    }
    start.resize(note("state_size")?.parse()?, 0.0);

    let n = rate as usize / 50;
    let net = onnx
        .model_for_read(&mut &file[..])?
        .with_input_fact(0, f32::fact([1, 1, n / 2 + 1, 2]).into())?
        .with_input_fact(1, f32::fact([start.len()]).into())?
        .into_optimized()?
        .into_runnable()?;

    let rest = 10f32.powf(-reduce_db as f32 / 20.0);
    let mut done: Vec<Vec<f32>> = vec![];
    for i in 0..a.ch.len() {
        // Many stereo files hold the same sound twice, so do that work once.
        if let Some(same) = (0..i).find(|&j| a.ch[j] == a.ch[i]) {
            done.push(done[same].clone());
            continue;
        }
        let x = resample(&a.ch[i], a.rate, rate);
        let y = resample(&run(&net, &x, n, &start)?, rate, a.rate);
        done.push(a.ch[i].iter().enumerate().map(|(i, x)| {
            let v = y.get(i).copied().unwrap_or(0.0);
            v + (x - v) * rest
        }).collect());
    }
    a.ch = done;
    Ok(())
}

fn run(net: &std::sync::Arc<TypedRunnableModel>, x: &[f32], n: usize, start: &[f32]) -> Res<Vec<f32>> {
    let hop = n / 2;
    let win: Vec<f32> = (0..n)
        .map(|i| {
            let s = (PI * (i as f64 + 0.5) / n as f64).sin();
            (0.5 * PI * s * s).sin() as f32
        })
        .collect();
    let mut planner = RealFftPlanner::<f32>::new();
    let (fwd, inv) = (planner.plan_fft_forward(n), planner.plan_fft_inverse(n));
    let (mut time, mut spec) = (vec![0f32; n], vec![Complex::new(0f32, 0.0); hop + 1]);
    let mut state = tensor1(start);
    let mut out = vec![0f32; x.len()];

    // The network needs a moment to learn the noise, so it hears the first 3 s twice.
    let warm = (x.len() / hop).min(300) as isize;
    // Its output is 4 frames behind its input.
    const LATE: isize = 4;
    for f in -warm..(x.len() / hop) as isize + 2 + LATE {
        let from = if f < 0 { f + warm } else { f } * hop as isize - hop as isize;
        for i in 0..n {
            let j = from + i as isize;
            time[i] = if j >= 0 { x.get(j as usize).copied().unwrap_or(0.0) * win[i] } else { 0.0 };
        }
        fwd.process(&mut time, &mut spec)?;
        let flat: Vec<f32> = spec.iter().flat_map(|z| [z.re, z.im]).collect();
        let input = Tensor::from_shape(&[1, 1, hop + 1, 2], &flat)?;
        // A fresh session every time: a reused one adds its own memory to `state`.
        let mut result = net.run(tvec!(input.into(), state.into()))?;
        state = result.remove(1).into_tensor();
        if f < LATE {
            continue;
        }
        let clean = result.remove(0).into_tensor();
        let clean = clean.to_plain_array_view::<f32>()?;
        for (z, v) in spec.iter_mut().zip(clean.as_slice().unwrap().chunks(2)) {
            *z = Complex::new(v[0], v[1]);
        }
        spec[0].im = 0.0;
        spec[hop].im = 0.0;
        inv.process(&mut spec, &mut time)?;
        let to = (f - LATE) * hop as isize - hop as isize;
        for i in 0..n {
            let j = to + i as isize;
            if j >= 0 && (j as usize) < out.len() {
                out[j as usize] += time[i] * win[i] / n as f32;
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filters::testing::*;

    /// Machine noise alone must almost vanish, at every rate, with either model.
    #[test]
    fn noise_without_voice_goes() {
        for (model, rates) in [(Model::Phone, &[8000, 16000][..]), (Model::Full, &[22050, 44100, 48000])] {
            for &rate in rates {
                let x = noise(rate as usize * 2, 0.1);
                let mut a = mono(rate, x.clone());
                isolate(&mut a, model, 40.0).unwrap();
                let drop = 10.0 * (power(&x) / power(&a.ch[0])).log10();
                assert!(drop > 20.0, "{model:?} at {rate} Hz: only {drop:.0} dB");
            }
        }
    }

    /// Loudness of each quarter second, as given by the official ONNX Runtime for the same sound.
    #[test]
    fn matches_the_official_runner() {
        for (model, rate, answers) in [
            (Model::Phone, 8000, [-59.85, -51.11, -21.12, -21.37, -49.56, -51.04, -21.28, -21.19]),
            (Model::Full, 48000, [-88.90, -74.78, -64.15, -85.24, -87.57, -84.08, -75.18, -86.53]),
        ] {
            let n = rate as usize * 2;
            let mut a = mono(rate, add(&voice(rate, 2.0), &noise(n, 0.05)));
            isolate(&mut a, model, 100.0).unwrap();
            // What is mixed back in at 100 dB is far below these levels for Phone, close to them for Full.
            let slack = if model == Model::Phone { 0.3 } else { 3.0 };
            for (part, want) in a.ch[0].chunks(n / 8).zip(answers) {
                let got = 10.0 * (power(part) + 1e-12).log10();
                assert!((got - want).abs() < slack, "{model:?}: {got:.2} dB, should be {want}");
            }
        }
    }

    #[test]
    fn reduce_db_limits_how_much_is_taken() {
        let x = noise(16000, 0.1);
        for limit in [0.0, 6.0, 12.0] {
            let mut a = mono(8000, x.clone());
            isolate(&mut a, Model::Phone, limit).unwrap();
            let drop = 10.0 * (power(&x) / power(&a.ch[0])).log10();
            assert!(drop < limit + 1.0 && drop > limit - 2.0, "asked {limit}, got {drop:.1}");
        }
    }

    #[test]
    fn odd_inputs_are_safe() {
        for x in [vec![0.0; 8000], vec![0.3; 1], noise(777, 1.0), vec![0.0; 80]] {
            let mut a = Audio { rate: 8000, ch: vec![x.clone(), x.clone()] };
            isolate(&mut a, Model::Phone, 40.0).unwrap();
            assert_eq!(a.ch[0].len(), x.len());
            assert!(a.ch[0].iter().all(|v| v.is_finite()));
            assert_eq!(a.ch[0], a.ch[1]);
        }
    }
}
