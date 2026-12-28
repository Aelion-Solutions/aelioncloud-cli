use crate::error::{CliError, Result};
#[cfg(all(not(windows), not(test)))]
use keyring_core::Entry;
use std::fmt;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(all(not(windows), not(test)))]
use std::sync::LazyLock;

static PLAINTEXT_FALLBACK_WARNED: AtomicBool = AtomicBool::new(false);

#[cfg(all(not(windows), not(test)))]
static KEYRING_STORE_INIT: LazyLock<keyring_core::Result<()>> = LazyLock::new(|| {
    #[cfg(target_os = "macos")]
    let store = apple_native_keyring_store::keychain::Store::new()?;
    #[cfg(all(
        unix,
        not(any(target_os = "macos", target_os = "ios", target_os = "android"))
    ))]
    let store = zbus_secret_service_keyring_store::Store::new()?;
    #[cfg(all(unix, not(any(target_os = "ios", target_os = "android"))))]
    {
        keyring_core::set_default_store(store);
        Ok(())
    }
    #[cfg(not(all(unix, not(any(target_os = "ios", target_os = "android")))))]
    Err(keyring_core::Error::Invalid(
        "platform".to_string(),
        "unsupported Unix keyring platform".to_string(),
    ))
});

#[cfg(all(not(windows), not(test)))]
fn new_keyring_entry(service: &str, username: &str) -> keyring_core::Result<Entry> {
    if let Err(err) = KEYRING_STORE_INIT.as_ref() {
        return Err(keyring_core::Error::Invalid(
            "store".to_string(),
            err.to_string(),
        ));
    }
    Entry::new(service, username)
}

#[cfg(windows)]
use winapi::um::dpapi::{CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN};
#[cfg(windows)]
use winapi::um::winbase::LocalFree;
#[cfg(windows)]
use winapi::um::wincrypt::DATA_BLOB;

#[cfg(all(not(windows), not(test)))]
const SERVICE_NAME: &str = "aelion-cli";
const ACCESS_TOKEN_SUFFIX: &str = "access-token";
const REFRESH_TOKEN_SUFFIX: &str = "refresh-token";

pub struct SecureStorage {
    #[cfg(all(not(windows), not(test)))]
    access_entry: Option<Entry>,
    #[cfg(all(not(windows), not(test)))]
    refresh_entry: Option<Entry>,
    #[cfg(all(not(windows), not(test)))]
    legacy_access_entry: Option<Entry>,
    #[cfg(all(not(windows), not(test)))]
    legacy_refresh_entry: Option<Entry>,
    #[cfg(all(not(windows), not(test)))]
    keyring_init_error: Option<String>,
    access_path: std::result::Result<PathBuf, String>,
    refresh_path: std::result::Result<PathBuf, String>,
}

impl fmt::Debug for SecureStorage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SecureStorage")
            .field("access_path", &self.access_path)
            .field("refresh_path", &self.refresh_path)
            .finish()
    }
}

impl SecureStorage {
    pub fn new(target: &str) -> Self {
        match secure_store_dir() {
            Ok(base_path) => Self::with_dir(target, base_path),
            Err(err) => Self::with_init_error(target, err),
        }
    }

