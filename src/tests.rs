//! Tests of whole plans. Each filter's own tests are in its file.
use crate::{
    audio::Audio,
    clean::render,
    filters::{level::loudness, repair::*, testing::{add, err, noise}, trace},
    plan::Plan,
};

const RATE: u32 = 48000;

fn voice() -> Vec<f32> {
    crate::filters::testing::voice(RATE, 3.0)
}
fn mono(x: Vec<f32>) -> Audio {
    crate::filters::testing::mono(RATE, x)
}
fn plan(json: &str) -> Plan {
    serde_json::from_str(json).unwrap()
}

#[test]
fn an_edit_that_does_nothing_leaves_the_sound_alone() {
    let v = voice();
    let (out, removed) = render(mono(v.clone()), &plan(r#"{"edits":[{"from":0,"to":3}]}"#)).unwrap();
    assert!(err(&out.ch[0], &v) < 1e-10);
    assert!(removed.ch[0].iter().all(|x| x.abs() < 1e-4));
}

#[test]
fn denoise_brings_the_result_closer_to_the_clean_voice() {
    let v = voice();
    let noisy = add(&v, &noise(v.len(), 0.03));
    let p = plan(r#"{"noise_samples":[{"from":0,"to":0.45}],"denoise_db":20}"#);
    let (out, _) = render(mono(noisy.clone()), &p).unwrap();
    let better = 10.0 * (err(&noisy, &v) / err(&out.ch[0], &v)).log10();
    assert!(better > 8.0, "only {better} dB better");
}

#[test]
fn an_edit_removes_only_its_box() {
    let v = voice();
    let p = plan(r#"{"edits":[{"from":0.7,"to":0.8,"reduce_db":60}]}"#);
    let (out, _) = render(mono(v.clone()), &p).unwrap();
    let at = |t: f64| (t * RATE as f64) as usize;
    let zero = vec![0.0; at(0.77) - at(0.73)];
    assert!(err(&out.ch[0][at(0.73)..at(0.77)], &zero) < 1e-7);
    assert!(err(&out.ch[0][at(0.85)..], &v[at(0.85)..]) < 1e-9);
}

#[test]
fn hum_goes_and_the_voice_stays() {
    let v = voice();
    let hum: Vec<f32> = (0..v.len()).map(|i| (i as f32 / RATE as f32 * 50.0 * std::f32::consts::TAU).sin() * 0.1).collect();
    let (out, _) = render(mono(add(&v, &hum)), &plan(r#"{"hum_hz":[50]}"#)).unwrap();
    let mid = RATE as usize..RATE as usize * 2;
    assert!(err(&out.ch[0][mid.clone()], &v[mid]) < 1e-5);
}

#[test]
fn repairs_find_and_fix_the_damage() {
    let clean: Vec<f32> = (0..48000).map(|i| (i as f32 * 0.03).sin() * 0.5).collect();
    let mut click = clean.clone();
    click[24000] += 0.4;
    assert!(clicks(&clean, RATE).is_empty());
    let (out, _) = render(mono(click), &plan(r#"{"repair_clicks":true}"#)).unwrap();
    assert!((out.ch[0][24000] - clean[24000]).abs() < 0.01);

    let clipped: Vec<f32> = clean.iter().map(|x| x.clamp(-0.4, 0.4)).collect();
    assert!(clipped_runs(&clean).is_empty());
    let (out, _) = render(mono(clipped.clone()), &plan(r#"{"repair_clipping":true}"#)).unwrap();
    assert!(err(&out.ch[0], &clean) < err(&clipped, &clean) / 10.0);
}

#[test]
fn loudness_hits_the_target_and_never_clips() {
    let mut x = voice();
    x[60000] = 0.9;
    let (out, _) = render(mono(x), &plan(r#"{"loudness_lufs":-16,"compress_ratio":2}"#)).unwrap();
    let (lufs, _) = loudness(&out).unwrap();
    assert!((lufs + 16.0).abs() < 1.0, "{lufs}");
    assert!(out.ch[0].iter().all(|v| v.abs() <= 0.8414));
}

#[test]
fn the_trace_finds_the_voice_and_obeys_corrections() {
    let v = voice();
    let noisy = add(&v, &noise(v.len(), 0.1));
    let times = [0.2, 0.25, 0.75, 0.76, 0.77];
    let found = trace::trace(&noisy, RATE, &times, &[]);
    assert!(found[..2].iter().all(Option::is_none), "{found:?}");
    assert!(found[2..].iter().all(|p| p.is_some_and(|hz| (hz - 150.0).abs() < 3.0)), "{found:?}");
    let fixes = plan(r#"{"voice_fixes":[{"from":0.7,"to":0.8,"no_voice":true}]}"#).voice_fixes;
    assert!(trace::trace(&noisy, RATE, &times, &fixes).iter().all(Option::is_none));
    let fixes = plan(r#"{"voice_fixes":[{"from":0.7,"to":0.8,"low_hz":280,"high_hz":320}]}"#).voice_fixes;
    assert!(trace::trace(&noisy, RATE, &times, &fixes)[3].is_none_or(|hz| hz > 270.0));
}

#[test]
fn tracing_keeps_faint_voice_lines_that_plain_denoise_loses() {
    let v = voice();
    let noisy = add(&v, &noise(v.len(), 0.4));
    // Strength of the voice's 10th line, 1500 Hz, while the voice is on.
    let line = |x: &[f32]| {
        let (mut re, mut im) = (0f64, 0f64);
        for i in 26400..45600 {
            let (s, c) = (i as f64 / RATE as f64 * 1500.0 * std::f64::consts::TAU).sin_cos();
            re += x[i] as f64 * c;
            im += x[i] as f64 * s;
        }
        re.hypot(im)
    };
    let kept = |voice_db: u32| {
        let p = plan(&format!(r#"{{"noise_samples":[{{"from":0,"to":0.45}}],"denoise_db":12,"voice_db":{voice_db}}}"#));
        line(&render(mono(noisy.clone()), &p).unwrap().0.ch[0]) / line(&v)
    };
    let (plain, traced) = (kept(0), kept(12));
    assert!(plain < 0.8 && traced > plain + 0.1 && traced < 1.2, "plain {plain}, traced {traced}");
}

#[test]
fn bad_plans_are_refused() {
    assert!(serde_json::from_str::<Plan>(r#"{"denoize_db":10}"#).is_err());
    for bad in [
        r#"{"denoise_db":10}"#,
        r#"{"edits":[{"from":2,"to":1}]}"#,
        r#"{"edits":[{"from":9,"to":10}]}"#,
        r#"{"edits":[{"from":0,"to":1,"low_hz":500,"high_hz":100}]}"#,
        r#"{"loudness_lufs":0}"#,
        r#"{"voice_db":10}"#,
        r#"{"isolate_db":40}"#,
        r#"{"echo_db":90}"#,
        r#"{"tone":2}"#,
        r#"{"voice_fixes":[{"from":0,"to":1,"low_hz":300,"high_hz":200}]}"#,
        r#"{"noise_samples":[{"from":0,"to":0.05}],"denoise_db":10}"#,
    ] {
        assert!(render(mono(voice()), &plan(bad)).is_err(), "{bad}");
    }
}

#[test]
fn highs_are_rebuilt_only_where_they_are_missing() {
    use crate::filters::resample::resample;
    let full = add(&voice(), &noise(RATE as usize * 3, 0.02));
    for (stops_at, want) in [(4000, false), (8000, true), (24000, false)] {
        for rate in [2 * stops_at, RATE] {
            let x = resample(&resample(&full, RATE, 2 * stops_at), 2 * stops_at, rate);
            let facts = crate::report::Facts::new(&Audio { rate, ch: vec![x] }, None).unwrap();
            assert_eq!(facts.lacks_highs(rate), want, "stops at {stops_at} Hz, rate {rate}");
        }
    }
    // A little hiss up there is not a voice.
    let hiss = add(&voice(), &noise(RATE as usize * 3, 0.0015));
    let facts = crate::report::Facts::new(&Audio { rate: RATE, ch: vec![hiss] }, None).unwrap();
    assert!(facts.lacks_highs(RATE));
}

#[test]
fn the_automatic_plan_fits_the_recording() {
    for (rate, echo) in [(8000, 0.0), (48000, 12.0)] {
        let x = add(&crate::filters::testing::voice(rate, 3.0), &noise(rate as usize * 3, 0.01));
        let a = Audio { rate, ch: vec![x] };
        let p = crate::report::Facts::new(&a, None).unwrap().plan(&a);
        assert_eq!((p.echo_db, p.tone), (echo, 1.0), "{rate} Hz");
        p.check(&a).unwrap();
    }
}
