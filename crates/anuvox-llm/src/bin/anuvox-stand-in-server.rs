//! A stand-in for llama.cpp's server, for tests: takes `--model FILE --port N` (other arguments
//! are written out and ignored), answers as `anuvox_llm::stand_in` does, and writes each request
//! it gets to its output. The model file's name changes it: `crash` ends at once as a server
//! that cannot load the model, `slow` takes a second and a half to listen.

use anuvox_llm::stand_in::StandIn;

#[tokio::main(flavor = "current_thread")]
async fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    println!("started with: {}", args.join(" "));
    println!("pid {}", std::process::id());
    let after = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned().unwrap_or_default();
    let (model, port) = (after("--model"), after("--port"));
    if model.contains("crash") {
        eprintln!("error: failed to load model '{model}'");
        std::process::exit(1);
    }
    if model.contains("slow") {
        tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
    }
    let s = StandIn::on(&format!("127.0.0.1:{port}")).await?;
    println!("listening on {}", s.address);
    let mut told = 0;
    loop {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        let seen = s.requests();
        for r in &seen[told..] {
            let body: serde_json::Value = serde_json::from_str(&r.body).unwrap_or_default();
            let turns = body["messages"].as_array().map_or(0, Vec::len);
            println!("request: {} {} model={} turns={turns} max_tokens={}", r.method, r.path, body["model"].as_str().unwrap_or_default(), body["max_tokens"]);
        }
        told = seen.len();
    }
}
