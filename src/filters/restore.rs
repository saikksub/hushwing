//! Rebuilds the high part of a voice that the recording lacks, with LavaSR v2 (Apache-2.0). See models/README.md.
//! The network guesses the whole voice; only its sound above `from_hz` is used, the rest stays as recorded.
use super::{resample::{self, resample}, stft};
use crate::audio::{Audio, Res};
use realfft::{RealFftPlanner, num_complex::Complex};
use std::f64::consts::PI;
use tract_onnx::prelude::*;

const RATE: u32 = 48000;
const N: usize = 2048;
const HOP: usize = 512;
const MELS: usize = 80;
/// Frames the network sees at once. It looks at most 27 frames to each side, so pieces join exactly.
const FRAMES: usize = 320;
const SIDE: usize = 32;

/// Adds sound above `from_hz`. A recording with a low sample rate comes back at 48 kHz.
pub fn restore(a: &mut Audio, from_hz: f64) -> Res<()> {
    let net = tract_onnx::onnx()
        .model_for_read(&mut &include_bytes!("../../models/restore.onnx")[..])?
        .with_input_fact(0, f32::fact([1, MELS, FRAMES]).into())?
        .into_optimized()?
        .into_runnable()?;
    let rate = if a.rate < 44100 { RATE } else { a.rate };
    let mut done: Vec<Vec<f32>> = vec![];
    for i in 0..a.ch.len() {
        // Many stereo files hold the same sound twice, so do that work once.
        if let Some(same) = (0..i).find(|&j| a.ch[j] == a.ch[i]) {
            done.push(done[same].clone());
            continue;
        }
        // The network learned from sound that was cut off at `from_hz` and then resampled with this short,
        // soft filter. A sharper one costs clarity. Whole hundreds of Hz keep the filter table small.
        let low = (from_hz / 100.0).round() as u32 * 200;
        let mut new = run(&net, &resample::with(&resample(&a.ch[i], a.rate, low), low, RATE, 6.0, 0.99))?;
        new = resample(&new, RATE, rate);
        let old = resample(&a.ch[i], a.rate, rate);
        new.resize(old.len(), 0.0);
        new.iter_mut().zip(&old).for_each(|(n, o)| *n -= o);
        let hz = rate as f64 / N as f64;
        stft::each(&mut new, N, |spec| {
            for (k, z) in spec.iter_mut().enumerate() {
                // A smooth change over 400 Hz that ends where the recording does.
                let t = ((k as f64 * hz - from_hz) / 400.0 + 1.0).clamp(0.0, 1.0);
                *z *= (t * t * (3.0 - 2.0 * t)) as f32;
            }
        });
        done.push(old.iter().zip(&new).map(|(o, n)| o + n).collect());
    }
    *a = Audio { rate, ch: done };
    Ok(())
}

