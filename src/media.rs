//! `media` seam facet: Jellyfin serves (`ServedBy`) movies and TV. The trait
//! carries no instance param, so each call resolves the first enabled endpoint
//! by name.

use plugin_toolkit::media::{
    MediaBackend, MediaCapability, MediaError, MediaMutation, MediaScanRequest, MediaType,
    MediaUrl,
};

use crate::endpoint::{endpoint_db, make_client, EndpointRow};
use crate::Client;

#[derive(Debug, Clone, Copy)]
pub struct JellyfinMedia {
    media_type: MediaType,
}

impl JellyfinMedia {
    pub fn new(media_type: MediaType) -> Self {
        Self { media_type }
    }
}

fn first_enabled() -> Result<EndpointRow, MediaError> {
    endpoint_db::list()
        .map_err(|e| MediaError::Transport(format!("read endpoints: {e}")))?
        .into_iter()
        .filter(|r| r.enabled)
        .min_by(|a, b| a.name.cmp(&b.name))
        .ok_or_else(|| MediaError::NotFound("no enabled jellyfin endpoint".into()))
}

fn client() -> Result<Client, MediaError> {
    make_client(&first_enabled()?.name).map_err(|e| MediaError::Transport(format!("{e:#}")))
}

/// Jellyfin refreshes every library at once, so every scope widens to a
/// whole-server refresh; item paths are re-derived from the `.mblink` roots.
pub async fn scan_libraries(
    client: &Client,
    req: &MediaScanRequest,
) -> Result<MediaMutation, MediaError> {
    if req.dry_run {
        return Ok(MediaMutation {
            ok: true,
            message: Some("would trigger POST /Library/Refresh".into()),
        });
    }
    client
        .refresh_libraries()
        .await
        .map_err(|e| MediaError::Transport(e.to_string()))?;
    Ok(MediaMutation {
        ok: true,
        message: Some("triggered POST /Library/Refresh".into()),
    })
}

#[plugin_toolkit::orca_async]
impl MediaBackend for JellyfinMedia {
    fn name(&self) -> &str {
        "jellyfin"
    }
    fn media_type(&self) -> MediaType {
        self.media_type
    }
    fn capabilities(&self) -> Vec<MediaCapability> {
        vec![
            MediaCapability::ServedBy,
            MediaCapability::Url,
            MediaCapability::Scan,
        ]
    }
    fn endpoint(&self) -> String {
        String::new()
    }

    async fn url(&self) -> Result<MediaUrl, MediaError> {
        Ok(MediaUrl {
            primary: first_enabled()?.base_url,
            alternates: Vec::new(),
        })
    }

    async fn scan(&self, req: &MediaScanRequest) -> Result<MediaMutation, MediaError> {
        scan_libraries(&client()?, req).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Config;
    use plugin_toolkit::media::Scope;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn req(dry_run: bool) -> MediaScanRequest {
        MediaScanRequest {
            scope: Scope::All,
            dry_run,
        }
    }

    #[test]
    fn facet_serves_its_media_type() {
        let m = JellyfinMedia::new(MediaType::Tv);
        assert_eq!(m.name(), "jellyfin");
        assert_eq!(m.media_type(), MediaType::Tv);
        assert!(m.capabilities().contains(&MediaCapability::Scan));
    }

    #[tokio::test]
    async fn scan_refreshes_every_library() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/Library/Refresh"))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&server)
            .await;
        let client = Client::new(Config::new(server.uri(), "tok"));
        assert!(scan_libraries(&client, &req(false)).await.unwrap().ok);
    }

    #[tokio::test]
    async fn dry_run_scan_makes_no_request() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(204))
            .expect(0)
            .mount(&server)
            .await;
        let client = Client::new(Config::new(server.uri(), "tok"));
        assert!(scan_libraries(&client, &req(true)).await.unwrap().ok);
    }
}
