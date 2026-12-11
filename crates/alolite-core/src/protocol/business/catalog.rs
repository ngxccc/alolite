use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::common::error::{CoreErrorCode, CoreErrorReason, TypedCoreError};
use crate::protocol::business::{
    sanitize_catalog_relative_path, sanitize_optional_photo_url, validate_zalo_photo_url,
};
use crate::protocol::registry::catalog as reg;
use crate::protocol::session::Session;
use crate::protocol::wire::{
    check_envelope_error, field_str, obj, require_login, unwrap_data, val_bool, val_i64, WireData,
};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct CatalogItem {
    pub id: String,
    pub name: String,
    pub version: i64,
    pub owner_id: String,
    pub is_default: bool,
    pub path: Option<String>,
    pub catalog_photo: Option<String>,
    pub total_product: i64,
    pub created_time: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct CatalogListQuery {
    pub limit: i32,
    pub page: i32,
    pub last_product_id: i64,
    pub version_list_catalog: i64,
}

impl Default for CatalogListQuery {
    fn default() -> Self {
        Self {
            limit: 20,
            page: 0,
            last_product_id: -1,
            version_list_catalog: 0,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct CatalogListPage {
    pub items: Vec<CatalogItem>,
    pub version: i64,
    pub has_more: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct CatalogMutationResult {
    pub item: CatalogItem,
    pub version_ls_catalog: i64,
    pub version_catalog: i64,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct CatalogItemWireData {
    #[serde(alias = "catalog_id", alias = "catalogId")]
    id: Option<Value>,
    #[serde(alias = "catalog_name", alias = "catalogName")]
    name: Option<Value>,
    #[serde(alias = "version_catalog")]
    version: Option<Value>,
    #[serde(rename = "ownerId", alias = "owner_id")]
    owner_id: Option<Value>,
    #[serde(rename = "isDefault", alias = "is_default")]
    is_default: Option<Value>,
    path: Option<Value>,
    #[serde(rename = "catalogPhoto", alias = "catalog_photo")]
    catalog_photo: Option<Value>,
    #[serde(rename = "totalProduct", alias = "total_product")]
    total_product: Option<Value>,
    #[serde(alias = "createdTime", alias = "create_time")]
    created_time: Option<Value>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct CatalogListWireData {
    items: Option<Vec<Value>>,
    #[serde(alias = "version_list_catalog", alias = "version_ls_catalog")]
    version: Option<Value>,
    #[serde(alias = "hasMore")]
    has_more: Option<Value>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct CatalogMutationWireData {
    item: Option<Value>,
    version_ls_catalog: Option<Value>,
    version_catalog: Option<Value>,
}

fn parse_catalog_item(v: &Value) -> Option<CatalogItem> {
    let w = CatalogItemWireData::from_value(v);
    let id = field_str(w.id.as_ref())?;
    let name = field_str(w.name.as_ref()).unwrap_or_default();
    Some(CatalogItem {
        id,
        name,
        version: val_i64(w.version.as_ref()).unwrap_or(0),
        owner_id: field_str(w.owner_id.as_ref()).unwrap_or_default(),
        is_default: val_bool(w.is_default.as_ref()).unwrap_or(false),
        path: field_str(w.path.as_ref())
            .as_deref()
            .and_then(sanitize_catalog_relative_path),
        catalog_photo: sanitize_optional_photo_url(field_str(w.catalog_photo.as_ref()).as_deref()),
        total_product: val_i64(w.total_product.as_ref()).unwrap_or(0),
        created_time: val_i64(w.created_time.as_ref()).unwrap_or(0),
    })
}

pub fn encode_register_catalog_params(enable: bool) -> Value {
    obj(&[("enable", json!(if enable { 1 } else { 0 }))])
}

pub fn encode_list_catalogs_params(query: &CatalogListQuery) -> Value {
    let limit = query.limit.clamp(1, 100);
    let page = query.page.max(0);
    obj(&[
        ("version_list_catalog", json!(query.version_list_catalog)),
        ("limit", json!(limit)),
        ("last_product_id", json!(query.last_product_id)),
        ("page", json!(page)),
    ])
}

pub fn encode_create_catalog_params(
    catalog_name: &str,
    catalog_photo: Option<&str>,
) -> Result<Value> {
    let name = catalog_name.trim();
    if name.is_empty() {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidCatalogName,
            "catalog name must not be empty",
        )
        .into());
    }
    let photo = match catalog_photo.map(str::trim).filter(|s| !s.is_empty()) {
        Some(url) => validate_zalo_photo_url(url)?,
        None => String::new(),
    };
    Ok(obj(&[
        ("catalog_name", json!(name)),
        ("catalog_photo", json!(photo)),
    ]))
}

pub fn encode_update_catalog_params(
    catalog_id: &str,
    catalog_name: &str,
    catalog_photo: Option<&str>,
) -> Result<Value> {
    let id = catalog_id.trim();
    if id.is_empty() {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidCatalogId,
            "invalid catalog id",
        )
        .into());
    }
    let name = catalog_name.trim();
    if name.is_empty() {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidCatalogName,
            "catalog name must not be empty",
        )
        .into());
    }
    let photo = match catalog_photo.map(str::trim).filter(|s| !s.is_empty()) {
        Some(url) => validate_zalo_photo_url(url)?,
        None => String::new(),
    };
    Ok(obj(&[
        ("catalog_id", json!(id)),
        ("catalog_name", json!(name)),
        ("catalog_photo", json!(photo)),
    ]))
}

pub fn encode_delete_catalog_params(catalog_id: &str) -> Result<Value> {
    let id = catalog_id.trim();
    if id.is_empty() {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidCatalogId,
            "invalid catalog id",
        )
        .into());
    }
    Ok(obj(&[("catalog_id", json!(id))]))
}

