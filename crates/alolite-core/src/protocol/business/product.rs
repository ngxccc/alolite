use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::clock::now_ms;
use crate::common::error::{CoreErrorCode, CoreErrorReason, TypedCoreError};
use crate::protocol::business::{
    sanitize_catalog_relative_path, sanitize_optional_photo_url, validate_zalo_photo_url,
};
use crate::protocol::registry::catalog as reg;
use crate::protocol::session::Session;
use crate::protocol::wire::{
    check_envelope_error, field_str, obj, require_login, unwrap_data, val_bool, val_i64, WireData,
};

pub const MAX_PRODUCT_PHOTOS: usize = 5;
pub const MAX_PRODUCT_PHOTO_BYTES: u64 = 10 * 1024 * 1024;
pub const DEFAULT_CURRENCY_UNIT: &str = "₫";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ProductCatalogItem {
    pub product_id: String,
    pub catalog_id: String,
    pub owner_id: String,
    pub product_name: String,
    pub price: String,
    pub currency_unit: String,
    pub description: String,
    pub product_photos: Vec<String>,
    pub path: Option<String>,
    pub create_time: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ProductListQuery {
    pub catalog_id: String,
    pub limit: i32,
    pub page: i32,
    pub version_catalog: i64,
    pub last_product_id: Option<String>,
}

impl ProductListQuery {
    pub fn for_catalog(catalog_id: impl Into<String>) -> Self {
        Self {
            catalog_id: catalog_id.into(),
            limit: 100,
            page: 0,
            version_catalog: 0,
            last_product_id: None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ProductListPage {
    pub items: Vec<ProductCatalogItem>,
    pub version: i64,
    pub has_more: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ProductDraft {
    pub catalog_id: String,
    pub product_name: String,
    pub price: String,
    pub description: String,
    pub currency_unit: Option<String>,
    pub product_photos: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ProductUpdateInput {
    pub catalog_id: String,
    pub product_id: String,
    pub product_name: String,
    pub price: String,
    pub description: String,
    pub currency_unit: Option<String>,
    pub product_photos: Vec<String>,
    pub create_time: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ProductMutationResult {
    pub item: ProductCatalogItem,
    pub version_ls_catalog: i64,
    pub version_catalog: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ProductDeleteResult {
    pub deleted_ids: Vec<String>,
    pub version_ls_catalog: i64,
    pub version_catalog: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct UploadedProductPhoto {
    pub photo_id: String,
    pub normal_url: String,
    pub hd_url: String,
    pub thumb_url: String,
    pub finished: bool,
    pub client_file_id: i64,
    pub chunk_id: i32,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct ProductItemWireData {
    #[serde(alias = "id", alias = "productId")]
    product_id: Option<Value>,
    #[serde(alias = "catalogId")]
    catalog_id: Option<Value>,
    #[serde(alias = "ownerId")]
    owner_id: Option<Value>,
    #[serde(alias = "name", alias = "productName")]
    product_name: Option<Value>,
    price: Option<Value>,
    #[serde(alias = "currencyUnit")]
    currency_unit: Option<Value>,
    description: Option<Value>,
    #[serde(alias = "productPhotos")]
    product_photos: Option<Vec<Value>>,
    path: Option<Value>,
    #[serde(alias = "createTime", alias = "created_time")]
    create_time: Option<Value>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct ProductListWireData {
    items: Option<Vec<Value>>,
    #[serde(alias = "version_catalog")]
    version: Option<Value>,
    #[serde(alias = "hasMore")]
    has_more: Option<Value>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct ProductMutationWireData {
    item: Option<Value>,
    version_ls_catalog: Option<Value>,
    version_catalog: Option<Value>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct ProductDeleteWireData {
    item: Option<Vec<Value>>,
    version_ls_catalog: Option<Value>,
    version_catalog: Option<Value>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct UploadProductPhotoWireData {
    #[serde(rename = "photoId", alias = "photo_id")]
    photo_id: Option<Value>,
    #[serde(rename = "normalUrl", alias = "normal_url")]
    normal_url: Option<Value>,
    #[serde(rename = "hdUrl", alias = "hd_url")]
    hd_url: Option<Value>,
    #[serde(rename = "thumbUrl", alias = "thumb_url")]
    thumb_url: Option<Value>,
    finished: Option<Value>,
    #[serde(rename = "clientFileId", alias = "client_file_id")]
    client_file_id: Option<Value>,
    #[serde(rename = "chunkId", alias = "chunk_id")]
    chunk_id: Option<Value>,
}

/// Sniff JPEG, PNG, or WebP magic bytes without trusting file extensions.
pub fn detect_allowed_image_format(bytes: &[u8]) -> Option<(&'static str, &'static str)> {
    if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        return Some(("jpg", "image/jpeg"));
    }
    if bytes.len() >= 8 && bytes[..8] == [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A] {
        return Some(("png", "image/png"));
    }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some(("webp", "image/webp"));
    }
    None
}

fn validate_product_photos(photos: &[String]) -> Result<Vec<String>> {
    if photos.len() > MAX_PRODUCT_PHOTOS {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::ProductPhotoLimitExceeded,
            "product photo limit exceeded",
        )
        .with_param("max", MAX_PRODUCT_PHOTOS)
        .into());
    }
    let mut validated = Vec::with_capacity(photos.len());
    for raw in photos {
        validated.push(validate_zalo_photo_url(raw)?);
    }
    Ok(validated)
}

fn normalize_currency(unit: Option<&str>) -> String {
    unit.map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_CURRENCY_UNIT)
        .to_string()
}

fn parse_product_item(v: &Value) -> Option<ProductCatalogItem> {
    let w = ProductItemWireData::from_value(v);
    let product_id = field_str(w.product_id.as_ref())?;
    let photos = w
        .product_photos
        .unwrap_or_default()
        .iter()
        .filter_map(|p| sanitize_optional_photo_url(field_str(Some(p)).as_deref()))
        .collect();
    Some(ProductCatalogItem {
        product_id,
        catalog_id: field_str(w.catalog_id.as_ref()).unwrap_or_default(),
        owner_id: field_str(w.owner_id.as_ref()).unwrap_or_default(),
        product_name: field_str(w.product_name.as_ref()).unwrap_or_default(),
        price: field_str(w.price.as_ref()).unwrap_or_default(),
        currency_unit: field_str(w.currency_unit.as_ref())
            .unwrap_or_else(|| DEFAULT_CURRENCY_UNIT.to_string()),
        description: field_str(w.description.as_ref()).unwrap_or_default(),
        product_photos: photos,
        path: field_str(w.path.as_ref())
            .as_deref()
            .and_then(sanitize_catalog_relative_path),
        create_time: val_i64(w.create_time.as_ref()).unwrap_or(0),
    })
}

pub fn encode_list_products_params(query: &ProductListQuery) -> Result<Value> {
    let catalog_id = query.catalog_id.trim();
    if catalog_id.is_empty() {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidCatalogId,
            "invalid catalog id",
        )
        .into());
    }
    let limit = query.limit.clamp(1, 100);
    let page = query.page.max(0);
    let last_product_id = match query
        .last_product_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(id) => json!(id),
        None => json!(-1),
    };
    Ok(obj(&[
        ("catalog_id", json!(catalog_id)),
        ("limit", json!(limit)),
        ("version_catalog", json!(query.version_catalog)),
        ("last_product_id", last_product_id),
        ("page", json!(page)),
    ]))
}

pub fn encode_view_product_params(product_id: &str) -> Result<Value> {
    let id = product_id.trim();
    if id.is_empty() {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidProductId,
            "invalid product id",
        )
        .into());
    }
    Ok(obj(&[("product_id", json!(id))]))
}

pub fn encode_create_product_params(draft: &ProductDraft, create_time_ms: i64) -> Result<Value> {
    let catalog_id = draft.catalog_id.trim();
    if catalog_id.is_empty() {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidCatalogId,
            "invalid catalog id",
        )
        .into());
    }
    let name = draft.product_name.trim();
    if name.is_empty() {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidProductName,
            "invalid product name",
        )
        .into());
    }
    let photos = validate_product_photos(&draft.product_photos)?;
    Ok(obj(&[
        ("product_name", json!(name)),
        ("price", json!(draft.price.trim())),
        ("description", json!(draft.description.trim())),
        ("product_photos", json!(photos)),
        ("catalog_id", json!(catalog_id)),
        (
            "currency_unit",
            json!(normalize_currency(draft.currency_unit.as_deref())),
        ),
        ("create_time", json!(create_time_ms)),
    ]))
}

