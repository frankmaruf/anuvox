//! Runs the stand-in for services with a key (anuvox_llm::stand_in) until it is ended, and
//! prints its address first: for trying the window with no account and no cost.
//!
//! cargo run --example api_stand_in [-- 127.0.0.1:PORT]

use std::io::Write;

#[tokio::main(flavor = "current_thread")]
async fn main() -> anyhow::Result<()> {
    let at = std::env::args().nth(1).unwrap_or_else(|| "127.0.0.1:0".into());
    let s = anuvox_llm::stand_in::StandIn::on(&at).await?;
    println!("{}", s.address);
    std::io::stdout().flush()?;
    std::future::pending::<()>().await;
    Ok(())
}
