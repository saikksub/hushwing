//! A digital pop filter: softens the thump that air from "p" and "b" makes in the microphone.
use super::{db, eq};

// These values removed the most pops from 20 studio voices while leaving clean speech alone.
/// Pops are found below this pitch, where a voice has little.
const SUB: f64 = 95.0;
/// Pops are softened below this pitch.
const DEEP: f64 = 150.0;
/// Most that the deep part is turned down, in dB.
const MOST: f64 = 24.0;
/// Longer than this is rumble or music, not a pop.
const LONGEST: f64 = 0.2;

fn below(x: &[f32], hz: f64, rate: u32) -> Vec<f32> {
    let mut y = x.to_vec();
    // Together these two make one sharp, even edge (Butterworth, 4th order).
    for q in [0.541, 1.307] {
        eq::zero_phase(&mut y, eq::lowpass(hz, q, rate as f64));
    }
    y
}

/// Power of every 5 ms.
fn levels(x: &[f32], step: usize) -> Vec<f64> {
    x.chunks(step).map(|c| c.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / c.len() as f64).collect()
}

/// The usual level within 0.3 s either side.
fn usual(level: &[f64], i: usize) -> f64 {
    let mut near = level[i.saturating_sub(60)..(i + 61).min(level.len())].to_vec();
    near.sort_by(f64::total_cmp);
    near[near.len() / 2]
}

/// Where the pops are, as ranges of 5 ms steps.
fn steps(x: &[f32], rate: u32) -> Vec<(usize, usize)> {
    let step = (rate as usize / 200).max(1);
    let sub = levels(&below(x, SUB, rate), step);
    let full = levels(x, step);
    let mut all = full.clone();
    all.sort_by(f64::total_cmp);
    // Quieter than 30 dB under loud speech, a thump goes unnoticed.
    let heard = (all.get(all.len() * 95 / 100).copied().unwrap_or(0.0) * 1e-3).max(1e-9);
    let mut pops: Vec<(usize, usize)> = vec![];
    let mut i = 0;
    while i < sub.len() {
        // Ten times the usual power is a burst. Steady hum and rumble never stand out like that.
        let line = if sub[i] > heard { (10.0 * usual(&sub, i)).max(heard) } else { f64::MAX };
        if sub[i] <= line {
            i += 1;
            continue;
        }
        let start = i;
        while i < sub.len() && sub[i] > line {
            i += 1;
        }
        // A voice that starts suddenly also stirs the deepest sounds, but it is mostly higher sound.
        let most = |l: &[f64]| l.iter().copied().fold(0.0, f64::max);
        let mostly_deep = most(&sub[start..i]) > 0.3 * most(&full[start.saturating_sub(4)..(i + 4).min(full.len())]);
        if mostly_deep && (i - start) as f64 * 0.005 <= LONGEST {
            let (from, to) = (start.saturating_sub(3), (i + 3).min(sub.len()));
            // A burst that wavers around the line is still one pop.
            match pops.last_mut() {
                Some((_, end)) if from <= *end => *end = to,
                _ => pops.push((from, to)),
            }
        }
    }
    pops
}

/// The start of every pop, in seconds.
pub fn find(x: &[f32], rate: u32) -> Vec<f64> {
    steps(x, rate).iter().map(|p| p.0 as f64 * 0.005).collect()
}

/// Brings the deep part of every pop down to its usual level. Everything else stays as it was.
pub fn soften(x: &mut [f32], rate: u32) {
    let pops = steps(x, rate);
    if pops.is_empty() {
        return;
    }
    let step = (rate as usize / 200).max(1);
    let deep = below(x, DEEP, rate);
    let level = levels(&deep, step);
    let mut gain = vec![1f64; level.len()];
    for (s, e) in pops {
        for i in s..e {
            gain[i] = gain[i].min((usual(&level, i) / level[i].max(1e-12)).sqrt().clamp(db(-MOST), 1.0));
        }
    }
    let at = |i: usize| gain[i.min(gain.len() - 1)];
    for (i, (v, d)) in x.iter_mut().zip(&deep).enumerate() {
        // Glides from the middle of one step to the middle of the next, so the change is not heard.
        let t = (i as f64 / step as f64 - 0.5).max(0.0);
        let g = at(t as usize) + (at(t as usize + 1) - at(t as usize)) * t.fract();
        if g < 1.0 {
            *v -= (*d as f64 * (1.0 - g)) as f32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filters::testing::*;

    /// A 60 ms thump that slides down in pitch.
    fn thump(rate: u32, n: usize, at: f64, level: f64) -> Vec<f32> {
        (0..n)
            .map(|i| {
                let t = i as f64 / rate as f64 - at;
                if !(0.0..0.06).contains(&t) {
                    return 0.0;
                }
                let swell = (t / 0.06 * std::f64::consts::PI).sin();
                (level * swell * ((70.0 - 400.0 * t) * t * std::f64::consts::TAU).sin()) as f32
            })
            .collect()
    }

    #[test]
    fn pops_are_found_and_softened() {
        for rate in RATES {
            for level in [0.2, 0.4, 0.8] {
                for at in [0.51, 1.2, 1.52] {
                    let v = voice(rate, 3.0);
                    let popped = add(&v, &thump(rate, v.len(), at, level));
                    let found = find(&popped, rate);
                    assert!(found.len() == 1 && (found[0] - at).abs() < 0.04, "{rate} Hz, {level}, {at}: {found:?}");
                    let mut y = popped.clone();
                    soften(&mut y, rate);
                    let better = 10.0 * (err(&popped, &v) / err(&y, &v)).log10();
                    assert!(better > 6.0, "{rate} Hz, {level}, {at}: only {better:.1} dB better");
                }
            }
        }
    }

    #[test]
    fn sound_without_pops_is_not_touched() {
        for rate in RATES {
            let n = rate as usize * 3;
            let deep = sine(rate, 85.0, 0.3, n);
            // On in every second half second, like `voice`, with the 30 ms start and end of a real one.
            let swell: Vec<f32> = (0..n)
                .map(|i| {
                    let t = (i as f32 / rate as f32) % 1.0 - 0.5;
                    deep[i] * (t / 0.03).min((0.5 - t) / 0.03).clamp(0.0, 1.0)
                })
                .collect();
            for (name, x) in [
                ("voice", voice(rate, 3.0)),
                ("noisy voice", add(&voice(rate, 3.0), &noise(n, 0.05))),
                ("hum", add(&voice(rate, 3.0), &sine(rate, 50.0, 0.2, n))),
                ("deep voice, starting and stopping", swell),
            ] {
                let mut y = x.clone();
                soften(&mut y, rate);
                assert!(x == y, "{name}, {rate} Hz: {:?}", find(&x, rate));
            }
        }
    }

    #[test]
    fn only_the_deep_part_of_the_moment_changes() {
        for rate in RATES {
            let n = rate as usize * 3;
            let high = sine(rate, 1000.0, 0.2, n);
            let mut y = add(&high, &thump(rate, n, 1.5, 0.5));
            soften(&mut y, rate);
            let far = rate as usize * 14 / 10;
            assert!(y[..far] == high[..far], "{rate} Hz: sound before the pop changed");
            let at = rate as usize * 3 / 2;
            let left = power(&y[at..at + rate as usize / 20]) / power(&high[at..at + rate as usize / 20]);
            assert!((0.9..1.6).contains(&left), "{rate} Hz: {left:.2}");
        }
    }

    #[test]
    fn safe_on_any_input() {
        for_all_inputs(|a| a.ch.iter_mut().for_each(|c| soften(c, a.rate)));
    }
}