pub fn parse_catalog_list_response(resp: &Value) -> Result<CatalogListPage> {
    check_envelope_error(resp)?;
    let data = unwrap_data(resp);
    let wire = CatalogListWireData::from_value(data);
    let items = wire
        .items
        .unwrap_or_default()
        .iter()
        .filter_map(parse_catalog_item)
        .collect();
    Ok(CatalogListPage {
        items,
        version: val_i64(wire.version.as_ref()).unwrap_or(0),
        has_more: val_bool(wire.has_more.as_ref()).unwrap_or(false),
    })
}

pub fn parse_catalog_mutation_response(resp: &Value) -> Result<CatalogMutationResult> {
    check_envelope_error(resp)?;
    let data = unwrap_data(resp);
    let wire = CatalogMutationWireData::from_value(data);
    let item_val = wire.item.as_ref().unwrap_or(data);
    let Some(item) = parse_catalog_item(item_val) else {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::Protocol,
            CoreErrorReason::CatalogResponseMissingData,
            "protocol error: catalog mutation response missing item data",
        )
        .into());
    };
    Ok(CatalogMutationResult {
        item,
        version_ls_catalog: val_i64(wire.version_ls_catalog.as_ref()).unwrap_or(0),
        version_catalog: val_i64(wire.version_catalog.as_ref()).unwrap_or(0),
    })
}

pub async fn register_catalog(s: &Session, enable: bool) -> Result<()> {
    require_login(s)?;
    let params = encode_register_catalog_params(enable);
    let resp = s.api_post(reg::REGISTER, Some(&params)).await?;
    check_envelope_error(&resp)
}

pub async fn list_catalogs(s: &Session, query: &CatalogListQuery) -> Result<CatalogListPage> {
    require_login(s)?;
    let params = encode_list_catalogs_params(query);
    let resp = s.api_post(reg::LIST, Some(&params)).await?;
    parse_catalog_list_response(&resp)
}

pub async fn create_catalog(
    s: &Session,
    catalog_name: &str,
    catalog_photo: Option<&str>,
) -> Result<CatalogMutationResult> {
    require_login(s)?;
    let params = encode_create_catalog_params(catalog_name, catalog_photo)?;
    let resp = s.api_post(reg::CREATE, Some(&params)).await?;
    parse_catalog_mutation_response(&resp)
}

pub async fn update_catalog(
    s: &Session,
    catalog_id: &str,
    catalog_name: &str,
    catalog_photo: Option<&str>,
) -> Result<CatalogMutationResult> {
    require_login(s)?;
    let params = encode_update_catalog_params(catalog_id, catalog_name, catalog_photo)?;
    let resp = s.api_post(reg::UPDATE, Some(&params)).await?;
    parse_catalog_mutation_response(&resp)
}

