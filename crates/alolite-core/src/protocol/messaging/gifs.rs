use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::protocol::registry::{self, CommandSpec};
use crate::protocol::session::{Session, SessionError};
use crate::protocol::wire::{
    error_text, next_client_message_id, obj, require_login, strip_group_prefix, unwrap_data,
    ErrorEnvelopeWireData, SendMessageReceipt, WireData,
};

pub const DEFAULT_GIF_LIMIT: u32 = 24;
const GIF_SEND_TYPE_ONLINE: u8 = 0;
const GIF_DEFAULT_SOURCE: i32 = -1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct GifItem {
    pub id: String,
    pub url: String,
    pub thumb_url: String,
    pub width: u32,
    pub height: u32,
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

impl GiphyVariantWireData {
    fn url_https(&self) -> Option<String> {
        self.url
            .as_ref()
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.replace("http://", "https://"))
    }

    fn dim(val: &Option<Value>) -> Option<u32> {
        val.as_ref().and_then(|v| {
            v.as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u32>().ok()))
        })
    }

    fn width(&self) -> Option<u32> {
        Self::dim(&self.width)
    }

    fn height(&self) -> Option<u32> {
        Self::dim(&self.height)
    }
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

impl GiphyItemWireData {
    fn id_str(&self) -> Option<String> {
        self.id.as_ref().and_then(|v| {
            v.as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
                .or_else(|| v.as_u64().map(|n| n.to_string()))
        })
    }

    pub fn into_gif_item(self) -> Option<GifItem> {
        let orig_url = self
            .original
            .as_ref()
            .and_then(GiphyVariantWireData::url_https);
        let normal_url = self
            .normal
            .as_ref()
            .and_then(GiphyVariantWireData::url_https);
        let hd_url = self.hd.as_ref().and_then(GiphyVariantWireData::url_https);
        let preview_url = self
            .preview
            .as_ref()
            .and_then(GiphyVariantWireData::url_https);

        let url = orig_url
            .clone()
            .or_else(|| normal_url.clone())
            .or_else(|| hd_url.clone())?;
        let thumb_url = normal_url
            .or(preview_url)
            .or(orig_url)
            .or(hd_url)
            .unwrap_or_else(|| url.clone());
        let width = self
            .original
            .as_ref()
            .and_then(GiphyVariantWireData::width)
            .or_else(|| self.normal.as_ref().and_then(GiphyVariantWireData::width))
            .unwrap_or(0);
        let height = self
            .original
            .as_ref()
            .and_then(GiphyVariantWireData::height)
            .or_else(|| self.normal.as_ref().and_then(GiphyVariantWireData::height))
            .unwrap_or(0);
        let id = self.id_str().unwrap_or_else(|| url.clone());

        Some(GifItem {
            id,
            url,
            thumb_url,
            width,
            height,
        })
    }
}

/// Giphy catalog / search response payload (`data.data_list`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GiphyListWireData {
    #[serde(rename = "data_list", alias = "dataList")]
    pub data_list: Vec<GiphyItemWireData>,
}

impl GiphyListWireData {
    pub fn into_items(self) -> Vec<GifItem> {
        self.data_list
            .into_iter()
            .filter_map(GiphyItemWireData::into_gif_item)
            .collect()
    }
}

pub(crate) fn parse_giphy_list_response(resp: &Value) -> Result<Vec<GifItem>> {
    let env = ErrorEnvelopeWireData::parse(resp);
    if let Some(code) = env.code_opt() {
        if code != 0 {
            return Err(SessionError::new(code, error_text(env.message())).into());
        }
    }
    let raw = unwrap_data(resp);
    let parsed_str;
    let data = if let Some(s) = raw.as_str() {
        parsed_str = serde_json::from_str::<Value>(s).ok();
        parsed_str.as_ref().unwrap_or(raw)
    } else {
        raw
    };
    Ok(GiphyListWireData::from_value(data).into_items())
}

