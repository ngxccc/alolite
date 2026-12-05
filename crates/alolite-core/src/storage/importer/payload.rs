use crate::protocol::wire::{opt_text, val_u64, WireData};

pub fn decode_zalo_cipher_payload(raw: &str, key: &str) -> String {
    decode_zalo_cipher_payload_with_meta(raw, key, 1).0
}

pub(super) fn decode_zalo_cipher_payload_with_meta(
    raw: &str,
    key: &str,
    mtype: i64,
) -> (String, serde_json::Map<String, serde_json::Value>) {
    if raw.is_empty() || key.is_empty() {
        return (raw.to_string(), serde_json::Map::new());
    }
    let s = if let Ok(val) = serde_json::from_str::<serde_json::Value>(raw) {
        if let Some(st) = val.as_str() {
            st.to_string()
        } else {
            raw.to_string()
        }
    } else {
        raw.to_string()
    };
    let key_chars: Vec<char> = key.chars().collect();
    let k_len = key_chars.len();
    let xored: String = s
        .chars()
        .enumerate()
        .map(|(i, c)| {
            let k = key_chars[i % k_len] as u32;
            let code = c as u32 ^ k;
            char::from_u32(code).unwrap_or(c)
        })
        .collect();
    extract_zalo_message_text_and_meta(&xored, mtype)
}

pub use crate::protocol::messaging::attachments::jxl_to_jpg_url;

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ImportedContentWireData {
    #[serde(rename = "title")]
    pub title: Option<serde_json::Value>,
    #[serde(rename = "description")]
    pub description: Option<serde_json::Value>,
    #[serde(rename = "desc")]
    pub desc: Option<serde_json::Value>,
    #[serde(rename = "href")]
    pub href: Option<serde_json::Value>,
    #[serde(rename = "thumb")]
    pub thumb: Option<serde_json::Value>,
    #[serde(rename = "action")]
    pub action: Option<serde_json::Value>,
    #[serde(rename = "catId")]
    pub cat_id: Option<serde_json::Value>,
    #[serde(rename = "id")]
    pub id: Option<serde_json::Value>,
    #[serde(rename = "type")]
    pub sticker_type: Option<serde_json::Value>,
    #[serde(rename = "oriUrl")]
    pub ori_url: Option<serde_json::Value>,
    #[serde(rename = "normalUrl")]
    pub normal_url: Option<serde_json::Value>,
    #[serde(rename = "thumbUrl")]
    pub thumb_url: Option<serde_json::Value>,
    #[serde(rename = "params")]
    pub params: Option<serde_json::Value>,
    #[serde(rename = "childnumber")]
    pub child_number: Option<serde_json::Value>,
}

impl ImportedContentWireData {
    pub fn title(&self) -> &str {
        opt_text(self.title.as_ref())
    }

    pub fn description(&self) -> &str {
        opt_text(self.description.as_ref())
    }

    pub fn href(&self) -> &str {
        opt_text(self.href.as_ref())
    }

    pub fn thumb(&self) -> &str {
        opt_text(self.thumb.as_ref())
    }

    pub fn action(&self) -> &str {
        opt_text(self.action.as_ref())
    }

    pub fn description_or_desc(&self) -> &str {
        match self.description() {
            "" => opt_text(self.desc.as_ref()),
            d => d,
        }
    }

    /// Rejects Zalo's `sendBubbleMessage` placeholder.
    pub fn bubble_title(&self) -> &str {
        let t = self.title();
        if t.is_empty() || t == "sendBubbleMessage" {
            ""
        } else {
            t
        }
    }

    /// Rejects the `Cuộc gọi` placeholder.
    pub fn bubble_desc(&self) -> &str {
        let d = self.description_or_desc();
        if d.is_empty() || d == "Cuộc gọi" {
            ""
        } else {
            d
        }
    }

    pub fn sticker_id(&self) -> Option<u64> {
        val_u64(self.id.as_ref())
    }

    pub fn sticker_cate_id(&self) -> u64 {
        val_u64(self.cat_id.as_ref()).unwrap_or(0)
    }

    /// Defaults to `7` (static PNG).
    pub fn sticker_type(&self) -> u64 {
        val_u64(self.sticker_type.as_ref()).unwrap_or(7)
    }

    pub fn has_cat_id(&self) -> bool {
        self.cat_id.is_some()
    }

    pub fn photo_url(&self) -> &str {
        match opt_text(self.ori_url.as_ref()) {
            "" => opt_text(self.normal_url.as_ref()),
            u => u,
        }
    }

    pub fn photo_thumb_url(&self) -> &str {
        match opt_text(self.thumb_url.as_ref()) {
            "" => opt_text(self.ori_url.as_ref()),
            u => u,
        }
    }

    pub fn has_photo_keys(&self) -> bool {
        self.ori_url.is_some() || self.thumb_url.is_some()
    }

    pub fn is_system_notice(&self) -> bool {
        self.params.is_some() && self.child_number.is_some()
    }
}

