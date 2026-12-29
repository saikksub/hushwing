# Hushwing

Cleans voice recordings on your own computer. Claude decides what to do by looking at a picture of the sound; Hushwing does the work, in Rust.

```sh
cargo install --path .
```

Then open Claude Code in this folder and say: "enhance my-recording.m4a".

It also works alone: `hushwing clean my-recording.m4a clean.wav`

- Reads WAV, MP3, M4A and FLAC. Writes WAV. Never changes your original.
- The recording stays on your computer. With Claude, measurements and a picture of the sound are sent to Claude.
- Needs no graphics card and no internet connection of its own.

Run `hushwing help` for the commands. `.claude/skills/enhance-audio/SKILL.md` lists every setting.

## License

MIT, see `LICENSE`. The voice isolation models are Apache-2.0, see `models/README.md`.
