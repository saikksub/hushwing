//! Steady noise removal (log-MMSE), box edits and the de-esser, in one pass over the spectrum.
use super::{db, trace};
use crate::{
    audio::{Audio, Res},
    plan::{Edit, Plan},
};
use realfft::{RealFftPlanner, num_complex::Complex};
use std::f64::consts::PI;

pub fn fft_size(rate: u32) -> usize {
    ((rate as f64 * 0.032) as usize).next_power_of_two()
}

pub fn spectral(a: &mut Audio, p: &Plan) -> Res<()> {
    let n = fft_size(a.rate);
    let (hop, bins, len) = (n / 4, n / 2 + 1, a.len());
    let (rate, hz) = (a.rate as f64, a.rate as f64 / n as f64);
    let win: Vec<f32> = (0..n).map(|i| (0.5 - 0.5 * (2.0 * PI * i as f64 / n as f64).cos()).sqrt() as f32).collect();
    let mut planner = RealFftPlanner::<f32>::new();
    let (fwd, inv) = (planner.plan_fft_forward(n), planner.plan_fft_inverse(n));
    let mut time = vec![0f32; n];
    let mut spec = vec![vec![Complex::new(0f32, 0.0); bins]; a.ch.len()];

    // Frame f starts at sample f*hop - n, so both ends of the file are fully covered.
    let mut load = |src: &[Vec<f32>], start: isize, spec: &mut [Vec<Complex<f32>>], pow: &mut [f64]| {
        pow.fill(0.0);
        for (c, s) in src.iter().zip(spec.iter_mut()) {
            for i in 0..n {
                let j = start + i as isize;
                time[i] = if j >= 0 && (j as usize) < len { c[j as usize] * win[i] } else { 0.0 };
            }
            fwd.process(&mut time, s).unwrap();
            pow.iter_mut().zip(s.iter()).for_each(|(p, z)| *p += z.norm_sqr() as f64 / src.len() as f64);
        }
    };

    let mut pow = vec![0f64; bins];
    let mut profiles: Vec<(f64, Vec<f64>)> = vec![];
    for s in &p.noise_samples {
        let (from, to) = ((s.from * rate) as usize, ((s.to * rate) as usize).min(len));
        let mut sum = vec![1e-12; bins];
        let mut count = 0.0;
        for start in (from..(to + 1).saturating_sub(n)).step_by(hop) {
            load(&a.ch, start as isize, &mut spec, &mut pow);
            sum.iter_mut().zip(&pow).for_each(|(s, p)| *s += p);
            count += 1.0;
        }
        if count < 4.0 {
            return Err(format!("noise sample {} to {} is too short, use at least 0.15 s", s.from, s.to).into());
        }
        sum.iter_mut().for_each(|s| *s /= count);
        profiles.push(((s.from + s.to) / 2.0, sum));
    }
    profiles.sort_by(|x, y| x.0.total_cmp(&y.0));

    let frames = (len + n) / hop + 1;
    let time_of = |f: usize| ((f * hop) as f64 - n as f64 / 2.0) / rate;
    let pitch = if p.voice_db > 0.0 {
        let times: Vec<f64> = (0..frames).map(time_of).collect();
        trace::trace(&a.mono(), a.rate, &times, &p.voice_fixes)
    } else {
        vec![None; frames]
    };

    let mut out = vec![vec![0f32; len]; a.ch.len()];
    let mut noise = vec![0f64; bins];
    let mut prev = vec![0f64; bins]; // last frame's cleaned power / noise
    let mut gain = vec![1f64; bins];
    let mut ess = 1f64;
    let mut buf = vec![0f32; n];
    let band = |lo: f64, hi: f64| ((lo / hz) as usize).min(bins)..((hi / hz) as usize).min(bins);
    let inv_scale = 1.0 / (2.0 * n as f32); // unnormalised FFT, and the windows add up to 2

    for (f, voiced) in pitch.iter().enumerate() {
        let start = (f * hop) as isize - n as isize;
        let t = time_of(f);
        load(&a.ch, start, &mut spec, &mut pow);

        let here = |e: &&Edit| t >= e.from && t <= e.to;
        let strength = p.edits.iter().filter(here).filter_map(|e| e.denoise_db).next_back().unwrap_or(p.denoise_db);
        let floor = db(-strength);
        if !profiles.is_empty() {
            blend(&profiles, t, &mut noise);
        }
        gain.fill(1.0);
        if !profiles.is_empty() {
            for k in 0..bins {
                // Log-MMSE (Ephraim & Malah 1985) with decision-directed SNR.
                let post = (pow[k] / noise[k]).min(1e4);
                let mut prior = (0.98 * prev[k] + 0.02 * (post - 1.0).max(0.0)).max(0.003);
                if let Some(hz0) = voiced {
                    // 1 on a line of the voice, 0 half way between two lines.
                    let from_line = (k as f64 * hz / hz0 + 0.5).fract() - 0.5;
                    let on_line = 1.0 - 2.0 * from_line.abs();
                    // Lines blur together higher up, so the trace fades out from 3 to 4 kHz.
                    let fade = ((4000.0 - k as f64 * hz) / 1000.0).clamp(0.0, 1.0);
                    prior *= db(2.0 * p.voice_db * fade * (2.0 * on_line - 1.0)); // prior is a power
                }
                let w = prior / (1.0 + prior);
                let g = (w * (0.5 * expint((w * post).max(1e-6))).exp()).min(1.0);
                prev[k] = g * g * post;
                gain[k] = g.max(floor);
            }
        }
        for e in p.edits.iter().filter(here).filter(|e| e.reduce_db > 0.0) {
            let g = db(-e.reduce_db);
            for k in band(e.low_hz, e.high_hz.unwrap_or(rate)) {
                // Never go below the room sound left elsewhere, or the edit is heard as a hole.
                let room = (noise[k] * floor * floor / pow[k].max(1e-12)).sqrt();
                gain[k] = gain[k].min(g.max(room));
            }
        }
        if p.deess_db > 0.0 {
            let e = |r: std::ops::Range<usize>| r.map(|k| pow[k] * gain[k] * gain[k]).sum::<f64>();
            let over = 10.0 * (e(band(5000.0, 10000.0)) / (e(band(300.0, 5000.0)) + 1e-9)).log10();
            let want = db(-over.clamp(0.0, p.deess_db));
            ess += (want - ess) * 0.5;
            band(5000.0, 10000.0).for_each(|k| gain[k] *= ess);
        }

        for (s, o) in spec.iter_mut().zip(out.iter_mut()) {
            s.iter_mut().zip(&gain).for_each(|(z, g)| *z *= *g as f32);
            s[0].im = 0.0;
            s[bins - 1].im = 0.0;
            inv.process(s, &mut buf).unwrap();
            for i in 0..n {
                let j = start + i as isize;
                if j >= 0 && (j as usize) < len {
                    o[j as usize] += buf[i] * win[i] * inv_scale;
                }
            }
        }
    }
    a.ch = out;
    Ok(())
}

