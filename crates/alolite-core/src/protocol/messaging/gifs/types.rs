use crate::protocol::wire::SendMessageReceipt;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct GifItem {
    pub id: String,
    pub url: String,
    pub thumb_url: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typegen", derive(specta::Type))]
pub struct GifCategory {
    pub id: u64,
    pub name: String,
    pub thumb_url: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GiphyVariantWireData {
    #[serde(rename = "url")]
    pub url: Option<Value>,
    #[serde(rename = "width")]
    pub width: Option<Value>,
    #[serde(rename = "height")]
    pub height: Option<Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GiphyItemWireData {
    #[serde(rename = "id")]
    pub id: Option<Value>,
    #[serde(rename = "original")]
    pub original: Option<GiphyVariantWireData>,
    #[serde(rename = "normal")]
    pub normal: Option<GiphyVariantWireData>,
    #[serde(rename = "hd")]
    pub hd: Option<GiphyVariantWireData>,
    #[serde(rename = "preview")]
    pub preview: Option<GiphyVariantWireData>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GiphyListWireData {
    #[serde(rename = "data_list", alias = "dataList")]
    pub data_list: Vec<GiphyItemWireData>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GiphyCategoryWireData {
    #[serde(rename = "id", alias = "cate_id")]
    pub id: Option<Value>,
    #[serde(rename = "name", alias = "title")]
    pub name: Option<Value>,
    #[serde(rename = "thumb", alias = "icon")]
    pub thumb: Option<Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GiphyCategoryListWireData {
    #[serde(rename = "data_list", alias = "dataList")]
    pub data_list: Vec<GiphyCategoryWireData>,
}

pub struct UploadedGifReceipt {
    pub receipt: SendMessageReceipt,
    pub thumb_url: String,
    pub width: u32,
    pub height: u32,
}
