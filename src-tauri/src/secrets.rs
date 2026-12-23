//! Secrets (jetons Shopify…) stockés dans le Gestionnaire d'identification Windows,
//! jamais dans la base SQLite ni dans un fichier.
use crate::error::{AppError, AppResult};

const SERVICE: &str = "app.pulse.dashboard";

/// Essais seulement : un fichier à la place du coffre-fort, absent des versions publiées.
#[cfg(any(debug_assertions, feature = "essai"))]
mod test_file {
    use std::collections::BTreeMap;
    fn path() -> Option<std::path::PathBuf> {
        std::env::var_os("PULSE_TEST_SECRETS").map(Into::into)
    }
    fn load() -> BTreeMap<String, String> {
        path().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
    pub fn get(name: &str) -> Option<Option<String>> {
        path().map(|_| load().get(name).cloned())
    }
    pub fn put(name: &str, value: Option<&str>) -> bool {
        let Some(p) = path() else { return false };
        let mut m = load();
        match value {
            Some(v) => m.insert(name.into(), v.into()),
            None => m.remove(name),
        };
        std::fs::write(p, serde_json::to_vec(&m).unwrap_or_default()).is_ok()
    }
}

fn entry(name: &str) -> AppResult<keyring::Entry> {
    keyring::Entry::new(SERVICE, name).map_err(|e| AppError::Secret(e.to_string()))
}

pub fn set(name: &str, value: &str) -> AppResult<()> {
    #[cfg(any(debug_assertions, feature = "essai"))]
    if test_file::put(name, Some(value)) {
        return Ok(());
    }
    entry(name)?
        .set_password(value)
        .map_err(|e| AppError::Secret(e.to_string()))
}

pub fn get(name: &str) -> AppResult<Option<String>> {
    #[cfg(any(debug_assertions, feature = "essai"))]
    if let Some(v) = test_file::get(name) {
        return Ok(v);
    }
    match entry(name)?.get_password() {
        Ok(v) => Ok(Some(v)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(AppError::Secret(e.to_string())),
    }
}

pub fn delete(name: &str) -> AppResult<()> {
    #[cfg(any(debug_assertions, feature = "essai"))]
    if test_file::put(name, None) {
        return Ok(());
    }
    match entry(name)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(AppError::Secret(e.to_string())),
    }
}