    pub fn with_dir(target: &str, base_path: PathBuf) -> Self {
        let storage_key = storage_key(target);

        #[cfg(windows)]
        {
            Self {
                access_path: Ok(
                    base_path.join(format!("{}-{}.bin", storage_key, ACCESS_TOKEN_SUFFIX))
                ),
                refresh_path: Ok(
                    base_path.join(format!("{}-{}.bin", storage_key, REFRESH_TOKEN_SUFFIX))
                ),
            }
        }

        #[cfg(all(not(windows), test))]
        {
            Self {
                access_path: Ok(
                    base_path.join(format!("{}-{}.secret", storage_key, ACCESS_TOKEN_SUFFIX))
                ),
                refresh_path: Ok(
                    base_path.join(format!("{}-{}.secret", storage_key, REFRESH_TOKEN_SUFFIX))
                ),
            }
        }

        #[cfg(all(not(windows), not(test)))]
        {
            let mut keyring_init_error: Option<String> = None;
            let access_entry = match new_keyring_entry(
                SERVICE_NAME,
                &format!("{}::{}", storage_key, ACCESS_TOKEN_SUFFIX),
            ) {
                Ok(entry) => Some(entry),
                Err(err) => {
                    keyring_init_error = Some(err.to_string());
                    None
                }
            };
            let refresh_entry = match new_keyring_entry(
                SERVICE_NAME,
                &format!("{}::{}", storage_key, REFRESH_TOKEN_SUFFIX),
            ) {
                Ok(entry) => Some(entry),
                Err(err) => {
                    if keyring_init_error.is_none() {
                        keyring_init_error = Some(err.to_string());
                    }
                    None
                }
            };
            let legacy_access_entry = new_keyring_entry(
                SERVICE_NAME,
                &format!("{}::{}", target, ACCESS_TOKEN_SUFFIX),
            )
            .ok();
            let legacy_refresh_entry = new_keyring_entry(
                SERVICE_NAME,
                &format!("{}::{}", target, REFRESH_TOKEN_SUFFIX),
            )
            .ok();

            Self {
                access_entry,
                refresh_entry,
                legacy_access_entry,
                legacy_refresh_entry,
                keyring_init_error,
                access_path: Ok(
                    base_path.join(format!("{}-{}.secret", storage_key, ACCESS_TOKEN_SUFFIX))
                ),
                refresh_path: Ok(
                    base_path.join(format!("{}-{}.secret", storage_key, REFRESH_TOKEN_SUFFIX))
                ),
            }
        }
    }

    fn with_init_error(_target: &str, message: String) -> Self {
        #[cfg(all(not(windows), not(test)))]
        {
            Self {
                access_entry: None,
                refresh_entry: None,
                legacy_access_entry: None,
                legacy_refresh_entry: None,
                keyring_init_error: None,
                access_path: Err(message.clone()),
                refresh_path: Err(message),
            }
        }

        #[cfg(any(windows, test))]
        {
            Self {
                access_path: Err(message.clone()),
                refresh_path: Err(message),
            }
        }
    }