pub(super) fn extract_zalo_message_text_and_meta(
    xored: &str,
    mtype: i64,
) -> (String, serde_json::Map<String, serde_json::Value>) {
    let mut meta = serde_json::Map::new();
    if let Ok(val) = serde_json::from_str::<serde_json::Value>(xored) {
        if let Some(inner) = val.as_str() {
            return (inner.to_string(), meta);
        }
        if let Some(arr) = val.as_array() {
            for item in arr {
                let item_wire = ImportedContentWireData::from_value(item);
                let title = item_wire.title();
                let desc = item_wire.description();
                let href = item_wire.href();
                let thumb = item_wire.thumb();
                if !title.is_empty() || !desc.is_empty() {
                    if !href.is_empty() {
                        meta.insert("link_url".into(), serde_json::json!(href));
                    }
                    if !title.is_empty() {
                        meta.insert("link_title".into(), serde_json::json!(title));
                    }
                    if !desc.is_empty() {
                        meta.insert("link_desc".into(), serde_json::json!(desc));
                    }
                    if !thumb.is_empty() {
                        meta.insert("link_thumb".into(), serde_json::json!(thumb));
                    }
                    let txt = if !title.is_empty() { title } else { desc };
                    return (txt.to_string(), meta);
                }
            }
        }
        let wire = ImportedContentWireData::from_value(&val);
        if mtype == 4 || wire.has_cat_id() {
            if let Some(sid) = wire.sticker_id() {
                meta.insert("stickerId".into(), serde_json::json!(sid));
                meta.insert("cateId".into(), serde_json::json!(wire.sticker_cate_id()));
                meta.insert("type".into(), serde_json::json!(wire.sticker_type()));
                return ("[Nhãn dán]".to_string(), meta);
            }
        }
        if mtype == 2 || wire.has_photo_keys() {
            let ori = jxl_to_jpg_url(wire.photo_url());
            let thumb = jxl_to_jpg_url(wire.photo_thumb_url());
            let title = match wire.title() {
                "" => "[Hình ảnh]",
                t => t,
            };
            if !ori.is_empty() {
                meta.insert("link_url".into(), serde_json::json!(ori));
            }
            if !thumb.is_empty() {
                meta.insert("link_thumb".into(), serde_json::json!(thumb));
            }
            meta.insert("link_title".into(), serde_json::json!(title));
            meta.insert("link_src".into(), serde_json::json!("Hình ảnh Zalo"));
            return (title.to_string(), meta);
        }
        match wire.action() {
            "recommened.calltime" => return ("📞 Cuộc gọi thoại/video".to_string(), meta),
            "recommened.misscall" => return ("📞 Cuộc gọi nhỡ".to_string(), meta),
            _ => {}
        }
        let href = wire.href();
        let title = wire.bubble_title();
        let desc = wire.bubble_desc();
        let thumb = wire.thumb();
        if !href.is_empty() {
            meta.insert("link_url".into(), serde_json::json!(href));
        }
        if !title.is_empty() {
            meta.insert("link_title".into(), serde_json::json!(title));
        }
        if !desc.is_empty() {
            meta.insert("link_desc".into(), serde_json::json!(desc));
        }
        if !thumb.is_empty() {
            meta.insert("link_thumb".into(), serde_json::json!(thumb));
        }
        if !title.is_empty() {
            return (title.to_string(), meta);
        }
        if !desc.is_empty() {
            return (desc.to_string(), meta);
        }
        if !href.is_empty() {
            return (href.to_string(), meta);
        }
        if wire.is_system_notice() {
            return ("📢 Thông báo hệ thống Zalo".to_string(), meta);
        }
    }
    (xored.to_string(), meta)
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "unit test assertions"
)]
mod tests {
    use super::*;
    use crate::storage::importer::crypto::FALLBACK_ZALO_PC_CIPHER_KEY;

    fn xor_encode(plain: &str, key: &str) -> String {
        let key_chars: Vec<char> = key.chars().collect();
        plain
            .chars()
            .enumerate()
            .map(|(i, c)| {
                let k = key_chars[i % key_chars.len()] as u32;
                char::from_u32(c as u32 ^ k).unwrap_or(c)
            })
            .collect()
    }

    #[test]
    fn jxl_to_jpg_url_and_decode_zalo_cipher_payload_work() {
        let jxl = "https://example.com/jxl/sample.jxl?jxlstatus=1&token=abc";
        let jpg = jxl_to_jpg_url(jxl);
        assert_eq!(jpg, "https://example.com/jpg/sample.jpg?token=abc");

        let plain = "Hello world";
        let enc = xor_encode(plain, FALLBACK_ZALO_PC_CIPHER_KEY);
        let json_enc = serde_json::Value::String(enc).to_string();
        let dec = decode_zalo_cipher_payload(&json_enc, FALLBACK_ZALO_PC_CIPHER_KEY);
        assert_eq!(dec, plain);
    }

    #[test]
    fn decode_zalo_cipher_payload_with_meta_extracts_sticker_and_photo() {
        let sticker_json = r#"{"id":1234,"catId":56,"type":7}"#;
        let enc_sticker =
            serde_json::Value::String(xor_encode(sticker_json, FALLBACK_ZALO_PC_CIPHER_KEY))
                .to_string();
        let (txt, meta) =
            decode_zalo_cipher_payload_with_meta(&enc_sticker, FALLBACK_ZALO_PC_CIPHER_KEY, 4);
        assert_eq!(txt, "[Nhãn dán]");
        assert_eq!(meta.get("stickerId"), Some(&serde_json::json!(1234)));
        assert_eq!(meta.get("cateId"), Some(&serde_json::json!(56)));

        let photo_json = r#"{"oriUrl":"https://example.com/jxl/a.jxl?jxlstatus=1","title":"Ảnh"}"#;
        let enc_photo =
            serde_json::Value::String(xor_encode(photo_json, FALLBACK_ZALO_PC_CIPHER_KEY))
                .to_string();
        let (ptxt, pmeta) =
            decode_zalo_cipher_payload_with_meta(&enc_photo, FALLBACK_ZALO_PC_CIPHER_KEY, 2);
        assert_eq!(ptxt, "Ảnh");
        assert_eq!(
            pmeta.get("link_url"),
            Some(&serde_json::json!("https://example.com/jpg/a.jpg"))
        );
    }
}
