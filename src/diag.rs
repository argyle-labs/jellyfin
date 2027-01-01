use plugin_toolkit::anyhow::Result;
use plugin_toolkit::contract::diagnostics::{
    DiagnoseArgs, DiagnosticsProvider, Finding, FindingKind, Severity,
};
use plugin_toolkit::contract::remediation::ManualSteps;
use plugin_toolkit::contract::BoxFuture;

const PROVIDER: &str = "jellyfin";
pub const UNREACHABLE: &str = "jellyfin.unreachable";
pub const SOFTWARE_TRANSCODE: &str = "jellyfin.software_transcode";

pub struct JellyfinDiagnostics;

impl DiagnosticsProvider for JellyfinDiagnostics {
    fn name(&self) -> &str {
        PROVIDER
    }

    fn kinds(&self) -> Vec<FindingKind> {
        vec![UNREACHABLE.into(), SOFTWARE_TRANSCODE.into()]
    }

    fn diagnose(&self, _args: DiagnoseArgs) -> BoxFuture<'_, Result<Vec<Finding>>> {
        Box::pin(async move {
            let mut findings = Vec::new();
            for (name, client) in crate::instance::connect_all()? {
                findings.extend(match client.sessions().await {
                    Ok(sessions) => software_transcodes(&name, &sessions),
                    Err(e) => vec![unreachable(&name, &e.to_string())],
                });
            }
            Ok(findings)
        })
    }
}

fn finding(kind: &str, subject: String, severity: Severity, cause: String) -> Finding {
    Finding {
        source: PROVIDER.to_string(),
        kind: kind.into(),
        subject,
        severity,
        cause,
        detail: String::new(),
        remediation: Vec::new(),
    }
}

pub fn unreachable(instance: &str, error: &str) -> Finding {
    finding(
        UNREACHABLE,
        instance.to_string(),
        Severity::Crit,
        format!("jellyfin `{instance}` did not answer: {error}"),
    )
    .fix(
        ManualSteps::new("a hung server under memory pressure recovers on restart")
            .step("Restart the jellyfin workload", "restart the service through orca's workload restart"),
    )
}

