use std::time::Duration;

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::types::{extract_zpw_sek, CompanionState, QrConfirmResult, QrLogin, QrScannedProfile};
use crate::session::{urlencode, Session};
use crate::wire::{ErrorEnvelopeWireData, WireData};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct QrLinkDataWireData {
    #[serde(rename = "enc_link_data")]
    pub enc_link_data_snake: Option<Value>,
    #[serde(rename = "encLinkData")]
    pub enc_link_data_camel: Option<Value>,
    #[serde(rename = "enc_link_hmac")]
    pub enc_link_hmac_snake: Option<Value>,
    #[serde(rename = "encLinkHmac")]
    pub enc_link_hmac_camel: Option<Value>,
}

impl QrLinkDataWireData {
    pub fn enc_link_data(&self) -> Option<&str> {
        self.enc_link_data_snake
            .as_ref()
            .or(self.enc_link_data_camel.as_ref())
            .and_then(Value::as_str)
    }

    pub fn enc_link_hmac(&self) -> Option<&str> {
        self.enc_link_hmac_snake
            .as_ref()
            .or(self.enc_link_hmac_camel.as_ref())
            .and_then(Value::as_str)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct QrScannedUserWireData {
    #[serde(rename = "display_name")]
    pub display_name_snake: Option<Value>,
    #[serde(rename = "displayName")]
    pub display_name_camel: Option<Value>,
    #[serde(rename = "avatarUrl")]
    pub avatar_url_camel: Option<Value>,
    #[serde(rename = "avatar")]
    pub avatar_url: Option<Value>,
    #[serde(rename = "avatar_url")]
    pub avatar_url_snake: Option<Value>,
    #[serde(rename = "thumb")]
    pub thumb: Option<Value>,
    #[serde(rename = "avt")]
    pub avt: Option<Value>,
    #[serde(rename = "link_data")]
    pub link_data: Option<Value>,
}

impl QrScannedUserWireData {
    pub fn display_name(&self) -> String {
        self.display_name_snake
            .as_ref()
            .or(self.display_name_camel.as_ref())
            .and_then(Value::as_str)
            .unwrap_or("Zalo User")
            .to_string()
    }

    pub fn avatar(&self) -> Option<String> {
        [
            &self.avatar_url,
            &self.avatar_url_camel,
            &self.avatar_url_snake,
            &self.thumb,
            &self.avt,
        ]
        .into_iter()
        .find_map(|v| v.as_ref().and_then(Value::as_str))
        .and_then(normalize_qr_avatar)
    }

    pub fn link_data(&self) -> QrLinkDataWireData {
        self.link_data
            .as_ref()
            .map(QrLinkDataWireData::from_value)
            .unwrap_or_default()
    }
}

pub fn normalize_qr_avatar(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.ends_with("/default") {
        return None;
    }
    if trimmed.starts_with("data:image/") {
        return Some(trimmed.to_string());
    }
    if alolite_common::is_http_url(trimmed) {
        let upgraded = if let Some(rest) = trimmed.strip_prefix("http://") {
            format!("https://{rest}")
        } else {
            trimmed.to_string()
        };
        return Some(crate::messaging::attachments::jxl_to_jpg_url(&upgraded));
    }
    if trimmed.starts_with("/9j/") {
        return Some(format!("data:image/jpeg;base64,{trimmed}"));
    }
    if trimmed.starts_with("iVBOR") {
        return Some(format!("data:image/png;base64,{trimmed}"));
    }
    if trimmed.starts_with("UklGR") {
        return Some(format!("data:image/webp;base64,{trimmed}"));
    }
    None
}

pub(crate) fn process_companion_link_data(cs: &mut CompanionState, data: &Value) -> Result<()> {
    let link = QrScannedUserWireData::from_value(data).link_data();
    let enc_data_str = link.enc_link_data();
    let enc_hmac_str = link.enc_link_hmac();

    if let (Some(enc_data), Some(enc_hmac)) = (enc_data_str, enc_hmac_str) {
        if !enc_data.is_empty() && !enc_hmac.is_empty() {
            use base64::{engine::general_purpose::STANDARD as B64, Engine};
            let data_bytes = B64
                .decode(enc_data.trim())
                .map_err(|e| anyhow::anyhow!("failed to decode enc_link_data base64: {e}"))?;
            let hmac_bytes = B64
                .decode(enc_hmac.trim())
                .map_err(|e| anyhow::anyhow!("failed to decode enc_link_hmac base64: {e}"))?;

            let proof = super::trust::create_companion_linking_proof(
                cs.identity_key.public_key(),
                cs.identity_key.private_key(),
                cs.linking_secret.as_bytes(),
                &data_bytes,
                &hmac_bytes,
                super::trust::Platform::Pc,
            )
            .map_err(|e| anyhow::anyhow!("failed to verify trusted-device linking proof: {e}"))?;

            let enc_meta = B64.encode(&proof.linking_metadata);
            let enc_asig = B64.encode(&proof.account_signature);
            let enc_dsig = B64.encode(&proof.device_signature);
            let enc_pk = B64.encode(cs.identity_key.public_key());

            let proof_query = format!(
                "&encLinkingMetaData={}&encAccountSign={}&encDeviceSign={}&encPK={}",
                urlencode(&enc_meta),
                urlencode(&enc_asig),
                urlencode(&enc_dsig),
                urlencode(&enc_pk),
            );
            cs.proof_query_params = Some(proof_query);
            cs.proof = Some(proof);
        }
    }
    Ok(())
}

/// Long-polls `chk_wait_scan` until scanned; HTTP 408 means "still waiting", not a failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QrWaitError {
    TokenRotated,
    Expired(u64),
    ServerError { code: i64, message: String },
    HttpStatus { status: u16, body: String },
}

impl std::fmt::Display for QrWaitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TokenRotated => write!(f, "QR token rotated without a new chk_wait_scan URL"),
            Self::Expired(secs) => write!(f, "hết thời gian chờ quét QR ({secs}s)"),
            Self::ServerError { code, message } => {
                write!(f, "waiting scan: server error {code}: {message}")
            }
            Self::HttpStatus { status, body } => write!(f, "waiting scan: HTTP {status}: {body}"),
        }
    }
}

