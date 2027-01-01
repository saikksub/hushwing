//! Follows the pitch of the voice.
use realfft::{RealFftPlanner, num_complex::Complex};
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

/// Where the tool looks by itself, and how far a correction may go.
const LOW: f64 = 80.0;
const HIGH: f64 = 350.0;
pub const LOWEST: f64 = 60.0;
pub const HIGHEST: f64 = 500.0;

/// The plan's correction to the automatic trace: the voice's lowest line is between
/// low_hz and high_hz here, or there is no voice here at all.
#[derive(Deserialize, Serialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Fix {
    pub from: f64,
    pub to: f64,
    #[serde(default = "low")]
    pub low_hz: f64,
    #[serde(default = "high")]
    pub high_hz: f64,
    #[serde(default)]
    pub no_voice: bool,
}
fn low() -> f64 {
    LOW
}
fn high() -> f64 {
    HIGH
}

/// The pitch of the voice at each time, or None where no voice is found.
/// Autocorrelation scores every pitch, then the smoothest strong path through them wins.
pub fn trace(x: &[f32], rate: u32, times: &[f64], fixes: &[Fix]) -> Vec<Option<f64>> {
    // Pitch needs little bandwidth, so work near 8 kHz.
    let step = (rate as usize / 8000).max(1);
    let x: Vec<f32> = x.chunks(step).map(|c| c.iter().sum::<f32>() / c.len() as f32).collect();
    let rate = rate as f64 / step as f64;
    let n = (rate * 0.05) as usize;
    let size = (n * 2).next_power_of_two();
    let (first, last) = ((rate / HIGHEST) as usize, (rate / LOWEST).ceil() as usize);
    let lags = last - first + 1;

    let mut planner = RealFftPlanner::<f32>::new();
    let (fwd, inv) = (planner.plan_fft_forward(size), planner.plan_fft_inverse(size));
    let win: Vec<f32> = (0..n).map(|i| (0.5 - 0.5 * (2.0 * PI * i as f64 / n as f64).cos()) as f32).collect();
    let mut spec = vec![Complex::new(0f32, 0.0); size / 2 + 1];
    let mut correlate = |buf: &mut Vec<f32>| {
        fwd.process(buf, &mut spec).unwrap();
        spec.iter_mut().for_each(|z| *z = Complex::new(z.norm_sqr(), 0.0));
        inv.process(&mut spec, buf).unwrap();
    };
    let mut shape = win.clone();
    shape.resize(size, 0.0);
    correlate(&mut shape);

    let jump = |a: usize, b: usize| 4.0 * ((a + first) as f64 / (b + first) as f64).log2().abs();
    let cost: Vec<f64> = (0..lags * lags).map(|i| jump(i / lags, i % lags)).collect();
    let favour = |lag: usize| 0.08 * (lag as f64 / first as f64).log2();
    let mut scores = Vec::with_capacity(times.len());
    let mut back = Vec::<Vec<u16>>::with_capacity(times.len());
    let mut best = vec![0f64; lags];
    let mut buf = vec![0f32; size];
    for &t in times {
        let start = (t * rate) as isize - n as isize / 2;
        buf.fill(0.0);
        for i in 0..n {
            let j = start + i as isize;
            buf[i] = if j >= 0 { x.get(j as usize).copied().unwrap_or(0.0) * win[i] } else { 0.0 };
        }
        correlate(&mut buf);
        let fix = fixes.iter().rfind(|f| t >= f.from && t <= f.to);
        let (low, high) = fix.map_or((LOW, HIGH), |f| (f.low_hz * 0.97, f.high_hz * 1.03));
        // One extra score on each side lets the peak be placed between lags later.
        let score: Vec<f64> = (first - 1..=last + 1)
            .map(|l| {
                let hz = rate / l as f64;
                if hz < low || hz > high {
                    return 0.0;
                }
                let at = |l: usize| (buf[l] / (buf[0] + 1e-6)) as f64 / (shape[l] / shape[0]) as f64;
                let (l0, c, r) = (at(l - 1), at(l), at(l + 1));
                // The true top of a peak lies between samples.
                let bend = l0 - 2.0 * c + r;
                let top = if c >= l0 && c >= r && bend < -1e-9 { c - (l0 - r).powi(2) / (8.0 * bend) } else { c };
                // A sound that repeats every 5 ms also repeats every 10 ms: prefer the shorter one.
                top - favour(l)
            })
            .collect();
        let (mut next, mut from) = (vec![0f64; lags], vec![0u16; lags]);
        for b in 0..lags {
            let (a, v) = (0..lags).map(|a| (a, best[a] - cost[a * lags + b])).max_by(|p, q| p.1.total_cmp(&q.1)).unwrap();
            next[b] = v + score[b + 1];
            from[b] = a as u16;
        }
        best = next;
        back.push(from);
        scores.push(score);
    }

    let mut at = (0..lags).max_by(|&a, &b| best[a].total_cmp(&best[b])).unwrap();
    let mut out = vec![None; times.len()];
    for i in (0..times.len()).rev() {
        let (l, c, r) = (scores[i][at], scores[i][at + 1], scores[i][at + 2]);
        let fix = fixes.iter().rfind(|f| times[i] >= f.from && times[i] <= f.to);
        let clear = c + favour(at + first);
        let voiced = fix.map_or(clear > 0.45, |f| !f.no_voice && clear > 0.15);
        if voiced {
            let bend = l - 2.0 * c + r;
            let shift = if bend < -1e-9 { (0.5 * (l - r) / bend).clamp(-0.5, 0.5) } else { 0.0 };
            out[i] = Some(rate / ((at + first) as f64 + shift));
        }
        at = back[i][at] as usize;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filters::testing::*;

    #[test]
    fn finds_every_pitch_at_every_rate() {
        let times: Vec<f64> = (20..80).map(|i| i as f64 / 100.0).collect();
        for rate in RATES {
            for hz in [90.0, 120.0, 180.0, 250.0, 330.0] {
                let n = rate as usize;
                let mut x = noise(n, 0.05);
                for h in 1..=8 {
                    x = add(&x, &sine(rate, hz * h as f64, 0.2 / h as f64, n));
                }
                let found = trace(&x, rate, &times, &[]);
                let good = found.iter().flatten().filter(|f| (**f / hz - 1.0).abs() < 0.03).count();
                assert!(good > 54, "{rate} Hz, pitch {hz}: {good} of 60");
            }
        }
    }

    #[test]
    fn hears_no_voice_in_noise_or_silence() {
        let times: Vec<f64> = (10..90).map(|i| i as f64 / 100.0).collect();
        for rate in RATES {
            for x in [noise(rate as usize, 0.5), vec![0.0; rate as usize], vec![0.0; 3]] {
                assert!(trace(&x, rate, &times, &[]).iter().flatten().count() < 8, "{rate} Hz");
            }
        }
    }
}
