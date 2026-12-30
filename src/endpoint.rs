//! Jellyfin endpoint registry and server diagnosis.
//!
//! Endpoints are typed config reconciled by orca; `#[endpoint_resource]` owns
//! their table and generates no tools. [`make_client`] resolves a registered
//! endpoint into a [`Client`]; the diagnosis functions below are library code
//! with no tool registration.
#![allow(clippy::disallowed_types)]

use plugin_toolkit::notify::{emit, registered_backend_names, Event, EventClass, Severity};
use plugin_toolkit::prelude::*;
use plugin_toolkit::secrets;

use crate::diag::SessionTranscodeHealth;
use crate::{Client, Config};

#[endpoint_resource(plugin = "jellyfin", skip = "list,detail,create,update,delete")]
pub struct JellyfinEndpoint {
    pub name: String,
    pub base_url: String,
    #[secret]
    pub token: String,
    pub enabled: bool,
}

pub fn make_client(name: &str) -> Result<Client> {
    let row = endpoint_db::get(name)?
        .with_context(|| format!("jellyfin endpoint '{name}' not registered"))?;
    if !row.enabled {
        bail!("jellyfin endpoint '{name}' is disabled");
    }
    let token = secrets::resolve_scoped("jellyfin", name, "token")?
        .expose_secret()
        .clone();
    Ok(Client::new(Config::new(row.base_url, token)))
}

#[derive(
    plugin_toolkit::serde::Serialize,
    plugin_toolkit::serde::Deserialize,
    plugin_toolkit::schemars::JsonSchema,
)]
#[serde(crate = "plugin_toolkit::serde")]
#[schemars(crate = "plugin_toolkit::schemars")]
#[serde(rename_all = "camelCase")]
pub struct JellyfinTranscodeHealthOutput {
    /// Total active sessions reported by `/Sessions`.
    pub session_count: usize,
    /// Sessions actively transcoding (have a `TranscodingInfo`).
    pub transcoding_count: usize,
    /// Sessions transcoding on the CPU instead of a hardware encoder/decoder.
    pub software_fallback_count: usize,
    /// True when at least one session is a software fallback — the single
    /// flag a caller branches on to alert "HW accel is not engaging".
    pub any_software_fallback: bool,
    /// Per-session detail.
    pub sessions: Vec<SessionTranscodeHealth>,
}

/// Per-session transcode state from `/Sessions`. A transcoding session whose
/// `TranscodingInfo.HardwareAccelerationType` is `none` or absent is a software
/// (CPU) fallback.
pub async fn transcode_health(endpoint: &str) -> Result<JellyfinTranscodeHealthOutput> {
    let sessions = make_client(endpoint)?.transcode_health().await?;
    let session_count = sessions.len();
    let transcoding_count = sessions.iter().filter(|s| s.is_transcoding).count();
    let software_fallback_count = sessions.iter().filter(|s| s.software_fallback).count();
    Ok(JellyfinTranscodeHealthOutput {
        session_count,
        transcoding_count,
        software_fallback_count,
        any_software_fallback: software_fallback_count > 0,
        sessions,
    })
}

/// Remediation policy for [`memory_guard`].
#[derive(
    Clone,
    Copy,
    plugin_toolkit::serde::Serialize,
    plugin_toolkit::serde::Deserialize,
    plugin_toolkit::schemars::JsonSchema,
    plugin_toolkit::clap::ValueEnum,
    Default,
)]
#[serde(crate = "plugin_toolkit::serde")]
#[schemars(crate = "plugin_toolkit::schemars")]
#[serde(rename_all = "lowercase")]
pub enum MemoryGuardAction {
    /// Detect-only: probe liveness + transcode load, never remediate.
    #[default]
    Probe,
    /// Detect, and if memory pressure is found, restart Jellyfin to recover.
    Recover,
}

#[derive(
    plugin_toolkit::clap::Args,
    plugin_toolkit::serde::Serialize,
    plugin_toolkit::serde::Deserialize,
    plugin_toolkit::schemars::JsonSchema,
)]
#[serde(crate = "plugin_toolkit::serde")]
#[schemars(crate = "plugin_toolkit::schemars")]
pub struct JellyfinMemoryGuardArgs {
    /// Registered endpoint name.
    pub endpoint: String,
    /// What to do when pressure is detected. `probe` (default) only reports;
    /// `recover` restarts Jellyfin to release accumulated memory.
    #[arg(long, value_enum, default_value_t = MemoryGuardAction::Probe)]
    #[serde(default)]
    pub action: MemoryGuardAction,
    /// Active-transcode count at or above which the service is considered
    /// under memory pressure even while still reachable. Each software
    /// transcode is a memory driver; the default catches a runaway pile-up.
    #[arg(long, default_value_t = 4)]
    #[serde(default = "default_transcode_threshold")]
    pub transcode_threshold: usize,
}

