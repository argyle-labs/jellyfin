plugin_toolkit::instrument::bootstrap!();
use plugin_toolkit::plugin::PluginServer;

fn main() -> plugin_toolkit::anyhow::Result<()> {
    PluginServer::named("jellyfin", plugin_toolkit::plugin_version!())
        .service(jellyfin::service::JellyfinBackend)
        .media(jellyfin::media::JellyfinMedia)
        .diagnostics(jellyfin::diag::JellyfinDiagnostics)
        .instance_config::<jellyfin::instance::JellyfinInstance>()
        .serve()
}
