# Hushwing

Cleans voice recordings on your own computer, with one command. It removes noise, hum, echo, clicks and pops, and evens out the tone and volume. Written in Rust.

## Install

macOS and Linux, in Terminal:

```sh
curl -fsSL https://raw.githubusercontent.com/saikksub/hushwing/HEAD/install.sh | sh
```

Windows, in PowerShell:

```powershell
irm https://raw.githubusercontent.com/saikksub/hushwing/HEAD/install.ps1 | iex
```

Then open a new terminal window. It installs for your user only and needs no admin password. To update, run the same line again. With Rust, you can instead run `cargo install --git https://github.com/saikksub/hushwing`.

## Use

```sh
hushwing clean my-recording.m4a clean.wav
```

If the recording sounds dull, as from a Bluetooth microphone, add `--fuller` to rebuild the missing highs:

```sh
hushwing clean my-recording.m4a clean.wav --fuller
```

- Reads WAV, MP3, M4A and FLAC. Writes WAV. Never changes your original.
- The recording stays on your computer, and no internet is needed.
- Needs no graphics card.
- Also saves a before and after picture, the settings it used, and the sound it removed.

To change the settings, edit the `.plan.json` file and run `hushwing render my-recording.m4a clean.plan.json clean.wav`. Run `hushwing help` for all commands.

## Optional: use it with Claude Code

Install Hushwing first, then add its [skill file](https://github.com/saikksub/hushwing/blob/HEAD/skills/enhance-audio/SKILL.md).

macOS and Linux:

```sh
curl -fsSL --create-dirs -o ~/.claude/skills/enhance-audio/SKILL.md https://raw.githubusercontent.com/saikksub/hushwing/HEAD/skills/enhance-audio/SKILL.md
```

Windows, in PowerShell:

```powershell
$d = "$HOME\.claude\skills\enhance-audio"; mkdir -Force $d | Out-Null; irm https://raw.githubusercontent.com/saikksub/hushwing/HEAD/skills/enhance-audio/SKILL.md -OutFile "$d\SKILL.md"
```

Open a new Claude Code window in the folder with your recording and say: "enhance my-recording.m4a". The recording stays on your computer, but measurements and a picture of the sound are sent to Claude.

## License

MIT, see `LICENSE`. The voice models are Apache-2.0, see `models/README.md`.
