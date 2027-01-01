use plugin_toolkit::anyhow::{anyhow, Result};
use plugin_toolkit::contract::config::OrcaEnv;
use plugin_toolkit::instances::{instances, InstanceConfig, PluginInstance};
use plugin_toolkit::secrets::get_required;
use plugin_toolkit::tool_manifest::minimal_ctx;
use serde::Deserialize;

use crate::{Client, Config};

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct JellyfinInstance {
    pub base_url: String,
}

impl InstanceConfig for JellyfinInstance {
    const PLUGIN: &'static str = "jellyfin";
}

fn enabled() -> Result<Vec<PluginInstance<JellyfinInstance>>> {
    let mut ctx = minimal_ctx(OrcaEnv::default());
    ctx.set_plugin_principal(JellyfinInstance::PLUGIN);
    let mut all: Vec<_> = instances::<JellyfinInstance>(&ctx)?
        .into_iter()
        .filter(|i| i.enabled)
        .collect();
    all.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(all)
}

fn connect_to(instance: &PluginInstance<JellyfinInstance>) -> Result<Client> {
    let decl = instance
        .secrets
        .get("token")
        .ok_or_else(|| anyhow!("instance `{}` has no `token` secret", instance.name))?;
    let token = get_required(&decl.path.to_string())?;
    Ok(Client::new(Config::new(
        instance.config.base_url.clone(),
        token.expose_secret().clone(),
    )))
}

pub fn connect() -> Result<Option<Client>> {
    enabled()?.first().map(connect_to).transpose()
}

pub fn connect_all() -> Result<Vec<(String, Client)>> {
    enabled()?
        .iter()
        .map(|i| Ok((i.name.clone(), connect_to(i)?)))
        .collect()
}