pub fn encode_update_product_params(input: &ProductUpdateInput) -> Result<Value> {
    let catalog_id = input.catalog_id.trim();
    if catalog_id.is_empty() {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidCatalogId,
            "invalid catalog id",
        )
        .into());
    }
    let product_id = input.product_id.trim();
    if product_id.is_empty() {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidProductId,
            "invalid product id",
        )
        .into());
    }
    let name = input.product_name.trim();
    if name.is_empty() {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidProductName,
            "invalid product name",
        )
        .into());
    }
    let photos = validate_product_photos(&input.product_photos)?;
    Ok(obj(&[
        ("product_id", json!(product_id)),
        ("product_name", json!(name)),
        ("price", json!(input.price.trim())),
        ("description", json!(input.description.trim())),
        ("product_photos", json!(photos)),
        ("catalog_id", json!(catalog_id)),
        (
            "currency_unit",
            json!(normalize_currency(input.currency_unit.as_deref())),
        ),
        ("create_time", json!(input.create_time)),
    ]))
}

pub fn encode_delete_product_params(catalog_id: &str, product_id: &str) -> Result<Value> {
    let cid = catalog_id.trim();
    let pid = product_id.trim();
    if cid.is_empty() {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidCatalogId,
            "invalid catalog id",
        )
        .into());
    }
    if pid.is_empty() {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidProductId,
            "invalid product id",
        )
        .into());
    }
    Ok(obj(&[
        ("catalog_id", json!(cid)),
        ("product_id", json!(pid)),
    ]))
}

