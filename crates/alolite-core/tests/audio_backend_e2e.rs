#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "Tier 1 E2E integration test suite"
)]

//! Tier 1 E2E regression tests for Linux PipeWire audio backend selection & fallback (Refs #366).

#[test]
fn e2e_pipewire_audio_preference_and_socket_resolution() {
    #[cfg(target_os = "linux")]
    {
        use std::path::Path;

        use alolite_call_media::{
            parse_audio_backend_preference, resolve_pipewire_socket_path, AudioBackendPreference,
        };

        assert_eq!(
            parse_audio_backend_preference("pipewire"),
            AudioBackendPreference::PipeWire
        );
        assert_eq!(
            parse_audio_backend_preference("pulse"),
            AudioBackendPreference::Pulse
        );
        assert_eq!(
            parse_audio_backend_preference("auto"),
            AudioBackendPreference::Auto
        );

        let dir = tempfile::tempdir().expect("temp runtime dir");
        let expected = dir.path().join("pipewire-0");
        assert_eq!(
            resolve_pipewire_socket_path(Some(dir.path()), None),
            Some(expected.clone())
        );
        assert!(!expected.exists());
        assert_eq!(
            resolve_pipewire_socket_path(Some(Path::new("/run/user/1000")), Some("/tmp/pw-test")),
            Some(std::path::PathBuf::from("/tmp/pw-test"))
        );
    }
}
