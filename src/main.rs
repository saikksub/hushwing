mod audio;
mod clean;
mod filters;
mod plan;
mod report;
#[cfg(test)]
mod tests;

use audio::Res;
use std::{fs, path::Path};

const HELP: &str = "hushwing: clean voice recordings on your own computer

  hushwing clean <audio> <out.wav>              do everything in one step
         add --fuller to rebuild the highs of a dull recording, such as Bluetooth
  hushwing report <audio> <folder>              measure the file and draw its sound
  hushwing report <audio> <folder> <from> <to>  draw one part, in seconds, close up
         add --plan <plan.json> to see the voice trace with the plan's corrections
  hushwing render <audio> <plan.json> <out.wav> clean the file by following the plan

clean and render also write <out>.removed.wav, which holds only what was taken away.
clean adds <out>.png, before above after, and <out>.plan.json, the plan it used.
Reads WAV, MP3, M4A and FLAC. Your original file is never changed.";

fn main() {
    if let Err(e) = run() {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

fn run() -> Res<()> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut plan = None;
    if args.first().is_some_and(|a| a == "report")
        && let Some(i) = args.iter().position(|a| a == "--plan")
    {
        let path = args.get(i + 1).ok_or("--plan needs a file name")?;
        plan = Some(read_plan(path)?);
        args.drain(i..i + 2);
    }
    let plan = plan.as_ref();
    let fuller = args.first().is_some_and(|a| a == "clean") && args.iter().any(|a| a == "--fuller");
    if fuller {
        args.retain(|a| a != "--fuller");
    }
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["report", input, dir] => report::write(&audio::load(Path::new(input))?, Path::new(dir), None, plan),
        ["report", input, dir, from, to] => {
            let num = |s: &str| s.parse::<f64>().map_err(|_| format!("{s} is not a number of seconds"));
            report::write(&audio::load(Path::new(input))?, Path::new(dir), Some((num(from)?, num(to)?)), plan)
        }
        ["clean", input, out] => {
            let (input, out) = (Path::new(input), Path::new(out));
            let removed = outputs(input, out)?;
            let a = audio::load(input)?;
            let before = report::Facts::new(&a, None)?;
            let mut plan = before.plan(&a);
            if fuller && before.lacks_highs(a.rate) {
                plan.restore_hz = 8000.0;
                println!("highs rebuilt: the sound above 8000 Hz is a guess");
            } else if fuller {
                println!("--fuller left out: it only suits recordings that stop near 8000 Hz, and this one does not");
            }
            let (done, gone) = clean::render(a, &plan)?;
            audio::save(out, &done)?;
            audio::save(&removed, &gone)?;
            let after = report::Facts::new(&done, None)?;
            let (picture, used) = (out.with_extension("png"), out.with_extension("plan.json"));
            report::compare(&before, &after, gone.rate, done.rate, &picture)?;
            fs::write(&used, serde_json::to_string_pretty(&plan)?)?;
            print!("{}", report::summary(&before, &after, &gone, &plan));
            println!("picture: {}\nplan: {}\nremoved sound: {}", picture.display(), used.display(), removed.display());
            Ok(())
        }
        ["render", input, plan, out] => {
            let (input, out) = (Path::new(input), Path::new(out));
            let removed = outputs(input, out)?;
            let (done, gone) = clean::render(audio::load(input)?, &read_plan(plan)?)?;
            audio::save(out, &done)?;
            audio::save(&removed, &gone)?;
            println!("{}\n{}", out.display(), removed.display());
            Ok(())
        }
        ["--version"] => {
            println!("hushwing {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        [] | ["help" | "-h" | "--help"] => {
            println!("{HELP}");
            Ok(())
        }
        _ => Err(format!("I don't understand that command\n\n{HELP}").into()),
    }
}

fn read_plan(path: &str) -> Res<plan::Plan> {
    let text = fs::read_to_string(path).map_err(|e| format!("cannot read {path}: {e}"))?;
    Ok(serde_json::from_str(&text).map_err(|e| format!("{path} is not a valid plan: {e}"))?)
}

/// Refuses names that would harm the original. Returns the name for the removed sound.
fn outputs(input: &Path, out: &Path) -> Res<std::path::PathBuf> {
    if out.extension().is_none_or(|e| !e.eq_ignore_ascii_case("wav")) {
        return Err("the output name must end in .wav".into());
    }
    let removed = out.with_extension("removed.wav");
    for o in [out, &removed] {
        if o.exists() && fs::canonicalize(o)? == fs::canonicalize(input)? {
            return Err("the output would replace your original, choose another name".into());
        }
    }
    Ok(removed)
}