pub(crate) fn build_send_gif_request(
    to_id: &str,
    gif: &GifItem,
    is_group: bool,
    client_id: u64,
    imei: &str,
) -> (CommandSpec, Value) {
    let thumb = if gif.thumb_url.trim().is_empty() {
        gif.url.as_str()
    } else {
        gif.thumb_url.as_str()
    };
    let client_id_str = client_id.to_string();
    if is_group {
        let clean_grid = strip_group_prefix(to_id);
        (
            registry::group::GIF,
            obj(&[
                ("thumb", json!(thumb)),
                ("width", json!(gif.width)),
                ("height", json!(gif.height)),
                ("msg", json!("")),
                ("type", json!(GIF_SEND_TYPE_ONLINE)),
                ("href", json!(gif.url)),
                ("contentId", json!(gif.id)),
                ("visibility", json!(0)),
                ("src", json!(GIF_DEFAULT_SOURCE)),
                ("imei", json!(imei)),
                ("grid", json!(clean_grid)),
                ("clientId", json!(client_id_str)),
            ]),
        )
    } else {
        (
            registry::message::GIF,
            obj(&[
                ("thumb", json!(thumb)),
                ("width", json!(gif.width)),
                ("height", json!(gif.height)),
                ("msg", json!("")),
                ("type", json!(GIF_SEND_TYPE_ONLINE)),
                ("href", json!(gif.url)),
                ("contentId", json!(gif.id)),
                ("src", json!(GIF_DEFAULT_SOURCE)),
                ("imei", json!(imei)),
                ("toid", json!(to_id)),
                ("clientId", json!(client_id_str)),
            ]),
        )
    }
}

pub async fn fetch_trending_gifs(s: &Session, offset: u32, limit: u32) -> Result<Vec<GifItem>> {
    require_login(s)?;
    let effective_limit = if limit == 0 { DEFAULT_GIF_LIMIT } else { limit };
    let params = obj(&[
        ("offset", json!(offset)),
        ("limit", json!(effective_limit)),
        ("imei", json!(s.imei)),
    ]);
    let resp = s
        .api_get(registry::sticker::GIPHY_TRENDING, Some(&params))
        .await?;
    parse_giphy_list_response(&resp)
}

pub async fn search_gifs(
    s: &Session,
    keyword: &str,
    offset: u32,
    limit: u32,
) -> Result<Vec<GifItem>> {
    let trimmed = keyword.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    require_login(s)?;
    let effective_limit = if limit == 0 { DEFAULT_GIF_LIMIT } else { limit };
    let params = obj(&[
        ("keyword", json!(trimmed)),
        ("offset", json!(offset)),
        ("limit", json!(effective_limit)),
    ]);
    let resp = s
        .api_get(registry::sticker::GIPHY_SEARCH, Some(&params))
        .await?;
    parse_giphy_list_response(&resp)
}

pub async fn send_gif(
    s: &Session,
    to_id: &str,
    gif: &GifItem,
    is_group: bool,
) -> Result<SendMessageReceipt> {
    send_gif_with_client_id(s, to_id, gif, is_group, next_client_message_id()).await
}

