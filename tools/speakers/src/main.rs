//! Voice prints, so that Anuvox can tell speakers apart (FR-ASR-007). Anuvox runs this like
//! any other engine program; without it, one voice speaks everybody.
//!
//! usage: anuvox-speakers MODEL WAV...
//!
//! Each WAV is 16 kHz mono. For each one a line is printed: the numbers of its voice print,
//! separated by spaces, or "-" when it is too short to tell.

use sherpa_onnx::{SpeakerEmbeddingExtractor, SpeakerEmbeddingExtractorConfig, Wave};
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((model, files)) = args.split_first() else {
        eprintln!("usage: anuvox-speakers MODEL WAV...");
        return ExitCode::from(2);
    };
    let config = SpeakerEmbeddingExtractorConfig { model: Some(model.clone()), num_threads: 2, debug: false, provider: Some("cpu".into()) };
    let Some(extractor) = SpeakerEmbeddingExtractor::create(&config) else {
        eprintln!("cannot load the model {model}");
        return ExitCode::FAILURE;
    };
    for file in files {
        let Some(wave) = Wave::read(file) else {
            eprintln!("cannot read {file}");
            return ExitCode::FAILURE;
        };
        let Some(stream) = extractor.create_stream() else {
            eprintln!("cannot listen to {file}");
            return ExitCode::FAILURE;
        };
        stream.accept_waveform(wave.sample_rate(), wave.samples());
        stream.input_finished();
        let print = if extractor.is_ready(&stream) { extractor.compute(&stream) } else { None };
        match print {
            Some(p) => println!("{}", p.iter().map(|x| format!("{x:.5}")).collect::<Vec<_>>().join(" ")),
            None => println!("-"),
        }
    }
    ExitCode::SUCCESS
}
