use std::{fs::File, path::Path};
use symphonia::core::{
    codecs::audio::AudioDecoderOptions,
    errors::Error,
    formats::{TrackType, probe::Hint},
    io::MediaSourceStream,
};

pub type Res<T> = Result<T, Box<dyn std::error::Error>>;

pub struct Audio {
    pub rate: u32,
    /// One Vec per channel, all the same length.
    pub ch: Vec<Vec<f32>>,
}

impl Audio {
    pub fn len(&self) -> usize {
        self.ch[0].len()
    }
    pub fn mono(&self) -> Vec<f32> {
        (0..self.len()).map(|i| self.ch.iter().map(|c| c[i]).sum::<f32>() / self.ch.len() as f32).collect()
    }
    pub fn secs(&self) -> f64 {
        self.len() as f64 / self.rate as f64
    }
}

// shortcut: the whole file is held in memory (about 1.4 GB per hour of 48 kHz stereo),
// stream it if people clean multi-hour recordings.
pub fn load(path: &Path) -> Res<Audio> {
    let file = File::open(path).map_err(|e| format!("cannot open {}: {e}", path.display()))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(e) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(e);
    }
    let mut format = symphonia::default::get_probe()
        .probe(&hint, mss, Default::default(), Default::default())
        .map_err(|e| format!("{} is not a WAV, MP3, M4A or FLAC file: {e}", path.display()))?;
    let track = format.default_track(TrackType::Audio).ok_or("no audio track in this file")?;
    let id = track.id;
    let params = track.codec_params.as_ref().and_then(|p| p.audio()).ok_or("unknown audio codec")?;
    let mut dec = symphonia::default::get_codecs()
        .make_audio_decoder(params, &AudioDecoderOptions::default())?;

    let (mut rate, mut ch, mut buf) = (0, Vec::<Vec<f32>>::new(), Vec::<Vec<f32>>::new());
    let mut bad = 0;
    while let Some(packet) = format.next_packet()? {
        if packet.track_id != id {
            continue;
        }
        match dec.decode(&packet) {
            Ok(a) => {
                if ch.is_empty() {
                    rate = a.spec().rate();
                    ch = vec![Vec::new(); a.num_planes()];
                } else if rate != a.spec().rate() || ch.len() != a.num_planes() {
                    return Err("the sample rate or channel count changes inside this file".into());
                }
                a.copy_to_vecs_planar(&mut buf);
                for (c, b) in ch.iter_mut().zip(&buf) {
                    c.extend_from_slice(b);
                }
            }
            Err(Error::DecodeError(_)) => bad += 1,
            Err(e) => return Err(e.into()),
        }
    }
    if bad > 0 {
        eprintln!("warning: skipped {bad} damaged packets, so the output is slightly shorter");
    }
    if ch.is_empty() || ch[0].is_empty() {
        return Err("this file contains no audio".into());
    }
    if rate < 8000 {
        return Err("sample rates below 8000 Hz are not supported".into());
    }
    Ok(Audio { rate, ch })
}

pub fn save(path: &Path, a: &Audio) -> Res<()> {
    let spec = hound::WavSpec {
        channels: a.ch.len() as u16,
        sample_rate: a.rate,
        bits_per_sample: 24,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(path, spec)
        .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    for i in 0..a.len() {
        for c in &a.ch {
            w.write_sample((c[i].clamp(-1.0, 1.0) * 8_388_607.0) as i32)?;
        }
    }
    Ok(w.finalize()?)
}