    fn resolve_path<'a>(
        slot: &'a std::result::Result<PathBuf, String>,
        label: &str,
    ) -> Result<&'a Path> {
        slot.as_deref().map_err(|err| {
            CliError::Config(format!(
                "Failed to resolve secure storage path for {}: {}",
                label, err
            ))
        })
    }

    pub fn get_access_token(&self) -> Result<Option<String>> {
        let path = Self::resolve_path(&self.access_path, "access token")?;

        #[cfg(windows)]
        {
            self.read_file_secret(path, "access token")
        }

        #[cfg(all(not(windows), test))]
        {
            self.read_unix_file_secret(path, "access token")
        }

        #[cfg(all(not(windows), not(test)))]
        {
            self.read_entry_with_fallback(
                self.access_entry.as_ref(),
                self.legacy_access_entry.as_ref(),
                path,
                "access token",
            )
        }
    }

    pub fn get_refresh_token(&self) -> Result<Option<String>> {
        let path = Self::resolve_path(&self.refresh_path, "refresh token")?;

        #[cfg(windows)]
        {
            self.read_file_secret(path, "refresh token")
        }

        #[cfg(all(not(windows), test))]
        {
            self.read_unix_file_secret(path, "refresh token")
        }

        #[cfg(all(not(windows), not(test)))]
        {
            self.read_entry_with_fallback(
                self.refresh_entry.as_ref(),
                self.legacy_refresh_entry.as_ref(),
                path,
                "refresh token",
            )
        }
    }

    pub fn set_access_token(&self, value: Option<&str>) -> Result<()> {
        let path = Self::resolve_path(&self.access_path, "access token")?;
        let normalized = normalize_secret(value);

        #[cfg(windows)]
        {
            self.write_file_secret(path, normalized, "access token")
        }

        #[cfg(all(not(windows), test))]
        {
            self.write_unix_file_secret(path, normalized, "access token")
        }

        #[cfg(all(not(windows), not(test)))]
        {
            self.write_entry_with_fallback(
                self.access_entry.as_ref(),
                self.legacy_access_entry.as_ref(),
                path,
                normalized,
                "access token",
            )
        }
    }

    pub fn set_refresh_token(&self, value: Option<&str>) -> Result<()> {
        let path = Self::resolve_path(&self.refresh_path, "refresh token")?;
        let normalized = normalize_secret(value);

        #[cfg(windows)]
        {
            self.write_file_secret(path, normalized, "refresh token")
        }

        #[cfg(all(not(windows), test))]
        {
            self.write_unix_file_secret(path, normalized, "refresh token")
        }

        #[cfg(all(not(windows), not(test)))]
        {
            self.write_entry_with_fallback(
                self.refresh_entry.as_ref(),
                self.legacy_refresh_entry.as_ref(),
                path,
                normalized,
                "refresh token",
            )
        }
    }

    #[cfg(all(not(windows), not(test)))]
    fn read_entry_with_fallback(
        &self,
        entry: Option<&Entry>,
        legacy_entry: Option<&Entry>,
        fallback_path: &Path,
        label: &str,
    ) -> Result<Option<String>> {
        let mut fallback_reason: Option<String> = self.keyring_init_error.clone();
        if let Some(primary) = entry {
            match primary.get_password() {
                Ok(value) => {
                    return Ok(normalize_secret(Some(&value)).map(str::to_string));
                }
                Err(keyring_core::Error::NoEntry) => {
                    if let Some(legacy) = legacy_entry {
                        if let Ok(value) = legacy.get_password() {
                            return Ok(normalize_secret(Some(&value)).map(str::to_string));
                        }
                    }
                }
                Err(err) => {
                    fallback_reason = Some(err.to_string());
                }
            }
        }

        let secret = self.read_unix_file_secret(fallback_path, label)?;
        if secret.is_some() {
            warn_plaintext_fallback_once(
                "reading",
                label,
                fallback_path,
                fallback_reason.as_deref(),
            );
        }
        Ok(secret)
    }

    #[cfg(all(not(windows), not(test)))]
    fn write_entry_with_fallback(
        &self,
        entry: Option<&Entry>,
        legacy_entry: Option<&Entry>,
        fallback_path: &Path,
        value: Option<&str>,
        label: &str,
    ) -> Result<()> {
        match value {
            Some(secret) => {
                let mut fallback_reason: Option<String> = self.keyring_init_error.clone();
                if let Some(primary) = entry {
                    match primary.set_password(secret) {
                        Ok(()) => {
                            if let Some(legacy) = legacy_entry {
                                let _ = legacy.delete_credential();
                            }
                            let _ = remove_file_if_exists(fallback_path);
                            return Ok(());
                        }
                        Err(err) => {
                            fallback_reason = Some(err.to_string());
                        }
                    }
                }

                self.write_unix_file_secret(fallback_path, Some(secret), label)?;
                warn_plaintext_fallback_once(
                    "storing",
                    label,
                    fallback_path,
                    fallback_reason.as_deref(),
                );
                Ok(())
            }
            None => {
                if let Some(primary) = entry {
                    let _ = primary.delete_credential();
                }
                if let Some(legacy) = legacy_entry {
                    let _ = legacy.delete_credential();
                }
                self.write_unix_file_secret(fallback_path, None, label)
            }
        }
    }

    #[cfg(not(windows))]
    fn read_unix_file_secret(&self, path: &Path, label: &str) -> Result<Option<String>> {
        if !path.exists() {
            return Ok(None);
        }

        let raw =
            fs::read(path).map_err(|err| storage_err("Failed to read", label, "from", err))?;

        let secret = match String::from_utf8(raw) {
            Ok(decoded) => decoded,
            Err(_) => {
                tracing::warn!(
                    path = %path.display(),
                    "corrupted {} in secure storage (invalid UTF-8); clearing unreadable file",
                    label
                );
                let _ = remove_file_if_exists(path);
                return Ok(None);
            }
        };

        match normalize_secret(Some(&secret)) {
            Some(clean) => Ok(Some(clean.to_string())),
            None => {
                let _ = remove_file_if_exists(path);
                Ok(None)
            }
        }
    }

    #[cfg(not(windows))]
    fn write_unix_file_secret(&self, path: &Path, value: Option<&str>, label: &str) -> Result<()> {
        if let Some(secret) = value {
            atomic_write_secret_bytes(path, secret.as_bytes(), label)?;
            return Ok(());
        }

        remove_file_if_exists(path)
            .map_err(|err| storage_err("Failed to clear", label, "from", err))
    }

    #[cfg(windows)]
    fn read_file_secret(&self, path: &Path, label: &str) -> Result<Option<String>> {
        if !path.exists() {
            return Ok(None);
        }

        let encrypted =
            fs::read(path).map_err(|err| storage_err("Failed to read", label, "from", err))?;

        if encrypted.is_empty() {
            tracing::warn!(
                path = %path.display(),
                "empty {} blob in secure storage; clearing file",
                label
            );
            let _ = remove_file_if_exists(path);
            return Ok(None);
        }

        let decrypted = match unprotect_bytes(&encrypted) {
            Ok(bytes) => bytes,
            Err(err) => {
                tracing::warn!(
                    path = %path.display(),
                    reason = %err,
                    "corrupted or undecryptable {} in secure storage; clearing file",
                    label
                );
                let _ = remove_file_if_exists(path);
                return Ok(None);
            }
        };

        let decoded = match String::from_utf8(decrypted) {
            Ok(text) => text,
            Err(_) => {
                tracing::warn!(
                    path = %path.display(),
                    "corrupted {} in secure storage (invalid UTF-8); clearing file",
                    label
                );
                let _ = remove_file_if_exists(path);
                return Ok(None);
            }
        };

        match normalize_secret(Some(&decoded)) {
            Some(clean) => Ok(Some(clean.to_string())),
            None => {
                let _ = remove_file_if_exists(path);
                Ok(None)
            }
        }
    }

    #[cfg(windows)]
    fn write_file_secret(&self, path: &Path, value: Option<&str>, label: &str) -> Result<()> {
        if let Some(secret) = value {
            let encrypted = protect_bytes(secret.as_bytes())
                .map_err(|err| storage_err("Failed to store", label, "in", err))?;

            atomic_write_secret_bytes(path, &encrypted, label)?;
            return Ok(());
        }

        remove_file_if_exists(path)
            .map_err(|err| storage_err("Failed to clear", label, "from", err))
    }
}

