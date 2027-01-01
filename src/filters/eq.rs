//! Tone filters: rumble, hum and clarity (RBJ cookbook biquads).
use super::db;
use std::f64::consts::PI;

pub type Biquad = [f64; 5];

fn biquad(b: [f64; 3], a: [f64; 3]) -> Biquad {
    [b[0] / a[0], b[1] / a[0], b[2] / a[0], a[1] / a[0], a[2] / a[0]]
}

pub fn highpass(f: f64, rate: f64) -> Biquad {
    let (s, c) = (2.0 * PI * f / rate).sin_cos();
    let al = s / 2f64.sqrt();
    biquad([(1.0 + c) / 2.0, -1.0 - c, (1.0 + c) / 2.0], [1.0 + al, -2.0 * c, 1.0 - al])
}

/// `q` is how sharp the edge is: 0.71 for one filter alone.
pub fn lowpass(f: f64, q: f64, rate: f64) -> Biquad {
    let (s, c) = (2.0 * PI * f / rate).sin_cos();
    let al = s / (2.0 * q);
    biquad([(1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0], [1.0 + al, -2.0 * c, 1.0 - al])
}

pub fn notch(f: f64, rate: f64) -> Biquad {
    let (s, c) = (2.0 * PI * f / rate).sin_cos();
    let al = s * 2.0 / f; // 4 Hz wide at every harmonic, so little voice is lost
    biquad([1.0, -2.0 * c, 1.0], [1.0 + al, -2.0 * c, 1.0 - al])
}

pub fn peak(f: f64, gain_db: f64, rate: f64) -> Biquad {
    let (s, c) = (2.0 * PI * f / rate).sin_cos();
    let (al, g) = (s / 1.6, db(gain_db / 2.0));
    biquad([1.0 + al * g, -2.0 * c, 1.0 - al * g], [1.0 + al / g, -2.0 * c, 1.0 - al / g])
}

/// Runs the filter forwards then backwards, so it applies twice and never shifts the sound in time.
pub fn zero_phase(x: &mut [f32], q: Biquad) {
    fn run<'a>(x: impl Iterator<Item = &'a mut f32>, q: Biquad) {
        let (mut z1, mut z2) = (0.0, 0.0);
        for v in x {
            let i = *v as f64;
            let o = q[0] * i + z1;
            z1 = q[1] * i - q[3] * o + z2;
            z2 = q[2] * i - q[4] * o;
            *v = o as f32;
        }
    }
    run(x.iter_mut(), q);
    run(x.iter_mut().rev(), q);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filters::testing::*;

    /// How much the filter changes a tone, in dB, away from the ends.
    fn gain(q: Biquad, rate: u32, hz: f64) -> f64 {
        let x = sine(rate, hz, 0.5, rate as usize * 2);
        let mut y = x.clone();
        zero_phase(&mut y, q);
        let mid = rate as usize / 2..rate as usize * 3 / 2;
        10.0 * (power(&y[mid.clone()]) / power(&x[mid])).log10()
    }

    #[test]
    fn highpass_cuts_rumble_and_keeps_voice() {
        for rate in RATES {
            for f in [40.0, 80.0, 150.0, 300.0] {
                let q = highpass(f, rate as f64);
                assert!(gain(q, rate, f / 4.0) < -40.0, "{rate} Hz, {f}");
                assert!(gain(q, rate, f * 3.0).abs() < 0.3, "{rate} Hz, {f}");
            }
        }
    }

    #[test]
    fn lowpass_keeps_only_the_deep_part() {
        for rate in RATES {
            for f in [65.0, 180.0, 1000.0] {
                let q = lowpass(f, 0.71, rate as f64);
                assert!(gain(q, rate, f / 3.0).abs() < 0.3, "{rate} Hz, {f}");
                assert!(gain(q, rate, f * 3.0) < -35.0, "{rate} Hz, {f}");
            }
        }
    }

    #[test]
    fn notch_removes_one_tone_only() {
        for rate in RATES {
            for f in [50.0, 60.0, 150.0, 600.0, 3000.0] {
                let q = notch(f, rate as f64);
                assert!(gain(q, rate, f) < -30.0, "{rate} Hz, {f}");
                assert!(gain(q, rate, f + 20.0).abs() < 0.6, "{rate} Hz, {f}");
            }
        }
    }

    #[test]
    fn clarity_lifts_by_the_amount_asked() {
        for rate in RATES {
            for g in [0.5, 1.0, 3.0] {
                let q = peak(3200.0, g, rate as f64);
                assert!((gain(q, rate, 3200.0) - 2.0 * g).abs() < 0.1, "{rate} Hz, {g}");
                assert!(gain(q, rate, 100.0).abs() < 0.1, "{rate} Hz, {g}");
            }
        }
    }

    #[test]
    fn safe_on_any_input() {
        for_all_inputs(|a| {
            for q in [highpass(80.0, a.rate as f64), notch(50.0, a.rate as f64), peak(3200.0, 3.0, a.rate as f64)] {
                a.ch.iter_mut().for_each(|c| zero_phase(c, q));
            }
        });
    }
}
