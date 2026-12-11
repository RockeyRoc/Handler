use std::sync::Arc;

use dashmap::DashMap;
use handler_core::SecretRef;

use crate::error::{GatewayError, GatewayResult};

/// Cross-platform encrypted/isolated secret storage interface (Windows DPAPI / macOS Keychain / Linux Secret Service / Env).
pub trait SecretStore: Send + Sync {
    fn backend_name(&self) -> &'static str;
    fn set_secret(&self, name: &str, value: &str) -> GatewayResult<()>;
    fn get_secret(&self, name: &str) -> GatewayResult<Option<String>>;
    fn delete_secret(&self, name: &str) -> GatewayResult<()>;
}

/// OS-native keyring backend backed by `keyring` v3 (`windows-native` DPAPI / Credential Manager on Windows).
#[derive(Debug, Clone)]
pub struct OsKeyringStore {
    service_name: String,
}

impl OsKeyringStore {
    pub fn new(service_name: impl Into<String>) -> Self {
        Self {
            service_name: service_name.into(),
        }
    }

    pub fn service_name(&self) -> &str {
        &self.service_name
    }
}

impl Default for OsKeyringStore {
    fn default() -> Self {
        Self::new("handler")
    }
}

impl SecretStore for OsKeyringStore {
    fn backend_name(&self) -> &'static str {
        if cfg!(windows) {
            "windows_dpapi_keyring"
        } else if cfg!(target_os = "macos") {
            "macos_keychain"
        } else {
            "linux_secret_service"
        }
    }

    fn set_secret(&self, name: &str, value: &str) -> GatewayResult<()> {
        let entry = keyring::Entry::new(&self.service_name, name)
            .map_err(|e| GatewayError::SecretStore(e.to_string()))?;
        entry
            .set_password(value)
            .map_err(|e| GatewayError::SecretStore(e.to_string()))
    }

    fn get_secret(&self, name: &str) -> GatewayResult<Option<String>> {
        let entry = keyring::Entry::new(&self.service_name, name)
            .map_err(|e| GatewayError::SecretStore(e.to_string()))?;
        match entry.get_password() {
            Ok(secret) => Ok(Some(secret)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(err) => Err(GatewayError::SecretStore(err.to_string())),
        }
    }

    fn delete_secret(&self, name: &str) -> GatewayResult<()> {
        let entry = keyring::Entry::new(&self.service_name, name)
            .map_err(|e| GatewayError::SecretStore(e.to_string()))?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(err) => Err(GatewayError::SecretStore(err.to_string())),
        }
    }
}

/// Environment-variable read-only secret store.
#[derive(Debug, Clone, Default)]
pub struct EnvSecretStore;

impl SecretStore for EnvSecretStore {
    fn backend_name(&self) -> &'static str {
        "env"
    }

    fn set_secret(&self, name: &str, _value: &str) -> GatewayResult<()> {
        Err(GatewayError::SecretStore(format!(
            "env secret store is read-only; set environment variable '{name}' externally"
        )))
    }

    fn get_secret(&self, name: &str) -> GatewayResult<Option<String>> {
        if let Ok(val) = std::env::var(name) {
            if !val.is_empty() {
                return Ok(Some(val));
            }
        }
        let upper = name.to_ascii_uppercase();
        if let Ok(val) = std::env::var(&upper) {
            if !val.is_empty() {
                return Ok(Some(val));
            }
        }
        Ok(None)
    }

    fn delete_secret(&self, name: &str) -> GatewayResult<()> {
        Err(GatewayError::SecretStore(format!(
            "env secret store is read-only; cannot delete '{name}'"
        )))
    }
}

/// Thread-safe in-memory secret store for isolated tests and ephemeral runs.
#[derive(Debug, Default)]
pub struct MemorySecretStore {
    entries: DashMap<String, String>,
}

impl MemorySecretStore {
    pub fn new() -> Self {
        Self {
            entries: DashMap::new(),
        }
    }
}

impl SecretStore for MemorySecretStore {
    fn backend_name(&self) -> &'static str {
        "memory"
    }

    fn set_secret(&self, name: &str, value: &str) -> GatewayResult<()> {
        self.entries.insert(name.to_string(), value.to_string());
        Ok(())
    }

    fn get_secret(&self, name: &str) -> GatewayResult<Option<String>> {
        Ok(self.entries.get(name).map(|v| v.value().clone()))
    }

    fn delete_secret(&self, name: &str) -> GatewayResult<()> {
        self.entries.remove(name);
        Ok(())
    }
}

/// Builds the configured `SecretStore` backend (`dpapi` / `keyring` / `env`).
pub fn build_secret_store(kind: &str) -> Arc<dyn SecretStore> {
    match kind.trim().to_ascii_lowercase().as_str() {
        "env" => Arc::new(EnvSecretStore),
        _ => Arc::new(OsKeyringStore::default()),
    }
}

/// Resolves a logical credential reference (`secret://...`, `env://...`, `local-no-key`, or literal).
pub fn resolve_secret_ref(raw_ref: &str, store: &dyn SecretStore) -> GatewayResult<String> {
    match SecretRef::parse(raw_ref) {
        SecretRef::None => Ok(String::new()),
        SecretRef::EnvVar { name } => match std::env::var(&name) {
            Ok(val) if !val.trim().is_empty() => Ok(val),
            _ => Err(GatewayError::SecretNotFound(format!("env://{name}"))),
        },
        SecretRef::Keyring { name } => {
            if let Some(val) = store.get_secret(&name)? {
                return Ok(val);
            }
            let upper = name.to_ascii_uppercase();
            if let Ok(val) = std::env::var(&upper) {
                if !val.trim().is_empty() {
                    return Ok(val);
                }
            }
            Err(GatewayError::SecretNotFound(format!("secret://{name}")))
        }
        SecretRef::Inline(val) => Ok(val),
    }
}
