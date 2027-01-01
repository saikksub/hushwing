use crate::{
    audio::{Audio, Res},
    filters::{denoise::fft_size, isolate::Model, level::loudness, pop, repair, resample::resample, trace},
    plan::{Plan, Span},
};
use realfft::{RealFftPlanner, num_complex::Complex};
use serde_json::json;
use std::{f64::consts::PI, fs, path::Path};

const W: usize = 1500; // plot size in pixels, without the axes
const H: usize = 640; // the small before/after panels use less
const LEFT: usize = 60;
const BOTTOM: usize = 34;
const PAGE_SECS: f64 = 60.0;

/// Everything the tool measures about a recording.
pub struct Facts {
    mono: Vec<f32>,
    /// Pitch of the voice every 10 ms.
    trace: Vec<Option<f64>>,
    /// Loudness every 10 ms, in dB.
    level: Vec<f64>,
    floor: f64,
    speech: f64,
    hum: Vec<f64>,
    clipped: usize,
    clicks: Vec<f64>,
    pops: Vec<f64>,
}

impl Facts {
    pub fn new(a: &Audio, plan: Option<&Plan>) -> Res<Self> {
        let mono = a.mono();
        let step = a.rate as usize / 100;
        let times: Vec<f64> = (0..a.len() / step).map(|i| i as f64 / 100.0).collect();
        // Energy is averaged over channels, so sound that is out of phase in stereo is not missed.
        let level: Vec<f64> = (0..a.len() / step)
            .map(|f| {
                let sum: f64 = a.ch.iter().flat_map(|c| &c[f * step..(f + 1) * step]).map(|v| (*v as f64).powi(2)).sum();
                10.0 * (sum / (step * a.ch.len()) as f64).max(1e-12).log10()
            })
            .collect();
        if level.is_empty() {
            return Err("this file is too short to analyse".into());
        }
        let mut sorted: Vec<f64> = level.iter().copied().filter(|l| *l > -100.0).collect();
        sorted.sort_by(f64::total_cmp);
        let pct = |p: f64| sorted.get((sorted.len() as f64 * p) as usize).copied().unwrap_or(-120.0);
        Ok(Facts {
            trace: trace::trace(&mono, a.rate, &times, plan.map_or(&[], |p| &p.voice_fixes)),
            floor: pct(0.1),
            speech: pct(0.95),
            hum: hum(&mono, a.rate),
            clipped: a.ch.iter().map(|c| repair::clipped_runs(c).len()).sum(),
            clicks: a.ch.iter().flat_map(|c| repair::clicks(c, a.rate)).map(|(s, _)| r2(s as f64 / a.rate as f64)).collect(),
            pops: pop::find(&mono, a.rate),
            mono,
            level,
        })
    }

    /// The plan the tool would use by itself.
    pub fn plan(&self, a: &Audio) -> Plan {
        let phone = phone_quality(&self.mono, a.rate);
        Plan {
            repair_clipping: self.clipped > 0,
            repair_clicks: !self.clicks.is_empty(),
            repair_pops: !self.pops.is_empty(),
            highpass_hz: 80.0,
            hum_hz: self.hum.clone(),
            isolate_db: 40.0,
            isolate_model: Some(if phone { Model::Phone } else { Model::Full }),
            noise_samples: quiet_spots(&self.level, &self.trace, self.floor),
            // Measured: helps full recordings made in rooms, costs phone-quality ones a little clarity.
            echo_db: if phone { 0.0 } else { 12.0 },
            tone: 1.0,
            deess_db: 3.0,
            compress_ratio: 2.0,
            loudness_lufs: Some(-16.0),
            ..Default::default()
        }
    }

    /// True when the recording stops near 8 kHz. Rebuilding a voice that has its highs would replace them with a guess.
    pub fn lacks_highs(&self, rate: u32) -> bool {
        // Measured: 20 studio recordings hold 5e-4 or more up there, dull phone recordings about 2e-4.
        empty_above(&self.mono, rate, 8000.0, 3.2e-4) && !phone_quality(&self.mono, rate)
    }

    pub fn gap(&self) -> f64 {
        self.speech - self.floor
    }
}

/// True when there is nothing useful above 4 kHz, even if the file claims a higher rate.
fn phone_quality(x: &[f32], rate: u32) -> bool {
    empty_above(x, rate, 4000.0, 3e-5)
}

