//! Dynamic (subprocess) entrypoint for the jellyfin plugin: registers the
//! `service` and `media` facets on the typed [`Plugin`] builder and serves them
//! over the orca socket.
plugin_toolkit::instrument::bootstrap!();
use jellyfin::media::JellyfinMedia;
use plugin_toolkit::media::MediaType;
use plugin_toolkit::plugin::Plugin;

fn main() -> plugin_toolkit::anyhow::Result<()> {
    Plugin::named("jellyfin")
        .service(jellyfin::service::JellyfinBackend)
        .media(JellyfinMedia::new(MediaType::Movies))
        .media(JellyfinMedia::new(MediaType::Tv))
        .serve()
}
