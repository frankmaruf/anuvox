# anuvox-speakers

Voice prints of short sound files, so that Anuvox can tell speakers apart and give each one a voice of their own (FR-ASR-007, FR-DUB-008). It is a program of its own because the library it uses, [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx) (Apache-2.0), is large and nothing else in Anuvox needs it. Without it, one voice speaks everybody.

```
CARGO_TARGET_DIR=~/.cache/anuvox-dev/speakers-target cargo build --release
install -D -m 755 ~/.cache/anuvox-dev/speakers-target/release/anuvox-speakers ~/.local/share/anuvox/bin/anuvox-speakers
```

The first build downloads sherpa-onnx's prebuilt library for the system. The model goes into Anuvox's models folder, `speakers/`:

```
https://github.com/k2-fsa/sherpa-onnx/releases/download/speaker-recongition-models/3dspeaker_speech_campplus_sv_zh_en_16k-common_advanced.onnx
sha256 53cab20ba8f2eb2f6e2d89ecc18e88ef3222169b61b4419cbc13666744a4574b
```

Use: `anuvox-speakers MODEL WAV...`, each WAV 16 kHz mono. One line per file: the numbers of its print, or `-` when it is too short. The settings name both (`[speakers] program`, `model`).
