#![allow(clippy::disallowed_types)]

use plugin_toolkit::contract::backup::{BackupSpec, BackupStrategy};
use plugin_toolkit::service::{
    BoxFuture, EnvVar, Mount, Routes, Runtime, ServiceBackend, ServiceCapability, ServiceError,
    WorkloadSpec,
};

pub const PROVIDER: &str = "jellyfin";
pub const IMAGE: &str = "gitea.scottkey.me/argyle-labs/jellyfin:latest";
pub const PORT: u16 = 8096;
pub const MEDIA_ROOT: &str = "/mnt/media";

#[derive(Debug, Clone, Default)]
pub struct JellyfinBackend;

pub fn workload(
    runtime: Runtime,
    instance: &str,
    routes: &Routes,
) -> Result<WorkloadSpec, ServiceError> {
    match runtime {
        Runtime::Docker | Runtime::Podman => {}
        Runtime::Lxc | Runtime::Vm => {
            return Err(ServiceError::Unsupported(
                format!("workload_spec({})", runtime.as_str()),
                PROVIDER.to_string(),
            ))
        }
    }
    let root = format!("/opt/{instance}");
    let mut localtime = Mount::bind("/etc/localtime", "/etc/localtime");
    localtime.read_only = true;
    let mut media = Mount::bind(MEDIA_ROOT, MEDIA_ROOT);
    media.read_only = true;
    let url = routes.primary_url();
    let env = if url.is_empty() {
        Vec::new()
    } else {
        vec![EnvVar {
            key: "JELLYFIN_PublishedServerUrl".to_string(),
            value: url,
        }]
    };
    Ok(WorkloadSpec {
        name: instance.to_string(),
        image: Some(IMAGE.to_string()),
        env,
        mounts: vec![
            localtime,
            Mount::bind(format!("{root}/config"), "/config"),
            Mount::bind(format!("{root}/cache"), "/cache"),
            media,
        ],
        ports: vec![format!("{}:{PORT}", routes.publish_port(PORT))],
        ..Default::default()
    })
}

impl ServiceBackend for JellyfinBackend {
    fn provider(&self) -> &str {
        PROVIDER
    }

    fn runtimes(&self) -> Vec<Runtime> {
        vec![Runtime::Docker, Runtime::Podman]
    }

    fn capabilities(&self) -> Vec<ServiceCapability> {
        vec![
            ServiceCapability::Deploy,
            ServiceCapability::Backup,
            ServiceCapability::Restore,
        ]
    }

    fn default_port(&self) -> u16 {
        PORT
    }

    fn data_paths(&self) -> Vec<String> {
        vec!["/config".to_string()]
    }

    fn backup_spec(&self) -> BackupSpec {
        BackupSpec {
            include: self.data_paths(),
            exclude: ["cache", "transcodes", "log"]
                .map(|dir| format!("/config/{dir}"))
                .to_vec(),
            strategies: vec![BackupStrategy::Paths],
        }
    }

    fn workload_spec<'a>(
        &'a self,
        runtime: Runtime,
        instance: &'a str,
        routes: &'a Routes,
    ) -> BoxFuture<'a, Result<WorkloadSpec, ServiceError>> {
        Box::pin(async move { workload(runtime, instance, routes) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use plugin_toolkit::deploy_target::MountKind;
    use plugin_toolkit::service::Route;

    #[test]
    fn docker_spec_is_the_jellyfin_workload() {
        let routes: Routes = vec![Route::new("lan_v4", "http", "jellyfin.lan", Some(18096))].into();
        let spec = workload(Runtime::Docker, "jellyfin", &routes).unwrap();
        assert_eq!(spec.name, "jellyfin");
        assert_eq!(
            spec.image.as_deref(),
            Some("gitea.scottkey.me/argyle-labs/jellyfin:latest")
        );
        assert_eq!(spec.ports, vec!["18096:8096".to_string()]);
        let m: Vec<_> = spec
            .mounts
            .iter()
            .map(|m| (m.source.as_str(), m.target.as_str(), m.read_only, m.kind))
            .collect();
        assert_eq!(
            m,
            vec![
                ("/etc/localtime", "/etc/localtime", true, MountKind::Bind),
                ("/opt/jellyfin/config", "/config", false, MountKind::Bind),
                ("/opt/jellyfin/cache", "/cache", false, MountKind::Bind),
                ("/mnt/media", "/mnt/media", true, MountKind::Bind),
            ]
        );
        assert_eq!(spec.env.len(), 1);
        assert_eq!(spec.env[0].key, "JELLYFIN_PublishedServerUrl");
        assert_eq!(spec.env[0].value, "http://jellyfin.lan:18096");
    }

    #[test]
    fn podman_matches_docker_and_defaults_port() {
        let d = workload(Runtime::Docker, "jf2", &Routes::new()).unwrap();
        let p = workload(Runtime::Podman, "jf2", &Routes::new()).unwrap();
        assert_eq!(d.ports, vec!["8096:8096".to_string()]);
        assert_eq!(p.ports, d.ports);
        assert_eq!(p.mounts[1].source, "/opt/jf2/config");
        assert!(p.env.is_empty());
    }

    #[test]
    fn lxc_and_vm_are_unsupported() {
        for rt in [Runtime::Lxc, Runtime::Vm] {
            let err = workload(rt, "jellyfin", &Routes::new()).unwrap_err();
            assert!(matches!(err, ServiceError::Unsupported(..)), "{err}");
        }
    }

    #[test]
    fn backend_declares_container_runtimes_and_backup() {
        let b = JellyfinBackend;
        assert_eq!(b.provider(), "jellyfin");
        assert_eq!(b.default_port(), 8096);
        assert_eq!(b.runtimes(), vec![Runtime::Docker, Runtime::Podman]);
        assert_eq!(
            b.capabilities(),
            vec![
                ServiceCapability::Deploy,
                ServiceCapability::Backup,
                ServiceCapability::Restore,
            ]
        );
    }

    #[test]
    fn backup_skips_regenerated_trees() {
        let spec = JellyfinBackend.backup_spec();
        assert_eq!(spec.include, vec!["/config".to_string()]);
        assert_eq!(
            spec.exclude,
            vec!["/config/cache", "/config/transcodes", "/config/log"]
        );
        assert_eq!(spec.strategies, vec![BackupStrategy::Paths]);
    }

    #[tokio::test]
    async fn backend_workload_spec_delegates() {
        let spec = JellyfinBackend
            .workload_spec(Runtime::Docker, "jellyfin", &Routes::new())
            .await
            .unwrap();
        assert_eq!(spec.image.as_deref(), Some(IMAGE));
    }
}