pub fn software_transcodes(instance: &str, sessions: &[SessionTranscodeHealth]) -> Vec<Finding> {
    sessions
        .iter()
        .filter(|s| s.software_fallback)
        .map(|s| {
            let mut f = finding(
                SOFTWARE_TRANSCODE,
                format!(
                    "{instance}/{}",
                    s.session_id.as_deref().unwrap_or("session")
                ),
                Severity::Warn,
                format!(
                    "`{}` is transcoding on the CPU",
                    s.now_playing.as_deref().unwrap_or("a stream")
                ),
            );
            f.detail = s.transcode_reasons.join(", ");
            f.fix(
                ManualSteps::new("hardware acceleration is configured inside Jellyfin")
                    .step("Check the GPU device", "confirm the render device is passed into the workload")
                    .step("Enable hardware acceleration", "Dashboard > Playback > Transcoding"),
            )
        })
        .collect()
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct RawSession {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub user_name: Option<String>,
    #[serde(default)]
    pub client: Option<String>,
    #[serde(default)]
    pub device_name: Option<String>,
    #[serde(default)]
    pub now_playing_item: Option<RawNowPlaying>,
    #[serde(default)]
    pub transcoding_info: Option<RawTranscodingInfo>,
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct RawNowPlaying {
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct RawTranscodingInfo {
    #[serde(default)]
    pub hardware_acceleration_type: Option<String>,
    #[serde(default)]
    pub is_video_direct: Option<bool>,
    #[serde(default)]
    pub video_codec: Option<String>,
    #[serde(default)]
    pub audio_codec: Option<String>,
    #[serde(default)]
    pub transcode_reasons: Option<Vec<String>>,
}
#[derive(Debug, Clone)]
pub struct SessionTranscodeHealth {
    pub session_id: Option<String>,
    pub user_name: Option<String>,
    pub client: Option<String>,
    pub device_name: Option<String>,
    pub now_playing: Option<String>,
    pub is_transcoding: bool,
    pub hardware_acceleration_type: Option<String>,
    pub software_fallback: bool,
    pub is_video_direct: Option<bool>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    pub transcode_reasons: Vec<String>,
}

impl SessionTranscodeHealth {
    pub fn from_raw(s: RawSession) -> Self {
        let now_playing = s.now_playing_item.and_then(|n| n.name);
        match s.transcoding_info {
            None => Self {
                session_id: s.id,
                user_name: s.user_name,
                client: s.client,
                device_name: s.device_name,
                now_playing,
                is_transcoding: false,
                hardware_acceleration_type: None,
                software_fallback: false,
                is_video_direct: None,
                video_codec: None,
                audio_codec: None,
                transcode_reasons: Vec::new(),
            },
            Some(t) => {
                let hw = t.hardware_acceleration_type.filter(|v| !v.is_empty());
                let software_fallback = match &hw {
                    None => true,
                    Some(v) => v.eq_ignore_ascii_case("none"),
                };
                Self {
                    session_id: s.id,
                    user_name: s.user_name,
                    client: s.client,
                    device_name: s.device_name,
                    now_playing,
                    is_transcoding: true,
                    hardware_acceleration_type: hw,
                    software_fallback,
                    is_video_direct: t.is_video_direct,
                    video_codec: t.video_codec,
                    audio_codec: t.audio_codec,
                    transcode_reasons: t.transcode_reasons.unwrap_or_default(),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(hw: Option<&str>, transcoding: bool) -> RawSession {
        RawSession {
            id: Some("s1".into()),
            user_name: Some("u".into()),
            client: Some("c".into()),
            device_name: Some("d".into()),
            now_playing_item: Some(RawNowPlaying {
                name: Some("Movie".into()),
            }),
            transcoding_info: transcoding.then(|| RawTranscodingInfo {
                hardware_acceleration_type: hw.map(str::to_string),
                is_video_direct: Some(false),
                video_codec: Some("h264".into()),
                audio_codec: Some("aac".into()),
                transcode_reasons: Some(vec!["VideoCodecNotSupported".into()]),
            }),
        }
    }

    #[test]
    fn hardware_transcode_is_not_fallback() {
        let h = SessionTranscodeHealth::from_raw(raw(Some("qsv"), true));
        assert!(h.is_transcoding);
        assert!(!h.software_fallback);
        assert_eq!(h.hardware_acceleration_type.as_deref(), Some("qsv"));
    }

    #[test]
    fn none_hwaccel_is_software_fallback() {
        let h = SessionTranscodeHealth::from_raw(raw(Some("none"), true));
        assert!(h.software_fallback);
    }

    #[test]
    fn absent_hwaccel_on_transcode_is_software_fallback() {
        let h = SessionTranscodeHealth::from_raw(raw(None, true));
        assert!(h.is_transcoding);
        assert!(h.software_fallback);
        assert_eq!(h.transcode_reasons, vec!["VideoCodecNotSupported"]);
    }

    #[test]
    fn only_software_fallback_becomes_a_finding() {
        let sessions = vec![
            SessionTranscodeHealth::from_raw(raw(Some("none"), true)),
            SessionTranscodeHealth::from_raw(raw(Some("qsv"), true)),
            SessionTranscodeHealth::from_raw(raw(None, false)),
        ];
        let f = software_transcodes("jf", &sessions);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].subject, "jf/s1");
        assert_eq!(f[0].severity, Severity::Warn);
    }

    #[test]
    fn unreachable_is_critical() {
        assert_eq!(unreachable("jf", "refused").severity, Severity::Crit);
    }

    #[test]
    fn direct_play_is_neither_transcoding_nor_fallback() {
        let h = SessionTranscodeHealth::from_raw(raw(None, false));
        assert!(!h.is_transcoding);
        assert!(!h.software_fallback);
        assert_eq!(h.now_playing.as_deref(), Some("Movie"));
    }
}
