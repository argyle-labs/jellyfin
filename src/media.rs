use plugin_toolkit::media::{
    Capability, MediaBackend, MediaError, MediaItem, MediaMutation, MediaScanRequest, MediaType,
    MediaUrl, Scope,
};

use crate::{Client, VirtualFolder};

#[derive(Debug, Clone)]
pub struct JellyfinMedia;

fn transport(e: impl std::fmt::Display) -> MediaError {
    MediaError::Transport(format!("{e:#}"))
}

async fn connect() -> Result<Client, MediaError> {
    crate::instance::connect()
        .map_err(transport)?
        .ok_or_else(|| MediaError::NotFound("no enabled jellyfin instance".into()))
}

pub fn library_item(folder: VirtualFolder) -> Option<MediaItem> {
    let title = folder.name?;
    Some(MediaItem {
        id: folder.item_id.unwrap_or_else(|| title.clone()),
        status: folder.collection_type,
        path: folder.locations.and_then(|l| l.into_iter().next()),
        title,
    })
}

pub fn scope_label(scope: &Scope) -> String {
    match scope {
        Scope::All => "every library".into(),
        Scope::Library(name) => format!("library {name:?}"),
        Scope::Item(id) => format!("'{}'", id.title),
        Scope::Path(p) => format!("path {p}"),
    }
}

#[plugin_toolkit::prelude::orca::seam]
impl MediaBackend for JellyfinMedia {
    fn name(&self) -> &str {
        "jellyfin"
    }
    fn media_type(&self) -> MediaType {
        MediaType::Movies
    }
    fn capabilities(&self) -> Vec<Capability> {
        vec![
            Capability::ServedBy,
            Capability::Url,
            Capability::List,
            Capability::Scan,
        ]
    }
    fn endpoint(&self) -> String {
        String::new()
    }

    async fn url(&self) -> Result<MediaUrl, MediaError> {
        Ok(MediaUrl {
            primary: connect().await?.base_url().to_string(),
            alternates: Vec::new(),
        })
    }

    async fn list(&self) -> Result<Vec<MediaItem>, MediaError> {
        Ok(connect()
            .await?
            .libraries()
            .await
            .map_err(transport)?
            .into_iter()
            .filter_map(library_item)
            .collect())
    }

    async fn scan(&self, req: &MediaScanRequest) -> Result<MediaMutation, MediaError> {
        let what = scope_label(&req.scope);
        if req.dry_run {
            return Ok(MediaMutation {
                ok: true,
                message: Some(format!("would refresh Jellyfin for {what}")),
            });
        }
        connect()
            .await?
            .refresh_libraries()
            .await
            .map_err(transport)?;
        Ok(MediaMutation {
            ok: true,
            message: Some(format!("refreshed Jellyfin for {what}")),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_maps_to_item_with_first_root() {
        let item = library_item(VirtualFolder {
            name: Some("Movies".into()),
            collection_type: Some("movies".into()),
            locations: Some(vec!["/mnt/media/movies".into(), "/x".into()]),
            item_id: Some("abc".into()),
        })
        .unwrap();
        assert_eq!(item.id, "abc");
        assert_eq!(item.path.as_deref(), Some("/mnt/media/movies"));
    }

    #[test]
    fn unnamed_library_is_skipped() {
        assert!(library_item(VirtualFolder {
            name: None,
            collection_type: None,
            locations: None,
            item_id: None,
        })
        .is_none());
    }

    #[test]
    fn declares_served_by_scan() {
        assert!(JellyfinMedia.capabilities().contains(&Capability::Scan));
    }
}