/// True when the loud moments hold less than this share of the voice's power above `limit` Hz.
fn empty_above(x: &[f32], rate: u32, limit: f64, share: f64) -> bool {
    if rate as f64 <= limit * 2.25 {
        return true;
    }
    let mut sp = Spectrum::new(fft_size(rate));
    let hz = sp.n as f64 / rate as f64;
    let (mut low, mut high) = (vec![], vec![]);
    for i in 0..400 {
        let p = sp.power(x, x.len() * i / 400);
        low.push(p[(500.0 * hz) as usize..(3500.0 * hz) as usize].iter().sum::<f64>());
        let top = ((1.875 * limit * hz) as usize).min(p.len());
        high.push(p[(1.1 * limit * hz) as usize..top].iter().sum::<f64>());
    }
    let loud = |v: &mut Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v[380]
    };
    loud(&mut high) < loud(&mut low) * share
}

/// What `clean` prints: a few lines instead of a full report.
pub fn summary(before: &Facts, after: &Facts, gone: &Audio, plan: &Plan) -> String {
    let mut out = format!("voice above background: {:.0} dB before, {:.0} dB after\n", before.gap(), after.gap());
    out += &format!("pauses with no voice: {:.0} dB before, {:.0} dB after\n", before.floor, after.floor);
    if !plan.hum_hz.is_empty() {
        out += &format!("hum removed: {:?} Hz\n", plan.hum_hz);
    }
    if before.clipped + before.clicks.len() + before.pops.len() > 0 {
        out += &format!("mended: {} clipped spots, {} clicks, {} pops\n", before.clipped, before.clicks.len(), before.pops.len());
    }
    // The riskiest moments: speech where more sound was taken away than kept.
    let n = gone.rate as usize / 4;
    let gone = gone.mono();
    let line = after.speech - 15.0;
    let mut risky: Vec<(f64, usize)> = (0..gone.len() / n)
        .filter(|i| after.level.get(i * 25..(i + 1) * 25).is_some_and(|l| l.iter().filter(|v| **v > line).count() > 12))
        .map(|i| {
            let p = |x: &[f32]| x[i * n..(i + 1) * n].iter().map(|v| (*v as f64).powi(2)).sum::<f64>() + 1e-9;
            (p(&gone) / p(&before.mono), i)
        })
        .filter(|(share, _)| *share > 0.5)
        .collect();
    risky.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut at: Vec<usize> = risky.iter().take(8).map(|r| r.1).collect();
    at.sort();
    let at: Vec<String> = at.iter().map(|i| format!("{:.2}", *i as f64 / 4.0)).collect();
    out + &if at.is_empty() {
        "no risky moments: the voice was louder than the noise everywhere\n".into()
    } else {
        format!("noise was louder than the voice at (seconds): {}\n", at.join(", "))
    }
}

/// The whole file before and after, one above the other in a single picture.
pub fn compare(before: &Facts, after: &Facts, from: u32, rate: u32, file: &Path) -> Res<()> {
    let end = before.mono.len() as f64 / from as f64;
    // Rebuilding the highs can raise the rate. Both pictures must reach the same pitch.
    let old = resample(&before.mono, from, rate);
    save(&[panel(&old, rate, 0.0, end, W, 330, &[]), panel(&after.mono, rate, 0.0, end, W, 330, &[])], file)
}