/// The noise at time t: follows the samples as the noise changes through the file.
fn blend(profiles: &[(f64, Vec<f64>)], t: f64, out: &mut [f64]) {
    let i = profiles.partition_point(|p| p.0 <= t);
    if i == 0 || i == profiles.len() {
        out.copy_from_slice(&profiles[i.min(profiles.len() - 1)].1);
        return;
    }
    let (a, b) = (&profiles[i - 1], &profiles[i]);
    let m = (t - a.0) / (b.0 - a.0);
    for k in 0..out.len() {
        out[k] = a.1[k] * (1.0 - m) + b.1[k] * m;
    }
}

/// Exponential integral E1 (Abramowitz & Stegun 5.1.53 and 5.1.56).
fn expint(x: f64) -> f64 {
    if x <= 1.0 {
        -x.ln() - std::f64::consts::EULER_GAMMA + x * (0.99999193 + x * (-0.24991055 + x * (0.05519968 + x * (-0.00976004 + x * 0.00107857))))
    } else {
        let a = 0.2677737343 + x * (8.6347608925 + x * (18.0590169730 + x * (8.5733287401 + x)));
        let b = 3.9584969228 + x * (21.0996530827 + x * (25.6329561486 + x * (9.5733223454 + x)));
        (-x).exp() / x * a / b
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{filters::testing::*, plan::Span};

    #[test]
    fn steady_noise_drops_by_the_amount_asked() {
        for rate in RATES {
            for level in [0.001, 0.03, 0.3] {
                for ask in [6.0, 12.0, 24.0] {
                    let x = noise(rate as usize, level);
                    let mut a = mono(rate, x.clone());
                    let p = Plan { denoise_db: ask, noise_samples: vec![Span { from: 0.0, to: 0.5 }], ..Default::default() };
                    spectral(&mut a, &p).unwrap();
                    let drop = 10.0 * (power(&x) / power(&a.ch[0])).log10();
                    assert!(drop > ask * 0.75 && drop < ask + 1.0, "{rate} Hz, level {level}: asked {ask}, got {drop:.1}");
                }
            }
        }
    }

    #[test]
    fn deesser_softens_hiss_and_leaves_vowels() {
        for rate in [22050, 44100, 48000] {
            let n = rate as usize;
            let run = |x: &[f32]| {
                let mut a = mono(rate, x.to_vec());
                spectral(&mut a, &Plan { deess_db: 6.0, ..Default::default() }).unwrap();
                10.0 * (power(&a.ch[0]) / power(x)).log10()
            };
            assert!(run(&sine(rate, 7000.0, 0.3, n)) < -4.0, "{rate} Hz");
            assert!(run(&sine(rate, 500.0, 0.3, n)).abs() < 0.2, "{rate} Hz");
        }
    }

    #[test]
    fn safe_on_any_input() {
        for_all_inputs(|a| {
            let p = Plan { deess_db: 6.0, ..Default::default() };
            spectral(a, &p).unwrap();
        });
    }
}
