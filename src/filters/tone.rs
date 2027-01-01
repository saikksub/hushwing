//! Moves the balance of low, middle and high sounds in a voice towards that of natural speech.
use super::{db, denoise::fft_size, stft};
use crate::audio::Audio;

/// Average speech in 1/3-octave bands, in dB: men and women together, from Moore and others 2008,
/// "Spectro-temporal characteristics of speech at high frequencies", table 1.
const SPEECH: [(f64, f64); 19] = [
    (125.0, 49.1), (160.0, 50.6), (200.0, 53.6), (250.0, 54.6), (315.0, 55.6), (400.0, 56.3), (500.0, 57.0),
    (630.0, 56.3), (800.0, 53.0), (1000.0, 49.3), (1250.0, 48.8), (1600.0, 49.1), (2000.0, 47.4),
    (2500.0, 46.3), (3150.0, 45.2), (4000.0, 42.1), (5000.0, 41.7), (6300.0, 41.0), (8000.0, 40.3),
];
/// Healthy voices differ from the average by about this much, so it is left alone.
const OWN: f64 = 2.0;
/// More change than this sounds unnatural.
const MOST: f64 = 6.0;

/// The change each band needs, as (Hz, dB). Empty when there is no voice to measure.
pub fn measure(a: &Audio) -> Vec<(f64, f64)> {
    let n = fft_size(a.rate);
    let per_bin = a.rate as f64 / n as f64;
    let edge = 2f64.powf(1.0 / 6.0);
    let bands: Vec<_> = SPEECH.iter().filter(|b| b.0 * edge < a.rate as f64 * 0.45).collect();
    // Power of every band in every piece of sound.
    let mut pieces: Vec<Vec<f64>> = vec![];
    for c in &a.ch {
        let mut f = 0;
        stft::each(&mut c.clone(), n, |spec| {
            if pieces.len() <= f {
                pieces.push(vec![0.0; bands.len()]);
            }
            for (sum, (hz, _)) in pieces[f].iter_mut().zip(&bands) {
                let (lo, hi) = (hz / edge / per_bin, hz * edge / per_bin);
                for (k, z) in spec.iter().enumerate().take(hi as usize + 2).skip(lo as usize) {
                    // Each bin counts by how much of it lies inside the band.
                    let share = (hi.min(k as f64 + 0.5) - lo.max(k as f64 - 0.5)).max(0.0);
                    *sum += z.norm_sqr() as f64 * share;
                }
            }
            f += 1;
        });
    }
    let total = |p: &Vec<f64>| p.iter().sum::<f64>();
    let mut loud: Vec<f64> = pieces.iter().map(total).collect();
    loud.sort_by(f64::total_cmp);
    let line = loud[loud.len() * 95 / 100] / 300.0;
    pieces.retain(|p| total(p) > line);
    if line < 1e-6 || pieces.is_empty() {
        return vec![];
    }
    let gap: Vec<f64> = bands
        .iter()
        .enumerate()
        .map(|(i, b)| b.1 - 10.0 * (pieces.iter().map(|p| p[i]).sum::<f64>() / pieces.len() as f64).max(1e-12).log10())
        .collect();
    // Only the shape matters, not the loudness: compare around the middle of the voice.
    let mut middle: Vec<f64> = bands.iter().zip(&gap).filter(|(b, _)| (200.0..=4000.0).contains(&b.0)).map(|x| *x.1).collect();
    middle.sort_by(f64::total_cmp);
    let level = middle[middle.len() / 2];
    // Beyond 12 dB down a band gets less and less help, and none at 24: it is not part of this voice
    // or was never recorded, so boosting it brings up noise.
    let need: Vec<f64> = gap.iter().map(|g| g - level).map(|g| if g > 12.0 { (24.0 - g).max(0.0) } else { g }).collect();
    // Averaged over about an octave, so the voice keeps its own character.
    (0..need.len())
        .map(|i| {
            let near = &need[i.saturating_sub(2)..(i + 3).min(need.len())];
            let g = near.iter().sum::<f64>() / near.len() as f64;
            (bands[i].0, (g.abs() - OWN).clamp(0.0, MOST).copysign(g))
        })
        .collect()
}