fn storage_err(action: &str, label: &str, prep: &str, err: impl fmt::Display) -> CliError {
    CliError::Config(format!(
        "{} {} {} secure storage: {}",
        action, label, prep, err
    ))
}

pub(crate) fn format_plaintext_fallback_warning(
    action: &str,
    label: &str,
    fallback_path: &Path,
    reason: Option<&str>,
) -> String {
    let reason_detail = reason
        .map(str::trim)
        .filter(|r| !r.is_empty())
        .map(|r| format!(" ({})", r))
        .unwrap_or_default();
    format!(
        "OS keyring unavailable while {} {}{}; falling back to plaintext 0600 file '{}'. Configure a system keyring or use AELION_API_KEY/AELION_TOKEN to avoid on-disk credentials.",
        action,
        label,
        reason_detail,
        fallback_path.display()
    )
}

#[cfg_attr(windows, allow(dead_code))]
pub(crate) fn warn_plaintext_fallback_once(
    action: &str,
    label: &str,
    fallback_path: &Path,
    reason: Option<&str>,
) {
    let message = format_plaintext_fallback_warning(action, label, fallback_path, reason);
    tracing::warn!(path = %fallback_path.display(), "{}", message);
    if !PLAINTEXT_FALLBACK_WARNED.swap(true, Ordering::Relaxed) {
        eprintln!("warn: {}", message);
    }
}

fn normalize_secret(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|s| !s.is_empty())
}

