//! Translates the lines of an S-3 result file (`{"pairs": [{"id", "start", "dur", "src"}]}` per
//! line) with the model on this computer, as a dub does: Anuvox's instructions, batches of 40,
//! the earlier lines and names that go along. Writes one JSON line per line translated and says
//! how long each batch took.
//! usage: local_bench MODELS_FOLDER MODEL_FILE S3.jsonl OUT_FOLDER LANGUAGE...

use anuvox_core::{
    config::{Dirs, LocalModelConfig},
    engine::{TranslateItem, Translator},
    lang, models,
};
use anuvox_llm::{api_translator::ApiTranslator, local_server::LocalSpec};
use std::{io::Write, path::PathBuf, time::Instant};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [data, model, source, out, languages @ ..] = &args[..] else { anyhow::bail!("usage: local_bench DATA_FOLDER MODEL_FILE S3.jsonl OUT_FOLDER LANGUAGE...") };
    let dirs = Dirs { config: PathBuf::from(data).join("config"), data: PathBuf::from(data), cache: PathBuf::from(data).join("cache") };
    let mut items = vec![];
    for line in std::fs::read_to_string(source)?.lines() {
        let v: serde_json::Value = serde_json::from_str(line)?;
        for p in v["pairs"].as_array().into_iter().flatten() {
            let text = p["src"].as_str().unwrap_or_default().to_string();
            items.push(TranslateItem { id: p["id"].as_u64().unwrap_or(0) as u32, text, seconds: p["dur"].as_f64().unwrap_or(2.0), too_long: None });
        }
    }
    let settings = LocalModelConfig::default();
    let program = anuvox_core::config::program(settings.program.as_ref())?;
    let model = PathBuf::from(model);
    let mut spec = LocalSpec::new(program, &settings, model.clone(), dirs.cache.join("local-model.log"));
    spec.args.extend(models::server_args(&dirs, &model));
    println!("{} lines; server arguments {:?}", items.len(), spec.args);
    std::fs::create_dir_all(out)?;
    for code in languages {
        let target = lang::target(code)?;
        let mut t = ApiTranslator::local(spec.clone(), &settings, target);
        let mut file = std::fs::File::create(PathBuf::from(out).join(format!("local-{code}.jsonl")))?;
        let began = Instant::now();
        let mut got = 0;
        for (n, batch) in items.chunks(40).enumerate() {
            let at = Instant::now();
            match t.translate(batch).await {
                Ok(rows) => {
                    got += rows.len();
                    for (id, text) in &rows {
                        writeln!(file, "{}", serde_json::json!({"id": id, "tgt": text}))?;
                    }
                    println!("{code} batch {}: {} of {} lines in {:.1} s", n + 1, rows.len(), batch.len(), at.elapsed().as_secs_f64());
                }
                Err(e) => println!("{code} batch {}: failed after {:.1} s: {e:#}", n + 1, at.elapsed().as_secs_f64()),
            }
        }
        let names = t.terms();
        println!("{code}: {got} of {} lines in {:.1} s; names {names:?}", items.len(), began.elapsed().as_secs_f64());
    }
    Ok(())
}
