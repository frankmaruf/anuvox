//! Asks the system keyring for a key that is not there, from inside an async runtime as the
//! assistant does, and says how long it took. Run it on a private session bus with a home of
//! its own, so that no real keyring is touched:
//!
//! dbus-run-session -- cargo run --example keyring_probe

use anuvox_core::secrets::{Keyring, Secrets};

fn main() {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("runtime");
    runtime.block_on(async {
        for name in ["provider:probe-missing", "provider:probe-missing"] {
            let at = std::time::Instant::now();
            let got = Keyring.get(name);
            println!("get {name}: {:?} after {:?}", got.map_err(|e| e.to_string()), at.elapsed());
        }
        let at = std::time::Instant::now();
        println!("set: {:?} after {:?}", Keyring.set("provider:probe-set", "x").map_err(|e| e.to_string()), at.elapsed());
        Keyring.delete("provider:probe-set").ok();
    });
}