pub fn encode_delete_products_params(catalog_id: &str, product_ids: &[String]) -> Result<Value> {
    let cid = catalog_id.trim();
    if cid.is_empty() {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidCatalogId,
            "invalid catalog id",
        )
        .into());
    }
    let ids: Vec<String> = product_ids
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    if ids.is_empty() {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidProductIdList,
            "invalid product id list",
        )
        .into());
    }
    Ok(obj(&[
        ("catalog_id", json!(cid)),
        ("product_ids", json!(ids)),
    ]))
}

pub fn encode_upload_product_photo_params(
    imei: &str,
    toid: &str,
    file_name: &str,
    total_size: usize,
    client_id: i64,
) -> Result<Value> {
    let target = toid.trim();
    if target.is_empty() {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidProductPhotoAccountId,
            "invalid account id for product photo upload",
        )
        .into());
    }
    if total_size == 0 || (total_size as u64) > MAX_PRODUCT_PHOTO_BYTES {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidProductPhotoSize,
            "invalid product photo size",
        )
        .with_param("max_mb", MAX_PRODUCT_PHOTO_BYTES / (1024 * 1024))
        .into());
    }
    let clean_name = file_name.trim().replace(['/', '\\', '"', '\r', '\n'], "_");
    let final_name = if clean_name.is_empty() {
        format!("Product_Photo_{client_id}.jpg")
    } else {
        clean_name
    };
    Ok(obj(&[
        ("totalChunk", json!(1)),
        ("fileName", json!(final_name)),
        ("clientId", json!(client_id)),
        ("totalSize", json!(total_size)),
        ("imei", json!(imei)),
        ("chunkId", json!(1)),
        ("toid", json!(target)),
        ("featureId", json!(1)),
    ]))
}

pub fn parse_product_list_response(resp: &Value) -> Result<ProductListPage> {
    check_envelope_error(resp)?;
    let data = unwrap_data(resp);
    let wire = ProductListWireData::from_value(data);
    let items = wire
        .items
        .unwrap_or_default()
        .iter()
        .filter_map(parse_product_item)
        .collect();
    Ok(ProductListPage {
        items,
        version: val_i64(wire.version.as_ref()).unwrap_or(0),
        has_more: val_bool(wire.has_more.as_ref()).unwrap_or(false),
    })
}

