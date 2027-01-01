use crate::{
    audio::{Audio, Res},
    filters::{echo, isolate::Model, trace::{self, Fix}},
};
use serde::{Deserialize, Serialize};

/// The settings for one recording. Every step is off unless the plan turns it on.
#[derive(Deserialize, Serialize, Default, Clone)]
#[serde(deny_unknown_fields, default)]
pub struct Plan {
    pub repair_clipping: bool,
    pub repair_clicks: bool,
    pub repair_pops: bool,
    pub highpass_hz: f64,
    pub hum_hz: Vec<f64>,
    pub isolate_db: f64,
    pub isolate_model: Option<Model>,
    pub echo_db: f64,
    pub echo_secs: Option<f64>,
    pub noise_samples: Vec<Span>,
    pub denoise_db: f64,
    pub voice_db: f64,
    pub voice_fixes: Vec<Fix>,
    pub edits: Vec<Edit>,
    pub deess_db: f64,
    /// Rebuild the voice above this pitch. 0 is off.
    pub restore_hz: f64,
    pub tone: f64,
    pub clarity_db: f64,
    pub compress_ratio: f64,
    pub loudness_lufs: Option<f64>,
}

#[derive(Deserialize, Serialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Span {
    pub from: f64,
    pub to: f64,
}

#[derive(Deserialize, Serialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    pub from: f64,
    pub to: f64,
    #[serde(default)]
    pub low_hz: f64,
    #[serde(default)]
    pub high_hz: Option<f64>,
    /// Turn this box down by this much.
    #[serde(default)]
    pub reduce_db: f64,
    /// Use this denoise strength here instead of the plan's.
    #[serde(default)]
    pub denoise_db: Option<f64>,
    #[serde(default)]
    pub why: String,
}

impl Plan {
    pub fn check(&self, a: &Audio) -> Res<()> {
        let range = |name: &str, v: f64, lo: f64, hi: f64| {
            if (lo..=hi).contains(&v) { Ok(()) } else { Err(format!("{name} is {v}, it must be {lo} to {hi}")) }
        };
        let span = |name: &str, from: f64, to: f64| {
            if from >= 0.0 && from < to && from < a.secs() {
                Ok(())
            } else {
                Err(format!("{name} {from} to {to} is not inside this {:.2} s file", a.secs()))
            }
        };
        let nyq = a.rate as f64 / 2.0;
        range("highpass_hz", self.highpass_hz, 0.0, 300.0)?;
        range("echo_db", self.echo_db, 0.0, 20.0)?;
        range("echo_secs", self.echo_secs.unwrap_or(echo::SECS), 0.1, 3.0)?;
        range("isolate_db", self.isolate_db, 0.0, 100.0)?;
        if self.isolate_db > 0.0 && self.isolate_model.is_none() {
            return Err("isolate_db needs isolate_model, \"full\" or \"phone\"".into());
        }
        range("denoise_db", self.denoise_db, 0.0, 40.0)?;
        range("voice_db", self.voice_db, 0.0, 20.0)?;
        range("deess_db", self.deess_db, 0.0, 12.0)?;
        if self.restore_hz != 0.0 {
            range("restore_hz", self.restore_hz, 3000.0, 16000.0)?;
        }
        range("tone", self.tone, 0.0, 1.0)?;
        range("clarity_db", self.clarity_db, 0.0, 6.0)?;
        if self.compress_ratio != 0.0 {
            range("compress_ratio", self.compress_ratio, 1.0, 6.0)?;
        }
        if let Some(l) = self.loudness_lufs {
            range("loudness_lufs", l, -36.0, -9.0)?;
        }
        for &h in &self.hum_hz {
            range("hum_hz", h, 20.0, nyq * 0.95)?;
        }
        for n in &self.noise_samples {
            span("noise sample", n.from, n.to)?;
        }
        for e in &self.edits {
            span("edit", e.from, e.to)?;
            range("reduce_db", e.reduce_db, 0.0, 80.0)?;
            range("edit denoise_db", e.denoise_db.unwrap_or(0.0), 0.0, 40.0)?;
            let high = e.high_hz.unwrap_or(nyq);
            if !(e.low_hz >= 0.0 && e.low_hz < high) {
                return Err(format!("edit at {} s: low_hz must be below high_hz", e.from).into());
            }
        }
        for f in &self.voice_fixes {
            span("voice fix", f.from, f.to)?;
            range("voice fix low_hz", f.low_hz, trace::LOWEST, f.high_hz)?;
            range("voice fix high_hz", f.high_hz, f.low_hz, trace::HIGHEST)?;
        }
        if self.voice_db > 0.0 && self.denoise_db == 0.0 {
            return Err("voice_db steers the noise removal, so it needs denoise_db too".into());
        }
        let denoises = self.denoise_db > 0.0 || self.edits.iter().any(|e| e.denoise_db.unwrap_or(0.0) > 0.0);
        if denoises && self.noise_samples.is_empty() {
            return Err("denoise_db needs at least one entry in noise_samples".into());
        }
        Ok(())
    }
}