/// Writes report.json and spectrogram PNGs. With a range, writes only that part, zoomed.
/// With a plan, the voice trace includes the plan's corrections.
pub fn write(a: &Audio, dir: &Path, zoom: Option<(f64, f64)>, plan: Option<&Plan>) -> Res<()> {
    if let Some(p) = plan {
        p.check(a)?;
    }
    if let Some((from, to)) = zoom
        && !(from >= 0.0 && from < to && from < a.secs())
    {
        return Err(format!("{from} to {to} is not inside this {:.2} s file", a.secs()).into());
    }
    fs::create_dir_all(dir)?;
    let facts = Facts::new(a, plan)?;
    let start = facts.plan(a);
    let Facts { mono, trace, level, floor, speech, hum, clipped, clicks, pops } = facts;
    if let Some((from, to)) = zoom {
        for (name, lines) in [("zoom", &[][..]), ("zoom-voice", &trace)] {
            let file = dir.join(format!("{name}-{from}-{to}.png"));
            save(&[panel(&mono, a.rate, from, to.min(a.secs()), W, H, lines)], &file)?;
            println!("{}", file.display());
        }
        return Ok(());
    }
    let (lufs, peak) = loudness(a)?;

    let pages = (a.secs() / PAGE_SECS).ceil() as usize;
    let mut pictures = vec![];
    for i in 0..pages {
        let from = i as f64 * PAGE_SECS;
        let to = (from + PAGE_SECS).min(a.secs());
        // A long file keeps one scale on every page; a short file uses the full width.
        let w = if pages == 1 { W } else { ((to - from) / PAGE_SECS * W as f64).ceil() as usize };
        let name = format!("spectrogram-{:02}.png", i + 1);
        let traced = format!("voice-{:02}.png", i + 1);
        save(&[panel(&mono, a.rate, from, to, w, H, &[])], &dir.join(&name))?;
        save(&[panel(&mono, a.rate, from, to, w, H, &trace)], &dir.join(&traced))?;
        pictures.push(json!({"file": name, "voice_traced": traced, "from": from, "to": r2(to)}));
    }

    let head = json!({
        "seconds": r2(a.secs()), "sample_rate": a.rate, "channels": a.ch.len(),
        "loudness_lufs": lufs.is_finite().then(|| r2(lufs)), "true_peak_db": r2(peak),
        "noise_floor_db": r2(floor), "speech_level_db": r2(speech),
        "clipped_spots": clipped, "click_count": clicks.len(), "click_times": &clicks[..clicks.len().min(50)],
        "pop_times": &pops[..pops.len().min(50)],
        "hum_hz": hum, "pictures": pictures, "starting_plan": start,
    });
    let head = serde_json::to_string_pretty(&head)?;
    // One sound per line keeps the file short enough to read.
    let sounds: Vec<String> = sounds(&mono, a.rate, &level, floor, speech).iter().map(|s| format!("    {s}")).collect();
    let text = format!(
        "{},\n  \"sounds_columns\": [\"from\", \"to\", \"peak_db\", \"rise_db_in_20ms\", \"centre_hz\"],\n  \"sounds\": [\n{}\n  ]\n}}\n",
        head.trim_end_matches('}').trim_end(),
        sounds.join(",\n")
    );
    fs::write(dir.join("report.json"), text)?;
    println!("{}", dir.join("report.json").display());
    Ok(())
}

fn r2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

/// The quietest moment without voice in each minute: 0.4 s if there is one, else 0.16 s.
fn quiet_spots(level: &[f64], trace: &[Option<f64>], floor: f64) -> Vec<Span> {
    let usable: Vec<f64> = (0..level.len())
        .map(|i| {
            let near = &trace[i.saturating_sub(3).min(trace.len())..(i + 4).min(trace.len())];
            // Digital silence says nothing about the noise either.
            if level[i] < -100.0 || near.iter().any(Option::is_some) { f64::INFINITY } else { level[i] }
        })
        .collect();
    let best = |part: &[f64], n: usize| {
        part.windows(n)
            .enumerate()
            // The loudest moment counts, so a word ending inside the window rules it out.
            .map(|(i, w)| (i, w.iter().copied().fold(f64::MIN, f64::max), n))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .filter(|b| b.1 < floor + 10.0)
    };
    let mut out = vec![];
    for (c, part) in usable.chunks(6000).enumerate() {
        if let Some((i, _, n)) = best(part, 40).or_else(|| best(part, 16)) {
            let from = (c * 6000 + i) as f64 / 100.0;
            out.push(Span { from, to: r2(from + n as f64 / 100.0) });
        }
    }
    out
}

/// Every stretch that stands out from the background, with numbers that help tell sounds apart.
fn sounds(x: &[f32], rate: u32, level: &[f64], floor: f64, speech: f64) -> Vec<String> {
    let line = floor + (0.3 * (speech - floor)).max(6.0);
    let mut spans: Vec<(usize, usize)> = vec![];
    for (i, _) in level.iter().enumerate().filter(|(_, l)| **l > line) {
        match spans.last_mut() {
            Some(s) if i - s.1 <= 8 => s.1 = i + 1,
            _ => spans.push((i, i + 1)),
        }
    }
    spans.retain(|(s, e)| e - s >= 3);
    let mut sp = Spectrum::new(fft_size(rate));
    spans
        .iter()
        .map(|&(s, e)| {
            let peak = level[s..e].iter().copied().fold(f64::MIN, f64::max);
            let rise = (s..e).map(|i| level[i] - level[i.saturating_sub(2)]).fold(0.0, f64::max);
            let (mut sum, mut weighted) = (1e-12, 0.0);
            for i in (s..e).step_by(2) {
                for (k, p) in sp.power(x, i * rate as usize / 100).iter().enumerate() {
                    sum += p;
                    weighted += p * k as f64;
                }
            }
            let centre = weighted / sum * rate as f64 / sp.n as f64;
            format!("[{:.2}, {:.2}, {peak:.1}, {rise:.0}, {centre:.0}]", s as f64 / 100.0, e as f64 / 100.0)
        })
        .collect()
}

