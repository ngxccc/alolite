pub mod auto_reply;
pub mod catalog;
pub mod product;
pub mod profile;

use anyhow::{bail, Result};

use crate::protocol::messaging::attachments::is_zalo_photo_cdn_url;

pub use auto_reply::{
    create_server_auto_reply, delete_server_auto_reply, list_server_auto_replies,
    update_server_auto_reply, ServerAutoReplyDraft, ServerAutoReplyRule, ServerAutoReplyScope,
    ServerAutoReplySnapshot,
};
pub use catalog::{
    create_catalog, delete_catalog, list_catalogs, register_catalog, update_catalog, CatalogItem,
    CatalogListPage, CatalogListQuery, CatalogMutationResult,
};
pub use product::{
    create_product, delete_product, delete_products, list_products, update_product,
    upload_product_photo, upload_product_photo_from_path, view_product, ProductCatalogItem,
    ProductDeleteResult, ProductDraft, ProductListPage, ProductListQuery, ProductMutationResult,
    ProductUpdateInput, UploadedProductPhoto, DEFAULT_CURRENCY_UNIT, MAX_PRODUCT_PHOTOS,
    MAX_PRODUCT_PHOTO_BYTES,
};
pub use profile::{
    get_biz_account, get_enterprise_profiles, BizAccountInfo, BizAccountProfile,
    BizStartPageSettings, BusinessCategory, EnterpriseProfileRecord,
};

pub(super) fn sanitize_catalog_relative_path(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('/')
        || trimmed.starts_with('\\')
        || trimmed.contains("..")
        || trimmed.contains("://")
        || trimmed.contains('@')
        || trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return None;
    }
    Some(trimmed.to_string())
}

fn is_allowed_zalo_photo_host(host: &str) -> bool {
    let h = host.to_ascii_lowercase();
    h == "zdn.vn"
        || h.ends_with(".zdn.vn")
        || h.ends_with(".zaloapp.com")
        || h.ends_with(".zalo.me")
}

pub(super) fn validate_zalo_photo_url(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!("URL ảnh sản phẩm không hợp lệ");
    }
    let parsed = reqwest::Url::parse(trimmed)
        .map_err(|_parse_err| anyhow::anyhow!("URL ảnh sản phẩm không hợp lệ"))?;
    let host_ok = parsed.host_str().is_some_and(is_allowed_zalo_photo_host);
    if parsed.scheme() != "https" || !host_ok || !is_zalo_photo_cdn_url(trimmed) {
        bail!("URL ảnh sản phẩm không hợp lệ (chỉ chấp nhận HTTPS trên CDN ảnh Zalo)");
    }
    Ok(trimmed.to_string())
}

pub(super) fn sanitize_optional_photo_url(raw: Option<&str>) -> Option<String> {
    let trimmed = raw?.trim();
    if trimmed.is_empty() {
        return None;
    }
    validate_zalo_photo_url(trimmed).ok()
}
