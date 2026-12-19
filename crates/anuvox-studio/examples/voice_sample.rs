//! What Settings, Dubbing, "Listen" does, from the command line: speaks the sample of a language
//! with the voice of the settings, on an output. usage: voice_sample LANGUAGE [OUTPUT]
fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let code = args.next().unwrap_or_else(|| "bn".into());
    let device = args.next();
    let dirs = anuvox_core::config::Dirs::system()?;
    let config = anuvox_core::config::Config::load(&dirs)?;
    let started = std::time::Instant::now();
    let audio = anuvox_studio::sample(&dirs, &config, &code)?;
    println!("spoken in {:.1} s: {:.1} s of sound", started.elapsed().as_secs_f64(), audio.seconds());
    anuvox_player::play_once(&audio, device.as_deref())?;
    println!("played");
    Ok(())
}
