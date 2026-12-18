//! Keys of paid services (FR-SEC-005): in the system's keyring, never in the settings file,
//! never logged. Without a keyring there is nowhere to keep them, and Anuvox says so.

use anyhow::{Result, anyhow};
use std::{collections::HashMap, sync::Mutex};

pub trait Secrets: Send + Sync {
    fn get(&self, name: &str) -> Result<Option<String>>;
    fn set(&self, name: &str, value: &str) -> Result<()>;
    fn delete(&self, name: &str) -> Result<()>;
}

/// The name under which a provider's key is kept.
pub fn provider_key(provider: &str) -> String {
    format!("provider:{provider}")
}

/// The system's keyring: Secret Service on Linux (KWallet or GNOME Keyring), Credential
/// Manager on Windows, Keychain on macOS.
pub struct Keyring;

const SERVICE: &str = "anuvox";

fn plain(e: &keyring::Error) -> anyhow::Error {
    anyhow!("the system keyring cannot be used ({e}). Keys are kept nowhere else, so this one is not kept")
}

impl Secrets for Keyring {
    fn get(&self, name: &str) -> Result<Option<String>> {
        match keyring::Entry::new(SERVICE, name).and_then(|e| e.get_password()) {
            Ok(key) => Ok(Some(key)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(plain(&e)),
        }
    }
    fn set(&self, name: &str, value: &str) -> Result<()> {
        keyring::Entry::new(SERVICE, name).and_then(|e| e.set_password(value)).map_err(|e| plain(&e))
    }
    fn delete(&self, name: &str) -> Result<()> {
        match keyring::Entry::new(SERVICE, name).and_then(|e| e.delete_credential()) {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(plain(&e)),
        }
    }
}

/// Keys held in memory only, for tests: they never touch the owner's keyring.
#[derive(Default)]
pub struct Memory(Mutex<HashMap<String, String>>);

impl Secrets for Memory {
    fn get(&self, name: &str) -> Result<Option<String>> {
        Ok(self.0.lock().unwrap_or_else(|e| e.into_inner()).get(name).cloned())
    }
    fn set(&self, name: &str, value: &str) -> Result<()> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).insert(name.into(), value.into());
        Ok(())
    }
    fn delete(&self, name: &str) -> Result<()> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).remove(name);
        Ok(())
    }
}

/// A key as it may be shown after it was entered: its last four characters.
pub fn masked(key: &str) -> String {
    let tail: String = key.chars().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect();
    if key.chars().count() <= 8 { "••••".into() } else { format!("••••{tail}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_shown_only_by_their_end() {
        assert_eq!(masked("sk-ant-0123456789abcd"), "••••abcd");
        assert_eq!(masked("short"), "••••");
        let m = Memory::default();
        m.set(&provider_key("x"), "secret").unwrap();
        assert_eq!(m.get("provider:x").unwrap().as_deref(), Some("secret"));
        m.delete("provider:x").unwrap();
        assert_eq!(m.get("provider:x").unwrap(), None);
    }
}
