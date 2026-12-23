use crate::error::{CliError, Result};
#[cfg(all(not(windows), not(test)))]
use keyring::Entry;
use std::fs;
use std::path::{Path, PathBuf};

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
    access_path: PathBuf,
    refresh_path: PathBuf,
}

impl SecureStorage {
    pub fn new(target: &str) -> Self {
        let storage_key = storage_key(target);
        let base_path = secure_store_dir();

        #[cfg(windows)]
        {
            Self {
                access_path: base_path.join(format!("{}-{}.bin", storage_key, ACCESS_TOKEN_SUFFIX)),
                refresh_path: base_path
                    .join(format!("{}-{}.bin", storage_key, REFRESH_TOKEN_SUFFIX)),
            }
        }

        #[cfg(all(not(windows), test))]
        {
            Self {
                access_path: base_path
                    .join(format!("{}-{}.secret", storage_key, ACCESS_TOKEN_SUFFIX)),
                refresh_path: base_path
                    .join(format!("{}-{}.secret", storage_key, REFRESH_TOKEN_SUFFIX)),
            }
        }

        #[cfg(all(not(windows), not(test)))]
        {
            let access_entry = Entry::new(
                SERVICE_NAME,
                &format!("{}::{}", storage_key, ACCESS_TOKEN_SUFFIX),
            )
            .ok();
            let refresh_entry = Entry::new(
                SERVICE_NAME,
                &format!("{}::{}", storage_key, REFRESH_TOKEN_SUFFIX),
            )
            .ok();
            let legacy_access_entry = Entry::new(
                SERVICE_NAME,
                &format!("{}::{}", target, ACCESS_TOKEN_SUFFIX),
            )
            .ok();
            let legacy_refresh_entry = Entry::new(
                SERVICE_NAME,
                &format!("{}::{}", target, REFRESH_TOKEN_SUFFIX),
            )
            .ok();

            Self {
                access_entry,
                refresh_entry,
                legacy_access_entry,
                legacy_refresh_entry,
                access_path: base_path
                    .join(format!("{}-{}.secret", storage_key, ACCESS_TOKEN_SUFFIX)),
                refresh_path: base_path
                    .join(format!("{}-{}.secret", storage_key, REFRESH_TOKEN_SUFFIX)),
            }
        }
    }

    pub fn get_access_token(&self) -> Result<Option<String>> {
        #[cfg(windows)]
        {
            self.read_file_secret(&self.access_path, "access token")
        }

        #[cfg(all(not(windows), test))]
        {
            self.read_unix_file_secret(&self.access_path, "access token")
        }

        #[cfg(all(not(windows), not(test)))]
        {
            self.read_entry_with_fallback(
                self.access_entry.as_ref(),
                self.legacy_access_entry.as_ref(),
                &self.access_path,
                "access token",
            )
        }
    }

    pub fn get_refresh_token(&self) -> Result<Option<String>> {
        #[cfg(windows)]
        {
            self.read_file_secret(&self.refresh_path, "refresh token")
        }

        #[cfg(all(not(windows), test))]
        {
            self.read_unix_file_secret(&self.refresh_path, "refresh token")
        }

        #[cfg(all(not(windows), not(test)))]
        {
            self.read_entry_with_fallback(
                self.refresh_entry.as_ref(),
                self.legacy_refresh_entry.as_ref(),
                &self.refresh_path,
                "refresh token",
            )
        }
    }

    pub fn set_access_token(&self, value: Option<&str>) -> Result<()> {
        #[cfg(windows)]
        {
            self.write_file_secret(&self.access_path, value, "access token")
        }

        #[cfg(all(not(windows), test))]
        {
            self.write_unix_file_secret(&self.access_path, value, "access token")
        }

        #[cfg(all(not(windows), not(test)))]
        {
            self.write_entry_with_fallback(
                self.access_entry.as_ref(),
                self.legacy_access_entry.as_ref(),
                &self.access_path,
                value,
                "access token",
            )
        }
    }

    pub fn set_refresh_token(&self, value: Option<&str>) -> Result<()> {
        #[cfg(windows)]
        {
            self.write_file_secret(&self.refresh_path, value, "refresh token")
        }

        #[cfg(all(not(windows), test))]
        {
            self.write_unix_file_secret(&self.refresh_path, value, "refresh token")
        }

        #[cfg(all(not(windows), not(test)))]
        {
            self.write_entry_with_fallback(
                self.refresh_entry.as_ref(),
                self.legacy_refresh_entry.as_ref(),
                &self.refresh_path,
                value,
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
        if let Some(primary) = entry {
            match primary.get_password() {
                Ok(value) => return Ok(Some(value)),
                Err(keyring::Error::NoEntry) => {
                    if let Some(legacy) = legacy_entry {
                        if let Ok(value) = legacy.get_password() {
                            return Ok(Some(value));
                        }
                    }
                }
                Err(err) => {
                    tracing::debug!(
                        error = %err,
                        "OS keyring unavailable while reading {}; falling back to 0600 file store",
                        label
                    );
                }
            }
        }

        self.read_unix_file_secret(fallback_path, label)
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
                            tracing::debug!(
                                error = %err,
                                "OS keyring unavailable while storing {}; falling back to 0600 file store",
                                label
                            );
                        }
                    }
                }

