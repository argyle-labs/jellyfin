#![allow(clippy::disallowed_types)]

pub mod diag;
pub mod instance;
pub mod media;
pub mod service;

use plugin_toolkit::http::{Client as HttpClient, HttpError, Response};

use crate::diag::{RawSession, SessionTranscodeHealth};

#[derive(Debug, Clone)]
pub struct Config {
    pub base_url: String,
    pub token: String,
}

impl Config {
    pub fn new(base_url: impl Into<String>, token: impl Into<String>) -> Self {
        Self {
            base_url: base_url.into(),
            token: token.into(),
        }
    }
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct ServerInfo {
    #[serde(default)]
    pub server_name: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub operating_system: Option<String>,
    #[serde(default)]
    pub id: Option<String>,
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct VirtualFolder {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub collection_type: Option<String>,
    #[serde(default)]
    pub locations: Option<Vec<String>>,
    #[serde(default)]
    pub item_id: Option<String>,
}

#[derive(Clone)]
pub struct Client {
    cfg: Config,
    http: HttpClient,
}

impl Client {
    pub fn new(cfg: Config) -> Self {
        Self {
            cfg,
            http: HttpClient::new(),
        }
    }

    pub fn base_url(&self) -> &str {
        self.cfg.base_url.trim_end_matches('/')
    }

    pub async fn server_info(&self) -> Result<ServerInfo, HttpError> {
        self.get("/System/Info").await?.json()
    }

    pub async fn libraries(&self) -> Result<Vec<VirtualFolder>, HttpError> {
        self.get("/Library/VirtualFolders").await?.json()
    }

    pub async fn sessions(&self) -> Result<Vec<SessionTranscodeHealth>, HttpError> {
        let raw: Vec<RawSession> = self.get("/Sessions").await?.json()?;
        Ok(raw.into_iter().map(SessionTranscodeHealth::from_raw).collect())
    }

    pub async fn liveness(&self) -> Result<u16, HttpError> {
        Ok(self.get("/System/Info").await?.status)
    }

    pub async fn refresh_libraries(&self) -> Result<(), HttpError> {
        self.http
            .post(self.url("/Library/Refresh"))
            .header("authorization", self.auth())
            .send()
            .await?;
        Ok(())
    }

    async fn get(&self, path: &str) -> Result<Response, HttpError> {
        self.http
            .get(self.url(path))
            .header("authorization", self.auth())
            .header("accept", "application/json")
            .send()
            .await
    }

    fn auth(&self) -> String {
        format!("MediaBrowser Token=\"{}\"", self.cfg.token)
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base_url())
    }
}