pub fn parse_product_view_response(resp: &Value) -> Result<ProductCatalogItem> {
    check_envelope_error(resp)?;
    let data = unwrap_data(resp);
    let item_val = data
        .get("item")
        .or_else(|| data.get("product"))
        .unwrap_or(data);
    parse_product_item(item_val).ok_or_else(|| {
        anyhow::Error::new(TypedCoreError::with_reason(
            CoreErrorCode::Protocol,
            CoreErrorReason::ProductResponseMissingData,
            "protocol error: product response missing item data",
        ))
    })
}

pub fn parse_product_mutation_response(resp: &Value) -> Result<ProductMutationResult> {
    check_envelope_error(resp)?;
    let data = unwrap_data(resp);
    let wire = ProductMutationWireData::from_value(data);
    let item_val = wire.item.as_ref().unwrap_or(data);
    let Some(item) = parse_product_item(item_val) else {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::Protocol,
            CoreErrorReason::ProductResponseMissingData,
            "protocol error: product mutation response missing item data",
        )
        .into());
    };
    Ok(ProductMutationResult {
        item,
        version_ls_catalog: val_i64(wire.version_ls_catalog.as_ref()).unwrap_or(0),
        version_catalog: val_i64(wire.version_catalog.as_ref()).unwrap_or(0),
    })
}

pub fn parse_product_delete_response(resp: &Value) -> Result<ProductDeleteResult> {
    check_envelope_error(resp)?;
    let data = unwrap_data(resp);
    let wire = ProductDeleteWireData::from_value(data);
    let deleted_ids = wire
        .item
        .unwrap_or_default()
        .iter()
        .filter_map(|v| field_str(Some(v)))
        .collect();
    Ok(ProductDeleteResult {
        deleted_ids,
        version_ls_catalog: val_i64(wire.version_ls_catalog.as_ref()).unwrap_or(0),
        version_catalog: val_i64(wire.version_catalog.as_ref()).unwrap_or(0),
    })
}

pub fn parse_upload_product_photo_response(resp: &Value) -> Result<UploadedProductPhoto> {
    check_envelope_error(resp)?;
    let data = unwrap_data(resp);
    let w = UploadProductPhotoWireData::from_value(data);
    let normal_url = sanitize_optional_photo_url(field_str(w.normal_url.as_ref()).as_deref())
        .unwrap_or_default();
    let hd_url =
        sanitize_optional_photo_url(field_str(w.hd_url.as_ref()).as_deref()).unwrap_or_default();
    let thumb_url =
        sanitize_optional_photo_url(field_str(w.thumb_url.as_ref()).as_deref()).unwrap_or_default();
    if normal_url.is_empty() && hd_url.is_empty() {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::Protocol,
            CoreErrorReason::ProductPhotoUploadMissingUrl,
            "protocol error: product photo upload response missing url",
        )
        .into());
    }
    Ok(UploadedProductPhoto {
        photo_id: field_str(w.photo_id.as_ref()).unwrap_or_default(),
        normal_url,
        hd_url,
        thumb_url,
        finished: val_bool(w.finished.as_ref()).unwrap_or(true),
        client_file_id: val_i64(w.client_file_id.as_ref()).unwrap_or(0),
        chunk_id: val_i64(w.chunk_id.as_ref())
            .and_then(|n| i32::try_from(n).ok())
            .unwrap_or(1),
    })
}

