use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct StickerPackInfo {
    pub id: u64,
    pub name: String,
    pub total_image: u32,
    pub icon_url: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct StickerItem {
    pub sticker_id: u64,
    pub cate_id: u64,
    pub sticker_type: u32,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sprite_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumb_url: Option<String>,
    #[serde(default)]
    pub total_frames: u32,
    #[serde(default)]
    pub duration_ms: u32,
    #[serde(default)]
    pub fkey: u32,
    #[serde(default)]
    pub ext: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StickerSuggestKeywordSet {
    pub keywords: Vec<String>,
    pub max_words: u32,
}

/// Sticker catalog bootstrap payload (`category/list/v2`); upgrades `dataUrl` to HTTPS.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct StickerCatalogWireData {
    #[serde(rename = "exCateIds")]
    pub ex_cate_ids: Option<Value>,
    #[serde(rename = "dataUrl")]
    pub data_url: Option<Value>,
    #[serde(rename = "data")]
    pub inline_data: Option<Vec<Value>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct StickerPackWireData {
    #[serde(rename = "id")]
    pub id: Option<Value>,
    #[serde(rename = "name")]
    pub name: Option<Value>,
    #[serde(rename = "totalImage")]
    pub total_image: Option<Value>,
    #[serde(rename = "iconUrl")]
    pub icon_url: Option<Value>,
    #[serde(rename = "thumbImg")]
    pub thumb_img: Option<Value>,
    #[serde(rename = "is_hidden", alias = "isHidden")]
    pub is_hidden: Option<Value>,
}

/// Owned sticker packs payload (`personalized/list`), preserving display order.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PersonalizedStickerListWireData {
    #[serde(rename = "sticker_cates", alias = "stickerCates")]
    pub sticker_cates: Option<Vec<Value>>,
    #[serde(rename = "version")]
    pub version: Option<Value>,
    #[serde(rename = "removeSticker")]
    pub remove_sticker: Option<Vec<Value>>,
    #[serde(rename = "expired_time")]
    pub expired_time: Option<Value>,
}

/// Sticker entry accepting both camelCase (catalog/detail) and snake_case (suggest/search) keys.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct StickerItemWireData {
    #[serde(rename = "id")]
    pub id: Option<Value>,
    #[serde(rename = "stickerId")]
    pub sticker_id_camel: Option<Value>,
    #[serde(rename = "sticker_id")]
    pub sticker_id_snake: Option<Value>,
    #[serde(rename = "cateId")]
    pub cate_id_camel: Option<Value>,
    #[serde(rename = "cate_id")]
    pub cate_id_snake: Option<Value>,
    #[serde(rename = "type")]
    pub sticker_type: Option<Value>,
    #[serde(rename = "stickerSpriteUrl", alias = "sticker_sprite_url")]
    pub sticker_sprite_url: Option<Value>,
    #[serde(rename = "stickerWebpUrl", alias = "sticker_webp_url")]
    pub sticker_webp_url: Option<Value>,
    #[serde(rename = "stickerUrl", alias = "sticker_url")]
    pub sticker_url: Option<Value>,
    #[serde(rename = "totalFrames", alias = "total_frames")]
    pub total_frames: Option<Value>,
    #[serde(rename = "duration")]
    pub duration: Option<Value>,
    #[serde(rename = "fkey")]
    pub fkey: Option<Value>,
    #[serde(rename = "ext")]
    pub ext: Option<Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct StickerKeywordsWireData {
    #[serde(rename = "keywords")]
    pub keywords: Option<Vec<Value>>,
    #[serde(rename = "word_search")]
    pub word_search: Option<Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct StickerSuggestWireData {
    #[serde(rename = "sugg_sticker")]
    pub sugg_sticker: Option<Vec<Value>>,
}