fn atomic_write_secret_bytes(path: &Path, bytes: &[u8], label: &str) -> Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| {
            CliError::Config(format!(
                "Secure storage path for {} is missing a parent directory",
                label
            ))
        })?;

    fs::create_dir_all(parent).map_err(|err| storage_err("Failed to prepare", label, "in", err))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(parent, fs::Permissions::from_mode(0o700))
            .map_err(|err| storage_err("Failed to secure directory for", label, "in", err))?;
    }

    let mut temp = tempfile::Builder::new()
        .prefix(".cred-")
        .suffix(".tmp")
        .tempfile_in(parent)
        .map_err(|err| storage_err("Failed to stage", label, "in", err))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(temp.path(), fs::Permissions::from_mode(0o600))
            .map_err(|err| storage_err("Failed to secure permissions for", label, "in", err))?;
    }

    temp.write_all(bytes)
        .and_then(|()| temp.flush())
        .and_then(|()| temp.as_file().sync_all())
        .map_err(|err| storage_err("Failed to write", label, "to", err))?;

    temp.persist(path)
        .map_err(|err| storage_err("Failed to commit", label, "to", err.error))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))
            .map_err(|err| storage_err("Failed to secure permissions for", label, "in", err))?;
    }

    Ok(())
}

fn remove_file_if_exists(path: &Path) -> std::io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}

fn storage_key(target: &str) -> String {
    format!("cred-{:016x}", fnv1a64(target.as_bytes()))
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn secure_store_dir() -> std::result::Result<PathBuf, String> {
    secure_store_dir_with_sources(
        std::env::var("AELION_SECURE_STORE_DIR").ok(),
        dirs::home_dir(),
    )
}

fn secure_store_dir_with_sources(
    env_override: Option<String>,
    home_dir: Option<PathBuf>,
) -> std::result::Result<PathBuf, String> {
    if let Some(custom) = env_override {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return Ok(PathBuf::from(trimmed));
        }
    }

    let home_dir = home_dir
        .ok_or_else(|| "Could not determine home directory for secure storage".to_string())?;
    Ok(home_dir.join(".aelion").join("secure-store"))
}

#[cfg(windows)]
struct LocalFreeGuard(*mut u8);

#[cfg(windows)]
impl Drop for LocalFreeGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                LocalFree(self.0.cast());
            }
        }
    }
}

#[cfg(windows)]
fn protect_bytes(bytes: &[u8]) -> std::result::Result<Vec<u8>, String> {
    if bytes.is_empty() {
        return Err("Cannot encrypt empty secret".to_string());
    }
    let cb_data = u32::try_from(bytes.len())
        .map_err(|_| "Secret payload exceeds maximum DPAPI buffer size".to_string())?;

    let mut input = DATA_BLOB {
        cbData: cb_data,
        pbData: bytes.as_ptr() as *mut u8,
    };
    let mut output = DATA_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };

    let result = unsafe {
        CryptProtectData(
            &mut input,
            std::ptr::null(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };

    if result == 0 {
        return Err(format!(
            "Windows DPAPI encryption failed: {}",
            std::io::Error::last_os_error()
        ));
    }

    let _guard = LocalFreeGuard(output.pbData);
    if output.pbData.is_null() || output.cbData == 0 {
        return Err("Windows DPAPI encryption returned an empty buffer".to_string());
    }

    let encrypted =
        unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec() };
    Ok(encrypted)
}

#[cfg(windows)]
fn unprotect_bytes(bytes: &[u8]) -> std::result::Result<Vec<u8>, String> {
    if bytes.is_empty() {
        return Err("Cannot decrypt empty DPAPI payload".to_string());
    }
    let cb_data = u32::try_from(bytes.len())
        .map_err(|_| "Encrypted payload exceeds maximum DPAPI buffer size".to_string())?;

    let mut input = DATA_BLOB {
        cbData: cb_data,
        pbData: bytes.as_ptr() as *mut u8,
    };
    let mut output = DATA_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };

    let result = unsafe {
        CryptUnprotectData(
            &mut input,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };

    if result == 0 {
        return Err(format!(
            "Windows DPAPI decryption failed: {}",
            std::io::Error::last_os_error()
        ));
    }

    let _guard = LocalFreeGuard(output.pbData);
    if output.pbData.is_null() || output.cbData == 0 {
        return Ok(Vec::new());
    }

    let decrypted =
        unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec() };
    Ok(decrypted)
}

#[cfg(test)]
#[path = "secure_storage.tests.rs"]
mod tests;
