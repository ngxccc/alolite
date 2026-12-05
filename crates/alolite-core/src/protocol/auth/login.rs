use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::clock::unix_now;
use crate::param_cipher::ParamCipher;
use crate::protocol::registry;
use crate::protocol::session::server_info::{ServerInfoResponseWireData, ServerInfoWireData};
use crate::protocol::wire::{field_str, obj, opt_text, WireData};
use crate::session::{urlencode, Session, ZPW_TYPE, ZPW_VER};

/// AES-256-CBC (zero IV) using a SHA-256 derived key over `{PW_KEY}-{phone}-{imei}-{salt}`
/// (even hex digits + reversed odd hex digits) and plaintext `salt + reverse(password)`.
pub fn encrypt_password(phone: &str, imei: &str, password: &str, salt: &str) -> Result<String> {
    const PW_KEY: &str = "9fc5vEW3";

    let mut h = Sha256::new();
    h.update(format!("{PW_KEY}-{phone}-{imei}-{salt}").as_bytes());
    let hex = h.finalize().iter().fold(String::new(), |mut acc, b| {
        use std::fmt::Write;
        #[allow(
            clippy::let_underscore_must_use,
            reason = "fmt::Write for String is infallible"
        )]
        let _ = write!(acc, "{b:02X}");
        acc
    });

    let even: Vec<char> = hex.chars().step_by(2).collect();
    let odd: Vec<char> = hex.chars().skip(1).step_by(2).collect();
    let enk: String =
        even[..16].iter().collect::<String>() + &odd.iter().rev().take(16).collect::<String>();

    let mut plain = salt.to_string();
    plain.extend(password.chars().rev());

    crate::crypto::encode_aes(enk.as_bytes(), &plain)
}

pub fn random_salt() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    const ALPHA: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
    let mut seed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(1)
        ^ ((std::process::id() as u64) << 17);
    let mut out = String::with_capacity(8);
    for _ in 0..8 {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        out.push(ALPHA[(seed >> 33) as usize % ALPHA.len()] as char);
    }
    out
}

pub async fn get_server_info(s: &Session) -> Result<Value> {
    let p = obj(&[
        ("imei", json!(s.imei)),
        ("type", json!(ZPW_TYPE)),
        ("client_version", json!(ZPW_VER)),
        ("computer_name", json!(s.computer_name)),
        ("sp_mtn", json!(-1)),
        ("bkt", json!(-1)),
    ]);

    let sig = if let Value::Object(ref m) = p {
        crate::crypto::sign_key("getserverinfo", m)
    } else {
        String::new()
    };
    let query = flatten_query(&p);

    let pq = format!(
        "{}?{query}&signkey={sig}",
        registry::auth::GET_SERVER_INFO.path
    );
    s.get_endpoint(registry::auth::GET_SERVER_INFO.domain.service_key(), &pq)
        .await
}