/// `amount` is how much of the needed change to make, 0 to 1.
pub fn shape(a: &mut Audio, amount: f64) {
    let bands = measure(a);
    if bands.is_empty() {
        return;
    }
    let n = fft_size(a.rate);
    let gain: Vec<f32> = (0..=n / 2)
        .map(|k| {
            let hz = k as f64 * a.rate as f64 / n as f64;
            let i = bands.partition_point(|b| b.0 < hz);
            let g = if i == 0 {
                bands[0].1
            } else if i == bands.len() {
                bands[i - 1].1
            } else {
                let ((f0, g0), (f1, g1)) = (bands[i - 1], bands[i]);
                g0 + (g1 - g0) * (hz / f0).ln() / (f1 / f0).ln()
            };
            db(g * amount) as f32
        })
        .collect();
    for c in &mut a.ch {
        stft::each(c, n, |spec| spec.iter_mut().zip(&gain).for_each(|(z, g)| *z *= *g));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filters::{eq, testing::*};

    /// Hiss with the balance of speech, then a broad boost or cut.
    fn coloured(rate: u32, hz: f64, g: f64) -> Audio {
        let mut a = mono(rate, noise(rate as usize * 3, 0.5));
        let n = fft_size(rate);
        stft::each(&mut a.ch[0], n, |spec| {
            for (k, z) in spec.iter_mut().enumerate() {
                let f = (k as f64 * rate as f64 / n as f64).max(100.0);
                let b = SPEECH[SPEECH.partition_point(|b| b.0 < f).min(SPEECH.len() - 1)];
                *z *= (db(b.1 - 57.0) / (f / 500.0).sqrt()) as f32;
            }
        });
        eq::zero_phase(&mut a.ch[0], eq::peak(hz, g / 2.0, rate as f64));
        a
    }

    fn at(bands: &[(f64, f64)], hz: f64) -> f64 {
        bands.iter().find(|b| b.0 == hz).unwrap().1
    }

    #[test]
    fn a_boomy_or_dull_voice_is_corrected_the_right_way() {
        for rate in RATES {
            for hz in [250.0, 1000.0, 2500.0] {
                let flat = at(&measure(&coloured(rate, hz, 0.0)), hz);
                let (up, down) = (at(&measure(&coloured(rate, hz, 9.0)), hz), at(&measure(&coloured(rate, hz, -9.0)), hz));
                assert!(flat.abs() < 1.0 && up < -1.0 && down > 1.0, "{rate} Hz, {hz}: {up:.1} {flat:.1} {down:.1}");
            }
        }
    }

    #[test]
    fn shaping_brings_the_balance_closer() {
        for rate in RATES {
            let mut a = mono(rate, add(&voice(rate, 4.0), &noise(rate as usize * 4, 0.01)));
            let far = |a: &Audio| measure(a).iter().map(|b| b.1.abs()).sum::<f64>();
            let before = far(&a);
            shape(&mut a, 1.0);
            assert!(far(&a) < before * 0.8, "{rate} Hz: {before:.1} to {:.1}", far(&a));
        }
    }

    #[test]
    fn never_changes_more_than_the_limit_and_never_moves_the_sound() {
        for rate in RATES {
            for hz in [200.0, 1000.0, 3000.0] {
                let x = sine(rate, hz, 0.1, rate as usize * 2);
                let mut a = mono(rate, x.clone());
                shape(&mut a, 1.0);
                let mid = rate as usize / 2..rate as usize * 3 / 2;
                let g = (power(&a.ch[0][mid.clone()]) / power(&x[mid.clone()])).sqrt();
                assert!(20.0 * g.log10().abs() < MOST + 0.5, "{rate} Hz, {hz}: {g:.2}");
                let same: Vec<f32> = x[mid.clone()].iter().map(|v| v * g as f32).collect();
                assert!(err(&a.ch[0][mid], &same) < 1e-5, "{rate} Hz, {hz}: moved");
            }
        }
    }

    #[test]
    fn missing_highs_are_left_alone() {
        // Phone sound saved at 48 kHz: nothing above 4 kHz.
        let mut a = mono(8000, noise(24000, 0.1));
        a = Audio { rate: 48000, ch: vec![crate::filters::resample::resample(&a.ch[0], 8000, 48000)] };
        assert!(at(&measure(&a), 8000.0) < 0.1);
    }

    #[test]
    fn zero_amount_changes_nothing() {
        let x = voice(48000, 1.0);
        let mut a = mono(48000, x.clone());
        shape(&mut a, 0.0);
        assert!(err(&a.ch[0], &x) < 1e-10);
    }

    #[test]
    fn safe_on_any_input() {
        for_all_inputs(|a| shape(a, 1.0));
    }
}
