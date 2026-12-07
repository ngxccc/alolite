use std::fmt;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::common::error::{CoreErrorCode, CoreErrorReason, TypedCoreError};
use crate::protocol::messaging::model::MessageKind;
use crate::protocol::wire::{field_str, obj, strip_group_prefix, val_bool, val_i64, WireData};

pub const MAX_CARD_PARAMS_BYTES: usize = 64 * 1024;
pub const MAX_OA_CARD_ITEMS: usize = 20;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct LocationCard {
    pub title: String,
    pub description: String,
    pub href: Option<String>,
    pub thumb: Option<String>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub place_id: Option<String>,
    pub is_user_location: bool,
    pub source_id: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct CardActionButton {
    pub action_id: String,
    pub title: String,
    pub href: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ECardPayload {
    pub title: String,
    pub description: String,
    pub preview_text: String,
    pub thumb: Option<String>,
    pub href: Option<String>,
    pub layout_type: Option<i32>,
    pub card_type: Option<String>,
    pub actions: Vec<CardActionButton>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct InfoChatCard {
    pub title: String,
    pub description: String,
    pub action: String,
    pub actions: Vec<CardActionButton>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct OaCardItem {
    pub title: String,
    pub description: String,
    pub thumb: Option<String>,
    pub href: Option<String>,
    pub action_id: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct OaCardList {
    pub items: Vec<OaCardItem>,
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct BankCardPayload {
    pub account_id: String,
    pub id: String,
    pub bank_logo: Option<String>,
    pub bank_name: String,
    pub bank_number: String,
    pub bin: String,
    pub holder_name: String,
    pub is_default: bool,
    pub is_public: bool,
}

impl fmt::Debug for BankCardPayload {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BankCardPayload")
            .field("account_id", &self.account_id)
            .field("id", &self.id)
            .field("bank_name", &self.bank_name)
            .field("bank_number", &mask_bank_number(&self.bank_number))
            .field("bin", &self.bin)
            .field("holder_name", &self.holder_name)
            .field("is_default", &self.is_default)
            .field("is_public", &self.is_public)
            .finish()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ContactCardPayload {
    pub user_id: String,
    pub display_name: String,
    pub avatar: Option<String>,
    pub phone: Option<String>,
    pub qr_code_url: Option<String>,
    pub href: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RichCardPayload {
    Location(LocationCard),
    ECard(ECardPayload),
    InfoChat(InfoChatCard),
    Oa(OaCardList),
    BankCard(BankCardPayload),
    ContactCard(ContactCardPayload),
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct CardEnvelopeWireData {
    title: Option<Value>,
    description: Option<Value>,
    desc: Option<Value>,
    href: Option<Value>,
    thumb: Option<Value>,
    action: Option<Value>,
    #[serde(rename = "type")]
    card_type: Option<Value>,
    params: Option<Value>,
    actions: Option<Vec<Value>>,
    #[serde(rename = "bankCardInfo", alias = "bank_card_info")]
    bank_card_info: Option<Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct LocationParamsWireData {
    latitude: Option<Value>,
    lat: Option<Value>,
    longitude: Option<Value>,
    lo: Option<Value>,
    #[serde(rename = "placeId", alias = "place_id")]
    place_id: Option<Value>,
    #[serde(rename = "isUserLocation", alias = "is_user_location")]
    is_user_location: Option<Value>,
    #[serde(rename = "srcId", alias = "sourceID", alias = "source_id")]
    src_id: Option<Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct ECardParamsWireData {
    #[serde(rename = "previewTxt", alias = "preview_txt")]
    preview_txt: Option<Value>,
    #[serde(rename = "layoutType", alias = "layout_type")]
    layout_type: Option<Value>,
    actions: Option<Vec<Value>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct CardActionWireData {
    #[serde(rename = "actionId", alias = "action_id", alias = "action")]
    action_id: Option<Value>,
    title: Option<Value>,
    #[serde(alias = "text", alias = "label")]
    label: Option<Value>,
    href: Option<Value>,
    url: Option<Value>,
    data: Option<Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct OaItemWireData {
    title: Option<Value>,
    description: Option<Value>,
    subtitle: Option<Value>,
    desc: Option<Value>,
    thumb: Option<Value>,
    #[serde(rename = "thumbUrl", alias = "thumb_url")]
    thumb_url: Option<Value>,
    href: Option<Value>,
    url: Option<Value>,
    #[serde(rename = "actionId", alias = "action_id", alias = "action")]
    action_id: Option<Value>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct BankCardWireData {
    #[serde(rename = "accountId", alias = "account_id")]
    account_id: Option<Value>,
    id: Option<Value>,
    #[serde(rename = "bankLogo", alias = "bank_logo")]
    bank_logo: Option<Value>,
    #[serde(rename = "bankName", alias = "bank_name")]
    bank_name: Option<Value>,
    #[serde(rename = "bankNumber", alias = "bank_number")]
    bank_number: Option<Value>,
    bin: Option<Value>,
    #[serde(rename = "holderName", alias = "holder_name")]
    holder_name: Option<Value>,
    #[serde(rename = "isDefault", alias = "is_default", alias = "default")]
    is_default: Option<Value>,
    #[serde(rename = "isPublic", alias = "is_public", alias = "public")]
    is_public: Option<Value>,
}

pub fn sanitize_http_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parsed = reqwest::Url::parse(trimmed).ok()?;
    match parsed.scheme() {
        "https" | "http" => Some(trimmed.to_string()),
        _ => None,
    }
}

pub fn mask_bank_number(raw: &str) -> String {
    let trimmed = raw.trim();
    let chars: Vec<char> = trimmed.chars().collect();
    if chars.len() <= 4 {
        return "*".repeat(chars.len());
    }
    let mask_len = chars.len() - 4;
    let tail: String = chars[mask_len..].iter().collect();
    format!("{}{}", "*".repeat(mask_len), tail)
}

fn val_f64(v: Option<&Value>) -> Option<f64> {
    v.and_then(|val| {
        val.as_f64()
            .or_else(|| val.as_str()?.trim().parse::<f64>().ok())
    })
    .filter(|n| n.is_finite())
}

fn parse_bounded_params(raw: Option<&Value>) -> Option<Value> {
    match raw? {
        Value::Object(_) => Some(raw?.clone()),
        Value::String(s) => {
            if s.len() > MAX_CARD_PARAMS_BYTES {
                return None;
            }
            serde_json::from_str::<Value>(s).ok()
        }
        _ => None,
    }
}

fn parse_action_buttons(items: Option<&[Value]>) -> Vec<CardActionButton> {
    let Some(arr) = items else {
        return Vec::new();
    };
    arr.iter()
        .take(8)
        .filter_map(|v| {
            let w = CardActionWireData::from_value(v);
            let action_id = field_str(w.action_id.as_ref()).unwrap_or_default();
            let title = field_str(w.title.as_ref())
                .or_else(|| field_str(w.label.as_ref()))
                .unwrap_or_else(|| action_id.clone());
            let href = field_str(w.href.as_ref())
                .or_else(|| field_str(w.url.as_ref()))
                .as_deref()
                .and_then(sanitize_http_url);
            let data = w.data.as_ref().and_then(|val| match val {
                Value::String(s) => {
                    let trimmed = s.trim();
                    (!trimmed.is_empty()).then(|| trimmed.to_string())
                }
                Value::Object(_) | Value::Array(_) => serde_json::to_string(val).ok(),
                _ => None,
            });
            if action_id.is_empty() && title.is_empty() && href.is_none() {
                return None;
            }
            Some(CardActionButton {
                action_id,
                title,
                href,
                data,
            })
        })
        .collect()
}

fn parse_bank_card_object(v: &Value) -> Option<BankCardPayload> {
    let w = BankCardWireData::from_value(v);
    let bank_name = field_str(w.bank_name.as_ref()).unwrap_or_default();
    let bank_number = field_str(w.bank_number.as_ref()).unwrap_or_default();
    if bank_name.trim().is_empty() || bank_number.trim().is_empty() {
        return None;
    }
    Some(BankCardPayload {
        account_id: field_str(w.account_id.as_ref()).unwrap_or_default(),
        id: field_str(w.id.as_ref()).unwrap_or_default(),
        bank_logo: field_str(w.bank_logo.as_ref())
            .as_deref()
            .and_then(sanitize_http_url),
        bank_name,
        bank_number,
        bin: field_str(w.bin.as_ref()).unwrap_or_default(),
        holder_name: field_str(w.holder_name.as_ref()).unwrap_or_default(),
        is_default: val_bool(w.is_default.as_ref()).unwrap_or(false),
        is_public: val_bool(w.is_public.as_ref()).unwrap_or(false),
    })
}

fn try_extract_bank_card(
    env: &CardEnvelopeWireData,
    raw: &Value,
    params: Option<&Value>,
) -> Option<BankCardPayload> {
    if let Some(info) = env.bank_card_info.as_ref() {
        if let Some(card) = parse_bank_card_object(info) {
            return Some(card);
        }
    }
    if let Some(card) = parse_bank_card_object(raw) {
        return Some(card);
    }
    if let Some(p) = params {
        if let Some(info) = p.get("bankCardInfo").or_else(|| p.get("bank_card_info")) {
            if let Some(card) = parse_bank_card_object(info) {
                return Some(card);
            }
        }
        if let Some(card) = parse_bank_card_object(p) {
            return Some(card);
        }
    }
    None
}

fn unwrap_content_value(raw_content: Option<&Value>) -> Value {
    match raw_content {
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.len() <= MAX_CARD_PARAMS_BYTES
                && (trimmed.starts_with('{') || trimmed.starts_with('['))
            {
                serde_json::from_str(trimmed).unwrap_or_else(|_| Value::Object(Default::default()))
            } else {
                Value::String(s.clone())
            }
        }
        Some(v) => v.clone(),
        None => Value::Object(Default::default()),
    }
}

pub fn is_info_chat_payload(msg_type: &str, raw_content: Option<&Value>) -> bool {
    if msg_type == "msginfo.actionlist" {
        return true;
    }
    if msg_type != "webchat" {
        return false;
    }
    let unwrapped = unwrap_content_value(raw_content);
    let Some(obj) = unwrapped.as_object() else {
        return false;
    };
    obj.get("action")
        .and_then(Value::as_str)
        .is_some_and(|a| a.eq_ignore_ascii_case("msginfo.actionlist"))
}

fn parse_location_card(raw: &Value) -> (RichCardPayload, String) {
    let env = CardEnvelopeWireData::from_value(raw);
    let params = parse_bounded_params(env.params.as_ref());
    let lp = params
        .as_ref()
        .map(LocationParamsWireData::from_value)
        .unwrap_or_default();
    let title = field_str(env.title.as_ref()).unwrap_or_default();
    let description = field_str(env.description.as_ref())
        .or_else(|| field_str(env.desc.as_ref()))
        .unwrap_or_default();
    let latitude = val_f64(lp.latitude.as_ref()).or_else(|| val_f64(lp.lat.as_ref()));
    let longitude = val_f64(lp.longitude.as_ref()).or_else(|| val_f64(lp.lo.as_ref()));
    let href = field_str(env.href.as_ref())
        .as_deref()
        .and_then(sanitize_http_url)
        .or_else(|| match (latitude, longitude) {
            (Some(lat), Some(lon))
                if (-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon) =>
            {
                Some(format!("https://www.google.com/maps?q={lat:.6},{lon:.6}"))
            }
            _ => None,
        });
    let thumb = field_str(env.thumb.as_ref())
        .as_deref()
        .and_then(sanitize_http_url);
    let fallback = if !title.is_empty() {
        title.clone()
    } else if !description.is_empty() {
        description.clone()
    } else {
        "[Vị trí]".to_string()
    };
    (
        RichCardPayload::Location(LocationCard {
            title,
            description,
            href,
            thumb,
            latitude,
            longitude,
            place_id: field_str(lp.place_id.as_ref()),
            is_user_location: val_bool(lp.is_user_location.as_ref()).unwrap_or(false),
            source_id: val_i64(lp.src_id.as_ref()).unwrap_or(0),
        }),
        fallback,
    )
}

fn parse_ecard_or_bank(raw: &Value) -> (MessageKind, RichCardPayload, String) {
    let env = CardEnvelopeWireData::from_value(raw);
    let params = parse_bounded_params(env.params.as_ref());
    if let Some(bank) = try_extract_bank_card(&env, raw, params.as_ref()) {
        let fallback = format!("[Thẻ ngân hàng] {}", bank.bank_name);
        return (
            MessageKind::BankCard,
            RichCardPayload::BankCard(bank),
            fallback,
        );
    }
    let ep = params
        .as_ref()
        .map(ECardParamsWireData::from_value)
        .unwrap_or_default();
    let title = field_str(env.title.as_ref()).unwrap_or_default();
    let description = field_str(env.description.as_ref())
        .or_else(|| field_str(env.desc.as_ref()))
        .unwrap_or_default();
    let preview_text = field_str(ep.preview_txt.as_ref())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "[Thiệp]".to_string());
    let actions = parse_action_buttons(ep.actions.as_deref().or(env.actions.as_deref()));
    let card = ECardPayload {
        title: title.clone(),
        description,
        preview_text: preview_text.clone(),
        thumb: field_str(env.thumb.as_ref())
            .as_deref()
            .and_then(sanitize_http_url),
        href: field_str(env.href.as_ref())
            .as_deref()
            .and_then(sanitize_http_url),
        layout_type: val_i64(ep.layout_type.as_ref()).and_then(|n| i32::try_from(n).ok()),
        card_type: field_str(env.card_type.as_ref()),
        actions,
    };
    let snippet = if preview_text != "[Thiệp]" {
        preview_text
    } else if !title.is_empty() {
        title
    } else {
        "[Thiệp]".to_string()
    };
    (MessageKind::ECard, RichCardPayload::ECard(card), snippet)
}

fn parse_info_chat_card(raw: &Value) -> (RichCardPayload, String) {
    let env = CardEnvelopeWireData::from_value(raw);
    let params = parse_bounded_params(env.params.as_ref());
    let ep = params
        .as_ref()
        .map(ECardParamsWireData::from_value)
        .unwrap_or_default();
    let title = field_str(env.title.as_ref()).unwrap_or_default();
    let description = field_str(env.description.as_ref())
        .or_else(|| field_str(env.desc.as_ref()))
        .unwrap_or_default();
    let action = field_str(env.action.as_ref()).unwrap_or_else(|| "msginfo.actionlist".into());
    let actions = parse_action_buttons(ep.actions.as_deref().or(env.actions.as_deref()));
    let fallback = if !title.is_empty() {
        title.clone()
    } else if !description.is_empty() {
        description.clone()
    } else {
        "[Thông báo]".to_string()
    };
    (
        RichCardPayload::InfoChat(InfoChatCard {
            title,
            description,
            action,
            actions,
        }),
        fallback,
    )
}

fn parse_oa_card_list(raw: &Value) -> (RichCardPayload, String) {
    let arr_opt = raw
        .as_array()
        .or_else(|| raw.get("items").and_then(Value::as_array));
    let mut items = Vec::new();
    if let Some(arr) = arr_opt {
        for v in arr.iter().take(MAX_OA_CARD_ITEMS) {
            let w = OaItemWireData::from_value(v);
            let title = field_str(w.title.as_ref()).unwrap_or_default();
            let description = field_str(w.description.as_ref())
                .or_else(|| field_str(w.subtitle.as_ref()))
                .or_else(|| field_str(w.desc.as_ref()))
                .unwrap_or_default();
            let thumb = field_str(w.thumb.as_ref())
                .or_else(|| field_str(w.thumb_url.as_ref()))
                .as_deref()
                .and_then(sanitize_http_url);
            let href = field_str(w.href.as_ref())
                .or_else(|| field_str(w.url.as_ref()))
                .as_deref()
                .and_then(sanitize_http_url);
            let action_id = field_str(w.action_id.as_ref());
            if title.is_empty() && description.is_empty() && href.is_none() && thumb.is_none() {
                continue;
            }
            items.push(OaCardItem {
                title,
                description,
                thumb,
                href,
                action_id,
            });
        }
    }
    let fallback = items
        .first()
        .and_then(|i| {
            if !i.title.is_empty() {
                Some(i.title.clone())
            } else {
                i.href.clone()
            }
        })
        .unwrap_or_else(|| "[Tin nhắn OA]".to_string());
    (RichCardPayload::Oa(OaCardList { items }), fallback)
}

fn try_extract_contact_card(
    msg_type: &str,
    raw: &Value,
    require_qr_url: bool,
) -> Option<ContactCardPayload> {
    if !raw.is_object() {
        return None;
    }
    let env = CardEnvelopeWireData::from_value(raw);
    let params = parse_bounded_params(env.params.as_ref());
    let desc_json = parse_bounded_params(env.description.as_ref())
        .or_else(|| parse_bounded_params(env.desc.as_ref()));

    let lookup_str = |keys: &[&str]| -> Option<String> {
        for source in [Some(raw), params.as_ref(), desc_json.as_ref()]
            .into_iter()
            .flatten()
        {
            let Some(map) = source.as_object() else {
                continue;
            };
            for key in keys {
                if let Some(val) = field_str(map.get(*key)) {
                    let trimmed = val.trim();
                    if !trimmed.is_empty() {
                        return Some(trimmed.to_string());
                    }
                }
            }
        }
        None
    };

    let qr_code_url =
        lookup_str(&["qrCodeUrl", "qr_code_url", "qrUrl"]).and_then(|u| sanitize_http_url(&u));
    let action = field_str(env.action.as_ref()).unwrap_or_default();
    let is_recommended_user = action.eq_ignore_ascii_case("recommened.user")
        || action.eq_ignore_ascii_case("recommended.user");
    let is_explicit_contact = matches!(msg_type, "chat.contact" | "contact") || is_recommended_user;

    if require_qr_url && qr_code_url.is_none() {
        return None;
    }
    if !is_explicit_contact && qr_code_url.is_none() {
        return None;
    }

    let user_id = lookup_str(&["gUid", "userId", "uid", "user_id", "id"]).unwrap_or_default();
    let display_name = lookup_str(&["title", "displayName", "dName", "name"]).unwrap_or_default();
    let avatar = lookup_str(&["thumb", "avatar", "avatarUrl"]).and_then(|u| sanitize_http_url(&u));
    let phone = lookup_str(&["phone", "phoneNumber", "phone_number"]);
    let href = lookup_str(&["href", "url"]).and_then(|u| sanitize_http_url(&u));

    if user_id.is_empty() && display_name.is_empty() && qr_code_url.is_none() && phone.is_none() {
        return None;
    }

    Some(ContactCardPayload {
        user_id,
        display_name,
        avatar,
        phone,
        qr_code_url,
        href,
    })
}

fn contact_card_fallback(card: &ContactCardPayload) -> String {
    if !card.display_name.is_empty() {
        format!("[Danh thiếp] {}", card.display_name)
    } else {
        "[Danh thiếp]".to_string()
    }
}

/// Normalize rich card wire payloads without exposing raw JSON in `ChatMessage.text`.
pub fn parse_rich_card(
    msg_type: &str,
    raw_content: Option<&Value>,
) -> Option<(MessageKind, RichCardPayload, String)> {
    let content = unwrap_content_value(raw_content);
    match msg_type {
        "chat.location" | "chat.location.new" | "location" | "24" => {
            let (card, text) = parse_location_card(&content);
            Some((MessageKind::Location, card, text))
        }
        "chat.ecard" => Some(parse_ecard_or_bank(&content)),
        "chat.list.action" => {
            let (card, text) = parse_oa_card_list(&content);
            Some((MessageKind::Oa, card, text))
        }
        "chat.contact" | "contact" => {
            let contact = try_extract_contact_card(msg_type, &content, false)?;
            let fallback = contact_card_fallback(&contact);
            Some((
                MessageKind::Contact,
                RichCardPayload::ContactCard(contact),
                fallback,
            ))
        }
        "chat.bank_card" | "chat.bankcard" | "chat.recommended" => {
            let env = CardEnvelopeWireData::from_value(&content);
            let params = parse_bounded_params(env.params.as_ref());
            if let Some(bank) = try_extract_bank_card(&env, &content, params.as_ref()) {
                let fallback = format!("[Thẻ ngân hàng] {}", bank.bank_name);
                return Some((
                    MessageKind::BankCard,
                    RichCardPayload::BankCard(bank),
                    fallback,
                ));
            }
            let contact = try_extract_contact_card(msg_type, &content, false)?;
            let fallback = contact_card_fallback(&contact);
            Some((
                MessageKind::Contact,
                RichCardPayload::ContactCard(contact),
                fallback,
            ))
        }
        _ if is_info_chat_payload(msg_type, Some(&content)) => {
            let (card, text) = parse_info_chat_card(&content);
            Some((MessageKind::InfoChat, card, text))
        }
        "webchat" | "" => {
            let contact = try_extract_contact_card(msg_type, &content, true)?;
            let fallback = contact_card_fallback(&contact);
            Some((
                MessageKind::Contact,
                RichCardPayload::ContactCard(contact),
                fallback,
            ))
        }
        _ => None,
    }
}

pub fn build_send_contact_card_payload(
    conv_id: &str,
    is_group: bool,
    contact_id: &str,
    qr_code_url: &str,
    phone: Option<&str>,
    imei: &str,
    client_id: u64,
) -> Result<(crate::protocol::registry::CommandSpec, Value)> {
    const MSGTYPE_FORWARD_CONTACT: u8 = 6;
    let clean_conv = strip_group_prefix(conv_id.trim());
    if clean_conv.is_empty() {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidConversationId,
            "invalid conversation id",
        )
        .into());
    }
    let clean_contact = contact_id.trim();
    if clean_contact.is_empty() {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidContactCardId,
            "invalid contact card id",
        )
        .into());
    }
    let clean_qr = sanitize_http_url(qr_code_url).unwrap_or_default();
    let mut msg_info = serde_json::Map::new();
    msg_info.insert("contactUid".to_string(), json!(clean_contact));
    msg_info.insert("qrCodeUrl".to_string(), json!(clean_qr));
    if let Some(clean_phone) = phone.map(str::trim).filter(|p| !p.is_empty()) {
        msg_info.insert("phone".to_string(), json!(clean_phone));
    }
    let msg_info_str = Value::Object(msg_info).to_string();

    if is_group {
        Ok((
            crate::protocol::registry::group::FORWARD,
            obj(&[
                ("grid", json!(clean_conv)),
                ("visibility", json!(0)),
                ("ttl", json!(0)),
                ("msgType", json!(MSGTYPE_FORWARD_CONTACT)),
                ("clientId", json!(client_id)),
                ("msgInfo", json!(msg_info_str)),
            ]),
        ))
    } else {
        Ok((
            crate::protocol::registry::message::FORWARD,
            obj(&[
                ("toId", json!(clean_conv)),
                ("imei", json!(imei.trim())),
                ("ttl", json!(0)),
                ("msgType", json!(MSGTYPE_FORWARD_CONTACT)),
                ("clientId", json!(client_id)),
                ("msgInfo", json!(msg_info_str)),
            ]),
        ))
    }
}

pub fn build_send_bank_card_payload(
    conv_id: &str,
    is_group: bool,
    card: &BankCardPayload,
    cli_msg_id: u64,
    ts_msg: u64,
) -> Result<Value> {
    let clean_conv = strip_group_prefix(conv_id.trim());
    if clean_conv.is_empty() {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidConversationId,
            "invalid conversation id",
        )
        .into());
    }
    let bank_number = card.bank_number.trim();
    let bin = card.bin.trim();
    if bin.is_empty() || bank_number.is_empty() {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::InvalidBankCardInfo,
            "invalid bank card info",
        )
        .into());
    }
    Ok(obj(&[
        ("binBank", json!(bin)),
        ("numAccBank", json!(bank_number)),
        ("nameAccBank", json!(card.holder_name.trim())),
        ("cliMsgId", json!(cli_msg_id)),
        ("tsMsg", json!(ts_msg)),
        ("destUid", json!(clean_conv)),
        ("destType", json!(if is_group { 1 } else { 0 })),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_rich_card_normalizes_location_ecard_info_chat_and_oa() {
        let loc_content = json!({
            "title": "Ben Thanh Market",
            "description": "District 1, HCMC",
            "href": "https://maps.google.com/?q=10.77,106.69",
            "thumb": "https://maps.example/thumb.png",
            "params": "{\"latitude\":10.7725,\"longitude\":106.698,\"placeId\":\"p1\",\"isUserLocation\":0,\"srcId\":2}"
        });
        let (kind, payload, text) =
            parse_rich_card("chat.location.new", Some(&loc_content)).expect("location");
        assert_eq!(kind, MessageKind::Location);
        assert_eq!(text, "Ben Thanh Market");
        let RichCardPayload::Location(loc) = payload else {
            panic!("expected location card");
        };
        assert_eq!(loc.latitude, Some(10.7725));
        assert_eq!(loc.longitude, Some(106.698));
        assert_eq!(loc.place_id.as_deref(), Some("p1"));
        assert_eq!(loc.source_id, 2);

        let ecard_content = json!({
            "title": "Happy Birthday",
            "description": "Best wishes",
            "params": "{\"previewTxt\":\"Chuc mung sinh nhat\",\"layoutType\":2,\"actions\":[{\"actionId\":\"action.open.reminder\",\"title\":\"Xem nhac hen\"}]}"
        });
        let (ekind, epayload, etext) =
            parse_rich_card("chat.ecard", Some(&ecard_content)).expect("ecard");
        assert_eq!(ekind, MessageKind::ECard);
        assert_eq!(etext, "Chuc mung sinh nhat");
        let RichCardPayload::ECard(ec) = epayload else {
            panic!("expected ecard");
        };
        assert_eq!(ec.layout_type, Some(2));
        assert_eq!(ec.actions.len(), 1);
        assert_eq!(ec.actions[0].action_id, "action.open.reminder");

        let info_content = json!({
            "action": "msginfo.actionlist",
            "title": "Lich hop nhom",
            "description": "9:00 sang mai",
            "params": "{\"actions\":[{\"actionId\":\"action.open.calendar.event\",\"title\":\"Xem su kien\"}]}"
        });
        let (ikind, ipayload, itext) =
            parse_rich_card("webchat", Some(&info_content)).expect("info_chat");
        assert_eq!(ikind, MessageKind::InfoChat);
        assert_eq!(itext, "Lich hop nhom");
        assert!(matches!(ipayload, RichCardPayload::InfoChat(_)));
        assert!(parse_rich_card("webchat", Some(&json!("hello plain text"))).is_none());

        let oa_items: Vec<Value> = (0..25)
            .map(|i| json!({"title": format!("Item {i}"), "href": format!("https://oa.zalo.me/{i}")}))
            .collect();
        let (okind, opayload, otext) =
            parse_rich_card("chat.list.action", Some(&Value::Array(oa_items))).expect("oa");
        assert_eq!(okind, MessageKind::Oa);
        assert_eq!(otext, "Item 0");
        let RichCardPayload::Oa(oa) = opayload else {
            panic!("expected oa");
        };
        assert_eq!(oa.items.len(), MAX_OA_CARD_ITEMS);
    }

    #[test]
    fn malformed_and_unsafe_urls_fall_back_safely_without_raw_json() {
        let oversized = "x".repeat(MAX_CARD_PARAMS_BYTES + 16);
        let bad_ecard = json!({
            "href": "javascript:alert(1)",
            "thumb": "data:text/html,<script>x</script>",
            "params": oversized
        });
        let (kind, payload, text) = parse_rich_card("chat.ecard", Some(&bad_ecard)).expect("ecard");
        assert_eq!(kind, MessageKind::ECard);
        assert_eq!(text, "[Thiệp]");
        let RichCardPayload::ECard(ec) = payload else {
            panic!("expected ecard");
        };
        assert!(ec.href.is_none());
        assert!(ec.thumb.is_none());
        assert!(ec.actions.is_empty());

        let bad_loc = json!({
            "href": "file:///etc/passwd",
            "params": "{broken json"
        });
        let (_, lpayload, ltext) =
            parse_rich_card("chat.location.new", Some(&bad_loc)).expect("location");
        assert_eq!(ltext, "[Vị trí]");
        let RichCardPayload::Location(loc) = lpayload else {
            panic!("expected location");
        };
        assert!(loc.href.is_none());
        assert!(loc.latitude.is_none());
    }

    #[test]
    fn bank_card_redaction_and_send_payload_serialization() {
        let card = BankCardPayload {
            account_id: "acc-1".into(),
            id: "card-1".into(),
            bank_logo: Some("https://cdn.example/vcb.png".into()),
            bank_name: "Vietcombank".into(),
            bank_number: "0123456789".into(),
            bin: "970436".into(),
            holder_name: "NGUYEN VAN A".into(),
            is_default: true,
            is_public: true,
        };
        let debug_str = format!("{card:?}");
        assert!(!debug_str.contains("0123456789"));
        assert!(debug_str.contains("******6789"));

        let payload =
            build_send_bank_card_payload("group_998877", true, &card, 1700000000111, 1700000000111)
                .expect("group payload");
        assert_eq!(payload["destUid"], "998877");
        assert_eq!(payload["destType"], 1);
        assert_eq!(payload["numAccBank"], "0123456789");
        assert_eq!(payload["binBank"], "970436");
        assert_eq!(payload["nameAccBank"], "NGUYEN VAN A");
        assert_eq!(payload["cliMsgId"], 1700000000111u64);
        assert_eq!(payload["tsMsg"], 1700000000111u64);

        let direct =
            build_send_bank_card_payload("112233", false, &card, 1700000000222, 1700000000222)
                .expect("direct payload");
        assert_eq!(direct["destUid"], "112233");
        assert_eq!(direct["destType"], 0);
        assert!(build_send_bank_card_payload("", false, &card, 1, 1).is_err());

        let (direct_spec, direct_contact) = build_send_contact_card_payload(
            "112233",
            false,
            "445566",
            "https://qr.example/u/445566.png",
            Some("+84369958053"),
            "imei-1",
            1700000000333,
        )
        .expect("direct contact payload");
        assert_eq!(direct_spec, crate::protocol::registry::message::FORWARD);
        assert_eq!(direct_contact["toId"], "112233");
        assert_eq!(direct_contact["msgType"], 6);
        assert_eq!(direct_contact["clientId"], 1700000000333u64);
        let direct_info: Value =
            serde_json::from_str(direct_contact["msgInfo"].as_str().expect("msgInfo str"))
                .expect("msgInfo json");
        assert_eq!(direct_info["contactUid"], "445566");
        assert_eq!(direct_info["qrCodeUrl"], "https://qr.example/u/445566.png");
        assert_eq!(direct_info["phone"], "+84369958053");

        let (group_spec, group_contact) = build_send_contact_card_payload(
            "group_998877",
            true,
            "445566",
            "",
            None,
            "imei-1",
            1700000000444,
        )
        .expect("group contact payload");
        assert_eq!(group_spec, crate::protocol::registry::group::FORWARD);
        assert_eq!(group_contact["grid"], "998877");
        assert_eq!(group_contact["msgType"], 6);
        let group_info: Value =
            serde_json::from_str(group_contact["msgInfo"].as_str().expect("msgInfo str"))
                .expect("msgInfo json");
        assert_eq!(group_info["contactUid"], "445566");
        assert!(group_info.get("phone").is_none());
        assert!(
            build_send_contact_card_payload("112233", false, "", "", None, "imei-1", 1).is_err()
        );

        let incoming = json!({
            "bankCardInfo": {
                "bankName": "Techcombank",
                "bankNumber": "1903123456",
                "bin": "970407",
                "holderName": "TRAN B"
            }
        });
        let (kind, parsed, text) =
            parse_rich_card("chat.ecard", Some(&incoming)).expect("incoming bank");
        assert_eq!(kind, MessageKind::BankCard);
        assert_eq!(text, "[Thẻ ngân hàng] Techcombank");
        assert!(matches!(parsed, RichCardPayload::BankCard(_)));
    }

    #[test]
    fn parse_chat_message_uses_preview_txt_and_blocks_unsafe_href_leak() {
        let ecard_wire = json!({
            "msgId": "ec-1",
            "msgType": "chat.ecard",
            "uidFrom": "u-2",
            "dName": "Bob",
            "ts": 1700000000000i64,
            "content": {
                "title": "Title",
                "href": "javascript:alert(1)",
                "params": "{\"previewTxt\":\"Snippet uu tien\"}"
            }
        });
        let msg = crate::protocol::messaging::polling::parse::parse_chat_message(&ecard_wire)
            .expect("parsed ecard");
        assert_eq!(msg.kind, MessageKind::ECard);
        assert_eq!(msg.text, "Snippet uu tien");
        assert!(msg.link_url.is_none());

        let unsafe_only = json!({
            "msgId": "ec-2",
            "msgType": "chat.ecard",
            "uidFrom": "u-2",
            "dName": "Bob",
            "ts": 1700000000001i64,
            "content": {
                "href": "javascript:alert(1)",
                "params": "{broken"
            }
        });
        let msg2 = crate::protocol::messaging::polling::parse::parse_chat_message(&unsafe_only)
            .expect("parsed fallback ecard");
        assert_eq!(msg2.text, "[Thiệp]");
        assert!(msg2.link_url.is_none());
    }

    #[test]
    fn contact_cards_and_location_auto_maps_href_parse_without_raw_json() {
        let recommended_wire = json!({
            "msgId": "cc-1",
            "msgType": "chat.recommended",
            "uidFrom": "u-2",
            "dName": "Duyên",
            "ts": 1700000000100i64,
            "content": {
                "title": "Duyên",
                "action": "recommened.user",
                "thumb": "https://s120-ava-talk.zadn.vn/avatar.jpg",
                "href": "https://zalo.me/789729899",
                "description": "{\"phone\":\"0901234567\",\"qrCodeUrl\":\"https:\\/\\/qr-talk.zdn.vn\\/3\\/789729899\\/a5963b8e8fd866863fc9.jpg\"}"
            }
        });
        let msg = crate::protocol::messaging::polling::parse::parse_chat_message(&recommended_wire)
            .expect("contact card message");
        assert_eq!(msg.kind, MessageKind::Contact);
        assert_eq!(msg.text, "[Danh thiếp] Duyên");
        assert!(msg.link_url.is_none());
        assert!(msg.link_desc.is_none());
        let Some(RichCardPayload::ContactCard(card)) = msg.rich_card else {
            panic!("expected contact card");
        };
        assert_eq!(card.display_name, "Duyên");
        assert_eq!(card.phone.as_deref(), Some("0901234567"));
        assert_eq!(
            card.qr_code_url.as_deref(),
            Some("https://qr-talk.zdn.vn/3/789729899/a5963b8e8fd866863fc9.jpg")
        );

        let raw_qr_wire = json!({
            "msgId": "cc-2",
            "msgType": "webchat",
            "uidFrom": "u-3",
            "dName": "Ngọc",
            "ts": 1700000000200i64,
            "content": "{\"qrCodeUrl\":\"https:\\/\\/qr-talk.zdn.vn\\/0\\/725658900\\/91d573cda99340cd1982.jpg\",\"gUid\":\"AD9EIQSRA65Q36CKOPDD6L84HD20DK00\"}"
        });
        let raw_msg = crate::protocol::messaging::polling::parse::parse_chat_message(&raw_qr_wire)
            .expect("raw qr contact card");
        assert_eq!(raw_msg.kind, MessageKind::Contact);
        assert_eq!(raw_msg.text, "[Danh thiếp]");
        let Some(RichCardPayload::ContactCard(raw_card)) = raw_msg.rich_card else {
            panic!("expected raw qr contact card");
        };
        assert_eq!(raw_card.user_id, "AD9EIQSRA65Q36CKOPDD6L84HD20DK00");
        assert_eq!(
            raw_card.qr_code_url.as_deref(),
            Some("https://qr-talk.zdn.vn/0/725658900/91d573cda99340cd1982.jpg")
        );

        let loc_without_href = json!({
            "title": "Vị trí được chia sẻ",
            "description": "11 Đường số 12, Phước Long",
            "params": "{\"latitude\":10.81878,\"longitude\":106.78036}"
        });
        let (_, loc_payload, _) =
            parse_rich_card("chat.location.new", Some(&loc_without_href)).expect("location");
        let RichCardPayload::Location(loc) = loc_payload else {
            panic!("expected location");
        };
        assert_eq!(
            loc.href.as_deref(),
            Some("https://www.google.com/maps?q=10.818780,106.780360")
        );
    }
}
