use crate::error::{CliError, Result};
use keyring::Entry;

const SERVICE_NAME: &str = "aelion-cli";
const ACCESS_TOKEN_SUFFIX: &str = "access-token";
const REFRESH_TOKEN_SUFFIX: &str = "refresh-token";

pub struct SecureStorage {
    access_entry: Entry,
    refresh_entry: Entry,
}

impl SecureStorage {
    pub fn new(target: &str) -> Self {
        let access_entry = Entry::new(
            SERVICE_NAME,
            &format!("{}::{}", target, ACCESS_TOKEN_SUFFIX),
        )
        .expect("failed to create access token keyring entry");
        let refresh_entry = Entry::new(
            SERVICE_NAME,
            &format!("{}::{}", target, REFRESH_TOKEN_SUFFIX),
        )
        .expect("failed to create refresh token keyring entry");

        Self {
            access_entry,
            refresh_entry,
        }
    }

    pub fn get_access_token(&self) -> Result<Option<String>> {
        self.read_entry(&self.access_entry, "access token")
    }

    pub fn get_refresh_token(&self) -> Result<Option<String>> {
        self.read_entry(&self.refresh_entry, "refresh token")
    }

    pub fn set_access_token(&self, value: Option<&str>) -> Result<()> {
        self.write_entry(&self.access_entry, value, "access token")
    }

    pub fn set_refresh_token(&self, value: Option<&str>) -> Result<()> {
        self.write_entry(&self.refresh_entry, value, "refresh token")
    }

    fn read_entry(&self, entry: &Entry, label: &str) -> Result<Option<String>> {
        match entry.get_password() {
            Ok(value) => Ok(Some(value)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(err) => Err(CliError::Config(format!(
                "Failed to read {} from secure storage: {}",
                label, err
            ))),
        }
    }

    fn write_entry(&self, entry: &Entry, value: Option<&str>, label: &str) -> Result<()> {
        match value {
            Some(secret) => entry.set_password(secret).map_err(|err| {
                CliError::Config(format!(
                    "Failed to store {} in secure storage: {}",
                    label, err
                ))
            }),
            None => match entry.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                Err(err) => Err(CliError::Config(format!(
                    "Failed to clear {} from secure storage: {}",
                    label, err
                ))),
            },
        }
    }
}