pub async fn delete_catalog(s: &Session, catalog_id: &str) -> Result<String> {
    require_login(s)?;
    let params = encode_delete_catalog_params(catalog_id)?;
    let resp = s.api_post(reg::DELETE, Some(&params)).await?;
    check_envelope_error(&resp)?;
    Ok(catalog_id.trim().to_string())
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::common::data_dir::AppPaths;
    use crate::protocol::crypto::decode_aes;
    use crate::protocol::session::LoginInfo;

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

    fn make_session(catalog_host: &str) -> Session {
        let mut s =
            Session::new(AppPaths::new(std::env::temp_dir()), false, false).expect("session");
        s.secret_key = Some(TEST_KEY.to_vec());
        s.zpw_sek = Some("mock-sek".into());
        let mut login = LoginInfo::default();
        login.uin = "10001".into();
        s.login = Some(login);
        s.domains.skip_builtin_candidates = true;
        s.domains
            .service_map_candidates
            .insert("catalog".into(), vec![catalog_host.to_string()]);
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
    fn encode_list_catalogs_uses_version_list_catalog_and_clamps() {
        let params = encode_list_catalogs_params(&CatalogListQuery {
            limit: 500,
            page: -3,
            last_product_id: -1,
            version_list_catalog: 7,
        });
        assert_eq!(
            params,
            json!({
                "version_list_catalog": 7,
                "limit": 100,
                "last_product_id": -1,
                "page": 0
            })
        );
    }

    #[test]
    fn encode_create_catalog_validates_name_and_photo_url() {
        assert!(encode_create_catalog_params("  ", None).is_err());
        assert!(encode_create_catalog_params("Drinks", Some("http://evil.example/a.jpg")).is_err());
        assert!(encode_create_catalog_params(
            "Drinks",
            Some("https://evil.example/photo-stal/a.jpg")
        )
        .is_err());
        assert!(encode_create_catalog_params(
            "Drinks",
            Some("https://zdn.vn.evil.example/jpg/a.png")
        )
        .is_err());
        assert!(encode_create_catalog_params("Drinks", Some("javascript:alert(1)")).is_err());
        assert_eq!(encode_register_catalog_params(true), json!({"enable": 1}));
        assert_eq!(encode_register_catalog_params(false), json!({"enable": 0}));
        assert!(encode_update_catalog_params("", "Name", None).is_err());
        assert!(encode_delete_catalog_params("  ").is_err());
        let ok = encode_create_catalog_params(
            "Drinks",
            Some("https://f10-zpg-r.zdn.vn/jpg/sample-cover.jpg"),
        )
        .expect("valid cdn url");
        assert_eq!(ok["catalog_name"], "Drinks");
    }

    #[test]
    fn parse_catalog_list_and_mutation_sanitizes_path_and_photo() {
        let resp = json!({
            "error_code": 0,
            "data": {
                "items": [{
                    "id": "cat-1",
                    "name": "Coffee",
                    "version": 4,
                    "ownerId": "10001",
                    "isDefault": true,
                    "path": "c/coffee-1",
                    "catalogPhoto": "https://f10-zpg-r.zdn.vn/jpg/cover.jpg",
                    "totalProduct": 12,
                    "created_time": 1700000000
                }, {
                    "id": "cat-2",
                    "name": "BadPath",
                    "path": "../../etc/passwd",
                    "catalogPhoto": "http://insecure.local/x.jpg"
                }],
                "version": 9,
                "has_more": 1
            }
        });
        let page = parse_catalog_list_response(&resp).expect("parse list");
        assert_eq!(page.version, 9);
        assert!(page.has_more);
        assert_eq!(page.items.len(), 2);
        assert_eq!(page.items[0].path.as_deref(), Some("c/coffee-1"));
        assert!(page.items[0].catalog_photo.is_some());
        assert!(page.items[1].path.is_none());
        assert!(page.items[1].catalog_photo.is_none());
    }

    #[tokio::test]
    async fn catalog_crud_roundtrip_sends_encrypted_form_body() {
        let list_body = json!({
            "error_code": 0,
            "data": {"items": [], "version": 1, "has_more": 0}
        })
        .to_string();
        let (host, cap) = spawn_capture_server(list_body);
        let s = make_session(&host);
        let page = list_catalogs(&s, &CatalogListQuery::default())
            .await
            .expect("list");
        assert_eq!(page.version, 1);
        let raw = cap.lock().expect("lock").clone();
        assert!(raw.starts_with("POST /api/prodcatalog/catalog/list?"));
        assert_eq!(
            extract_form_params(&raw),
            json!({"version_list_catalog": 0, "limit": 20, "last_product_id": -1, "page": 0})
        );

        let create_body = json!({
            "error_code": 0,
            "data": {
                "item": {"id": "cat-9", "name": "Tea", "ownerId": "10001"},
                "version_ls_catalog": 2,
                "version_catalog": 3
            }
        })
        .to_string();
        let (host2, cap2) = spawn_capture_server(create_body);
        let s2 = make_session(&host2);
        let created = create_catalog(&s2, "Tea", None).await.expect("create");
        assert_eq!(created.item.id, "cat-9");
        assert_eq!(created.version_ls_catalog, 2);
        assert_eq!(
            extract_form_params(&cap2.lock().expect("lock")),
            json!({"catalog_name": "Tea", "catalog_photo": ""})
        );
    }

    #[test]
    fn validation_and_protocol_errors_emit_typed_core_reasons() {
        let err_name = encode_create_catalog_params("  ", None).expect_err("empty name must fail");
        let typed_name = err_name
            .downcast_ref::<TypedCoreError>()
            .expect("must return TypedCoreError");
        assert_eq!(typed_name.code, CoreErrorCode::InvalidInput);
        assert_eq!(typed_name.reason, Some(CoreErrorReason::InvalidCatalogName));

        let err_cdn = encode_create_catalog_params("Tea", Some("https://example.com/a.jpg"))
            .expect_err("non-zalo cdn url must fail");
        let typed_cdn = err_cdn
            .downcast_ref::<TypedCoreError>()
            .expect("must return TypedCoreError");
        assert_eq!(typed_cdn.code, CoreErrorCode::InvalidInput);
        assert_eq!(
            typed_cdn.reason,
            Some(CoreErrorReason::InvalidProductPhotoCdnUrl)
        );

        let empty_resp = json!({ "error_code": 0, "data": {} });
        let err_proto = parse_catalog_mutation_response(&empty_resp)
            .expect_err("missing catalog item must fail");
        let typed_proto = err_proto
            .downcast_ref::<TypedCoreError>()
            .expect("must return TypedCoreError");
        assert_eq!(typed_proto.code, CoreErrorCode::Protocol);
        assert_eq!(
            typed_proto.reason,
            Some(CoreErrorReason::CatalogResponseMissingData)
        );
    }
}