fn default_transcode_threshold() -> usize {
    4
}

#[derive(
    plugin_toolkit::serde::Serialize,
    plugin_toolkit::serde::Deserialize,
    plugin_toolkit::schemars::JsonSchema,
)]
#[serde(crate = "plugin_toolkit::serde")]
#[schemars(crate = "plugin_toolkit::schemars")]
#[serde(rename_all = "camelCase")]
pub struct JellyfinMemoryGuardOutput {
    /// True when the service answered the liveness probe.
    pub reachable: bool,
    /// HTTP status from the liveness probe, when reachable.
    pub liveness_status: Option<u16>,
    /// Active transcoding sessions observed (when reachable).
    pub transcoding_count: usize,
    /// True when the detector judged the service under memory pressure.
    pub pressure_detected: bool,
    /// Why pressure was flagged (unreachable / transcode pile-up), if any.
    pub pressure_reason: Option<String>,
    /// True when a Jellyfin restart was performed this call.
    pub restarted: bool,
    /// Liveness status after a restart, when one was performed and re-probed.
    pub post_restart_status: Option<u16>,
    /// True when recovery completed and the service is reachable again.
    pub recovered: bool,
}

/// Detect memory pressure (failed liveness probe or a transcode pile-up) and,
/// under [`MemoryGuardAction::Recover`], restart Jellyfin to reap the ffmpeg
/// workers, re-probe, and notify the outcome. Only a failed restart is an error.
pub async fn memory_guard(args: JellyfinMemoryGuardArgs) -> Result<JellyfinMemoryGuardOutput> {
    let client = make_client(&args.endpoint)?;

    let liveness = client.liveness().await;
    let (reachable, liveness_status) = match &liveness {
        Ok(status) => (true, Some(*status)),
        Err(_) => (false, None),
    };

    let transcoding_count = if reachable {
        match client.transcode_health().await {
            Ok(sessions) => sessions.iter().filter(|s| s.is_transcoding).count(),
            Err(_) => 0,
        }
    } else {
        0
    };

    let pressure_reason = if !reachable {
        Some("liveness probe failed (timeout/5xx under memory thrash)".to_string())
    } else if transcoding_count >= args.transcode_threshold {
        Some(format!(
            "{transcoding_count} active transcodes ≥ threshold {}",
            args.transcode_threshold
        ))
    } else {
        None
    };
    let pressure_detected = pressure_reason.is_some();

    let mut restarted = false;
    let mut post_restart_status: Option<u16> = None;
    if pressure_detected && matches!(args.action, MemoryGuardAction::Recover) {
        client
            .restart()
            .await
            .context("jellyfin restart (memory_guard recovery) failed")?;
        restarted = true;
        // A freshly-restarting server may not answer yet; that is
        // not-yet-recovered, not a failure.
        if let Ok(status) = client.liveness().await {
            post_restart_status = Some(status);
        }
    }

    let recovered = if restarted {
        post_restart_status.is_some()
    } else {
        reachable && !pressure_detected
    };

    notify_outcome(
        &args.endpoint,
        pressure_detected,
        restarted,
        recovered,
        pressure_reason.as_deref(),
        transcoding_count,
    )
    .await;

    Ok(JellyfinMemoryGuardOutput {
        reachable,
        liveness_status,
        transcoding_count,
        pressure_detected,
        pressure_reason,
        restarted,
        post_restart_status,
        recovered,
    })
}

/// Fan an outcome event through the notifications domain. A soft no-op when no
/// backend is configured on this host.
async fn notify_outcome(
    endpoint: &str,
    pressure_detected: bool,
    restarted: bool,
    recovered: bool,
    reason: Option<&str>,
    transcoding_count: usize,
) {
    if registered_backend_names().is_empty() {
        return;
    }
    let (class, severity, title) = match (pressure_detected, restarted, recovered) {
        (false, _, _) => (
            EventClass::Heartbeat,
            Severity::Info,
            format!("jellyfin '{endpoint}': memory healthy"),
        ),
        (true, true, true) => (
            EventClass::Lifecycle,
            Severity::Warn,
            format!("jellyfin '{endpoint}': memory pressure — restarted, recovered"),
        ),
        (true, true, false) => (
            EventClass::Alert,
            Severity::Error,
            format!("jellyfin '{endpoint}': restarted but not yet reachable"),
        ),
        (true, false, _) => (
            EventClass::Drift,
            Severity::Warn,
            format!("jellyfin '{endpoint}': memory pressure detected (probe-only)"),
        ),
    };
    let body = format!(
        "active transcodes: {transcoding_count}{}",
        reason.map(|r| format!("\nreason: {r}")).unwrap_or_default()
    );
    let event = Event::new(class, severity, title, "jellyfin:memory_guard")
        .with_host(endpoint.to_string())
        .with_body(body);
    let _ = emit(&event).await;
}