/// What the network thinks the whole voice sounds like.
fn run(net: &std::sync::Arc<TypedRunnableModel>, x: &[f32]) -> Res<Vec<f32>> {
    let win: Vec<f32> = (0..N).map(|i| (0.5 - 0.5 * (2.0 * PI * i as f64 / N as f64).cos()) as f32).collect();
    let bands = mel_bands();
    let mut planner = RealFftPlanner::<f32>::new();
    let (fwd, inv) = (planner.plan_fft_forward(N), planner.plan_fft_inverse(N));
    let (mut time, mut spec) = (vec![0f32; N], vec![Complex::new(0f32, 0.0); N / 2 + 1]);
    let total = x.len().div_ceil(HOP);
    let first = |f: usize| (f * HOP) as isize - ((N - HOP) / 2) as isize;
    let mut out = vec![0f32; x.len()];
    for begin in (0..total).step_by(FRAMES - 2 * SIDE) {
        let mut mel = vec![1e-7f32.ln(); MELS * FRAMES];
        for t in 0..FRAMES {
            let Some(f) = (begin + t).checked_sub(SIDE).filter(|f| *f < total) else { continue };
            for i in 0..N {
                let j = first(f) + i as isize;
                time[i] = if j >= 0 { x.get(j as usize).copied().unwrap_or(0.0) * win[i] } else { 0.0 };
            }
            fwd.process(&mut time, &mut spec)?;
            for (m, band) in bands.iter().enumerate() {
                let sum: f32 = band.iter().map(|(k, w)| spec[*k].norm() * w).sum();
                mel[m * FRAMES + t] = sum.max(1e-7).ln();
            }
        }
        let result = net.run(tvec!(Tensor::from_shape(&[1, MELS, FRAMES], &mel)?.into()))?;
        let (re, im) = (result[0].to_plain_array_view::<f32>()?, result[1].to_plain_array_view::<f32>()?);
        for t in SIDE..FRAMES - SIDE {
            let f = begin + t - SIDE;
            if f >= total {
                break;
            }
            for (k, z) in spec.iter_mut().enumerate() {
                *z = Complex::new(re[[0, k, t]], im[[0, k, t]]);
            }
            spec[0].im = 0.0;
            spec[N / 2].im = 0.0;
            inv.process(&mut spec, &mut time)?;
            for i in 0..N {
                let j = first(f) + i as isize;
                if j >= 0 && (j as usize) < out.len() {
                    // The squared windows of overlapping frames add up to 1.5.
                    out[j as usize] += time[i] * win[i] / (1.5 * N as f32);
                }
            }
        }
    }
    Ok(out)
}

/// The 80 pitch bands the network was trained on: Slaney's scale, 0 to 8000 Hz.
/// It was trained with bands laid out for 44.1 kHz but fed with 48 kHz sound, so this must be too.
fn mel_bands() -> Vec<Vec<(usize, f32)>> {
    let top = 15.0 + 8f64.ln() * 27.0 / 6.4f64.ln();
    let edge = |i: usize| {
        let m = top * i as f64 / (MELS + 1) as f64;
        if m < 15.0 { m * 200.0 / 3.0 } else { 1000.0 * ((m - 15.0) * 6.4f64.ln() / 27.0).exp() }
    };
    (0..MELS)
        .map(|m| {
            let (lo, mid, hi) = (edge(m), edge(m + 1), edge(m + 2));
            (0..=N / 2)
                .map(|k| (k, k as f64 * 44100.0 / N as f64))
                .map(|(k, f)| (k, (((f - lo) / (mid - lo)).min((hi - f) / (hi - mid)) * 2.0 / (hi - lo)) as f32))
                .filter(|(_, w)| *w > 0.0)
                .collect()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filters::testing::*;

    /// The recorded part must stay as it was, and sound must appear above it.
    #[test]
    fn only_the_missing_part_is_added() {
        for (rate, from_hz) in [(8000, 4000.0), (16000, 8000.0), (48000, 8000.0)] {
            let x = resample(&resample(&voice(48000, 3.0), 48000, 2 * from_hz as u32), 2 * from_hz as u32, rate);
            let mut a = mono(rate, x.clone());
            restore(&mut a, from_hz).unwrap();
            assert_eq!(a.rate, 48000);
            let old = resample(&x, rate, 48000);
            assert_eq!(a.ch[0].len(), old.len());
            let added: Vec<f32> = a.ch[0].iter().zip(&old).map(|(n, o)| n - o).collect();
            assert!(power(&added) > 0.0, "{rate}: nothing was added");
            let below = resample(&added, 48000, (2.0 * (from_hz - 500.0)) as u32);
            assert!(power(&below) < power(&old) * 1e-4, "{rate}: the recorded part changed");
        }
    }

    #[test]
    fn odd_inputs_are_safe() {
        for x in [vec![0.0; 8000], vec![0.3; 1], noise(777, 1.0)] {
            let mut a = Audio { rate: 44100, ch: vec![x.clone(), x.clone()] };
            restore(&mut a, 8000.0).unwrap();
            assert_eq!((a.rate, a.ch[0].len()), (44100, x.len()));
            assert!(a.ch[0].iter().all(|v| v.is_finite()));
            assert_eq!(a.ch[0], a.ch[1]);
        }
    }
}
