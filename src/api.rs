use crate::config::Config;
use crate::error::{CliError, Result};
use reqwest::Client;
use serde::de::DeserializeOwned;
use serde::Serialize;

pub struct ApiClient {
    client: Client,
    config: Config,
}

impl ApiClient {
    pub fn new(config: Config) -> Self {
        let client = Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .build()
            .unwrap();

        Self { client, config }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.config.host, path)
    }

    pub async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        let mut req = self.client.get(&self.url(path));

        if let Some(token) = &self.config.token {
            req = req.header("Authorization", format!("Bearer {}", token));
        }

        let response = req.send().await?;

        if !response.status().is_success() {
            let status = response.status();
            let text = response.text().await.unwrap_or_default();
            return Err(CliError::Api(format!("API Error {}: {}", status, text)));
        }

        let data = response.json::<T>().await?;
        Ok(data)
    }

    pub async fn post<T: DeserializeOwned, B: Serialize>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<T> {
        let mut req = self.client.post(&self.url(path)).json(body);

        if let Some(token) = &self.config.token {
            req = req.header("Authorization", format!("Bearer {}", token));
        }

        let response = req.send().await?;

        if !response.status().is_success() {
            let status = response.status();
            let text = response.text().await.unwrap_or_default();
            return Err(CliError::Api(format!("API Error {}: {}", status, text)));
        }

        let data = response.json::<T>().await?;
        Ok(data)
    }

    pub async fn delete(&self, path: &str) -> Result<()> {
        let mut req = self.client.delete(&self.url(path));

        if let Some(token) = &self.config.token {
            req = req.header("Authorization", format!("Bearer {}", token));
        }

        let response = req.send().await?;

        if !response.status().is_success() {
            let status = response.status();
            let text = response.text().await.unwrap_or_default();
            return Err(CliError::Api(format!("API Error {}: {}", status, text)));
        }

        Ok(())
    }
}