/// Mains hum: steady narrow peaks at multiples of 50 or 60 Hz.
fn hum(x: &[f32], rate: u32) -> Vec<f64> {
    let n = (rate as usize * 2).next_power_of_two();
    let hz = rate as f64 / n as f64;
    if x.len() < n {
        return vec![];
    }
    let top = (640.0 / hz) as usize;
    let mut sp = Spectrum::new(n);
    let step = ((x.len() - n) / 200).max(n / 4);
    let frames: Vec<Vec<f64>> =
        (n / 2..=x.len() - n / 2).step_by(step).map(|c| sp.power(x, c)[..top].to_vec()).collect();
    // The quieter frames: hum is still there when the voice stops.
    let steady: Vec<f64> = (0..top)
        .map(|k| {
            let mut v: Vec<f64> = frames.iter().map(|f| f[k]).collect();
            v.sort_by(f64::total_cmp);
            v[v.len() / 4]
        })
        .collect();
    let find = |base: f64| -> Vec<f64> {
        (1..=10)
            .map(|m| base * m as f64)
            .filter(|f| {
                let c = (f / hz).round() as usize;
                let (near, far) = ((1.0 / hz).ceil() as usize, (15.0 / hz) as usize);
                let mut around: Vec<f64> =
                    (c - far..c - 3 * near).chain(c + 3 * near..c + far).map(|k| steady[k]).collect();
                around.sort_by(f64::total_cmp);
                let peak = steady[c - near..=c + near].iter().copied().fold(0.0, f64::max);
                peak > 1e-9 && peak > 30.0 * around[around.len() / 2]
            })
            .collect()
    };
    let (a, b) = (find(50.0), find(60.0));
    let best = if a.len() >= b.len() { a } else { b };
    if best.len() >= 2 || best.first().is_some_and(|f| *f <= 60.0) { best } else { vec![] }
}

struct Spectrum {
    n: usize,
    win: Vec<f32>,
    fft: std::sync::Arc<dyn realfft::RealToComplex<f32>>,
    time: Vec<f32>,
    spec: Vec<Complex<f32>>,
    pow: Vec<f64>,
}

impl Spectrum {
    fn new(n: usize) -> Self {
        Spectrum {
            n,
            win: (0..n).map(|i| (0.5 - 0.5 * (2.0 * PI * i as f64 / n as f64).cos()) as f32).collect(),
            fft: RealFftPlanner::new().plan_fft_forward(n),
            time: vec![0.0; n],
            spec: vec![Complex::default(); n / 2 + 1],
            pow: vec![0.0; n / 2 + 1],
        }
    }
    /// Power spectrum of the window centred on sample `centre`; a full-scale sine reads about 1.
    fn power(&mut self, x: &[f32], centre: usize) -> &[f64] {
        for i in 0..self.n {
            let v = (centre + i).checked_sub(self.n / 2).and_then(|j| x.get(j));
            self.time[i] = v.copied().unwrap_or(0.0) * self.win[i];
        }
        self.fft.process(&mut self.time, &mut self.spec).unwrap();
        let scale = (4.0 / self.n as f64).powi(2);
        self.pow.iter_mut().zip(&self.spec).for_each(|(p, z)| *p = z.norm_sqr() as f64 * scale);
        &self.pow
    }
}

// ---- pictures ----

fn mel(f: f64) -> f64 {
    (1.0 + f / 700.0).ln()
}

