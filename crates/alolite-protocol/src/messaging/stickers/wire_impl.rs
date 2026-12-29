use std::collections::HashSet;

use serde_json::Value;

use crate::wire::{opt_url_str, val_u64};

use super::types::{
    PersonalizedStickerListWireData, StickerCatalogWireData, StickerItem, StickerItemWireData,
    StickerKeywordsWireData, StickerPackInfo, StickerPackWireData, StickerSuggestWireData,
};
use super::{DEFAULT_SUGGEST_MAX_WORDS, STICKER_CATE_HIDDEN_OFF, STICKER_CATE_HIDDEN_STORE};

pub(super) fn data_array(dec: &Value) -> Vec<Value> {
    dec.get("data")
        .and_then(Value::as_array)
        .or_else(|| dec.as_array())
        .cloned()
        .unwrap_or_default()
}

pub(super) fn unix_now_secs() -> u64 {
    u64::try_from(alolite_common::clock::unix_now()).unwrap_or(0)
}

impl StickerCatalogWireData {
    pub fn excluded_ids(&self) -> HashSet<u64> {
        self.ex_cate_ids
            .as_ref()
            .and_then(Value::as_array)
            .map(|arr| arr.iter().filter_map(Value::as_u64).collect())
            .unwrap_or_default()
    }

    pub fn data_url(&self) -> Option<String> {
        self.data_url
            .as_ref()
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(alolite_common::upgrade_http_to_https)
    }
}

impl StickerPackWireData {
    pub fn id(&self) -> Option<u64> {
        self.id.as_ref().and_then(|v| {
            v.as_u64()
                .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
        })
    }

    pub fn name(&self) -> String {
        self.name
            .as_ref()
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string()
    }

    pub fn total_image(&self) -> u32 {
        self.total_image
            .as_ref()
            .and_then(Value::as_u64)
            .unwrap_or(16) as u32
    }

    pub fn icon_url(&self) -> String {
        let raw = self
            .icon_url
            .as_ref()
            .or(self.thumb_img.as_ref())
            .and_then(Value::as_str)
            .unwrap_or("");
        alolite_common::upgrade_http_to_https(raw)
    }

    pub fn is_store_hidden(&self) -> bool {
        matches!(
            self.is_hidden.as_ref().and_then(Value::as_u64),
            Some(STICKER_CATE_HIDDEN_OFF | STICKER_CATE_HIDDEN_STORE)
        )
    }

    pub(super) fn into_pack_info(self) -> Option<StickerPackInfo> {
        let id = self.id()?;
        let name = self.name();
        if name.is_empty() {
            return None;
        }
        Some(StickerPackInfo {
            id,
            name,
            total_image: self.total_image(),
            icon_url: self.icon_url(),
        })
    }
}

impl PersonalizedStickerListWireData {
    pub fn cate_ids(&self) -> Vec<u64> {
        let ids: Vec<u64> = self
            .sticker_cates
            .as_deref()
            .unwrap_or_default()
            .iter()
            .filter_map(|v| {
                v.as_u64()
                    .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
            })
            .collect();
        if ids.is_empty() {
            vec![0]
        } else {
            ids
        }
    }

    pub fn version(&self) -> u64 {
        self.version.as_ref().and_then(Value::as_u64).unwrap_or(0)
    }

    pub fn removed_sticker_ids(&self) -> HashSet<u64> {
        self.remove_sticker
            .as_deref()
            .unwrap_or_default()
            .iter()
            .filter_map(|v| {
                v.get("sticker_id")
                    .or_else(|| v.get("id"))
                    .and_then(Value::as_u64)
            })
            .collect()
    }

    pub fn expired_time_secs(&self) -> u64 {
        self.expired_time
            .as_ref()
            .and_then(Value::as_u64)
            .unwrap_or(0)
    }
}

