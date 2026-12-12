use base64::Engine as _;

use super::*;
use crate::core::events::{CoreEvent, CoreImageData};

#[test]
fn core_error_dto_sanitizes_raw_reqwest_url_into_vietnamese_network_error() {
    let dto = CoreErrorDto::from_error(
        "error sending request for url (https://tt-chat3-wpa.chat.zalo.me/api/message/deleteconver?zpw_ver=695&zpw_type=23)",
    );
    assert_eq!(dto.code, CoreErrorCode::Network);
    assert!(!dto.message.contains("http"));
    assert!(dto.message.contains("Không có kết nối mạng"));
}

#[test]
fn core_image_data_encodes_valid_png_data_url() {
    let img = CoreImageData {
        width: 2,
        height: 2,
        rgba: vec![
            255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
        ],
    };
    let uri = img.to_png_data_url().expect("valid PNG data url");
    assert!(uri.starts_with("data:image/png;base64,"));
    let b64 = uri.trim_start_matches("data:image/png;base64,");
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(b64)
        .unwrap();
    assert_eq!(&decoded[..8], b"\x89PNG\r\n\x1a\n");
}

#[test]
fn core_event_dto_serializes_tagged_payload() {
    let dto = CoreEventDto::from(CoreEvent::StickerImageReady {
        key: "stk_1_2".into(),
        path: "/tmp/stickers_cache/stk_1_2.png".into(),
    });
    let val = serde_json::to_value(dto).unwrap();
    assert_eq!(val["type"], "StickerImageReady");
    assert_eq!(val["payload"]["key"], "stk_1_2");
    assert_eq!(val["payload"]["path"], "/tmp/stickers_cache/stk_1_2.png");
}

#[tokio::test]
async fn bootstrap_snapshot_hydrates_assets_stickers_and_redacted_diagnostics() {
    let session = alolite_protocol::Session::new(
        alolite_common::data_dir::AppPaths::new(std::env::temp_dir()),
        false,
        false,
    )
    .unwrap();
    let engine = crate::core::CoreEngine::builder(session)
        .db_path(":memory:")
        .call_audio_mode(crate::core::CallAudioMode::Null)
        .persist_settings(false)
        .build();
    let snap = engine.bootstrap_snapshot().await;
    assert!(!snap.logged_in);
    assert!(!snap.popular_stickers.is_empty());
    assert!(!snap.onion_stickers.is_empty());
    assert!(!snap.pinned_packs.is_empty());
    assert!(snap.app_logo_data_url.starts_with("data:image/png;base64,"));

    let diag = engine.dev_diagnostics();
    assert_eq!(diag.crypto.zpw_ver, alolite_protocol::session::ZPW_VER);
    assert_eq!(diag.crypto.param_cipher_key_len, 32);
}

#[test]
fn core_error_dto_with_reason_and_not_logged_in_preserve_typed_fields() {
    let dto = CoreErrorDto::with_reason(
        CoreErrorCode::InvalidInput,
        CoreErrorReason::UnsupportedImageSourceScheme,
        "unsupported image source scheme 'ftp:'",
    )
    .with_param("scheme", "ftp");
    assert_eq!(dto.code, CoreErrorCode::InvalidInput);
    assert_eq!(
        dto.reason,
        Some(CoreErrorReason::UnsupportedImageSourceScheme)
    );
    assert_eq!(
        dto.params
            .as_ref()
            .and_then(|p| p.get("scheme"))
            .map(String::as_str),
        Some("ftp")
    );

    let not_logged_in = CoreErrorDto::not_logged_in();
    assert_eq!(not_logged_in.code, CoreErrorCode::NotLoggedIn);
    assert_eq!(not_logged_in.reason, Some(CoreErrorReason::NotLoggedIn));
}

#[test]
fn core_error_dto_invalid_input_sets_invalid_input_code() {
    let err = CoreErrorDto::invalid_input("Mã PIN không đúng");
    assert_eq!(err.code, CoreErrorCode::InvalidInput);
    assert_eq!(err.message, "Mã PIN không đúng");
}

#[test]
fn core_error_dto_from_error_classifies_error_codes() {
    assert_eq!(
        CoreErrorDto::from_error("not logged in").code,
        CoreErrorCode::NotLoggedIn
    );
    assert_eq!(
        CoreErrorDto::from_error("Network timeout while connecting").code,
        CoreErrorCode::Network
    );
    assert_eq!(
        CoreErrorDto::from_error("Resource not found").code,
        CoreErrorCode::NotFound
    );
    assert_eq!(
        CoreErrorDto::from_error("Invalid thread id").code,
        CoreErrorCode::InvalidInput
    );
    assert_eq!(
        CoreErrorDto::from_error("Rate limit exceeded").code,
        CoreErrorCode::RateLimited
    );
    assert_eq!(
        CoreErrorDto::from_error("sqlite storage busy").code,
        CoreErrorCode::Storage
    );
    assert_eq!(
        CoreErrorDto::from_error("Failed to decode protocol frame").code,
        CoreErrorCode::Protocol
    );
    assert_eq!(
        CoreErrorDto::from_error("unexpected failure").code,
        CoreErrorCode::Internal
    );
}

#[test]
fn core_error_dto_from_anyhow_prefers_typed_and_session_errors() {
    let typed = anyhow::Error::new(
        TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::ProductPhotoLimitExceeded,
            "product photo limit exceeded",
        )
        .with_param("max", 5),
    );
    let dto = CoreErrorDto::from_anyhow(typed);
    assert_eq!(dto.code, CoreErrorCode::InvalidInput);
    assert_eq!(dto.reason, Some(CoreErrorReason::ProductPhotoLimitExceeded));
    assert_eq!(
        dto.params
            .as_ref()
            .and_then(|p| p.get("max"))
            .map(String::as_str),
        Some("5")
    );

    let not_found = anyhow::Error::new(alolite_protocol::session::SessionError::new(
        212,
        "Không tìm thấy mục",
    ));
    assert_eq!(
        CoreErrorDto::from_anyhow(not_found).code,
        CoreErrorCode::NotFound
    );

    let rate_limited = anyhow::Error::new(alolite_protocol::session::SessionError::new(
        429, "Too fast",
    ));
    assert_eq!(
        CoreErrorDto::from_anyhow(rate_limited).code,
        CoreErrorCode::RateLimited
    );

    let auth_expired = anyhow::Error::new(alolite_protocol::session::SessionError::new(
        600,
        "Session invalid",
    ));
    assert_eq!(
        CoreErrorDto::from_anyhow(auth_expired).code,
        CoreErrorCode::NotLoggedIn
    );
}
