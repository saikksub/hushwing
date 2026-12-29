//! Sounds and checks shared by the filter tests.
use crate::audio::Audio;

pub const RATES: [u32; 6] = [8000, 16000, 22050, 44100, 48000, 96000];

/// A buzzy 150 Hz "voice", on in every second half second, starting at 0.5 s.
pub fn voice(rate: u32, secs: f64) -> Vec<f32> {
    (0..(rate as f64 * secs) as usize)
        .map(|i| {
            let t = i as f64 / rate as f64;
            if (t * 2.0) as u32 % 2 == 0 {
                return 0.0;
            }
            let buzz: f64 = (1..=26)
                .map(|h| h as f64)
                .filter(|h| h * 150.0 < rate as f64 * 0.45)
                .map(|h| (t * 150.0 * h * std::f64::consts::TAU).sin() / h)
                .sum();
            (buzz * 0.1) as f32
        })
        .collect()
}

pub fn sine(rate: u32, hz: f64, level: f64, n: usize) -> Vec<f32> {
    (0..n).map(|i| ((i as f64 * hz / rate as f64 * std::f64::consts::TAU).sin() * level) as f32).collect()
}

pub fn noise(n: usize, level: f32) -> Vec<f32> {
    let mut s = 1u32;
    (0..n)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            (s as f32 / u32::MAX as f32 * 2.0 - 1.0) * level
        })
        .collect()
}

pub fn add(a: &[f32], b: &[f32]) -> Vec<f32> {
    a.iter().zip(b).map(|(a, b)| a + b).collect()
}
pub fn err(a: &[f32], b: &[f32]) -> f64 {
    a.iter().zip(b).map(|(a, b)| ((a - b) as f64).powi(2)).sum::<f64>() / a.len() as f64
}
pub fn power(a: &[f32]) -> f64 {
    a.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / a.len() as f64
}
pub fn mono(rate: u32, x: Vec<f32>) -> Audio {
    Audio { rate, ch: vec![x] }
}

/// Runs a filter on every rate with odd lengths, silence, full-scale noise, tiny sound, DC and
/// a lone spike, in stereo. The length must stay the same and every sample must be a real number.
pub fn for_all_inputs(filter: impl Fn(&mut Audio)) {
    for rate in RATES {
        for n in [1, 2, 7, 500, 4097, rate as usize / 2] {
            let mut spike = vec![0.0; n];
            spike[n / 2] = 1.0;
            for (name, x) in [
                ("silence", vec![0.0; n]),
                ("loud", noise(n, 1.0)),
                ("tiny", noise(n, 1e-7)),
                ("constant", vec![0.5; n]),
                ("spike", spike),
            ] {
                let mut a = Audio { rate, ch: vec![x.clone(), noise(n, 0.1)] };
                filter(&mut a);
                for c in &a.ch {
                    assert_eq!(c.len(), n, "{name}, {rate} Hz, {n} samples");
                    assert!(c.iter().all(|v| v.is_finite() && v.abs() < 10.0), "{name}, {rate} Hz, {n} samples");
                }
            }
        }
    }
}
