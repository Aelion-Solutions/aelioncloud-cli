use crate::error::{CliError, Result};
#[cfg(not(windows))]
use keyring::Entry;

#[cfg(windows)]
use std::fs;
#[cfg(windows)]
use std::path::PathBuf;

#[cfg(windows)]
use winapi::um::dpapi::{CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN};
#[cfg(windows)]
use winapi::um::winbase::LocalFree;
#[cfg(windows)]
use winapi::um::wincrypt::DATA_BLOB;

#[cfg(not(windows))]
const SERVICE_NAME: &str = "aelion-cli";
const ACCESS_TOKEN_SUFFIX: &str = "access-token";
const REFRESH_TOKEN_SUFFIX: &str = "refresh-token";

pub struct SecureStorage {
    #[cfg(not(windows))]
    access_entry: Entry,
    #[cfg(not(windows))]
    refresh_entry: Entry,
    #[cfg(not(windows))]
    legacy_access_entry: Entry,
    #[cfg(not(windows))]
    legacy_refresh_entry: Entry,
    #[cfg(windows)]
    access_path: PathBuf,
    #[cfg(windows)]
    refresh_path: PathBuf,
}

impl SecureStorage {
    pub fn new(target: &str) -> Self {
        let storage_key = storage_key(target);

        #[cfg(not(windows))]
        {
            let access_entry = Entry::new(
                SERVICE_NAME,
                &format!("{}::{}", storage_key, ACCESS_TOKEN_SUFFIX),
            )
            .expect("failed to create access token keyring entry");
            let refresh_entry = Entry::new(
                SERVICE_NAME,
                &format!("{}::{}", storage_key, REFRESH_TOKEN_SUFFIX),
            )
            .expect("failed to create refresh token keyring entry");
            let legacy_access_entry = Entry::new(
                SERVICE_NAME,
                &format!("{}::{}", target, ACCESS_TOKEN_SUFFIX),
            )
            .expect("failed to create legacy access token keyring entry");
            let legacy_refresh_entry = Entry::new(
                SERVICE_NAME,
                &format!("{}::{}", target, REFRESH_TOKEN_SUFFIX),
            )
            .expect("failed to create legacy refresh token keyring entry");

            Self {
                access_entry,
                refresh_entry,
                legacy_access_entry,
                legacy_refresh_entry,
            }
        }

        #[cfg(windows)]
        {
            let base_path = secure_store_dir();
            Self {
                access_path: base_path.join(format!("{}-{}.bin", storage_key, ACCESS_TOKEN_SUFFIX)),
                refresh_path: base_path
                    .join(format!("{}-{}.bin", storage_key, REFRESH_TOKEN_SUFFIX)),
            }
        }
    }

    pub fn get_access_token(&self) -> Result<Option<String>> {
        #[cfg(not(windows))]
        {
            self.read_entry(
                &self.access_entry,
                &self.legacy_access_entry,
                "access token",
            )
        }

        #[cfg(windows)]
        {
            self.read_file_secret(&self.access_path, "access token")
        }
    }

    pub fn get_refresh_token(&self) -> Result<Option<String>> {
        #[cfg(not(windows))]
        {
            self.read_entry(
                &self.refresh_entry,
                &self.legacy_refresh_entry,
                "refresh token",
            )
        }

        #[cfg(windows)]
        {
            self.read_file_secret(&self.refresh_path, "refresh token")
        }
    }

    pub fn set_access_token(&self, value: Option<&str>) -> Result<()> {
        #[cfg(not(windows))]
        {
            self.write_entry(
                &self.access_entry,
                &self.legacy_access_entry,
                value,
                "access token",
            )
        }

        #[cfg(windows)]
        {
            self.write_file_secret(&self.access_path, value, "access token")
        }
    }

    pub fn set_refresh_token(&self, value: Option<&str>) -> Result<()> {
        #[cfg(not(windows))]
        {
            self.write_entry(
                &self.refresh_entry,
                &self.legacy_refresh_entry,
                value,
                "refresh token",
            )
        }

        #[cfg(windows)]
        {
            self.write_file_secret(&self.refresh_path, value, "refresh token")
        }
    }

    #[cfg(not(windows))]
    fn read_entry(
        &self,
        entry: &Entry,
        legacy_entry: &Entry,
        label: &str,
    ) -> Result<Option<String>> {
        match entry.get_password() {
            Ok(value) => Ok(Some(value)),
            Err(keyring::Error::NoEntry) => match legacy_entry.get_password() {
                Ok(value) => Ok(Some(value)),
                Err(keyring::Error::NoEntry) => Ok(None),
                Err(err) => Err(CliError::Config(format!(
                    "Failed to read {} from secure storage: {}",
                    label, err
                ))),
            },
            Err(err) => Err(CliError::Config(format!(
                "Failed to read {} from secure storage: {}",
                label, err
            ))),
        }
    }

    #[cfg(not(windows))]
    fn write_entry(
        &self,
        entry: &Entry,
        legacy_entry: &Entry,
        value: Option<&str>,
        label: &str,
    ) -> Result<()> {
        match value {
            Some(secret) => {
                entry.set_password(secret).map_err(|err| {
                    CliError::Config(format!(
                        "Failed to store {} in secure storage: {}",
                        label, err
                    ))
                })?;

                let _ = legacy_entry.delete_credential();
                Ok(())
            }
            None => match entry.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => {
                    let _ = legacy_entry.delete_credential();
                    Ok(())
                }
                Err(err) => Err(CliError::Config(format!(
                    "Failed to clear {} from secure storage: {}",
                    label, err
                ))),
            },
        }
    }

    #[cfg(windows)]
    fn read_file_secret(&self, path: &PathBuf, label: &str) -> Result<Option<String>> {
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
    fn write_file_secret(&self, path: &PathBuf, value: Option<&str>, label: &str) -> Result<()> {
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

        match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(CliError::Config(format!(
                "Failed to clear {} from secure storage: {}",
                label, err
            ))),
        }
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

#[cfg(windows)]
fn secure_store_dir() -> PathBuf {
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
