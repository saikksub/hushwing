//! Every filter the plan can use, one per file, each with its own tests.
//! The plan chooses and combines them.
pub mod denoise;
pub mod echo;
pub mod eq;
pub mod isolate;
pub mod level;
pub mod pop;
pub mod repair;
pub mod resample;
pub mod restore;
pub mod stft;
#[cfg(test)]
pub mod testing;
pub mod tone;
pub mod trace;

pub fn db(x: f64) -> f64 {
    10f64.powf(x / 20.0)
}
