//! Splits sound into overlapping short pieces of pitch, lets a filter change them, and joins them again.
use realfft::{RealFftPlanner, num_complex::Complex};
use std::f64::consts::PI;

/// Calls `change` with the spectrum of every piece of `n` samples, a quarter piece apart.
pub fn each(c: &mut [f32], n: usize, mut change: impl FnMut(&mut [Complex<f32>])) {
    let (hop, len) = (n / 4, c.len());
    let win: Vec<f32> = (0..n).map(|i| (0.5 - 0.5 * (2.0 * PI * i as f64 / n as f64).cos()).sqrt() as f32).collect();
    let mut planner = RealFftPlanner::<f32>::new();
    let (fwd, inv) = (planner.plan_fft_forward(n), planner.plan_fft_inverse(n));
    let (mut time, mut spec) = (vec![0f32; n], vec![Complex::new(0f32, 0.0); n / 2 + 1]);
    // Finished samples replace the original only once no later piece needs to read them.
    let mut out = vec![0f32; n];
    for f in 0..=(len + n) / hop {
        let start = (f * hop) as isize - n as isize;
        for i in 0..n {
            let j = start + i as isize;
            time[i] = if j >= 0 { c.get(j as usize).copied().unwrap_or(0.0) * win[i] } else { 0.0 };
        }
        fwd.process(&mut time, &mut spec).unwrap();
        change(&mut spec);
        spec[0].im = 0.0;
        spec[n / 2].im = 0.0;
        inv.process(&mut spec, &mut time).unwrap();
        for i in 0..n {
            out[i] += time[i] * win[i] / (2.0 * n as f32);
        }
        for (i, v) in out[..hop].iter().enumerate() {
            let j = start + i as isize;
            if j >= 0 && (j as usize) < len {
                c[j as usize] = *v;
            }
        }
        out.copy_within(hop.., 0);
        out[n - hop..].fill(0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filters::testing::*;

    #[test]
    fn no_change_gives_the_same_sound_back() {
        for len in [1, 7, 511, 512, 513, 20000] {
            let x = noise(len, 0.5);
            let mut y = x.clone();
            each(&mut y, 512, |_| {});
            assert!(err(&x, &y) < 1e-12, "{len}");
        }
    }
}
