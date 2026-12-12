use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct ProductListQuery {
    pub catalog_id: String,
    pub limit: i32,
    pub page: i32,
    pub version_catalog: i64,
    pub last_product_id: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct ProductListPage {
    pub items: Vec<ProductCatalogItem>,
    pub version: i64,
    pub has_more: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct ProductDraft {
    pub catalog_id: String,
    pub product_name: String,
    pub price: String,
    pub description: String,
    pub currency_unit: Option<String>,
    pub product_photos: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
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

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct ProductMutationResult {
    pub item: ProductCatalogItem,
    pub version_ls_catalog: i64,
    pub version_catalog: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct ProductDeleteResult {
    pub deleted_ids: Vec<String>,
    pub version_ls_catalog: i64,
    pub version_catalog: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct UploadedProductPhoto {
    pub photo_id: String,
    pub normal_url: String,
    pub hd_url: String,
    pub thumb_url: String,
    pub finished: bool,
    pub client_file_id: i64,
    pub chunk_id: i32,
}
