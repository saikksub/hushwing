//! Runs a plan: the filters, always in this order.
use crate::{
    audio::{Audio, Res},
    filters::{db, denoise, echo, eq, isolate, level, pop, repair, restore, tone},
    plan::Plan,
};

/// Runs the plan. Returns the finished audio and the sound that cleaning took away.
pub fn render(mut a: Audio, p: &Plan) -> Res<(Audio, Audio)> {
    p.check(&a)?;
    let rate = a.rate as f64;
    let original = a.ch.clone();
    for c in &mut a.ch {
        if p.repair_clipping {
            for (s, e) in repair::clipped_runs(c) {
                repair::bridge(c, s, e);
            }
        }
        if p.repair_clicks {
            for (s, e) in repair::clicks(c, a.rate) {
                repair::bridge(c, s, e);
            }
        }
        if p.repair_pops {
            pop::soften(c, a.rate);
        }
        for &h in &p.hum_hz {
            eq::zero_phase(c, eq::notch(h, rate));
        }
        if p.highpass_hz > 0.0 {
            eq::zero_phase(c, eq::highpass(p.highpass_hz, rate));
        }
    }
    if let Some(m) = p.isolate_model.filter(|_| p.isolate_db > 0.0) {
        isolate::isolate(&mut a, m, p.isolate_db)?;
    }
    if p.echo_db > 0.0 {
        echo::reduce(&mut a, p.echo_db, p.echo_secs.unwrap_or(echo::SECS));
    }
    if p.denoise_db > 0.0 || p.deess_db > 0.0 || !p.edits.is_empty() {
        denoise::spectral(&mut a, p)?;
    }
    let mut removed = Audio { rate: a.rate, ch: original };
    for (r, c) in removed.ch.iter_mut().zip(&a.ch) {
        r.iter_mut().zip(c).for_each(|(r, c)| *r -= c);
    }
    if p.restore_hz > 0.0 {
        restore::restore(&mut a, p.restore_hz)?;
    }
    let rate = a.rate as f64;
    if p.tone > 0.0 {
        tone::shape(&mut a, p.tone);
    }
    if p.clarity_db > 0.0 {
        a.ch.iter_mut().for_each(|c| eq::zero_phase(c, eq::peak(3200.0, p.clarity_db / 2.0, rate)));
    }
    if p.compress_ratio > 1.0 {
        level::compress(&mut a, p.compress_ratio)?;
    }
    if let Some(target) = p.loudness_lufs {
        let now = level::loudness(&a)?.0;
        if now.is_finite() {
            let g = db(target - now) as f32;
            a.ch.iter_mut().flatten().for_each(|x| *x *= g);
        }
    }
    level::limit(&mut a, db(-1.5) as f32);
    Ok((a, removed))
}