/// Read and validate a local product image file (non-symlink, regular file, <= 10 MiB, JPEG/PNG/WebP magic bytes).
pub fn load_validated_product_photo(path: &Path) -> Result<(String, Vec<u8>)> {
    let meta = std::fs::symlink_metadata(path).context(TypedCoreError::with_reason(
        CoreErrorCode::Storage,
        CoreErrorReason::ProductPhotoMetadataReadFailed,
        "failed to read product photo metadata",
    ))?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidProductPhotoPath,
            "invalid product photo path",
        )
        .into());
    }
    let len = meta.len();
    if len == 0 || len > MAX_PRODUCT_PHOTO_BYTES {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidProductPhotoSize,
            "invalid product photo size",
        )
        .with_param("max_mb", MAX_PRODUCT_PHOTO_BYTES / (1024 * 1024))
        .into());
    }
    let file = std::fs::File::open(path).context(TypedCoreError::with_reason(
        CoreErrorCode::Storage,
        CoreErrorReason::ProductPhotoReadFailed,
        "failed to read product photo file",
    ))?;
    let opened_meta = file.metadata().context(TypedCoreError::with_reason(
        CoreErrorCode::Storage,
        CoreErrorReason::ProductPhotoMetadataReadFailed,
        "failed to read product photo metadata",
    ))?;
    if !opened_meta.file_type().is_file() {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidProductPhotoPath,
            "invalid product photo path",
        )
        .into());
    }
    let mut bytes = Vec::with_capacity(usize::try_from(len).unwrap_or(0));
    file.take(MAX_PRODUCT_PHOTO_BYTES + 1)
        .read_to_end(&mut bytes)
        .context(TypedCoreError::with_reason(
            CoreErrorCode::Storage,
            CoreErrorReason::ProductPhotoReadFailed,
            "failed to read product photo file",
        ))?;
    if bytes.is_empty() || (bytes.len() as u64) > MAX_PRODUCT_PHOTO_BYTES {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidProductPhotoSize,
            "invalid product photo size",
        )
        .with_param("max_mb", MAX_PRODUCT_PHOTO_BYTES / (1024 * 1024))
        .into());
    }
    let Some((ext, _mime)) = detect_allowed_image_format(&bytes) else {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidProductPhotoFormat,
            "invalid product photo format",
        )
        .into());
    };
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .map(|s| s.replace(['/', '\\', '"', '\r', '\n'], "_"))
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("product_photo_{}", now_ms()));
    Ok((format!("{stem}.{ext}"), bytes))
}

pub async fn list_products(s: &Session, query: &ProductListQuery) -> Result<ProductListPage> {
    require_login(s)?;
    let params = encode_list_products_params(query)?;
    let resp = s.api_post(reg::PRODUCT_LIST, Some(&params)).await?;
    parse_product_list_response(&resp)
}

pub async fn view_product(s: &Session, product_id: &str) -> Result<ProductCatalogItem> {
    require_login(s)?;
    let params = encode_view_product_params(product_id)?;
    let resp = s.api_post(reg::PRODUCT_VIEW, Some(&params)).await?;
    parse_product_view_response(&resp)
}

pub async fn create_product(s: &Session, draft: &ProductDraft) -> Result<ProductMutationResult> {
    require_login(s)?;
    let params = encode_create_product_params(draft, i64::try_from(now_ms()).unwrap_or(i64::MAX))?;
    let resp = s.api_post(reg::PRODUCT_CREATE, Some(&params)).await?;
    parse_product_mutation_response(&resp)
}

pub async fn update_product(
    s: &Session,
    input: &ProductUpdateInput,
) -> Result<ProductMutationResult> {
    require_login(s)?;
    let params = encode_update_product_params(input)?;
    let resp = s.api_post(reg::PRODUCT_UPDATE, Some(&params)).await?;
    parse_product_mutation_response(&resp)
}

pub async fn delete_product(s: &Session, catalog_id: &str, product_id: &str) -> Result<String> {
    require_login(s)?;
    let params = encode_delete_product_params(catalog_id, product_id)?;
    let resp = s.api_post(reg::PRODUCT_DELETE, Some(&params)).await?;
    check_envelope_error(&resp)?;
    Ok(product_id.trim().to_string())
}

pub async fn delete_products(
    s: &Session,
    catalog_id: &str,
    product_ids: &[String],
) -> Result<ProductDeleteResult> {
    require_login(s)?;
    let params = encode_delete_products_params(catalog_id, product_ids)?;
    let resp = s.api_post(reg::PRODUCT_MDELETE, Some(&params)).await?;
    parse_product_delete_response(&resp)
}