impl std::error::Error for QrWaitError {}

pub async fn wait_for_scan(s: &Session, q: &mut QrLogin) -> Result<QrScannedProfile> {
    wait_for_scan_with(s, q, |_| {}).await
}

pub async fn wait_for_scan_with<F>(
    s: &Session,
    q: &mut QrLogin,
    mut on_qr_refresh: F,
) -> Result<QrScannedProfile>
where
    F: FnMut(&QrLogin),
{
    let mut url = format!("{}&lang=vi", q.chk_wait_scan);
    let deadline = std::time::Instant::now() + Duration::from_secs(q.qr_timeout.max(30));
    let mut attempts: u32 = 0;
    loop {
        if std::time::Instant::now() >= deadline {
            return Err(QrWaitError::Expired(q.qr_timeout).into());
        }

        let (status, text, _) = get_raw(s, &url).await?;
        match status {
            // Nothing scanned yet — the long poll expired.
            408 => {
                tokio::time::sleep(Duration::from_millis(800)).await;
                continue;
            }
            200 => {
                let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
                let env = ErrorEnvelopeWireData::parse(&v);
                if env.code() == 0 {
                    if let Some(data) = v.get("data").filter(|d| !d.is_null()) {
                        if let Some(cs) = &mut q.companion_state {
                            if let Err(e) = process_companion_link_data(cs, data) {
                                alolite_common::logger::log_tag(
                                    "auth",
                                    alolite_common::logger::LogLevel::Warn,
                                    &format!("Lỗi xử lý chứng thực liên kết companion: {e}"),
                                );
                            }
                        }
                        let scanned = QrScannedUserWireData::from_value(data);
                        return Ok(QrScannedProfile {
                            display_name: scanned.display_name(),
                            avatar: scanned.avatar(),
                        });
                    }
                } else if let Some(data) = v.get("data").filter(|d| !d.is_null()) {
                    if data.get("token_id").is_some()
                        || data.get("base64_qr").is_some()
                        || data.get("qr_cnt").is_some()
                    {
                        if let Ok(mut next_q) = QrLogin::from_data(data) {
                            next_q.companion_state = q.companion_state.take();
                            if next_q.chk_wait_scan.is_empty() {
                                return Err(QrWaitError::TokenRotated.into());
                            }
                            *q = next_q;
                            url = format!("{}&lang=vi", q.chk_wait_scan);
                            attempts = 0;
                            on_qr_refresh(q);
                            tokio::time::sleep(Duration::from_millis(800)).await;
                            continue;
                        }
                    }
                    attempts += 1;
                    if attempts > q.qr_retry.max(1) {
                        return Err(QrWaitError::ServerError {
                            code: env.code(),
                            message: env.message().to_string(),
                        }
                        .into());
                    }
                } else if env.code() == 18012 {
                    // 18012 ("Invalid status"): QR is still pending scan; keep waiting until deadline.
                } else {
                    attempts += 1;
                    if attempts > q.qr_retry.max(1) {
                        return Err(QrWaitError::ServerError {
                            code: env.code(),
                            message: env.message().to_string(),
                        }
                        .into());
                    }
                }
                tokio::time::sleep(Duration::from_millis(800)).await;
            }
            other => {
                return Err(QrWaitError::HttpStatus {
                    status: other,
                    body: crate::session::truncate(&text, 200),
                }
                .into());
            }
        }
    }
}

pub const QR_CONFIRM_REJECTED_CODE: i64 = 18010;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QrConfirmError {
    Rejected(String),
}

impl std::fmt::Display for QrConfirmError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Rejected(msg) => {
                if msg.is_empty() {
                    f.write_str("Bạn đã từ chối đăng nhập")
                } else {
                    f.write_str(msg)
                }
            }
        }
    }
}

impl std::error::Error for QrConfirmError {}