pub async fn send_gif_with_client_id(
    s: &Session,
    to_id: &str,
    gif: &GifItem,
    is_group: bool,
    client_id: u64,
) -> Result<SendMessageReceipt> {
    require_login(s)?;
    if gif.url.trim().is_empty() {
        bail!("GIF URL must not be empty");
    }
    let (spec, params) = build_send_gif_request(to_id, gif, is_group, client_id, &s.imei);
    // Online GIF send delivers AES-encrypted `params` in the query string with an empty POST body.
    let resp = s.api_post_query(spec, Some(&params)).await?;
    let env = ErrorEnvelopeWireData::parse(&resp);
    if let Some(code) = env.code_opt() {
        if code != 0 {
            return Err(SessionError::new(code, error_text(env.message())).into());
        }
    }
    Ok(SendMessageReceipt::from_wire(&resp))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parse_giphy_list_extracts_items_and_upgrades_http_urls() {
        let fixture = json!({
            "error_code": 0,
            "error_message": "Successful.",
            "data": {
                "data_list": [
                    {
                        "id": "gif_cat_01",
                        "original": {
                            "url": "http://media.giphy.com/media/cat01/giphy.gif",
                            "width": 480,
                            "height": 270
                        },
                        "normal": {
                            "url": "http://media.giphy.com/media/cat01/200w.gif",
                            "width": 200,
                            "height": 112
                        }
                    },
                    {
                        "id": "gif_dog_02",
                        "original": {
                            "url": "https://media.giphy.com/media/dog02/giphy.gif",
                            "width": "320",
                            "height": "240"
                        },
                        "preview": {
                            "url": "https://media.giphy.com/media/dog02/preview.gif"
                        }
                    }
                ]
            }
        });

        let items = parse_giphy_list_response(&fixture).expect("fixture should parse");
        assert_eq!(items.len(), 2);
        assert_eq!(
            items[0],
            GifItem {
                id: "gif_cat_01".into(),
                url: "https://media.giphy.com/media/cat01/giphy.gif".into(),
                thumb_url: "https://media.giphy.com/media/cat01/200w.gif".into(),
                width: 480,
                height: 270,
            }
        );
        assert_eq!(
            items[1],
            GifItem {
                id: "gif_dog_02".into(),
                url: "https://media.giphy.com/media/dog02/giphy.gif".into(),
                thumb_url: "https://media.giphy.com/media/dog02/preview.gif".into(),
                width: 320,
                height: 240,
            }
        );
    }

    #[test]
    fn parse_giphy_list_handles_double_encoded_data_and_skips_empty_entries() {
        let inner = json!({
            "data_list": [
                { "id": "broken_empty" },
                {
                    "id": 9981,
                    "hd": { "url": "https://media.giphy.com/media/9981/hd.gif" }
                }
            ]
        });
        let fixture = json!({
            "error_code": 0,
            "data": inner.to_string()
        });

        let items =
            parse_giphy_list_response(&fixture).expect("double-encoded fixture should parse");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, "9981");
        assert_eq!(items[0].url, "https://media.giphy.com/media/9981/hd.gif");
        assert_eq!(
            items[0].thumb_url,
            "https://media.giphy.com/media/9981/hd.gif"
        );
    }

    #[test]
    fn parse_giphy_list_propagates_nonzero_error_code() {
        let fixture = json!({
            "error_code": 216,
            "error_message": "Rate limited"
        });
        let err = parse_giphy_list_response(&fixture).expect_err("non-zero code must fail");
        assert!(err.to_string().contains("216"));
    }

    #[test]
    fn build_send_gif_request_1to1_matches_wire_contract() {
        let gif = GifItem {
            id: "giphy_abc".into(),
            url: "https://media.giphy.com/media/abc/giphy.gif".into(),
            thumb_url: "https://media.giphy.com/media/abc/200w.gif".into(),
            width: 480,
            height: 360,
        };
        let (spec, body) =
            build_send_gif_request("123456789", &gif, false, 1_731_215_400_123, "imei-test");

        assert_eq!(spec, registry::message::GIF);
        assert_eq!(body["toid"], "123456789");
        assert!(body.get("grid").is_none());
        assert!(body.get("visibility").is_none());
        assert_eq!(body["type"], 0);
        assert_eq!(body["msg"], "");
        assert_eq!(body["href"], gif.url);
        assert_eq!(body["thumb"], gif.thumb_url);
        assert_eq!(body["width"], 480);
        assert_eq!(body["height"], 360);
        assert_eq!(body["contentId"], "giphy_abc");
        assert_eq!(body["src"], -1);
        assert_eq!(body["imei"], "imei-test");
        assert_eq!(body["clientId"], "1731215400123");
    }

    #[test]
    fn build_send_gif_request_group_strips_prefix_and_sets_visibility() {
        let gif = GifItem {
            id: "giphy_xyz".into(),
            url: "https://media.giphy.com/media/xyz/giphy.gif".into(),
            thumb_url: String::new(),
            width: 300,
            height: 200,
        };
        let (spec, body) =
            build_send_gif_request("g987654321", &gif, true, 1_731_215_400_999, "imei-group");

        assert_eq!(spec, registry::group::GIF);
        assert_eq!(body["grid"], "987654321");
        assert!(body.get("toid").is_none());
        assert_eq!(body["visibility"], 0);
        assert_eq!(body["thumb"], gif.url);
        assert_eq!(body["clientId"], "1731215400999");
    }
}
