use anyhow::{bail, Result};
use serde_json::{json, Map, Value};

use super::polling::get_raw;
use super::types::{CompanionState, QrLogin};
use crate::session::{urlencode, Session};

/// Setting `self_g = 1` asks the server for the raw `qr_cnt` payload instead of a rendered PNG.
pub fn req_qr_params(s: &Session, language: &str, self_g: u8) -> Map<String, Value> {
    req_qr_params_form(s, language, self_g, 0)
}

pub fn req_qr_params_form(
    s: &Session,
    language: &str,
    self_g: u8,
    qr_form: u8,
) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("language".into(), json!(language));
    m.insert(
        "client_time".into(),
        json!(alolite_common::clock::unix_now()),
    );
    m.insert("imei".into(), json!(s.imei));
    m.insert("computer_name".into(), json!(s.computer_name));
    // All previously logged-in UIDs on this device joined by commas (empty on first login).
    m.insert("logged_uids".into(), json!(s.logged_uids_csv()));
    m.insert("self_g".into(), json!(self_g));
    m.insert("qr_form".into(), json!(qr_form));
    m
}

fn now_ms() -> i64 {
    alolite_common::clock::now_ms() as i64
}

// Field order and signkey over the encrypted envelope must match the wire format;
// without signkey the server answers `18022 Invalid Signature`.
pub(crate) fn reqqr_url(
    auth: &str,
    cipher: &crate::param_cipher::ParamCipher,
    payload: &Value,
    api_type: &str,
    api_version: &str,
) -> Result<String> {
    let body = cipher.build_body(api_type, api_version, payload, "reqqr")?;
    const ORDER: [&str; 7] = [
        "zcid",
        "zcid_ext",
        "enc_ver",
        "params",
        "type",
        "client_version",
        "signkey",
    ];
    let mut pairs: Vec<String> = Vec::with_capacity(ORDER.len());
    for k in ORDER {
        let v = body
            .get(k)
            .ok_or_else(|| anyhow::anyhow!("reqqr: missing parameter {k}"))?;
        let val = match v {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        pairs.push(format!("{k}={}", urlencode(&val)));
    }
    Ok(format!("{auth}/api/login/reqqr?{}", pairs.join("&")))
}

async fn reqqr(s: &Session, params: Map<String, Value>, tag: &str) -> Result<QrLogin> {
    let cipher =
        crate::param_cipher::ParamCipher::new(crate::session::ZPW_TYPE, &s.imei, now_ms())?;
    let url = reqqr_url(
        &s.domains.auth,
        &cipher,
        &Value::Object(params),
        crate::session::ZPW_TYPE,
        crate::session::ZPW_VER,
    )?;

    let (status, text, _) = get_raw(s, &url).await?;
    if status != 200 {
        bail!(
            "{tag}: HTTP {status}: {}",
            crate::session::truncate(&text, 200)
        );
    }
    let v: Value = serde_json::from_str(&text).map_err(|e| {
        anyhow::anyhow!(
            "{tag}: response is not valid JSON ({e}): {}",
            crate::session::truncate(&text, 200)
        )
    })?;
    let v = s.maybe_decrypt(v, cipher.key().as_bytes()).await;
    let env = crate::wire::ErrorEnvelopeWireData::parse(&v);
    let code = env.code();
    if code != 0 {
        bail!("{tag}: server error {code}: {}", env.message());
    }
    QrLogin::from_data(
        v.get("data")
            .ok_or_else(|| anyhow::anyhow!("{tag}: response has no data"))?,
    )
}

/// Plain QR1 ticket (`self_g = 0`, `qr_form = 0`); the server renders the PNG without a biometric check.
pub async fn request_qr_plain(s: &Session, language: &str) -> Result<QrLogin> {
    reqqr(s, req_qr_params_form(s, language, 0, 0), "reqqr").await
}

/// Trusted Companion Device linking QR ticket (`qr_form = 1`, `"Z1@"` payload).
/// Dormant in production while servers keep `qr_format_trust_device` at `0`.
pub async fn request_qr_trusted(s: &Session, language: &str) -> Result<QrLogin> {
    let identity_key = super::trust::generate_identity_key_pair()
        .map_err(|e| anyhow::anyhow!("failed to generate Curve25519 key pair: {e}"))?;
    let linking_secret = super::trust::generate_linking_secret_key()
        .map_err(|e| anyhow::anyhow!("failed to generate linking secret: {e}"))?;

    let mut q = reqqr(s, req_qr_params_form(s, language, 1, 1), "reqqr (trusted)").await?;

    let linking_ts_ms = (alolite_common::clock::unix_now() as u64) * 1000;
    let qr2_payload = super::trust::generate_linking_qr(
        identity_key.public_key(),
        Some(linking_secret.as_bytes()),
        &q.token_id,
        linking_ts_ms,
        super::trust::Platform::Pc,
        None,
    )
    .map_err(|e| anyhow::anyhow!("failed to build trusted-device QR2 payload: {e}"))?;

    q.qr_payload = qr2_payload;
    q.companion_state = Some(CompanionState {
        identity_key,
        linking_secret,
        proof_query_params: None,
        proof: None,
    });

    Ok(q)
}

/// Follows `Session::qr_format_trust_device` (`0` = plain QR1, `1` = Trusted Companion QR2),
/// falling back to plain QR1 on failure; `ZALO_QR_TRUSTED=1|0` overrides for testing.
pub async fn request_qr(s: &Session, language: &str) -> Result<QrLogin> {
    let trusted = trusted_qr_override().unwrap_or(s.qr_format_trust_device);
    if !trusted {
        return request_qr_plain(s, language).await;
    }
    match request_qr_trusted(s, language).await {
        Ok(q) => Ok(q),
        Err(e) => {
            alolite_common::logger::log_tag(
                "auth",
                alolite_common::logger::LogLevel::Debug,
                &format!("Liên kết thiết bị tin cậy thất bại ({e}), chuyển sang QR trực tiếp"),
            );
            request_qr_plain(s, language).await
        }
    }
}

fn trusted_qr_override() -> Option<bool> {
    match std::env::var("ZALO_QR_TRUSTED")
        .ok()
        .as_deref()
        .map(str::trim)
    {
        Some(v) if v == "1" || v.eq_ignore_ascii_case("true") => Some(true),
        Some(v) if v == "0" || v.eq_ignore_ascii_case("false") => Some(false),
        _ => None,
    }
}
