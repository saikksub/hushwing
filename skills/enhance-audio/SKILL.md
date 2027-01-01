---
name: enhance-audio
description: Remove noise from a voice recording (WAV, MP3, M4A, FLAC) and make the voice clear, using the hushwing command. Use when someone asks to clean, denoise, enhance or fix audio, or to remove hum, hiss, barks, clicks, echo or background noise.
---

# Enhance audio

You are the driver and `hushwing` is the car. Every filter is built in. You only choose settings; never write audio code. You cannot hear the file, so you judge by one picture and a few numbers.

If `hushwing` is not installed, ask the user to install it from https://github.com/saikksub/hushwing.

Say this once, before you start: the recording stays on their computer, but measurements and a picture of the sound are sent to the AI service they use.

## Usual path: one command

1. Run `hushwing clean input.wav input-clean.wav`.
2. Look at the one picture it names: before on top, after below.
3. If the pauses are dark and the voice lines are whole, stop. Tell the user where the file is, what was removed, and which moments the summary called risky. Ask them to listen to those: only a person can confirm how it sounds.

Most recordings end here. Do not run reports, zooms or extra rounds unless step 2 shows a problem.

## If something is wrong

Edit `input-clean.plan.json`, then run `hushwing render input.wav input-clean.plan.json input-clean.wav`. Always render from the original. Two extra rounds at most.

| You see | Change |
|---|---|
| A noise left in a pause (bark, bang, door) | add an edit: `{"from": 5.94, "to": 6.18, "reduce_db": 60}` |
| A noise left beside a word | the same with `low_hz` and `high_hz`, covering only pitches with no voice lines, 15 to 25 dB |
| Voice lines missing or thin after cleaning | lower `isolate_db` to 15 to 20 |
| It still sounds noisy to the user | raise `isolate_db` up to 100 |
| The user still hears an echo | `"echo_db"` 16, `"echo_secs"` 0.4 to 0.6. More than that thins the voice |
| Voice no longer sounds like the speaker | `"tone"` 0.5, or 0 to keep the original balance |
| Picture nearly empty above 8000 Hz (Bluetooth, calls, old recordings) and the user wants a fuller, clearer sound | run step 1 again with `--fuller` at the end. Tell them the sound above that pitch is the computer's guess |
| Flat line along the whole file | add its pitch to `hum_hz` |
| "s" sounds harsh, or voice dull | `deess_db` up to 6, `clarity_db` up to 4 |

To place an edit exactly, zoom into 1 to 3 seconds: `hushwing report input.wav work 5.8 7.8`, and open only the `zoom-` picture.

Never cut a word to remove a noise unless the user agrees. If a noise covers a word completely, say so and suggest re-recording that line.

## Reading the picture

Time runs left to right in seconds, pitch bottom to top in Hz, brighter is louder.

- Stacked, evenly spaced lines that bend together: voice.
- Short bright patch above 4000 Hz beside voice lines: "s" or "sh", keep it.
- Flat line along the whole file: hum. Even haze: hiss or fan.
- Sudden wall across all pitches: bark, bang. Very thin vertical lines: clicks, keyboard.

## All plan settings

Leave out any you don't need. Filters always run in this order.

```json
{
  "repair_clipping": true,
  "repair_clicks": true,
  "repair_pops": true,
  "hum_hz": [50, 150],
  "highpass_hz": 80,
  "isolate_model": "full",
  "isolate_db": 40,
  "echo_db": 12,
  "echo_secs": 0.3,
  "noise_samples": [{"from": 0.0, "to": 0.9}],
  "denoise_db": 0,
  "voice_db": 0,
  "voice_fixes": [],
  "edits": [{"from": 5.94, "to": 6.18, "reduce_db": 60, "why": "bark"}],
  "deess_db": 3,
  "restore_hz": 0,
  "tone": 1,
  "clarity_db": 0,
  "compress_ratio": 2,
  "loudness_lufs": -16
}
```

- `isolate_model`: `"full"` for normal recordings, `"phone"` when the picture is empty above 4000 Hz. The tool picks this itself.
- `repair_pops` softens the thump of air from "p" and "b". `clean` turns it on only when it finds some.
- `echo_db`: `clean` turns this on for normal recordings and leaves it off for `"phone"` ones.
- `restore_hz` rebuilds the missing voice above this pitch and leaves everything below as recorded. Off unless you set it. Use 8000, never 4000: on `"phone"` recordings it lowers speech quality.
- `tone` (0 to 1) measures the voice and moves its low, middle and high balance towards natural speech. Normal differences between people are left alone.
- `loudness_lufs`: -16 suits podcasts, -14 suits online video.
- `denoise_db` (10 to 18) is maths-only cleaning for steady noise. Use it with `isolate_db` 0 when the sound to keep is not a voice. It needs `noise_samples`: at least 0.15 s of background only.
- `voice_db` 12 makes `denoise_db` follow the traced voice in heavy noise. `voice_fixes` corrects the trace, for example `{"from": 0.3, "to": 0.7, "low_hz": 300, "high_hz": 400}`.
