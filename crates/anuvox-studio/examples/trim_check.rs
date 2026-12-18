//! What the limit for dub sound would remove: run on a copy of the database and the clips,
//! never on the real ones, since it removes.
//!
//! cargo run --release -p anuvox-studio --example trim_check -- COPY_OF_DB COPY_OF_CLIPS LIMIT_GB

use anuvox_core::cache::Cache;
use std::time::Duration;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [db, clips, limit] = args.as_slice() else { anyhow::bail!("needs a copy of the database, a copy of the clips and a limit in GB") };
    let cache = Cache::open(db.as_ref(), clips.as_ref())?;
    let before = cache.clip_bytes();
    let done = cache.trim((limit.parse::<f64>()? * 1e9) as u64, &[], Duration::from_secs(3600))?;
    println!("{} MB before; {} dubs and {} MB removed; {} MB left", before / 1_000_000, done.dubs, done.bytes / 1_000_000, cache.clip_bytes() / 1_000_000);
    Ok(())
}