/// Time runs left to right, pitch runs bottom to top (mel scale), brightness is level.
/// `lines` marks the traced voice, one pitch per 10 ms, in green.
/// Colours always span -100 to -20 dB, so before and after pictures compare directly.
fn panel(x: &[f32], rate: u32, from: f64, to: f64, w: usize, h: usize, lines: &[Option<f64>]) -> Panel {
    let top = (rate as f64 / 2.0).min(16000.0);
    let (iw, ih) = (LEFT + w + 10, h + BOTTOM);
    let mut img = vec![0u8; iw * ih * 3];
    let mut sp = Spectrum::new(fft_size(rate));
    let bin = |y: f64| 700.0 * ((y / h as f64 * mel(top)).exp() - 1.0) * sp_hz(rate);
    let rows: Vec<(usize, usize)> = (0..h)
        .map(|y| {
            let lo = bin(y as f64).round() as usize;
            (lo, (bin(y as f64 + 1.0).round() as usize).max(lo + 1))
        })
        .collect();
    for px in 0..w {
        let t = from + (px as f64 + 0.5) / w as f64 * (to - from);
        let pow = sp.power(x, (t * rate as f64) as usize);
        for (y, &(lo, hi)) in rows.iter().enumerate() {
            let p = pow[lo.min(pow.len() - 1)..hi.min(pow.len()).max(lo.min(pow.len() - 1) + 1)].iter().copied().fold(0.0, f64::max);
            let v = ((10.0 * p.max(1e-12).log10() + 100.0) / 80.0).clamp(0.0, 1.0);
            put(&mut img, iw, LEFT + px, h - 1 - y, colour(v));
        }
        if let Some(Some(hz)) = lines.get((t * 100.0) as usize) {
            for line in (1..=8).map(|m| hz * m as f64).filter(|f| *f < top) {
                let y = h - 1 - (mel(line) / mel(top) * h as f64) as usize;
                put(&mut img, iw, LEFT + px, y, [0, 255, 120]);
            }
        }
    }
    for f in [100, 250, 500, 1000, 2000, 3000, 5000, 8000, 12000] {
        if (f as f64) < top {
            let y = h - 1 - (mel(f as f64) / mel(top) * h as f64) as usize;
            for px in (LEFT - 6..LEFT).chain((LEFT..LEFT + w).step_by(8)) {
                put(&mut img, iw, px, y, [150; 3]);
            }
            text(&mut img, iw, ih, 2, y.saturating_sub(7), &f.to_string());
        }
    }
    let every = [0.05, 0.1, 0.25, 0.5, 1.0, 2.0, 5.0].into_iter().find(|s| (to - from) / s <= 20.0).unwrap_or(10.0);
    for i in (from / every).ceil() as usize..=(to / every) as usize {
        let t = i as f64 * every;
        let px = LEFT + ((t - from) / (to - from) * w as f64) as usize;
        for y in (0..h).step_by(8).chain(h..h + 6) {
            put(&mut img, iw, px.min(iw - 1), y, [150; 3]);
        }
        text(&mut img, iw, ih, px.saturating_sub(16), h + 10, &format!("{}", r2(t)));
    }
    (iw, ih, img)
}

/// Width, height and RGB pixels.
type Panel = (usize, usize, Vec<u8>);

/// Saves panels of equal width, stacked from top to bottom.
fn save(panels: &[Panel], file: &Path) -> Res<()> {
    let h: usize = panels.iter().map(|p| p.1).sum();
    let all: Vec<u8> = panels.iter().flat_map(|p| &p.2).copied().collect();
    let mut enc = png::Encoder::new(std::io::BufWriter::new(fs::File::create(file)?), panels[0].0 as u32, h as u32);
    enc.set_color(png::ColorType::Rgb);
    enc.write_header()?.write_image_data(&all)?;
    Ok(())
}

fn sp_hz(rate: u32) -> f64 {
    fft_size(rate) as f64 / rate as f64
}

fn put(img: &mut [u8], w: usize, x: usize, y: usize, c: [u8; 3]) {
    let i = (y * w + x) * 3;
    img[i..i + 3].copy_from_slice(&c);
}

fn colour(v: f64) -> [u8; 3] {
    const STOPS: [[f64; 3]; 5] =
        [[0., 0., 4.], [80., 18., 123.], [182., 54., 121.], [251., 136., 97.], [252., 253., 191.]];
    let i = ((v * 4.0) as usize).min(3);
    let m = v * 4.0 - i as f64;
    std::array::from_fn(|c| (STOPS[i][c] * (1.0 - m) + STOPS[i + 1][c] * m) as u8)
}

/// Digits and a dot in a 3x5 font, drawn at triple size.
fn text(img: &mut [u8], w: usize, h: usize, x: usize, y: usize, s: &str) {
    const FONT: [u16; 11] = [
        0b111101101101111, 0b010110010010111, 0b111001111100111, 0b111001111001111, 0b101101111001001,
        0b111100111001111, 0b111100111101111, 0b111001001001001, 0b111101111101111, 0b111101111001111,
        0b000000000000010,
    ];
    for (i, ch) in s.chars().enumerate() {
        let g = FONT[ch.to_digit(10).unwrap_or(10) as usize];
        for p in 0..135 {
            let (px, py) = (p % 9, p / 9);
            let (cx, cy) = (x + i * 12 + px, y + py);
            if g >> (14 - (py / 3 * 3 + px / 3)) & 1 == 1 && cx < w && cy < h {
                put(img, w, cx, cy, [255; 3]);
            }
        }
    }
}
