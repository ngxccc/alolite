use std::collections::HashSet;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::common::error::{CoreErrorCode, CoreErrorReason, TypedCoreError};
use crate::protocol::business::sanitize_catalog_relative_path;
use crate::protocol::registry::business_profile as reg;
use crate::protocol::session::Session;
use crate::protocol::wire::{
    check_envelope_error, field_str, obj, require_login, unwrap_data, val_i64, WireData,
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub enum BusinessCategory {
    #[default]
    Other,
    RealEstate,
    TechnologyAndDevices,
    TravelAndHospitality,
    EducationAndTraining,
    ShoppingAndRetail,
    CosmeticsAndBeauty,
    RestaurantAndCafe,
    AutoAndMotorbike,
    FashionAndApparel,
    FoodAndBeverage,
    MediaAndEntertainment,
    InternalCommunications,
    Transportation,
    Telecommunications,
}

impl BusinessCategory {
    pub fn from_wire_code(code: i32) -> Self {
        match code {
            1 => Self::RealEstate,
            2 => Self::TechnologyAndDevices,
            3 => Self::TravelAndHospitality,
            4 => Self::EducationAndTraining,
            5 => Self::ShoppingAndRetail,
            6 => Self::CosmeticsAndBeauty,
            7 => Self::RestaurantAndCafe,
            8 => Self::AutoAndMotorbike,
            9 => Self::FashionAndApparel,
            10 => Self::FoodAndBeverage,
            11 => Self::MediaAndEntertainment,
            12 => Self::InternalCommunications,
            13 => Self::Transportation,
            14 => Self::Telecommunications,
            _ => Self::Other,
        }
    }

    pub fn wire_code(self) -> i32 {
        match self {
            Self::Other => 0,
            Self::RealEstate => 1,
            Self::TechnologyAndDevices => 2,
            Self::TravelAndHospitality => 3,
            Self::EducationAndTraining => 4,
            Self::ShoppingAndRetail => 5,
            Self::CosmeticsAndBeauty => 6,
            Self::RestaurantAndCafe => 7,
            Self::AutoAndMotorbike => 8,
            Self::FashionAndApparel => 9,
            Self::FoodAndBeverage => 10,
            Self::MediaAndEntertainment => 11,
            Self::InternalCommunications => 12,
            Self::Transportation => 13,
            Self::Telecommunications => 14,
        }
    }

    pub fn label_vi(self) -> &'static str {
        match self {
            Self::Other => "",
            Self::RealEstate => "Bất động sản",
            Self::TechnologyAndDevices => "Công nghệ & Thiết bị",
            Self::TravelAndHospitality => "Du lịch & Lưu trú",
            Self::EducationAndTraining => "Giáo dục & Đào tạo",
            Self::ShoppingAndRetail => "Mua sắm & Bán lẻ",
            Self::CosmeticsAndBeauty => "Mỹ phẩm & Làm đẹp",
            Self::RestaurantAndCafe => "Nhà hàng & Quán ăn",
            Self::AutoAndMotorbike => "Ô tô & Xe máy",
            Self::FashionAndApparel => "Thời trang & May mặc",
            Self::FoodAndBeverage => "Thực phẩm & Đồ uống",
            Self::MediaAndEntertainment => "Truyền thông & Giải trí",
            Self::InternalCommunications => "Truyền thông nội bộ",
            Self::Transportation => "Vận tải",
            Self::Telecommunications => "Viễn thông",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct BizAccountInfo {
    pub description: Option<String>,
    pub category: BusinessCategory,
    pub address: String,
    pub website: String,
    pub email: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct BizStartPageSettings {
    pub enable_biz_label: bool,
    pub enable_category: bool,
    pub enable_address: bool,
    pub cta_profile: i32,
    pub cta_catalog: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct BizAccountProfile {
    pub user_id: String,
    pub pkg_id: i32,
    pub is_business: bool,
    pub biz: Option<BizAccountInfo>,
    pub setting_start_page: Option<BizStartPageSettings>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnterpriseProfileRecord {
    pub user_id: String,
    pub display_name: Option<String>,
    pub organization_name: Option<String>,
    pub avatar: Option<String>,
    pub raw: Value,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct BizInfoWireData {
    desc: Option<Value>,
    cate: Option<Value>,
    addr: Option<Value>,
    website: Option<Value>,
    email: Option<Value>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct StartPageWireData {
    enable_biz_label: Option<Value>,
    enable_cate: Option<Value>,
    enable_add: Option<Value>,
    cta_profile: Option<Value>,
    cta_catalog: Option<Value>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct BizAccountWireData {
    biz: Option<Value>,
    #[serde(alias = "bizInfo")]
    biz_info: Option<Value>,
    setting_start_page: Option<Value>,
    #[serde(rename = "pkgId", alias = "pkg_id")]
    pkg_id: Option<Value>,
    #[serde(rename = "bizPkg", alias = "biz_pkg")]
    biz_pkg: Option<Value>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct EnterpriseRecordWireData {
    #[serde(alias = "uid", alias = "userId", alias = "user_id")]
    id: Option<Value>,
    #[serde(alias = "displayName", alias = "display_name", alias = "zaloName")]
    name: Option<Value>,
    #[serde(alias = "orgName", alias = "org_name", alias = "companyName")]
    organization_name: Option<Value>,
    #[serde(alias = "avatarUrl")]
    avatar: Option<Value>,
}

pub fn encode_get_biz_account_params(friend_id: &str) -> Result<Value> {
    let fid = friend_id.trim();
    if fid.is_empty() {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidUserId,
            "invalid user id",
        )
        .into());
    }
    Ok(obj(&[("fid", json!(fid))]))
}

pub fn encode_enterprise_profiles_params(uids: &[String]) -> Result<Value> {
    let mut seen = HashSet::new();
    let mut normalized = Vec::new();
    for raw in uids {
        let uid = raw.trim();
        if !uid.is_empty() && seen.insert(uid.to_string()) {
            normalized.push(uid.to_string());
        }
    }
    if normalized.is_empty() {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidUidList,
            "invalid UID list",
        )
        .into());
    }
    Ok(obj(&[("uids", json!(normalized))]))
}

pub fn parse_biz_account_response(user_id: &str, resp: &Value) -> Result<BizAccountProfile> {
    check_envelope_error(resp)?;
    let data = unwrap_data(resp);
    let wire = BizAccountWireData::from_value(data);

    let pkg_id_from_pkg = wire
        .biz_pkg
        .as_ref()
        .and_then(|v| val_i64(v.get("pkgId").or_else(|| v.get("pkg_id"))));
    let pkg_id = val_i64(wire.pkg_id.as_ref())
        .or(pkg_id_from_pkg)
        .and_then(|n| i32::try_from(n).ok())
        .unwrap_or(0);

    let biz_val = wire.biz.as_ref().or(wire.biz_info.as_ref());
    let biz = biz_val.filter(|v| v.is_object()).map(|v| {
        let b = BizInfoWireData::from_value(v);
        let cate = val_i64(b.cate.as_ref())
            .and_then(|n| i32::try_from(n).ok())
            .unwrap_or(0);
        BizAccountInfo {
            description: field_str(b.desc.as_ref()),
            category: BusinessCategory::from_wire_code(cate),
            address: field_str(b.addr.as_ref()).unwrap_or_default(),
            website: field_str(b.website.as_ref()).unwrap_or_default(),
            email: field_str(b.email.as_ref()).unwrap_or_default(),
        }
    });

    let setting_start_page = wire
        .setting_start_page
        .as_ref()
        .filter(|v| v.is_object())
        .map(|v| {
            let s = StartPageWireData::from_value(v);
            BizStartPageSettings {
                enable_biz_label: val_i64(s.enable_biz_label.as_ref()).unwrap_or(0) != 0,
                enable_category: val_i64(s.enable_cate.as_ref()).unwrap_or(0) != 0,
                enable_address: val_i64(s.enable_add.as_ref()).unwrap_or(0) != 0,
                cta_profile: val_i64(s.cta_profile.as_ref())
                    .and_then(|n| i32::try_from(n).ok())
                    .unwrap_or(0),
                cta_catalog: field_str(s.cta_catalog.as_ref())
                    .as_deref()
                    .and_then(sanitize_catalog_relative_path),
            }
        });

    Ok(BizAccountProfile {
        user_id: user_id.trim().to_string(),
        pkg_id,
        is_business: pkg_id > 0 || biz.is_some(),
        biz,
        setting_start_page,
    })
}

pub fn parse_enterprise_profiles_response(resp: &Value) -> Result<Vec<EnterpriseProfileRecord>> {
    check_envelope_error(resp)?;
    let data = unwrap_data(resp);
    let mut records = Vec::new();
    let entries: Vec<(Option<String>, &Value)> = if let Some(arr) = data.as_array() {
        arr.iter().map(|v| (None, v)).collect()
    } else if let Some(arr) = data
        .get("profiles")
        .or_else(|| data.get("items"))
        .or_else(|| data.get("data"))
        .and_then(Value::as_array)
    {
        arr.iter().map(|v| (None, v)).collect()
    } else if let Some(map) = data
        .get("profiles")
        .and_then(Value::as_object)
        .or_else(|| data.as_object())
    {
        map.iter()
            .filter(|(_, v)| v.is_object())
            .map(|(k, v)| (Some(k.clone()), v))
            .collect()
    } else {
        Vec::new()
    };

    for (fallback_uid, val) in entries {
        let w = EnterpriseRecordWireData::from_value(val);
        let Some(uid) = field_str(w.id.as_ref()).or(fallback_uid) else {
            continue;
        };
        records.push(EnterpriseProfileRecord {
            user_id: uid,
            display_name: field_str(w.name.as_ref()),
            organization_name: field_str(w.organization_name.as_ref()),
            avatar: field_str(w.avatar.as_ref()),
            raw: val.clone(),
        });
    }
    Ok(records)
}

pub async fn get_biz_account(s: &Session, friend_id: &str) -> Result<BizAccountProfile> {
    require_login(s)?;
    let params = encode_get_biz_account_params(friend_id)?;
    let resp = s.api_post(reg::GET_BIZACC, Some(&params)).await?;
    parse_biz_account_response(friend_id, &resp)
}

pub async fn get_enterprise_profiles(
    s: &Session,
    uids: &[String],
) -> Result<Vec<EnterpriseProfileRecord>> {
    require_login(s)?;
    let params = encode_enterprise_profiles_params(uids)?;
    let resp = s.api_post(reg::ENTERPRISE_PROFILES, Some(&params)).await?;
    parse_enterprise_profiles_response(&resp)
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::common::data_dir::AppPaths;
    use crate::protocol::crypto::decode_aes;
    use crate::protocol::session::{LoginInfo, SessionError};

    const TEST_KEY: &[u8] = b"1234567890123456";

    fn spawn_capture_server(response_body: String) -> (String, Arc<Mutex<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let addr = listener.local_addr().expect("local addr");
        let captured = Arc::new(Mutex::new(String::new()));
        let cap_clone = Arc::clone(&captured);
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 8192];
                let n = stream.read(&mut buf).unwrap_or(0);
                *cap_clone.lock().expect("lock capture") =
                    String::from_utf8_lossy(&buf[..n]).to_string();
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    response_body.len(),
                    response_body
                );
                stream.write_all(resp.as_bytes()).expect("write response");
                stream.flush().expect("flush");
            }
        });
        (format!("http://{addr}"), captured)
    }

    fn make_session(profile_host: &str) -> Session {
        let mut s =
            Session::new(AppPaths::new(std::env::temp_dir()), false, false).expect("session");
        s.secret_key = Some(TEST_KEY.to_vec());
        s.zpw_sek = Some("mock-sek".into());
        let mut login = LoginInfo::default();
        login.uin = "10001".into();
        s.login = Some(login);
        s.domains.skip_builtin_candidates = true;
        s.domains.profile.clear();
        s.domains
            .service_map_candidates
            .insert("profile".into(), vec![profile_host.to_string()]);
        s
    }

    fn extract_form_params(raw_http: &str) -> Value {
        let body = raw_http.split("\r\n\r\n").nth(1).expect("http body");
        let url = reqwest::Url::parse(&format!("http://localhost/?{body}")).expect("form url");
        let decoded_url = url
            .query_pairs()
            .find_map(|(k, v)| (k == "params").then(|| v.into_owned()))
            .expect("params field");
        let plain = decode_aes(TEST_KEY, &decoded_url).expect("aes decode");
        serde_json::from_str(&plain).expect("json")
    }

    #[test]
    fn encode_get_biz_account_rejects_empty_fid() {
        assert!(encode_get_biz_account_params("   ").is_err());
        assert_eq!(
            encode_get_biz_account_params(" 42 ").expect("valid"),
            json!({"fid": "42"})
        );
    }

    #[test]
    fn encode_enterprise_profiles_dedups_and_rejects_empty() {
        assert!(encode_enterprise_profiles_params(&[]).is_err());
        let params = encode_enterprise_profiles_params(&[
            " 10 ".into(),
            "".into(),
            "20".into(),
            "10".into(),
        ])
        .expect("valid");
        assert_eq!(params, json!({"uids": ["10", "20"]}));
    }

    #[test]
    fn parse_biz_account_handles_business_and_personal_and_sanitizes_cta() {
        let resp = json!({
            "error_code": 0,
            "data": {
                "pkgId": 2,
                "biz": {
                    "desc": "Coffee Roasters",
                    "cate": 7,
                    "addr": "123 Le Loi",
                    "website": "https://example.vn",
                    "email": "shop@example.vn"
                },
                "setting_start_page": {
                    "enable_biz_label": 1,
                    "enable_cate": 1,
                    "enable_add": 0,
                    "cta_profile": 1,
                    "cta_catalog": "shop/coffee-123"
                }
            }
        });
        let profile = parse_biz_account_response("999", &resp).expect("parse biz");
        assert!(profile.is_business);
        assert_eq!(profile.pkg_id, 2);
        let biz = profile.biz.expect("biz info");
        assert_eq!(biz.category, BusinessCategory::RestaurantAndCafe);
        assert_eq!(biz.description.as_deref(), Some("Coffee Roasters"));
        assert_eq!(
            profile
                .setting_start_page
                .expect("start page")
                .cta_catalog
                .as_deref(),
            Some("shop/coffee-123")
        );

        let personal = parse_biz_account_response(
            "111",
            &json!({"error_code": 0, "data": {"pkgId": 0, "setting_start_page": {"cta_catalog": "../evil"}}}),
        )
        .expect("parse personal");
        assert!(!personal.is_business);
        assert_eq!(personal.pkg_id, 0);
        assert!(personal
            .setting_start_page
            .expect("start page")
            .cta_catalog
            .is_none());
    }

    #[test]
    fn parse_enterprise_profiles_handles_array_and_map_shapes() {
        let arr_resp = json!({
            "error_code": 0,
            "data": {
                "profiles": [
                    {"uid": "10", "displayName": "Alice", "orgName": "Acme"},
                    {"uid": "20", "displayName": "Bob"}
                ]
            }
        });
        let items = parse_enterprise_profiles_response(&arr_resp).expect("parse array");
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].user_id, "10");
        assert_eq!(items[0].organization_name.as_deref(), Some("Acme"));

        let map_resp = json!({
            "error_code": 0,
            "data": {
                "30": {"name": "Carol", "companyName": "Beta"}
            }
        });
        let mapped = parse_enterprise_profiles_response(&map_resp).expect("parse map");
        assert_eq!(mapped.len(), 1);
        assert_eq!(mapped[0].user_id, "30");
        assert_eq!(mapped[0].organization_name.as_deref(), Some("Beta"));
    }

    #[tokio::test]
    async fn get_biz_account_posts_encrypted_form_params_and_surfaces_envelope_error() {
        let body = json!({
            "error_code": 0,
            "data": {"pkgId": 1, "biz": {"cate": 5, "addr": "HCM", "website": "", "email": ""}}
        })
        .to_string();
        let (host, captured) = spawn_capture_server(body);
        let s = make_session(&host);
        let profile = get_biz_account(&s, "555").await.expect("get_biz_account");
        assert!(profile.is_business);
        assert_eq!(
            profile.biz.expect("biz").category,
            BusinessCategory::ShoppingAndRetail
        );
        let raw = captured.lock().expect("lock").clone();
        assert!(raw.starts_with("POST /api/social/friend/get-bizacc?"));
        assert_eq!(extract_form_params(&raw), json!({"fid": "555"}));

        let err_body = json!({
            "error_code": 0,
            "data": {"error_code": 12074, "error_message": "zBusiness required"}
        })
        .to_string();
        let (err_host, _) = spawn_capture_server(err_body);
        let s2 = make_session(&err_host);
        let err = get_biz_account(&s2, "555").await.expect_err("must error");
        assert_eq!(
            err.downcast_ref::<SessionError>().map(|e| e.code),
            Some(12074)
        );
    }

    #[test]
    fn validation_errors_emit_typed_core_reasons() {
        let err_uid = encode_get_biz_account_params("   ").expect_err("empty fid must fail");
        let typed_uid = err_uid
            .downcast_ref::<TypedCoreError>()
            .expect("must return TypedCoreError");
        assert_eq!(typed_uid.code, CoreErrorCode::InvalidInput);
        assert_eq!(typed_uid.reason, Some(CoreErrorReason::InvalidUserId));

        let err_list = encode_enterprise_profiles_params(&[" ".to_string()])
            .expect_err("empty list must fail");
        let typed_list = err_list
            .downcast_ref::<TypedCoreError>()
            .expect("must return TypedCoreError");
        assert_eq!(typed_list.code, CoreErrorCode::InvalidInput);
        assert_eq!(typed_list.reason, Some(CoreErrorReason::InvalidUidList));
    }
}
