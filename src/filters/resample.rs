//! Changes the sample rate.
use std::f64::consts::PI;

/// Windowed-sinc resampling.
pub fn resample(x: &[f32], from: u32, to: u32) -> Vec<f32> {
    with(x, from, to, 32.0, 0.97)
}

/// The same with a filter `reach` samples long that passes the share `pass` of the possible pitches.
pub fn with(x: &[f32], from: u32, to: u32, reach: f64, pass: f64) -> Vec<f32> {
    if from == to {
        return x.to_vec();
    }
    let (mut a, mut b) = (from as usize, to as usize);
    while b > 0 {
        (a, b) = (b, a % b);
    }
    let (up, down) = (to as usize / a, from as usize / a);
    let cut = (to as f64 / from as f64).min(1.0) * pass;
    let half = (reach / cut).ceil() as isize;
    // One filter for each position an output sample can have between two input samples.
    let table: Vec<Vec<f32>> = (0..up)
        .map(|p| {
            let taps: Vec<f64> = (1 - half..=half)
                .map(|k| {
                    let t = k as f64 - p as f64 / up as f64;
                    let sinc = if t.abs() < 1e-9 { 1.0 } else { (PI * t * cut).sin() / (PI * t * cut) };
                    sinc * (0.5 + 0.5 * (PI * t / (half as f64 + 1.0)).cos())
                })
                .collect();
            let sum: f64 = taps.iter().sum();
            taps.iter().map(|t| (t / sum) as f32).collect()
        })
        .collect();
    (0..(x.len() * up).div_ceil(down))
        .map(|i| {
            let first = (i * down / up) as isize + 1 - half;
            let taps = &table[i * down % up];
            taps.iter()
                .enumerate()
                .map(|(k, t)| t * if first + k as isize >= 0 { x.get((first + k as isize) as usize).copied().unwrap_or(0.0) } else { 0.0 })
                .sum()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filters::testing::*;

    #[test]
    fn there_and_back_changes_nothing_audible() {
        for from in RATES {
            for to in RATES.into_iter().filter(|r| *r != from) {
                let hz = 0.35 * from.min(to) as f64;
                let x = sine(from, hz, 0.5, from as usize / 2);
                let y = resample(&resample(&x, from, to), to, from);
                let mid = from as usize / 10..from as usize * 4 / 10;
                let e = 10.0 * (err(&x[mid.clone()], &y[mid.clone()]) / power(&x[mid])).log10();
                assert!(e < -50.0, "{from} to {to}: {e:.0} dB");
            }
        }
    }

    #[test]
    fn sound_above_the_new_limit_is_removed() {
        for (from, to, hz) in [(48000, 8000, 5000.0), (44100, 16000, 9500.0), (96000, 48000, 30000.0)] {
            let y = resample(&sine(from, hz, 0.5, from as usize / 2), from, to);
            assert!(power(&y[y.len() / 5..y.len() * 4 / 5]) < 1e-7, "{from} to {to}");
        }
    }
}
