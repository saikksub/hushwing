//! Softens room echo by predicting the late echo from the sound just before it (Lebart 2001).
use super::{db, denoise::fft_size};
use crate::audio::Audio;
use realfft::{RealFftPlanner, num_complex::Complex};
use std::f64::consts::PI;

/// `secs` is how long the room takes to fall silent (RT60): 0.3 small room, 0.6 large, 1+ hall.
pub fn reduce(a: &mut Audio, reduce_db: f64, secs: f64) {
    let n = fft_size(a.rate);
    let (hop, len) = (n / 4, a.len());
    let win: Vec<f32> = (0..n).map(|i| (0.5 - 0.5 * (2.0 * PI * i as f64 / n as f64).cos()).sqrt() as f32).collect();
    let mut planner = RealFftPlanner::<f32>::new();
    let (fwd, inv) = (planner.plan_fft_forward(n), planner.plan_fft_inverse(n));
    // Sound older than 50 ms is echo. By then it has faded by this much.
    let delay = (0.05 * a.rate as f64 / hop as f64).round().max(1.0) as usize;
    let fade = 10f64.powf(-6.0 * (delay * hop) as f64 / a.rate as f64 / secs);
    let floor = db(-reduce_db);
    let (mut time, mut spec) = (vec![0f32; n], vec![Complex::new(0f32, 0.0); n / 2 + 1]);
    for c in &mut a.ch {
        let mut out = vec![0f32; len];
        let mut past = vec![vec![0f64; n / 2 + 1]; delay];
        let mut gain = vec![1f64; n / 2 + 1];
        for f in 0..=(len + n) / hop {
            let start = (f * hop) as isize - n as isize;
            for i in 0..n {
                let j = start + i as isize;
                time[i] = if j >= 0 { c.get(j as usize).copied().unwrap_or(0.0) * win[i] } else { 0.0 };
            }
            fwd.process(&mut time, &mut spec).unwrap();
            let old = &mut past[f % delay];
            for (k, z) in spec.iter_mut().enumerate() {
                let p = z.norm_sqr() as f64;
                let want = (1.0 - fade * old[k] / p.max(1e-12)).max(0.0).sqrt().max(floor);
                gain[k] += (want - gain[k]) * 0.5;
                // Smoothed, so the prediction does not jump with every frame.
                old[k] = if p > old[k] { p } else { 0.3 * old[k] + 0.7 * p };
                *z *= gain[k] as f32;
            }
            spec[0].im = 0.0;
            spec[n / 2].im = 0.0;
            inv.process(&mut spec, &mut time).unwrap();
            for i in 0..n {
                let j = start + i as isize;
                if j >= 0 && (j as usize) < len {
                    out[j as usize] += time[i] * win[i] / (2.0 * n as f32);
                }
            }
        }
        *c = out;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filters::testing::*;

    #[test]
    fn echo_tails_drop_and_dry_speech_survives() {
        for secs in [0.3, 0.6, 1.2] {
            let rate = 16000;
            let dry = voice(rate, 2.0);
            // A simple room: exponentially fading noise.
            let room: Vec<f32> = noise((secs * rate as f64) as usize, 0.05)
                .iter()
                .enumerate()
                .map(|(i, v)| v * 10f32.powf(-3.0 * i as f32 / rate as f32 / secs as f32))
                .collect();
            let mut wet = dry.clone();
            for (i, x) in dry.iter().enumerate().filter(|(_, x)| **x != 0.0) {
                for (j, h) in room.iter().enumerate().take(dry.len() - i) {
                    wet[i + j] += x * h;
                }
            }
            let mut a = mono(rate, wet.clone());
            reduce(&mut a, 15.0, secs);
            // The voice stops at 1.0 s; what follows is only echo.
            let tail = rate as usize * 11 / 10..rate as usize * 13 / 10;
            let drop = 10.0 * (power(&wet[tail.clone()]) / power(&a.ch[0][tail])).log10();
            let talk = rate as usize * 6 / 10..rate as usize * 9 / 10;
            let kept = 10.0 * (power(&a.ch[0][talk.clone()]) / power(&dry[talk])).log10();
            assert!(drop > 4.0, "{secs} s room: tail only {drop:.1} dB lower");
            assert!(kept.abs() < 4.0, "{secs} s room: voice changed by {kept:.1} dB");
        }
    }

    #[test]
    fn safe_on_any_input() {
        for_all_inputs(|a| {
            reduce(a, 20.0, 0.5);
        });
    }
}