pub(super) fn normalize_https_url(v: Option<&Value>) -> Option<String> {
    let raw = opt_url_str(v)?;
    if raw
        .bytes()
        .any(|b| b <= 0x1f || b == b'"' || b == b'\'' || b == b'\\' || b == b')')
    {
        return None;
    }
    if let Some(rest) = raw
        .strip_prefix("http://")
        .or_else(|| raw.strip_prefix("HTTP://"))
    {
        return Some(format!("https://{rest}"));
    }
    if raw.starts_with("https://") || raw.starts_with("HTTPS://") {
        return Some(raw.to_string());
    }
    None
}

impl StickerItemWireData {
    pub fn id(&self) -> Option<u64> {
        val_u64(self.id.as_ref().or(self.sticker_id_camel.as_ref()))
    }

    pub fn sticker_id(&self) -> Option<u64> {
        val_u64(
            self.sticker_id_snake
                .as_ref()
                .or(self.id.as_ref())
                .or(self.sticker_id_camel.as_ref()),
        )
    }

    pub fn cate_id(&self, default: u64) -> u64 {
        val_u64(self.cate_id_camel.as_ref().or(self.cate_id_snake.as_ref())).unwrap_or(default)
    }

    pub fn cate_id_snake(&self) -> u64 {
        val_u64(self.cate_id_snake.as_ref().or(self.cate_id_camel.as_ref())).unwrap_or(0)
    }

    pub fn sticker_type(&self) -> u32 {
        val_u64(self.sticker_type.as_ref()).unwrap_or(7) as u32
    }

    pub fn sprite_url(&self) -> Option<String> {
        normalize_https_url(self.sticker_sprite_url.as_ref())
    }

    pub fn thumb_url(&self) -> Option<String> {
        normalize_https_url(self.sticker_webp_url.as_ref())
            .or_else(|| normalize_https_url(self.sticker_url.as_ref()))
    }

    pub fn total_frames(&self) -> u32 {
        val_u64(self.total_frames.as_ref())
            .unwrap_or(0)
            .min(u32::MAX as u64) as u32
    }

    pub fn duration_ms(&self) -> u32 {
        val_u64(self.duration.as_ref())
            .unwrap_or(0)
            .min(u32::MAX as u64) as u32
    }

    pub fn fkey(&self) -> u32 {
        let total = self.total_frames();
        let raw = val_u64(self.fkey.as_ref())
            .unwrap_or(0)
            .min(u32::MAX as u64) as u32;
        if total > 0 {
            raw.min(total.saturating_sub(1))
        } else {
            0
        }
    }

    pub fn ext(&self) -> u32 {
        val_u64(self.ext.as_ref()).unwrap_or(0).min(u32::MAX as u64) as u32
    }

    pub fn to_sticker_item(&self, sticker_id: u64, cate_id: u64, label: String) -> StickerItem {
        StickerItem {
            sticker_id,
            cate_id,
            sticker_type: self.sticker_type(),
            label,
            sprite_url: self.sprite_url(),
            thumb_url: self.thumb_url(),
            total_frames: self.total_frames(),
            duration_ms: self.duration_ms(),
            fkey: self.fkey(),
            ext: self.ext(),
        }
    }
}

impl StickerKeywordsWireData {
    pub fn keyword_strings(&self) -> Vec<&str> {
        self.keywords
            .as_deref()
            .unwrap_or_default()
            .iter()
            .filter_map(Value::as_str)
            .collect()
    }

    pub fn max_words(&self) -> u32 {
        self.word_search
            .as_ref()
            .and_then(|v| {
                v.as_u64()
                    .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
            })
            .filter(|&n| n > 0)
            .map(|n| n.min(u32::MAX as u64) as u32)
            .unwrap_or(DEFAULT_SUGGEST_MAX_WORDS)
    }
}

impl StickerSuggestWireData {
    pub fn entries(&self) -> &[Value] {
        self.sugg_sticker.as_deref().unwrap_or_default()
    }
}