/// Upload validated image bytes via `12036 /api/product/upload/photo` (`INV-1`, `INV-2`).
pub async fn upload_product_photo(
    s: &Session,
    file_name: &str,
    file_bytes: &[u8],
) -> Result<UploadedProductPhoto> {
    let login = require_login(s)?;
    if detect_allowed_image_format(file_bytes).is_none() {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidProductPhotoFormat,
            "invalid product photo format",
        )
        .into());
    }
    let toid = if !login.send2me_id.trim().is_empty() {
        login.send2me_id.trim()
    } else {
        login.uin.trim()
    };
    let client_id = i64::try_from(now_ms()).unwrap_or(i64::MAX);
    let params =
        encode_upload_product_photo_params(&s.imei, toid, file_name, file_bytes.len(), client_id)?;
    let resp = s
        .api_post_multipart(
            reg::UPLOAD_PHOTO,
            Some(&params),
            "chunkContent",
            "undefined",
            "application/octet-stream",
            file_bytes,
        )
        .await?;
    parse_upload_product_photo_response(&resp)
}

/// Read, validate on `spawn_blocking` (`INV-3`), and upload a local product image (`12036`).
pub async fn upload_product_photo_from_path(
    s: &Session,
    path: PathBuf,
) -> Result<UploadedProductPhoto> {
    require_login(s)?;
    let (file_name, bytes) =
        tokio::task::spawn_blocking(move || load_validated_product_photo(&path))
            .await
            .map_err(|e| {
                anyhow::Error::new(TypedCoreError::with_reason(
                    CoreErrorCode::Internal,
                    CoreErrorReason::ProductPhotoReadFailed,
                    format!("product photo read task failed: {e}"),
                ))
            })??;
    upload_product_photo(s, &file_name, &bytes).await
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
    const TINY_PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00];

    fn spawn_capture_server(
        status_line: &str,
        response_body: String,
    ) -> (String, Arc<Mutex<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let addr = listener.local_addr().expect("local addr");
        let captured = Arc::new(Mutex::new(String::new()));
        let cap_clone = Arc::clone(&captured);
        let status = status_line.to_string();
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 16384];
                let n = stream.read(&mut buf).unwrap_or(0);
                *cap_clone.lock().expect("lock capture") =
                    String::from_utf8_lossy(&buf[..n]).to_string();
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    response_body.len(),
                    response_body
                );
                stream.write_all(resp.as_bytes()).expect("write response");
                stream.flush().expect("flush");
            }
        });
        (format!("http://{addr}"), captured)
    }

    fn make_session(catalog_hosts: Vec<String>, file_hosts: Vec<String>) -> Session {
        let mut s =
            Session::new(AppPaths::new(std::env::temp_dir()), false, false).expect("session");
        s.secret_key = Some(TEST_KEY.to_vec());
        s.zpw_sek = Some("mock-sek".into());
        let mut login = LoginInfo::default();
        login.uin = "10001".into();
        s.login = Some(login);
        s.domains.skip_builtin_candidates = true;
        s.domains.file.clear();
        if !catalog_hosts.is_empty() {
            s.domains
                .service_map_candidates
                .insert("catalog".into(), catalog_hosts);
        }
        if !file_hosts.is_empty() {
            s.domains
                .service_map_candidates
                .insert("file".into(), file_hosts);
        }
        s
    }

    fn extract_query_params(raw_http: &str) -> Value {
        let req_line = raw_http.lines().next().expect("req line");
        let path_q = req_line.split_whitespace().nth(1).expect("path");
        let url = reqwest::Url::parse(&format!("http://localhost{path_q}")).expect("url");
        let decoded_url = url
            .query_pairs()
            .find_map(|(k, v)| (k == "params").then(|| v.into_owned()))
            .expect("params");
        let plain = decode_aes(TEST_KEY, &decoded_url).expect("aes decode");
        serde_json::from_str(&plain).expect("json")
    }

    #[test]
    fn detect_allowed_image_format_sniffs_magic_bytes() {
        assert_eq!(
            detect_allowed_image_format(&[0xFF, 0xD8, 0xFF, 0xE0]),
            Some(("jpg", "image/jpeg"))
        );
        assert_eq!(
            detect_allowed_image_format(TINY_PNG),
            Some(("png", "image/png"))
        );
        assert_eq!(
            detect_allowed_image_format(b"RIFF1234WEBP...."),
            Some(("webp", "image/webp"))
        );
        assert_eq!(detect_allowed_image_format(b"#!/bin/sh\necho hi"), None);
    }

    #[test]
    fn create_product_validates_photo_limit_and_currency_default() {
        let valid_url = "https://f10-zpg-r.zdn.vn/jpg/item.jpg".to_string();
        let too_many = ProductDraft {
            catalog_id: "cat-1".into(),
            product_name: "Latte".into(),
            price: "45000".into(),
            description: "Hot".into(),
            currency_unit: None,
            product_photos: vec![valid_url.clone(); 6],
        };
        let err = encode_create_product_params(&too_many, 1000).expect_err("too many photos");
        let typed = err
            .downcast_ref::<TypedCoreError>()
            .expect("TypedCoreError");
        assert_eq!(typed.code, CoreErrorCode::InvalidInput);
        assert_eq!(
            typed.reason,
            Some(CoreErrorReason::ProductPhotoLimitExceeded)
        );
        assert_eq!(
            typed
                .params
                .as_ref()
                .and_then(|p| p.get("max"))
                .map(String::as_str),
            Some("5")
        );

        let ok = ProductDraft {
            product_photos: vec![valid_url],
            ..too_many
        };
        let encoded = encode_create_product_params(&ok, 1000).expect("valid");
        assert_eq!(encoded["currency_unit"], DEFAULT_CURRENCY_UNIT);
        assert_eq!(encoded["price"], "45000");
    }

    #[test]
    fn load_validated_product_photo_rejects_non_image_and_symlink() {
        let dir = tempfile::tempdir().expect("tempdir");
        let missing = dir.path().join("does-not-exist.png");
        let missing_err = load_validated_product_photo(&missing).expect_err("missing file");
        let missing_typed = missing_err
            .downcast_ref::<TypedCoreError>()
            .expect("context TypedCoreError");
        assert_eq!(missing_typed.code, CoreErrorCode::Storage);
        assert_eq!(
            missing_typed.reason,
            Some(CoreErrorReason::ProductPhotoMetadataReadFailed)
        );

        let bad = dir.path().join("fake.jpg");
        std::fs::write(&bad, b"not a real jpeg").expect("write");
        let bad_err = load_validated_product_photo(&bad).expect_err("bad format");
        let bad_typed = bad_err
            .downcast_ref::<TypedCoreError>()
            .expect("TypedCoreError");
        assert_eq!(bad_typed.code, CoreErrorCode::InvalidInput);
        assert_eq!(
            bad_typed.reason,
            Some(CoreErrorReason::InvalidProductPhotoFormat)
        );

        let good = dir.path().join("real.png");
        std::fs::write(&good, TINY_PNG).expect("write");
        let (name, bytes) = load_validated_product_photo(&good).expect("valid png");
        assert_eq!(name, "real.png");
        assert_eq!(bytes, TINY_PNG);

        let empty = dir.path().join("empty.png");
        std::fs::write(&empty, b"").expect("write empty");
        let empty_err = load_validated_product_photo(&empty).expect_err("empty file");
        let empty_typed = empty_err
            .downcast_ref::<TypedCoreError>()
            .expect("TypedCoreError");
        assert_eq!(empty_typed.code, CoreErrorCode::InvalidInput);
        assert_eq!(
            empty_typed.reason,
            Some(CoreErrorReason::InvalidProductPhotoSize)
        );
        assert_eq!(
            empty_typed
                .params
                .as_ref()
                .and_then(|p| p.get("max_mb"))
                .map(String::as_str),
            Some("10")
        );

        #[cfg(unix)]
        {
            let link = dir.path().join("link.png");
            std::os::unix::fs::symlink(&good, &link).expect("symlink");
            let link_err = load_validated_product_photo(&link).expect_err("symlink");
            let link_typed = link_err
                .downcast_ref::<TypedCoreError>()
                .expect("TypedCoreError");
            assert_eq!(link_typed.code, CoreErrorCode::InvalidInput);
            assert_eq!(
                link_typed.reason,
                Some(CoreErrorReason::InvalidProductPhotoPath)
            );
        }
    }

    #[test]
    fn product_upload_and_view_errors_carry_typed_reasons() {
        let toid_err = encode_upload_product_photo_params("imei", "  ", "a.png", 10, 1)
            .expect_err("empty toid");
        let toid_typed = toid_err
            .downcast_ref::<TypedCoreError>()
            .expect("TypedCoreError");
        assert_eq!(toid_typed.code, CoreErrorCode::InvalidInput);
        assert_eq!(
            toid_typed.reason,
            Some(CoreErrorReason::InvalidProductPhotoAccountId)
        );

        let proto_err = parse_product_view_response(&json!({"error_code": 0, "data": {}}))
            .expect_err("empty view");
        let proto_typed = proto_err
            .downcast_ref::<TypedCoreError>()
            .expect("TypedCoreError");
        assert_eq!(proto_typed.code, CoreErrorCode::Protocol);
        assert_eq!(
            proto_typed.reason,
            Some(CoreErrorReason::ProductResponseMissingData)
        );
    }

    #[tokio::test]
    async fn upload_product_photo_fails_over_withholds_sek_on_non_zalo_host_and_falls_back_toid() {
        let (bad_host, _) = spawn_capture_server("404 Not Found", "missing".into());
        let ok_body = json!({
            "error_code": 0,
            "data": {
                "photoId": "p-77",
                "normalUrl": "https://f10-zpg-r.zdn.vn/jpg/p-77.jpg",
                "hdUrl": "https://f10-zpg-r.zdn.vn/jpg/p-77-hd.jpg",
                "thumbUrl": "https://f10-zpg-r.zdn.vn/jpg/p-77-t.jpg",
                "finished": 1,
                "clientFileId": 123,
                "chunkId": 1
            }
        })
        .to_string();
        let (good_host, cap) = spawn_capture_server("200 OK", ok_body);

        let s = make_session(vec![], vec![bad_host, good_host]);
        let uploaded = upload_product_photo(&s, "mug.png", TINY_PNG)
            .await
            .expect("upload with failover");
        assert_eq!(uploaded.photo_id, "p-77");
        assert_eq!(uploaded.normal_url, "https://f10-zpg-r.zdn.vn/jpg/p-77.jpg");

        let raw = cap.lock().expect("lock").clone();
        assert!(raw.starts_with("POST /api/product/upload/photo?"));
        // (INV-2) Non-Zalo loopback host must not receive zpw_sek header
        assert!(!raw.to_ascii_lowercase().contains("zpw_sek:"));
        assert!(raw.contains("name=\"chunkContent\""));
        let params = extract_query_params(&raw);
        assert_eq!(params["toid"], "10001");
        assert_eq!(params["totalChunk"], 1);
        assert_eq!(params["chunkId"], 1);
        assert_eq!(params["featureId"], 1);
        assert_eq!(params["totalSize"], TINY_PNG.len());
    }

    #[tokio::test]
    async fn multipart_http_error_redacts_encrypted_params_in_error_message() {
        let (err_host, _) = spawn_capture_server("500 Internal Server Error", "boom".into());
        let s = make_session(vec![], vec![err_host]);
        let err = upload_product_photo(&s, "mug.png", TINY_PNG)
            .await
            .expect_err("must fail");
        let msg = err.to_string();
        assert!(msg.contains("HTTP 500"));
        assert!(
            msg.contains("params=<redacted>"),
            "expected redacted params in: {msg}"
        );
    }

    #[tokio::test]
    async fn delete_products_mdelete_parses_deleted_ids() {
        let body = json!({
            "error_code": 0,
            "data": {
                "item": [101, 102],
                "version_ls_catalog": 5,
                "version_catalog": 6
            }
        })
        .to_string();
        let (host, _) = spawn_capture_server("200 OK", body);
        let s = make_session(vec![host], vec![]);
        let res = delete_products(&s, "cat-1", &["101".into(), "102".into()])
            .await
            .expect("mdelete");
        assert_eq!(res.deleted_ids, vec!["101", "102"]);
        assert_eq!(res.version_catalog, 6);
    }
}
