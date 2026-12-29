//! Loudness, compressor and limiter.
use super::db;
use crate::audio::{Audio, Res};
use ebur128::{EbuR128, Mode};

/// Integrated loudness in LUFS and true peak in dB.
pub fn loudness(a: &Audio) -> Res<(f64, f64)> {
    let mut m = EbuR128::new(a.ch.len() as u32, a.rate, Mode::I | Mode::TRUE_PEAK)?;
    m.add_frames_planar_f32(&a.ch.iter().map(|c| &c[..]).collect::<Vec<_>>())?;
    let mut tp = 0f64;
    for c in 0..a.ch.len() as u32 {
        tp = tp.max(m.true_peak(c)?);
    }
    Ok((m.loudness_global()?, 20.0 * tp.max(1e-9).log10()))
}

/// Turns down words louder than the file's average. Quiet parts, and their noise, are not raised.
pub fn compress(a: &mut Audio, ratio: f64) -> Res<()> {
    let threshold = loudness(a)?.0;
    if !threshold.is_finite() {
        return Ok(()); // too quiet or too short to measure
    }
    let coef = |ms: f64| 1.0 - (-1000.0 / (ms * a.rate as f64)).exp();
    let (attack, release, smooth) = (coef(10.0), coef(150.0), coef(10.0));
    let (mut env, mut cut) = (0f64, 0f64);
    for i in 0..a.len() {
        let e = a.ch.iter().map(|c| (c[i] as f64).powi(2)).sum::<f64>() / a.ch.len() as f64;
        env += (e - env) * smooth;
        let over = (10.0 * env.max(1e-12).log10() - threshold).max(0.0);
        let want = over * (1.0 - 1.0 / ratio);
        cut += (want - cut) * if want > cut { attack } else { release };
        let g = db(-cut) as f32;
        a.ch.iter_mut().for_each(|c| c[i] *= g);
    }
    Ok(())
}

/// Look-ahead limiter: no sample leaves above `top`.
pub fn limit(a: &mut Audio, top: f32) {
    let (n, look) = (a.len(), a.rate as usize / 200);
    let need = |a: &Audio, i: usize| top / a.ch.iter().fold(top, |m, c| m.max(c[i].abs()));
    if (0..n).all(|i| need(a, i) == 1.0) {
        return;
    }
    // Smallest gain needed in the next `look` samples, slow release, then averaged over `look`.
    let release = 1.0 - (-1.0 / (0.1 * a.rate as f64)).exp();
    let mut window = std::collections::VecDeque::<(usize, f64)>::new();
    let (mut held, mut sum, mut g) = (vec![0f64; look], 0f64, 1f64);
    for i in 0..n + look - 1 {
        if i < n {
            let v = need(a, i) as f64;
            while window.back().is_some_and(|w| w.1 >= v) {
                window.pop_back();
            }
            window.push_back((i, v));
        }
        while window.front().is_some_and(|w| w.0 + look <= i) {
            window.pop_front();
        }
        let m = window.front().map_or(1.0, |w| w.1);
        g = if m < g { m } else { g + (m - g) * release };
        sum += g - std::mem::replace(&mut held[i % look], g);
        if let Some(k) = (i + 1).checked_sub(look) {
            let g = (sum / look as f64) as f32;
            a.ch.iter_mut().for_each(|c| c[k] = (c[k] * g).clamp(-top, top));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filters::testing::*;

    #[test]
    fn limiter_holds_every_ceiling() {
        for rate in RATES {
            for top in [0.1, 0.5, 0.84] {
                let mut a = mono(rate, noise(rate as usize / 2, 1.0));
                limit(&mut a, top);
                assert!(a.ch[0].iter().all(|v| v.abs() <= top), "{rate} Hz, {top}");
                let quiet = noise(1000, top * 0.9);
                let mut a = mono(rate, quiet.clone());
                limit(&mut a, top);
                assert_eq!(a.ch[0], quiet, "sound under the ceiling must not change");
            }
        }
    }

    #[test]
    fn compressor_narrows_the_gap_between_loud_and_quiet() {
        for rate in RATES {
            let half = rate as usize;
            let mut last = 20.0;
            for ratio in [1.5, 2.0, 4.0] {
                let mut x = sine(rate, 300.0, 0.05, half);
                x.extend(sine(rate, 300.0, 0.5, half));
                let mut a = mono(rate, x);
                compress(&mut a, ratio).unwrap();
                let level = |r: std::ops::Range<usize>| 10.0 * power(&a.ch[0][r]).log10();
                let gap = level(half + half / 2..half * 2) - level(half / 4..half * 3 / 4);
                assert!(gap < last - 0.2 && gap > 8.0, "{rate} Hz, ratio {ratio}: {gap:.1} dB");
                last = gap;
            }
        }
    }

    #[test]
    fn safe_on_any_input() {
        for_all_inputs(|a| {
            compress(a, 4.0).unwrap();
            limit(a, 0.8);
        });
    }
}
