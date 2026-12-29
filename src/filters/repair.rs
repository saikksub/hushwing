//! Finds and mends clipped peaks and clicks.

/// Flat tops: 3 or more samples in a row stuck at the file's peak.
pub fn clipped_runs(x: &[f32]) -> Vec<(usize, usize)> {
    let top = x.iter().fold(0f32, |m, v| m.max(v.abs())) * 0.9999;
    if top < 0.1 {
        return vec![];
    }
    runs(x.len(), |i| x[i].abs() >= top && (i == 0 || x[i].signum() == x[i - 1].signum() || x[i - 1].abs() < top))
        .into_iter()
        .filter(|(s, e)| e - s >= 3)
        .collect()
}

/// Spikes shorter than 1 ms that are far sharper than the sound around them.
pub fn clicks(x: &[f32], rate: u32) -> Vec<(usize, usize)> {
    let (w, widest) = (rate as usize / 100, rate as usize / 1000);
    let bend = |i: usize| {
        if i == 0 || i + 1 >= x.len() { 0.0 } else { (x[i + 1] - 2.0 * x[i] + x[i - 1]).abs() as f64 }
    };
    // Total bend within 10 ms either side, kept up to date as i moves along.
    let mut near: f64 = (0..w.min(x.len())).map(bend).sum();
    let mut sharp = vec![false; x.len()];
    for (i, hit) in sharp.iter_mut().enumerate() {
        let count = (i + w).min(x.len()) - i.saturating_sub(w);
        let d = bend(i);
        *hit = d > 0.01 && d > 20.0 * near / count as f64;
        near += if i + w < x.len() { bend(i + w) } else { 0.0 } - if i >= w { bend(i - w) } else { 0.0 };
    }
    runs(x.len(), |i| sharp[i])
        .into_iter()
        .filter(|(s, e)| e - s <= widest)
        .map(|(s, e)| (s.saturating_sub(1), (e + 1).min(x.len())))
        .collect()
}

fn runs(n: usize, hit: impl Fn(usize) -> bool) -> Vec<(usize, usize)> {
    let (mut out, mut start) = (vec![], None);
    for i in 0..=n {
        match (i < n && hit(i), start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                out.push((s, i));
                start = None;
            }
            _ => {}
        }
    }
    out
}

/// Replaces x[s..e] with a smooth curve that follows the slope on both sides.
pub fn bridge(x: &mut [f32], s: usize, e: usize) {
    if s < 2 || e + 1 >= x.len() {
        return;
    }
    let (a, b, n) = (x[s - 1], x[e], (e - s + 1) as f32);
    let (ma, mb) = ((a - x[s - 2]) * n, (x[e + 1] - b) * n);
    let cap = 2.0 * x[s..e].iter().fold(a.abs().max(b.abs()), |m, v| m.max(v.abs()));
    for (i, v) in x.iter_mut().enumerate().take(e).skip(s) {
        let t = (i + 1 - s) as f32 / n;
        let (t2, t3) = (t * t, t * t * t);
        let y = (2.0 * t3 - 3.0 * t2 + 1.0) * a + (t3 - 2.0 * t2 + t) * ma + (3.0 * t2 - 2.0 * t3) * b + (t3 - t2) * mb;
        *v = y.clamp(-cap, cap);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filters::testing::*;

    #[test]
    fn clicks_of_any_size_are_found_and_mended() {
        for rate in RATES {
            for height in [0.2, 0.5, -0.9] {
                let clean = sine(rate, 200.0, 0.4, rate as usize);
                let mut x = clean.clone();
                let at = rate as usize / 2;
                x[at] += height;
                let found = clicks(&x, rate);
                assert_eq!(found.len(), 1, "{rate} Hz, {height}");
                bridge(&mut x, found[0].0, found[0].1);
                assert!((x[at] - clean[at]).abs() < 0.03, "{rate} Hz, {height}: {} vs {}", x[at], clean[at]);
            }
        }
    }

    #[test]
    fn clipping_is_found_at_any_level_and_mended() {
        for rate in RATES {
            for top in [0.2, 0.5, 0.9] {
                let clean = sine(rate, 150.0, top as f64 * 1.25, rate as usize);
                let mut x: Vec<f32> = clean.iter().map(|v| v.clamp(-top, top)).collect();
                let before = err(&x, &clean);
                for (s, e) in clipped_runs(&x) {
                    bridge(&mut x, s, e);
                }
                assert!(err(&x, &clean) < before / 4.0, "{rate} Hz, {top}");
            }
        }
    }

    #[test]
    fn clean_sound_is_left_alone() {
        for rate in RATES {
            for x in [voice(rate, 1.0), noise(rate as usize, 0.3), sine(rate, 440.0, 0.7, rate as usize)] {
                assert!(clicks(&x[..rate as usize / 2], rate).is_empty(), "{rate} Hz");
                assert!(clipped_runs(&x).is_empty(), "{rate} Hz");
            }
        }
    }
}