/// Diagnostic unencrypted v1 login path; production accounts reject it with `18060`.
pub async fn login_by_password_v1(
    s: &mut Session,
    phone: &str,
    password: &str,
) -> Result<crate::protocol::wire::ActionAck> {
    let mut o = obj(&[
        ("phone_num", json!(phone)),
        ("password", json!(password)),
        ("cptch_token", json!("")),
        ("cptch_answer", json!("")),
        ("type", json!(ZPW_TYPE)),
        ("client_version", json!(ZPW_VER)),
        ("computer_name", json!(s.computer_name)),
        ("imei", json!(s.imei)),
        ("ref", json!(crate::endpoints::CHAT_ORIGIN)),
    ]);

    let sig = if let Value::Object(ref m) = o {
        crate::crypto::sign_key("loginbypassw", m)
    } else {
        String::new()
    };
    if let Value::Object(ref mut m) = o {
        m.insert("signkey".into(), json!(sig));
    }

    let form = format!("params={}", urlencode(&o.to_string()));
    let resp = s
        .post_endpoint_form(
            registry::ApiDomain::Auth.service_key(),
            "/api/login/loginByPassw",
            form,
        )
        .await?;

    let env = LoginResponseWireData::from_value(&resp);
    let code = env.code();
    if code != 0 {
        anyhow::bail!("v1 login error {code}: {}", env.message());
    }
    if let Some(cfg) = &env.data {
        apply_login_config(s, cfg);
    }
    Ok(crate::protocol::wire::ActionAck::from_wire(&resp))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct CaptchaChallenge {
    pub token: String,
    pub captcha_img: String,
    pub expiration_time: u64,
}

#[derive(Debug, Clone)]
pub enum LoginPasswordOutcome {
    Success(crate::protocol::wire::ActionAck),
    CaptchaRequired(CaptchaChallenge),
}

#[derive(Debug, Clone)]
pub enum LoginPasswordRpcOutcome {
    Success {
        ack: crate::protocol::wire::ActionAck,
        config: Option<Box<LoginConfigWireData>>,
    },
    CaptchaRequired(CaptchaChallenge),
}

pub async fn login_by_password_rpc(
    s: &Session,
    phone: &str,
    password: &str,
    iso: &str,
    captcha_token: Option<&str>,
    captcha_answer: Option<&str>,
) -> Result<LoginPasswordRpcOutcome> {
    let salt = random_salt();
    let pwd = encrypt_password(phone, &s.imei, password, &salt)?;
    let client_time = unix_now();

    let payload = obj(&[
        ("phone_num", json!(phone)),
        ("iso_country_code", json!(iso)),
        ("password", json!(pwd)),
        ("salt", json!(salt)),
        ("cptch_token", json!(captcha_token.unwrap_or(""))),
        ("cptch_answer", json!(captcha_answer.unwrap_or(""))),
        ("make_answer", json!(0)),
        ("language", json!("vi")),
        ("logged_uids", {
            let csv = s.logged_uids_csv();
            if csv.is_empty() {
                json!(null)
            } else {
                json!(csv)
            }
        }),
        ("computer_name", json!(s.computer_name)),
        ("imei", json!(s.imei)),
    ]);

    let cipher = ParamCipher::new(ZPW_TYPE, &s.imei, client_time)?;
    let body = cipher.build_body(ZPW_TYPE, ZPW_VER, &payload, "loginbypasswv2")?;

    // Official client sends parameters in POST body (application/x-www-form-urlencoded)
    // and does NOT attach `ref` on desktop.
    let form_body = flatten_query(&body);
    let resp = s
        .post_endpoint_form(
            registry::auth::LOGIN_BY_PASSW_V2.domain.service_key(),
            registry::auth::LOGIN_BY_PASSW_V2.path,
            form_body,
        )
        .await?;
    let resp = s.maybe_decrypt(resp, cipher.key().as_bytes()).await;

    let env = LoginResponseWireData::from_value(&resp);
    let code = env.code();
    if code == 18029 {
        if let Some(data) = resp.get("data") {
            let token = data
                .get("token")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let captcha_img = data
                .get("captcha_img")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let expiration_time = data
                .get("expiration_time")
                .and_then(Value::as_u64)
                .unwrap_or(300);
            if !token.is_empty() && !captcha_img.is_empty() {
                return Ok(LoginPasswordRpcOutcome::CaptchaRequired(CaptchaChallenge {
                    token,
                    captcha_img,
                    expiration_time,
                }));
            }
        }
    }
    if code != 0 {
        anyhow::bail!("login error {code}: {}", env.message());
    }

    Ok(LoginPasswordRpcOutcome::Success {
        ack: crate::protocol::wire::ActionAck::from_wire(&resp),
        config: env.data.map(Box::new),
    })
}

pub fn apply_login_password_config(s: &mut Session, config: Option<&LoginConfigWireData>) {
    if let Some(cfg) = config {
        apply_login_config(s, cfg);
    }
    // The cookie minted by the login edge is authoritative; the `zpw_sek` echoed in the
    // encrypted body can lag behind it and would otherwise replace a working jar entry.
    if let Some(sek) = s.take_server_zpw_sek() {
        s.set_zpw_sek(sek);
    }
}

pub async fn login_by_password(
    s: &mut Session,
    phone: &str,
    password: &str,
    iso: &str,
    captcha_token: Option<&str>,
    captcha_answer: Option<&str>,
) -> Result<LoginPasswordOutcome> {
    match login_by_password_rpc(s, phone, password, iso, captcha_token, captcha_answer).await? {
        LoginPasswordRpcOutcome::Success { ack, config } => {
            apply_login_password_config(s, config.as_deref());
            Ok(LoginPasswordOutcome::Success(ack))
        }
        LoginPasswordRpcOutcome::CaptchaRequired(challenge) => {
            Ok(LoginPasswordOutcome::CaptchaRequired(challenge))
        }
    }
}

pub async fn get_login_captcha(s: &Session) -> Result<CaptchaChallenge> {
    let client_time = unix_now();
    let payload = obj(&[
        ("client_time", json!(client_time)),
        ("imei", json!(s.imei)),
        ("computer_name", json!(s.computer_name)),
    ]);

    let cipher = ParamCipher::new(ZPW_TYPE, &s.imei, client_time)?;
    let body = cipher.build_body(ZPW_TYPE, ZPW_VER, &payload, "getcaptcha")?;

    let query = flatten_query(&body);
    let pq = format!("{}?{query}", registry::auth::GET_CAPTCHA.path);
    let resp = s
        .get_endpoint(registry::auth::GET_CAPTCHA.domain.service_key(), &pq)
        .await?;
    let dec = s.maybe_decrypt(resp, cipher.key().as_bytes()).await;

    let env = crate::protocol::wire::ErrorEnvelopeWireData::parse(&dec);
    let code = env.code();
    if code != 0 {
        anyhow::bail!("getCaptcha error {code}: {}", env.message());
    }

    let data = dec
        .get("data")
        .ok_or_else(|| anyhow::anyhow!("getCaptcha response has no data"))?;
    let token = data
        .get("token")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let captcha_img = data
        .get("captcha_img")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let expiration_time = data
        .get("expiration_time")
        .and_then(Value::as_u64)
        .unwrap_or(300);

    if token.is_empty() || captcha_img.is_empty() {
        anyhow::bail!("getCaptcha missing token or captcha_img");
    }

    Ok(CaptchaChallenge {
        token,
        captcha_img,
        expiration_time,
    })
}

fn flatten_query(v: &Value) -> String {
    let Some(m) = v.as_object() else {
        return String::new();
    };
    m.iter()
        .map(|(k, val)| {
            let sv = match val {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            format!("{}={}", k, urlencode(&sv))
        })
        .collect::<Vec<_>>()
        .join("&")
}

pub async fn get_login_info(s: &Session) -> Result<Value> {
    let client_time = unix_now();
    let payload = obj(&[
        ("imei", json!(s.imei)),
        ("computer_name", json!(s.computer_name)),
        ("language", json!("vi")),
        ("ts", json!(client_time)),
    ]);
    let cipher = ParamCipher::new(ZPW_TYPE, &s.imei, client_time)?;
    let body = cipher.build_body(ZPW_TYPE, ZPW_VER, &payload, "getlogininfo")?;
    let query = flatten_query(&body);

    // Try both auth host (wpa.zaloapp.com, where PC session cookies live)
    // and wpa_chat (wpa.chat.zalo.me, where web session cookies live).
    let pq = format!("{}?{query}&nretry=0", registry::auth::GET_LOGIN_INFO.path);
    let mut last_err = anyhow::anyhow!("get_login_info failed on all hosts");

    for endpoint in [
        registry::auth::GET_LOGIN_INFO.domain.service_key(),
        "wpa_chat",
    ] {
        match s.get_endpoint(endpoint, &pq).await {
            Ok(resp) => {
                let decrypted = s.maybe_decrypt(resp, cipher.key().as_bytes()).await;
                let env = crate::protocol::wire::ErrorEnvelopeWireData::parse(&decrypted);
                if env.code() == 0 {
                    return Ok(decrypted);
                }
            }
            Err(e) => {
                last_err = e;
            }
        }
    }
    Err(last_err)
}

pub async fn fetch_and_apply_server_info(s: &mut Session) -> Result<()> {
    let resp = get_server_info(s).await?;
    let env = ServerInfoResponseWireData::from_value(&resp);
    if let Some(d) = &env.data {
        s.apply_server_info_wire(d);
    }
    Ok(())
}

pub fn apply_login_info_response(s: &mut Session, info: &Value) {
    let server_sek = s.take_server_zpw_sek();
    // Credentials established by the login step outrank this hydration call: only fill the
    // gaps, never replace a token the server has already accepted.
    let live_sek = s.zpw_sek.clone().filter(|v| !v.is_empty());
    let live_key = s.secret_key.clone();
    if live_sek.is_none() {
        if let Some(sek) = super::qr::extract_zpw_sek(info) {
            s.set_zpw_sek(sek);
        }
    }
    let env = LoginResponseWireData::from_value(info);
    if let Some(cfg) = &env.data {
        apply_login_config(s, cfg);
    }
    if let Some(sek) = server_sek.or(live_sek) {
        s.set_zpw_sek(sek);
    }
    if let Some(key) = live_key {
        s.secret_key = Some(key);
    }
}

pub async fn fetch_and_apply_login_info(s: &mut Session) -> Result<()> {
    let info = get_login_info(s).await?;
    apply_login_info_response(s, &info);
    Ok(())
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LoginAccountWireData {
    #[serde(rename = "userId")]
    pub user_id: Option<Value>,
    #[serde(rename = "uid")]
    pub uid: Option<Value>,
    #[serde(rename = "zpw_sek")]
    pub zpw_sek: Option<Value>,
    #[serde(rename = "display_name")]
    pub display_name: Option<Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LoginSettingsWireData {
    #[serde(rename = "profile")]
    pub profile: Option<LoginSettingsProfileWireData>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LoginSettingsProfileWireData {
    #[serde(rename = "name")]
    pub name: Option<Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LoginResponseWireData {
    #[serde(rename = "error_code")]
    pub error_code: Option<Value>,
    #[serde(rename = "error_message")]
    pub error_message: Option<Value>,
    #[serde(rename = "data")]
    pub data: Option<LoginConfigWireData>,
}

impl LoginResponseWireData {
    pub fn code(&self) -> i64 {
        self.error_code
            .as_ref()
            .and_then(Value::as_i64)
            .unwrap_or(0)
    }

    pub fn message(&self) -> &str {
        opt_text(self.error_message.as_ref())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LoginConfigWireData {
    #[serde(flatten)]
    pub server_info: ServerInfoWireData,
    #[serde(rename = "uid")]
    pub uid: Option<Value>,
    #[serde(rename = "userId")]
    pub user_id: Option<Value>,
    #[serde(rename = "account")]
    pub account: Option<LoginAccountWireData>,
    #[serde(rename = "dkey")]
    pub dkey: Option<Value>,
    #[serde(rename = "zpw_enk")]
    pub zpw_enk: Option<Value>,
    #[serde(rename = "send2me_id")]
    pub send2me_id: Option<Value>,
    #[serde(rename = "zpw_sek")]
    pub zpw_sek: Option<Value>,
    #[serde(rename = "display_name")]
    pub display_name: Option<Value>,
    #[serde(rename = "settings")]
    pub settings: Option<LoginSettingsWireData>,
}

impl LoginConfigWireData {
    /// Wire precedence: `uid` > `userId` > `account.userId` > `account.uid` > `dkey`.
    pub fn dkey(&self) -> String {
        field_str(self.uid.as_ref())
            .or_else(|| field_str(self.user_id.as_ref()))
            .or_else(|| {
                let acc = self.account.as_ref()?;
                field_str(acc.user_id.as_ref()).or_else(|| field_str(acc.uid.as_ref()))
            })
            .or_else(|| field_str(self.dkey.as_ref()))
            .unwrap_or_default()
    }

    /// Raw `data.dkey` without falling back to `uid`, used for `.zl.zip` backup key derivation.
    pub fn raw_dkey(&self) -> String {
        field_str(self.dkey.as_ref()).unwrap_or_default()
    }

    pub fn zpw_enk(&self) -> String {
        field_str(self.zpw_enk.as_ref()).unwrap_or_default()
    }

    pub fn send2me_id(&self) -> String {
        field_str(self.send2me_id.as_ref()).unwrap_or_default()
    }

    pub fn zpw_sek(&self) -> String {
        field_str(self.zpw_sek.as_ref())
            .or_else(|| {
                let acc = self.account.as_ref()?;
                field_str(acc.zpw_sek.as_ref())
            })
            .unwrap_or_default()
    }

    /// Wire precedence: `account.display_name` > `display_name` > `settings.profile.name`.
    pub fn display_name(&self) -> String {
        self.account
            .as_ref()
            .and_then(|a| field_str(a.display_name.as_ref()))
            .or_else(|| field_str(self.display_name.as_ref()))
            .or_else(|| {
                let st = self.settings.as_ref()?;
                let prof = st.profile.as_ref()?;
                field_str(prof.name.as_ref())
            })
            .unwrap_or_default()
    }

    pub fn lp_chat(&self) -> Option<String> {
        field_str(self.server_info.zpw_chts_new.as_ref())
    }

    pub fn lp_control(&self) -> Option<String> {
        field_str(self.server_info.zpw_ctrs_new.as_ref())
    }
}

/// Retains established credentials when a partial payload omits fields, and clears the expired marker (#21).
pub fn apply_login_config(s: &mut Session, typed: &LoginConfigWireData) {
    let new_dkey = typed.dkey();
    let raw_backup_dkey = typed.raw_dkey();
    let new_enk = typed.zpw_enk();
    let new_send2me_id = typed.send2me_id();
    let new_sek = typed.zpw_sek();
    let new_name = typed.display_name();

    if !new_enk.is_empty() {
        let raw = crate::crypto::parse_secret_key(&new_enk);
        s.secret_key = Some(raw);
    }
    if crate::logger::log_enabled("auth", crate::logger::LogLevel::Debug) {
        crate::logger::log_tag(
            "auth",
            crate::logger::LogLevel::Debug,
            &format!(
                "config: dkey={} ký tự, zpw_enk={} ký tự, zpw_sek={} ký tự",
                new_dkey.len(),
                new_enk.len(),
                new_sek.len()
            ),
        );
    }
    if !new_sek.is_empty() {
        s.set_zpw_sek(new_sek.clone());
    }

    let mut current = s.login.take().unwrap_or_default();
    if !new_dkey.is_empty() {
        current.uin = new_dkey.to_string();
    }
    s.record_known_uid(&current.uin);
    if !new_enk.is_empty() {
        current.zpw_enk = new_enk.to_string();
    }
    if !new_sek.is_empty() {
        current.zpw_sek = new_sek.to_string();
    } else if current.zpw_sek.is_empty() {
        if let Some(sek) = &s.zpw_sek {
            current.zpw_sek = sek.clone();
        }
    }
    if !new_name.is_empty() {
        current.display_name = new_name.to_string();
    }
    if !new_send2me_id.is_empty() {
        current.send2me_id = new_send2me_id.to_string();
    }

    if !raw_backup_dkey.is_empty() {
        s.backup_dkey = Some(raw_backup_dkey);
    }
    s.login = Some(current);

    s.apply_server_info_wire(&typed.server_info);
    // A real login response means the session is fresh: drop the "refused" marker so it
    // cannot leak into the new `session.json` (#21).
    s.clear_expired();
    if let Some(v) = typed.lp_chat() {
        s.domains.lp_chat = normalize_host(&v);
    }
    if let Some(v) = typed.lp_control() {
        s.domains.lp_control = normalize_host(&v);
    }
}

fn normalize_host(v: &str) -> String {
    if v.starts_with("http") {
        v.trim_end_matches('/').to_string()
    } else {
        format!("https://{}", v.trim_end_matches('/'))
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apply_login_config_captures_zpw_sek() {
        let mut s = Session::new(
            crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        let cfg = LoginConfigWireData::from_value(&serde_json::json!({
            "dkey": "12345",
            "zpw_enk": "dGVzdF9lbmtfMzJfYnl0ZXNfbG9uZ19hZXNfa2V5IQ==",
            "zpw_sek": "sek_abc_123",
            "display_name": "Test User"
        }));
        apply_login_config(&mut s, &cfg);
        assert_eq!(s.zpw_sek.as_deref(), Some("sek_abc_123"));
        let login = s.login.as_ref().unwrap();
        assert_eq!(login.zpw_sek, "sek_abc_123");
        assert_eq!(login.uin, "12345");
        assert_eq!(s.backup_dkey(), Some("12345"));
    }

    #[test]
    fn apply_login_config_preserves_distinct_dkey_separately_from_uid() {
        let mut s = Session::new(
            crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        let cfg = LoginConfigWireData::from_value(&serde_json::json!({
            "uid": "100001",
            "dkey": "distinct_backup_dkey_999",
            "zpw_enk": "dGVzdF9lbmtfMzJfYnl0ZXNfbG9uZ19hZXNfa2V5IQ==",
            "zpw_sek": "sek_distinct_123"
        }));
        apply_login_config(&mut s, &cfg);
        assert_eq!(s.login.as_ref().unwrap().uin, "100001");
        assert_eq!(s.backup_dkey(), Some("distinct_backup_dkey_999"));
    }

    #[test]
    fn apply_login_config_clears_the_expired_marker() {
        let mut s = Session::new(
            crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        s.mark_expired();
        assert!(s.is_expired_marked());

        let cfg = LoginConfigWireData::from_value(&serde_json::json!({
            "dkey": "12345",
            "zpw_enk": "dGVzdF9lbmtfMzJfYnl0ZXNfbG9uZ19hZXNfa2V5IQ==",
            "zpw_sek": "sek_after_relogin",
        }));
        apply_login_config(&mut s, &cfg);

        // Keeping the marker would pin the next start to the login screen (#21).
        assert!(!s.is_expired_marked());
        assert_eq!(s.zpw_sek.as_deref(), Some("sek_after_relogin"));
    }

    #[test]
    fn apply_login_config_captures_nested_account_zpw_sek() {
        let mut s = Session::new(
            crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        let cfg = LoginConfigWireData::from_value(&serde_json::json!({
            "dkey": "12345",
            "zpw_enk": "dGVzdF9lbmtfMzJfYnl0ZXNfbG9uZ19hZXNfa2V5IQ==",
            "account": {
                "zpw_sek": "sek_nested_456",
                "display_name": "Nested User"
            }
        }));
        apply_login_config(&mut s, &cfg);
        assert_eq!(s.zpw_sek.as_deref(), Some("sek_nested_456"));
        let login = s.login.as_ref().unwrap();
        assert_eq!(login.zpw_sek, "sek_nested_456");
    }

    #[test]
    fn login_response_wire_data_parses_captcha_error() {
        let resp = serde_json::json!({
            "error_code": 18029,
            "error_message": "Captcha required",
            "data": {
                "captcha_img": "base64_test_img",
                "token": "token_xyz_123",
                "expiration_time": 300
            }
        });
        let env = LoginResponseWireData::from_value(&resp);
        assert_eq!(env.code(), 18029);
        assert_eq!(env.message(), "Captcha required");
    }

    #[test]
    fn login_password_form_body_omits_ref_and_contains_mandatory_fields() {
        let cipher = ParamCipher::new("23", "test_imei", 1700000000).unwrap();
        let payload = serde_json::json!({
            "phone_num": "0857044507",
            "iso_country_code": "VN",
            "password": "encrypted_pwd",
            "salt": "12345678",
            "cptch_token": "token_123",
            "cptch_answer": "ABCD",
            "make_answer": 0,
            "language": "vi",
            "logged_uids": null,
            "computer_name": "pc",
            "imei": "test_imei"
        });
        let body = cipher
            .build_body("23", "695", &payload, "loginbypasswv2")
            .unwrap();
        let form_body = flatten_query(&body);
        assert!(!form_body.contains("ref="));
        assert!(form_body.contains("zcid="));
        assert!(form_body.contains("signkey="));
        assert!(form_body.contains("params="));
        assert!(form_body.contains("enc_ver=v2"));
    }

    fn spawn_http_once(
        status: u16,
        resp_body: String,
    ) -> (String, std::thread::JoinHandle<String>) {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::time::Duration;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let host = format!("http://{}", listener.local_addr().unwrap());
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut raw = Vec::new();
            while !raw.ends_with(b"\r\n\r\n") {
                let mut b = [0u8];
                stream.read_exact(&mut b).unwrap();
                raw.push(b[0]);
            }
            let head = String::from_utf8(raw).unwrap();
            let req_target = head
                .lines()
                .next()
                .unwrap()
                .split_whitespace()
                .nth(1)
                .unwrap()
                .to_string();
            let reason = if status == 404 { "Not Found" } else { "OK" };
            write!(
                stream,
                "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}",
                resp_body.len(),
                resp_body
            )
            .unwrap();
            req_target
        });
        (host, handle)
    }

    #[tokio::test]
    async fn get_server_info_fails_over_on_404_with_signed_query() {
        let (bad_host, bad_h) = spawn_http_once(404, "missing".into());
        let (good_host, good_h) = spawn_http_once(
            200,
            r#"{"error_code":0,"data":{"zpw_ws":["wss://ws9.example.test"]}}"#.into(),
        );

        let mut s = Session::new(
            crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        s.domains.skip_builtin_candidates = true;
        s.domains.auth = bad_host;
        s.domains
            .service_map_candidates
            .insert("auth".into(), vec![good_host]);

        let resp = get_server_info(&s).await.unwrap();
        assert_eq!(resp["data"]["zpw_ws"][0], "wss://ws9.example.test");
        let _ = bad_h.join().unwrap();
        let req_target = good_h.join().unwrap();
        assert!(req_target.starts_with("/api/login/getServerInfo?"));
        assert!(req_target.contains("&signkey="));
    }
}