pub(crate) fn parse_confirm_poll_response(
    v: &mut Value,
    cookie_sek: Option<&str>,
) -> Result<Option<QrConfirmResult>> {
    let env = ErrorEnvelopeWireData::parse(v);
    let code = env.code_opt();
    if code == Some(0) {
        if let Some(sek) = cookie_sek {
            if let Some(d) = v.get_mut("data").and_then(Value::as_object_mut) {
                d.insert("zpw_sek".into(), Value::String(sek.to_string()));
            }
        }
        // Absent or empty zpw_sek means scanned, not yet confirmed on the phone.
        if let Some(sek) = extract_zpw_sek(v) {
            if !sek.is_empty() && sek != "EXPIRED" {
                return Ok(Some(QrConfirmResult::new(sek, v.clone())));
            }
        }
        if v.get("data")
            .and_then(|d| d.get("chatUid").or_else(|| d.get("uid")))
            .and_then(Value::as_str)
            .is_some_and(|u| !u.is_empty())
        {
            return Ok(Some(QrConfirmResult::new(String::new(), v.clone())));
        }
        Ok(None)
    } else if code == Some(QR_CONFIRM_REJECTED_CODE) {
        Err(QrConfirmError::Rejected(env.message().to_string()).into())
    } else if code == Some(18012) || code == Some(18011) || code == Some(18013) {
        // 18012 / 18011 / 18013: phone scanned, waiting for user to tap Confirm
        Ok(None)
    } else if let Some(err_code) = code {
        bail!("pc-status: server error {err_code}: {}", env.message());
    } else {
        Ok(None)
    }
}

pub async fn confirm(s: &Session, q: &QrLogin) -> Result<QrConfirmResult> {
    if q.chk_wait_cfirm.is_empty() {
        bail!("reqqr: missing chk_wait_cfirm");
    }
    let mut cfirm_url = q.chk_wait_cfirm.clone();
    if let Some(cs) = &q.companion_state {
        if let Some(ref params) = cs.proof_query_params {
            cfirm_url.push_str(params);
        }
    }
    let deadline = std::time::Instant::now() + Duration::from_secs(q.qr_timeout.max(60));
    if q.companion_state.is_some() {
        alolite_common::logger::log_tag(
            "auth",
            alolite_common::logger::LogLevel::Info,
            "Đã quét mã QR! Vui lòng xác thực sinh trắc học (FaceID/Vân tay) trên điện thoại…",
        );
    } else {
        alolite_common::logger::log_tag(
            "auth",
            alolite_common::logger::LogLevel::Info,
            "Đã quét mã QR! Vui lòng bấm 'Đăng nhập' trên điện thoại…",
        );
    }
    loop {
        if std::time::Instant::now() >= deadline {
            bail!("QR confirmation expired while waiting on phone");
        }

        let (status, text, cookie_sek) = get_raw(s, &cfirm_url).await?;
        if status == 408 {
            tokio::time::sleep(Duration::from_millis(800)).await;
            continue;
        }
        if status != 200 {
            bail!(
                "pc-status: HTTP {status}: {}",
                crate::session::truncate(&text, 200)
            );
        }

        let mut v: Value = serde_json::from_str(&text).map_err(|e| {
            anyhow::anyhow!(
                "pc-status: response is not valid JSON ({e}): {}",
                crate::session::truncate(&text, 200)
            )
        })?;
        if let Some(res) = parse_confirm_poll_response(&mut v, cookie_sek.as_deref())? {
            return Ok(res);
        }
        tokio::time::sleep(Duration::from_millis(800)).await;
    }
}

// Bypass Session::send error gating so HTTP 408 long-poll timeouts reach the caller.
pub(crate) async fn get_raw(s: &Session, url: &str) -> Result<(u16, String, Option<String>)> {
    let resp = s.http.get(url).send().await?;
    let status = resp.status().as_u16();

    let mut sek = None;
    for val in resp.headers().get_all("set-cookie") {
        if let Ok(sc) = val.to_str() {
            if let Some((_, rest)) = sc.split_once("zpw_sek=") {
                let token = rest.split(';').next().unwrap_or("").trim();
                if !token.is_empty() && token != "EXPIRED" {
                    sek = Some(token.to_string());
                }
            }
        }
    }

    let text = resp.text().await?;
    if alolite_common::logger::log_enabled("http", alolite_common::logger::LogLevel::Debug) {
        alolite_common::logger::log_tag(
            "http",
            alolite_common::logger::LogLevel::Debug,
            &format!("→ GET {}", crate::session::redact_url(url)),
        );
        alolite_common::logger::log_tag(
            "http",
            alolite_common::logger::LogLevel::Debug,
            &format!("← {status} {}", crate::session::truncate(&text, 200)),
        );
        if let Some(ref k) = sek {
            alolite_common::logger::log_tag(
                "http",
                alolite_common::logger::LogLevel::Debug,
                &format!(
                    "Captured zpw_sek cookie: {}",
                    crate::session::redact_secret(k)
                ),
            );
        }
    }
    Ok((status, text, sek))
}