                self.write_unix_file_secret(fallback_path, Some(secret), label)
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

        let secret = fs::read_to_string(path).map_err(|err| {
            CliError::Config(format!(
                "Failed to read {} from secure storage: {}",
                label, err
            ))
        })?;

        Ok(Some(secret))
    }

    #[cfg(not(windows))]
    fn write_unix_file_secret(&self, path: &Path, value: Option<&str>, label: &str) -> Result<()> {
        use std::os::unix::fs::PermissionsExt;

        if let Some(secret) = value {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).map_err(|err| {
                    CliError::Config(format!(
                        "Failed to prepare secure storage for {}: {}",
                        label, err
                    ))
                })?;
                let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
            }

            fs::write(path, secret.as_bytes()).map_err(|err| {
                CliError::Config(format!(
                    "Failed to store {} in secure storage: {}",
                    label, err
                ))
            })?;
            fs::set_permissions(path, fs::Permissions::from_mode(0o600)).map_err(|err| {
                CliError::Config(format!(
                    "Failed to secure permissions for {}: {}",
                    label, err
                ))
            })?;
            return Ok(());
        }

        remove_file_if_exists(path).map_err(|err| {
            CliError::Config(format!(
                "Failed to clear {} from secure storage: {}",
                label, err
            ))
        })
    }

    #[cfg(windows)]
    fn read_file_secret(&self, path: &Path, label: &str) -> Result<Option<String>> {
        if !path.exists() {
            return Ok(None);
        }

        let encrypted = fs::read(path).map_err(|err| {
            CliError::Config(format!(
                "Failed to read {} from secure storage: {}",
                label, err
            ))
        })?;

        let decrypted = unprotect_bytes(&encrypted).map_err(|err| {
            CliError::Config(format!(
                "Failed to read {} from secure storage: {}",
                label, err
            ))
        })?;

        String::from_utf8(decrypted).map(Some).map_err(|err| {
            CliError::Config(format!(
                "Failed to decode {} from secure storage: {}",
                label, err
            ))
        })
    }

    #[cfg(windows)]
    fn write_file_secret(&self, path: &Path, value: Option<&str>, label: &str) -> Result<()> {
        if let Some(secret) = value {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).map_err(|err| {
                    CliError::Config(format!(
                        "Failed to prepare secure storage for {}: {}",
                        label, err
                    ))
                })?;
            }

            let encrypted = protect_bytes(secret.as_bytes()).map_err(|err| {
                CliError::Config(format!(
                    "Failed to store {} in secure storage: {}",
                    label, err
                ))
            })?;

            fs::write(path, encrypted).map_err(|err| {
                CliError::Config(format!(
                    "Failed to store {} in secure storage: {}",
                    label, err
                ))
            })?;
            return Ok(());
        }

        remove_file_if_exists(path).map_err(|err| {
            CliError::Config(format!(
                "Failed to clear {} from secure storage: {}",
                label, err
            ))
        })
    }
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

fn secure_store_dir() -> PathBuf {
    if let Ok(custom) = std::env::var("AELION_SECURE_STORE_DIR") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }

    let home_dir = dirs::home_dir().expect("failed to resolve home directory for secure storage");
    home_dir.join(".aelion").join("secure-store")
}

#[cfg(windows)]
fn protect_bytes(bytes: &[u8]) -> std::result::Result<Vec<u8>, String> {
    let mut input = DATA_BLOB {
        cbData: bytes.len() as u32,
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
        return Err("Windows DPAPI encryption failed".to_string());
    }

    let encrypted =
        unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec() };
    unsafe {
        LocalFree(output.pbData.cast());
    }
    Ok(encrypted)
}

#[cfg(windows)]
fn unprotect_bytes(bytes: &[u8]) -> std::result::Result<Vec<u8>, String> {
    let mut input = DATA_BLOB {
        cbData: bytes.len() as u32,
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
        return Err("Windows DPAPI decryption failed".to_string());
    }

    let decrypted =
        unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec() };
    unsafe {
        LocalFree(output.pbData.cast());
    }
    Ok(decrypted)
}

#[cfg(test)]
#[path = "secure_storage.tests.rs"]
mod tests;
