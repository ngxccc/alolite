use crate::common::error::{CoreErrorCode, CoreErrorReason, TypedCoreError};
use crate::protocol::wire::{
    error_text, next_client_message_id, obj, require_login, strip_group_prefix, ActionAck,
    SendMessageReceipt, WireData,
};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::model::{serialize_mention_info, OutgoingMention};
use super::stickers::send_sticker_with_client_id;
use super::threads::ChatMessage;
use crate::clock::now_ms;
use crate::protocol::registry;
use crate::protocol::session::{Session, SessionError};

fn split_closing_rtf_delim<'a>(after: &'a str, delim: &str) -> Option<(&'a str, &'a str)> {
    let mut offset = 0usize;
    while let Some(slice) = after.get(offset..) {
        let rel = slice.find(delim)?;
        let idx = offset + rel;
        if delim == "*" && after.get(idx + 1..).is_some_and(|s| s.starts_with('*')) {
            offset = idx + 2;
            continue;
        }
        if idx > 0 {
            let inner = after.get(..idx)?;
            let tail = after.get(idx + delim.len()..)?;
            return Some((inner, tail));
        }
        offset = idx + delim.len();
    }
    None
}

fn split_leading_url_token(rest: &str) -> Option<(&str, &str)> {
    if !(rest.starts_with("http://") || rest.starts_with("https://")) {
        return None;
    }
    let end = rest
        .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\''))
        .unwrap_or(rest.len());
    if end < 10 {
        return None;
    }
    rest.split_at_checked(end)
}

const MAX_OUTBOUND_RTF_DEPTH: usize = 4;

fn push_rtf_emitted(slice: &str, out: &mut String, cur: &mut usize, map: &mut Vec<usize>) {
    out.push_str(slice);
    for _ in slice.encode_utf16() {
        map.push(*cur);
        *cur += 1;
    }
}

fn push_rtf_stripped(slice: &str, cur: usize, map: &mut Vec<usize>) {
    for _ in slice.encode_utf16() {
        map.push(cur);
    }
}

fn extract_inline_rtf_spans(
    input: &str,
    depth: usize,
    out_text: &mut String,
    clean_u16: &mut usize,
    raw_to_clean_u16: &mut Vec<usize>,
    styles: &mut Vec<Value>,
) {
    let mut rest = input;
    while !rest.is_empty() {
        let prev_is_alnum = out_text
            .chars()
            .next_back()
            .is_some_and(|c| c.is_ascii_alphanumeric());
        if !prev_is_alnum {
            if let Some((url_tok, tail)) = split_leading_url_token(rest) {
                push_rtf_emitted(url_tok, out_text, clean_u16, raw_to_clean_u16);
                rest = tail;
                continue;
            }
        }

        if let Some(after) = rest.strip_prefix('`') {
            if let Some((inner, tail)) = split_closing_rtf_delim(after, "`") {
                if !inner.is_empty() && !inner.contains('\n') {
                    push_rtf_stripped("`", *clean_u16, raw_to_clean_u16);
                    push_rtf_emitted(inner, out_text, clean_u16, raw_to_clean_u16);
                    push_rtf_stripped("`", *clean_u16, raw_to_clean_u16);
                    rest = tail;
                    continue;
                }
            }
        }

        let mut matched_span = false;
        if depth < MAX_OUTBOUND_RTF_DEPTH {
            if let Some(after_prefix) = rest.strip_prefix("[size=") {
                if let Some((size_str, after_open)) = after_prefix.split_once(']') {
                    if let Ok(px) = size_str.parse::<u32>() {
                        if (10..=36).contains(&px) {
                            if let Some((inner, tail)) =
                                split_closing_rtf_delim(after_open, "[/size]")
                            {
                                if !inner.is_empty() && !inner.contains('\n') {
                                    let span_start = *clean_u16;
                                    let open_tag = format!("[size={size_str}]");
                                    push_rtf_stripped(&open_tag, *clean_u16, raw_to_clean_u16);
                                    extract_inline_rtf_spans(
                                        inner,
                                        depth + 1,
                                        out_text,
                                        clean_u16,
                                        raw_to_clean_u16,
                                        styles,
                                    );
                                    let span_len = clean_u16.saturating_sub(span_start);
                                    push_rtf_stripped("[/size]", *clean_u16, raw_to_clean_u16);
                                    if span_len > 0 {
                                        styles.push(json!({
                                            "start": span_start,
                                            "len": span_len,
                                            "st": format!("f_{px}"),
                                        }));
                                    }
                                    rest = tail;
                                    continue;
                                }
                            }
                        }
                    }
                }
            }
            if let Some(after_prefix) = rest.strip_prefix("[color=") {
                if let Some((hex, after_open)) = after_prefix.split_once(']') {
                    if hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                        if let Some((inner, tail)) = split_closing_rtf_delim(after_open, "[/color]")
                        {
                            if !inner.is_empty() && !inner.contains('\n') {
                                let span_start = *clean_u16;
                                let open_tag = format!("[color={hex}]");
                                push_rtf_stripped(&open_tag, *clean_u16, raw_to_clean_u16);
                                extract_inline_rtf_spans(
                                    inner,
                                    depth + 1,
                                    out_text,
                                    clean_u16,
                                    raw_to_clean_u16,
                                    styles,
                                );
                                let span_len = clean_u16.saturating_sub(span_start);
                                push_rtf_stripped("[/color]", *clean_u16, raw_to_clean_u16);
                                if span_len > 0 {
                                    styles.push(json!({
                                        "start": span_start,
                                        "len": span_len,
                                        "st": format!("c_{}", hex.to_ascii_lowercase()),
                                    }));
                                }
                                rest = tail;
                                continue;
                            }
                        }
                    }
                }
            }
            for (delim, st_tag) in [
                ("***", "b,i"),
                ("**", "b"),
                ("__", "u"),
                ("~~", "s"),
                ("*", "i"),
            ] {
                if let Some(after) = rest.strip_prefix(delim) {
                    if delim == "*" && after.starts_with('*') {
                        continue;
                    }
                    if let Some((inner, tail)) = split_closing_rtf_delim(after, delim) {
                        let invalid_ws = matches!(delim, "*" | "***")
                            && (inner.starts_with(char::is_whitespace)
                                || inner.ends_with(char::is_whitespace));
                        if !inner.is_empty() && !inner.contains('\n') && !invalid_ws {
                            let span_start = *clean_u16;
                            push_rtf_stripped(delim, *clean_u16, raw_to_clean_u16);
                            let nested_depth = if delim == "***" { depth + 2 } else { depth + 1 };
                            extract_inline_rtf_spans(
                                inner,
                                nested_depth,
                                out_text,
                                clean_u16,
                                raw_to_clean_u16,
                                styles,
                            );
                            let span_len = clean_u16.saturating_sub(span_start);
                            push_rtf_stripped(delim, *clean_u16, raw_to_clean_u16);
                            if span_len > 0 {
                                styles.push(json!({
                                    "start": span_start,
                                    "len": span_len,
                                    "st": st_tag,
                                }));
                            }
                            rest = tail;
                            matched_span = true;
                            break;
                        }
                    }
                }
            }
        }
        if matched_span {
            continue;
        }
        let mut chars = rest.chars();
        if let Some(ch) = chars.next() {
            let mut buf = [0u8; 4];
            push_rtf_emitted(
                ch.encode_utf8(&mut buf),
                out_text,
                clean_u16,
                raw_to_clean_u16,
            );
            rest = chars.as_str();
        } else {
            break;
        }
    }
}

pub fn extract_zalo_rtf_text_properties_with_mentions(
    raw: &str,
    mentions: &[OutgoingMention],
) -> (String, Option<String>, Vec<OutgoingMention>) {
    let mut out_text = String::with_capacity(raw.len());
    let mut styles: Vec<Value> = Vec::new();
    let mut clean_u16 = 0usize;
    let mut raw_to_clean_u16: Vec<usize> = Vec::with_capacity(raw.len() + 1);

    let push_emitted = |slice: &str, out: &mut String, cur: &mut usize, map: &mut Vec<usize>| {
        out.push_str(slice);
        for _ in slice.encode_utf16() {
            map.push(*cur);
            *cur += 1;
        }
    };
    let push_stripped = |slice: &str, cur: usize, map: &mut Vec<usize>| {
        for _ in slice.encode_utf16() {
            map.push(cur);
        }
    };

    for (line_idx, raw_line) in raw.split('\n').enumerate() {
        if line_idx > 0 {
            push_emitted("\n", &mut out_text, &mut clean_u16, &mut raw_to_clean_u16);
        }
        let mut line = raw_line;
        let mut line_tags: Vec<String> = Vec::new();
        if let Some(after_ind) = line.strip_prefix("[ind=") {
            if let Some((ind_str, after_open)) = after_ind.split_once(']') {
                if let Ok(ind_val) = ind_str.parse::<u32>() {
                    if (10..=50).contains(&ind_val) {
                        let prefix = format!("[ind={ind_str}]");
                        push_stripped(&prefix, clean_u16, &mut raw_to_clean_u16);
                        line = after_open;
                        line_tags.push(format!("ind_{ind_val}"));
                    }
                }
            }
        }
        if let Some(rest) = line.strip_prefix("### ") {
            push_stripped("### ", clean_u16, &mut raw_to_clean_u16);
            line = rest;
            line_tags.push("b".to_string());
            line_tags.push("f_16".to_string());
        } else if let Some(rest) = line.strip_prefix("## ") {
            push_stripped("## ", clean_u16, &mut raw_to_clean_u16);
            line = rest;
            line_tags.push("b".to_string());
            line_tags.push("f_18".to_string());
        } else if let Some(rest) = line.strip_prefix("# ") {
            push_stripped("# ", clean_u16, &mut raw_to_clean_u16);
            line = rest;
            line_tags.push("b".to_string());
            line_tags.push("f_18".to_string());
        } else if let Some(rest) = line.strip_prefix("- ") {
            push_stripped("- ", clean_u16, &mut raw_to_clean_u16);
            line = rest;
            line_tags.push("lst_1".to_string());
        } else if let Some(rest) = line.strip_prefix("* ") {
            push_stripped("* ", clean_u16, &mut raw_to_clean_u16);
            line = rest;
            line_tags.push("lst_1".to_string());
        } else if let Some(rest) = line.strip_prefix("1. ") {
            push_stripped("1. ", clean_u16, &mut raw_to_clean_u16);
            line = rest;
            line_tags.push("lst_2".to_string());
        }

        let line_start_u16 = clean_u16;
        extract_inline_rtf_spans(
            line,
            0,
            &mut out_text,
            &mut clean_u16,
            &mut raw_to_clean_u16,
            &mut styles,
        );
        let line_len_u16 = clean_u16.saturating_sub(line_start_u16);
        if !line_tags.is_empty() && line_len_u16 > 0 {
            styles.push(json!({
                "start": line_start_u16,
                "len": line_len_u16,
                "st": line_tags.join(","),
            }));
        }
    }
    raw_to_clean_u16.push(clean_u16);

    if styles.is_empty() {
        (raw.to_string(), None, mentions.to_vec())
    } else {
        let max_idx = raw_to_clean_u16.len().saturating_sub(1);
        let remapped_mentions: Vec<OutgoingMention> = mentions
            .iter()
            .map(|m| {
                let raw_start = (m.pos as usize).min(max_idx);
                let raw_end = raw_start.saturating_add(m.len as usize).min(max_idx);
                let new_start = raw_to_clean_u16[raw_start];
                let new_end = raw_to_clean_u16[raw_end];
                OutgoingMention {
                    pos: u32::try_from(new_start).unwrap_or(m.pos),
                    len: u32::try_from(new_end.saturating_sub(new_start)).unwrap_or(m.len),
                    uid: m.uid.clone(),
                    mention_type: m.mention_type,
                }
            })
            .collect();
        let prop_str = json!({
            "styles": styles,
            "ver": 0,
        })
        .to_string();
        (out_text, Some(prop_str), remapped_mentions)
    }
}

pub fn extract_zalo_rtf_text_properties(raw: &str) -> (String, Option<String>) {
    let (clean, props, _) = extract_zalo_rtf_text_properties_with_mentions(raw, &[]);
    (clean, props)
}

/// Incoming `rtf` rich-text payload; style `start`/`len` offsets are UTF-16 code units.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RtfParamsWireData {
    #[serde(rename = "styles")]
    pub styles: Option<Vec<Value>>,
}

impl RtfParamsWireData {
    pub fn parse(params_str: &str) -> Option<Self> {
        serde_json::from_str(params_str.trim()).ok()
    }

    pub fn styles(&self) -> &[Value] {
        self.styles.as_deref().unwrap_or_default()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RtfStyleWireData {
    #[serde(rename = "start")]
    pub start: Option<Value>,
    #[serde(rename = "len")]
    pub len: Option<Value>,
    #[serde(rename = "st")]
    pub style: Option<Value>,
}

impl RtfStyleWireData {
    pub fn span(&self) -> Option<(usize, usize, String)> {
        let start = self.start.as_ref()?.as_u64()? as usize;
        let len = self.len.as_ref()?.as_u64()? as usize;
        let style = self.style.as_ref()?.as_str()?.to_string();
        Some((start, len, style))
    }
}

pub(super) fn format_incoming_zalo_rtf(title: &str, params_str: &str) -> String {
    let Some(params) = RtfParamsWireData::parse(params_str) else {
        return title.to_string();
    };
    let styles = params.styles();
    if styles.is_empty() {
        return title.to_string();
    }
    let u16_units: Vec<u16> = title.encode_utf16().collect();
    let raw_spans: Vec<(usize, usize, String)> = styles
        .iter()
        .filter_map(|s| {
            let (start, len, st) = RtfStyleWireData::from_value(s).span()?;
            let end = start.checked_add(len)?;
            (len > 0 && end <= u16_units.len()).then_some((start, end, st))
        })
        .collect();
    if raw_spans.is_empty() {
        return title.to_string();
    }
    let mut boundaries = std::collections::BTreeSet::new();
    boundaries.insert(0usize);
    boundaries.insert(u16_units.len());
    for &(s, e, _) in &raw_spans {
        boundaries.insert(s);
        boundaries.insert(e);
    }
    let points: Vec<usize> = boundaries.into_iter().collect();
    let mut out = String::with_capacity(title.len() + raw_spans.len() * 4);
    let mut emitted_line_prefix_at: Option<usize> = None;
    for pair in points.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if a >= b {
            continue;
        }
        let Some(slice) = u16_units.get(a..b) else {
            continue;
        };
        let is_line_start = a == 0 || u16_units.get(a.saturating_sub(1)) == Some(&(b'\n' as u16));
        if is_line_start && emitted_line_prefix_at != Some(a) {
            emitted_line_prefix_at = Some(a);
            let mut indent_val: Option<&str> = None;
            let mut list_prefix: Option<&str> = None;
            for (s, e, st) in &raw_spans {
                if *s == a && *e >= b {
                    for tag in st.split(',').map(str::trim) {
                        if let Some(ind) = tag.strip_prefix("ind_") {
                            if !ind.is_empty() && ind.bytes().all(|c| c.is_ascii_digit()) {
                                indent_val = Some(ind);
                            }
                        } else if tag == "lst_1" {
                            list_prefix = Some("- ");
                        } else if tag == "lst_2" {
                            list_prefix = Some("1. ");
                        }
                    }
                }
            }
            if let Some(ind) = indent_val {
                out.push_str("[ind=");
                out.push_str(ind);
                out.push(']');
            }
            if let Some(lp) = list_prefix {
                out.push_str(lp);
            }
        }

        let mut is_bold = false;
        let mut is_italic = false;
        let mut is_under = false;
        let mut is_strike = false;
        let mut size_px: Option<&str> = None;
        let mut color_hex: Option<&str> = None;
        for (s, e, st) in &raw_spans {
            if *s <= a && b <= *e {
                for tag in st.split(',').map(str::trim) {
                    if tag == "b" {
                        is_bold = true;
                    } else if tag == "i" {
                        is_italic = true;
                    } else if tag == "u" {
                        is_under = true;
                    } else if tag == "s" {
                        is_strike = true;
                    } else if let Some(px) = tag.strip_prefix("f_") {
                        if !px.is_empty() && px.bytes().all(|c| c.is_ascii_digit()) {
                            size_px = Some(px);
                        }
                    } else if let Some(hex) = tag.strip_prefix("c_") {
                        if hex.len() == 6 && hex.bytes().all(|c| c.is_ascii_hexdigit()) {
                            color_hex = Some(hex);
                        }
                    }
                }
            }
        }
        let mut wrapped = String::from_utf16_lossy(slice);
        if is_italic {
            wrapped = format!("*{wrapped}*");
        }
        if is_bold {
            wrapped = format!("**{wrapped}**");
        }
        if is_under {
            wrapped = format!("__{wrapped}__");
        }
        if is_strike {
            wrapped = format!("~~{wrapped}~~");
        }
        if let Some(hex) = color_hex {
            wrapped = format!("[color={hex}]{wrapped}[/color]");
        }
        if let Some(px) = size_px {
            wrapped = format!("[size={px}]{wrapped}[/size]");
        }
        out.push_str(&wrapped);
    }
    out
}

fn check_session_error(resp: &Value) -> Result<()> {
    let env = crate::protocol::wire::ErrorEnvelopeWireData::parse(resp);
    if let Some(code) = env.code_opt() {
        if code != 0 {
            return Err(SessionError::new(code, error_text(env.message())).into());
        }
    }
    Ok(())
}

pub async fn send_message(s: &Session, to_id: &str, text: &str) -> Result<SendMessageReceipt> {
    send_message_with_client_id(s, to_id, text, next_client_message_id()).await
}

/// Send a 1-1 text message preserving caller-supplied `clientId` (`INV-4`).
pub async fn send_message_with_client_id(
    s: &Session,
    to_id: &str,
    text: &str,
    now: u64,
) -> Result<SendMessageReceipt> {
    require_login(s)?;
    let (clean_text, text_props_opt) = extract_zalo_rtf_text_properties(text);
    let mut body = obj(&[
        ("toid", json!(to_id)),
        ("message", json!(clean_text)),
        ("clientId", json!(now)),
        ("imei", json!(s.imei)),
    ]);
    if let (Some(tp), Some(map)) = (text_props_opt, body.as_object_mut()) {
        map.insert("textProperties".into(), json!(tp));
    }
    let resp = s.api_post(registry::message::SMS, Some(&body)).await?;
    check_session_error(&resp)?;
    Ok(SendMessageReceipt::from_wire(&resp))
}

pub async fn send_group_message(s: &Session, grid: &str, text: &str) -> Result<SendMessageReceipt> {
    send_group_message_with_client_id(s, grid, text, next_client_message_id()).await
}

/// Send a group text message preserving caller-supplied `clientId` (`INV-4`).
pub async fn send_group_message_with_client_id(
    s: &Session,
    grid: &str,
    text: &str,
    now: u64,
) -> Result<SendMessageReceipt> {
    require_login(s)?;
    let clean_grid = strip_group_prefix(grid);
    let (clean_text, text_props_opt) = extract_zalo_rtf_text_properties(text);
    let mut body = obj(&[
        ("grid", json!(clean_grid)),
        ("message", json!(clean_text)),
        ("clientId", json!(now)),
        ("imei", json!(s.imei)),
        ("visibility", json!(0)),
    ]);
    if let (Some(tp), Some(map)) = (text_props_opt, body.as_object_mut()) {
        map.insert("textProperties".into(), json!(tp));
    }
    let resp = s.api_post(registry::group::SEND_MSG, Some(&body)).await?;
    check_session_error(&resp)?;
    Ok(SendMessageReceipt::from_wire(&resp))
}

/// Route group text with mentions to `/api/group/mention` (`11198`), or plain `SEND_MSG` when empty.
pub async fn send_group_message_with_mentions(
    s: &Session,
    grid: &str,
    text: &str,
    mentions: &[OutgoingMention],
    now: u64,
) -> Result<SendMessageReceipt> {
    let (clean_text, text_props_opt, remapped_mentions) =
        extract_zalo_rtf_text_properties_with_mentions(text, mentions);
    let Some(mention_info) = serialize_mention_info(&remapped_mentions) else {
        return send_group_message_with_client_id(s, grid, text, now).await;
    };
    require_login(s)?;
    let clean_grid = strip_group_prefix(grid);
    let mut body = obj(&[
        ("grid", json!(clean_grid)),
        ("message", json!(clean_text)),
        ("clientId", json!(now)),
        ("mentionInfo", json!(mention_info)),
        ("language", json!("vi")),
        ("visibility", json!(0)),
        ("imei", json!(s.imei)),
    ]);
    if let (Some(tp), Some(map)) = (text_props_opt, body.as_object_mut()) {
        map.insert("textProperties".into(), json!(tp));
    }
    let resp = s.api_post(registry::group::MENTION, Some(&body)).await?;
    check_session_error(&resp)?;
    Ok(SendMessageReceipt::from_wire(&resp))
}

/// Send a quote/reply message, falling back to plain text if the quote is rejected.
pub async fn send_quote_message(
    s: &Session,
    to_id: &str,
    text: &str,
    quoted: &ChatMessage,
    is_group: bool,
) -> Result<SendMessageReceipt> {
    send_quote_message_with_client_id(s, to_id, text, quoted, is_group, next_client_message_id())
        .await
}

/// Send a quote/reply message preserving `clientId`, falling back to plain text on quote failure.
pub async fn send_quote_message_with_client_id(
    s: &Session,
    to_id: &str,
    text: &str,
    quoted: &ChatMessage,
    is_group: bool,
    now: u64,
) -> Result<SendMessageReceipt> {
    send_quote_message_with_mentions(s, to_id, text, quoted, is_group, &[], now).await
}

/// Send a quote/reply message with optional group `mentionInfo`, preserving mentions on fallback.
pub async fn send_quote_message_with_mentions(
    s: &Session,
    to_id: &str,
    text: &str,
    quoted: &ChatMessage,
    is_group: bool,
    mentions: &[OutgoingMention],
    now: u64,
) -> Result<SendMessageReceipt> {
    let login = require_login(s)?;
    let my_uid = login.uin.as_str();
    let qmsg_owner = if quoted.is_outgoing {
        my_uid
    } else if !quoted.sender.is_empty() && quoted.sender.chars().all(|c| c.is_ascii_digit()) {
        quoted.sender.as_str()
    } else if !is_group {
        to_id
    } else {
        "0"
    };

    let qmsg_id_num = quoted
        .id
        .trim()
        .parse::<u64>()
        .ok()
        .or_else(|| {
            quoted
                .wire_ref
                .server_id
                .as_ref()
                .and_then(|v| v.as_u64().or_else(|| v.as_str()?.trim().parse().ok()))
        })
        .unwrap_or_else(|| now.saturating_sub(1000));
    let qmsg_ts = if quoted.ts > 0 {
        quoted.ts as u64
    } else {
        now.saturating_sub(1000)
    };
    let qmsg_cli_id = quoted
        .client_message_id
        .trim()
        .parse::<u64>()
        .ok()
        .or_else(|| {
            quoted
                .wire_ref
                .client_id
                .as_ref()
                .and_then(|v| v.as_u64().or_else(|| v.as_str()?.trim().parse().ok()))
        })
        .unwrap_or(qmsg_ts);

    let quote_res: Result<Value> = async {
        if quoted.id.starts_with("out_") || quoted.id.starts_with("local_") || quoted.id.is_empty()
        {
            anyhow::bail!("local quote id");
        }
        let (clean_text, text_props_opt, remapped_mentions) =
            extract_zalo_rtf_text_properties_with_mentions(text, mentions);
        if is_group {
            let clean_grid = strip_group_prefix(to_id);
            let mut body = obj(&[
                ("grid", json!(clean_grid)),
                ("message", json!(clean_text)),
                ("clientId", json!(now)),
                ("language", json!("vi")),
                ("qmsgOwner", json!(qmsg_owner)),
                ("qmsgId", json!(qmsg_id_num)),
                ("qmsgCliId", json!(qmsg_cli_id)),
                ("qmsgType", json!(1)),
                ("qmsg", json!(quoted.text)),
                ("qmsgTs", json!(qmsg_ts)),
                ("visibility", json!(0)),
                ("ttl", json!(0)),
                ("imei", json!(s.imei)),
                ("zsource", json!(101)),
            ]);
            if let (Some(tp), Some(map)) = (text_props_opt, body.as_object_mut()) {
                map.insert("textProperties".into(), json!(tp));
            }
            if let (Some(mention_info), Some(map)) = (
                serialize_mention_info(&remapped_mentions),
                body.as_object_mut(),
            ) {
                map.insert("mentionInfo".into(), json!(mention_info));
            }
            let resp = s.api_post(registry::group::QUOTE, Some(&body)).await?;
            if crate::protocol::wire::ErrorEnvelopeWireData::parse(&resp).code() != 0 {
                anyhow::bail!("quote error");
            }
            Ok(resp)
        } else {
            let mut body = obj(&[
                ("toid", json!(to_id)),
                ("message", json!(clean_text)),
                ("clientId", json!(now)),
                ("qmsgOwner", json!(qmsg_owner)),
                ("qmsgId", json!(qmsg_id_num)),
                ("qmsgCliId", json!(qmsg_cli_id)),
                ("qmsgType", json!(1)),
                ("qmsgTs", json!(qmsg_ts)),
                ("qmsg", json!(quoted.text)),
                ("imei", json!(s.imei)),
                ("ttl", json!(0)),
                ("zsource", json!(101)),
            ]);
            if let (Some(tp), Some(map)) = (text_props_opt, body.as_object_mut()) {
                map.insert("textProperties".into(), json!(tp));
            }
            let resp = s.api_post(registry::message::QUOTE, Some(&body)).await?;
            if crate::protocol::wire::ErrorEnvelopeWireData::parse(&resp).code() != 0 {
                anyhow::bail!("quote error");
            }
            Ok(resp)
        }
    }
    .await;

    match quote_res {
        Ok(r) => Ok(SendMessageReceipt::from_wire(&r)),
        Err(_) => {
            if is_group {
                send_group_message_with_mentions(s, to_id, text, mentions, now).await
            } else {
                send_message_with_client_id(s, to_id, text, now).await
            }
        }
    }
}

pub async fn forward_message(
    s: &Session,
    target_id: &str,
    target_is_group: bool,
    msg: &ChatMessage,
) -> Result<SendMessageReceipt> {
    forward_message_with_client_id(s, target_id, target_is_group, msg, next_client_message_id())
        .await
}

pub async fn forward_message_with_client_id(
    s: &Session,
    target_id: &str,
    target_is_group: bool,
    msg: &ChatMessage,
    now: u64,
) -> Result<SendMessageReceipt> {
    if msg.is_oa() {
        return Err(TypedCoreError::with_reason(
            CoreErrorCode::InvalidInput,
            CoreErrorReason::ForwardOaUnsupported,
            "forwarding Official Account (OA) messages is not supported",
        )
        .into());
    }
    if let Some(sid) = msg.sticker_id.filter(|&id| id > 0) {
        let cid = msg.sticker_cate_id.unwrap_or(0);
        let stype = msg.sticker_type.unwrap_or(7);
        return send_sticker_with_client_id(s, target_id, sid, cid, stype, target_is_group, now)
            .await;
    }
    if target_is_group {
        send_group_message_with_client_id(s, target_id, &msg.text, now).await
    } else {
        send_message_with_client_id(s, target_id, &msg.text, now).await
    }
}

pub async fn send_contact_card(
    s: &Session,
    conv_id: &str,
    is_group: bool,
    contact_id: &str,
    qr_code_url: Option<&str>,
    phone: Option<&str>,
) -> Result<(SendMessageReceipt, String)> {
    let clean_contact = contact_id.trim();
    let mut resolved_qr = qr_code_url
        .and_then(crate::protocol::messaging::cards::sanitize_http_url)
        .unwrap_or_default();
    if resolved_qr.is_empty() && !clean_contact.is_empty() {
        let qr_req = json!({ "fids": [clean_contact] });
        if let Ok(qr_resp) = s
            .api_post(
                crate::protocol::registry::social::FRIEND_MGET_QR,
                Some(&qr_req),
            )
            .await
        {
            if let Some(qr_map) = crate::protocol::wire::unwrap_data(&qr_resp).as_object() {
                if let Some(url) = qr_map
                    .get(clean_contact)
                    .and_then(|v| v.as_str())
                    .and_then(crate::protocol::messaging::cards::sanitize_http_url)
                {
                    resolved_qr = url;
                }
            }
        }
    }
    let client_id = crate::protocol::wire::next_client_message_id();
    let (spec, params) = crate::protocol::messaging::cards::build_send_contact_card_payload(
        conv_id,
        is_group,
        clean_contact,
        &resolved_qr,
        phone,
        &s.imei,
        client_id,
    )?;
    let resp = s.api_post(spec, Some(&params)).await?;
    Ok((SendMessageReceipt::from_wire(&resp), resolved_qr))
}

pub async fn send_bank_card(
    s: &Session,
    conv_id: &str,
    is_group: bool,
    card: &crate::protocol::messaging::cards::BankCardPayload,
) -> Result<SendMessageReceipt> {
    let msg_id = crate::protocol::wire::next_client_message_id();
    let params = crate::protocol::messaging::cards::build_send_bank_card_payload(
        conv_id, is_group, card, msg_id, msg_id,
    )?;
    let resp = s
        .api_post(crate::protocol::registry::transfer::CARD, Some(&params))
        .await?;
    Ok(SendMessageReceipt::from_wire(&resp))
}

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize, specta::Type,
)]
pub enum MessageDeleteTarget {
    #[default]
    ForMe,
    GroupAdmin,
}

impl MessageDeleteTarget {
    pub fn only_me_flag(self) -> u8 {
        match self {
            Self::ForMe => 1,
            Self::GroupAdmin => 0,
        }
    }
}

pub fn build_delete_message_payload(
    login_uin: &str,
    imei: &str,
    to_id: &str,
    is_group: bool,
    msg: &ChatMessage,
    target: MessageDeleteTarget,
    req_cli_msg_id: u64,
) -> Result<(registry::CommandSpec, Value)> {
    if target == MessageDeleteTarget::GroupAdmin {
        if !is_group {
            return Err(TypedCoreError::with_reason(
                CoreErrorCode::InvalidInput,
                CoreErrorReason::GroupAdminDeleteRequiresGroup,
                "group admin delete is only valid for group chats",
            )
            .into());
        }
        if msg.is_recalled_message() {
            return Err(TypedCoreError::with_reason(
                CoreErrorCode::InvalidInput,
                CoreErrorReason::GroupAdminDeleteRecalledUnsupported,
                "cannot delete a recalled message as group admin",
            )
            .into());
        }
    }

    let dest_id = if is_group {
        strip_group_prefix(to_id).trim()
    } else {
        to_id.trim()
    };
    let is_numeric_uid = |s: &str| {
        let t = s.trim();
        !t.is_empty() && t != "0" && t.chars().all(|c| c.is_ascii_digit())
    };
    let wire_sender_uid = ["uidFrom", "fromUid", "fromId", "senderId"]
        .iter()
        .find_map(|key| {
            msg.wire_ref
                .fields
                .get(*key)
                .and_then(|v| match v {
                    Value::String(s) => Some(s.trim().to_string()),
                    Value::Number(n) => Some(n.to_string()),
                    _ => None,
                })
                .filter(|s| is_numeric_uid(s))
        });
    let owner_id_owned: String;
    let owner_id = if msg.is_outgoing {
        login_uin.trim()
    } else if !is_group {
        dest_id
    } else if let Some(uid) = msg
        .sender_id
        .as_deref()
        .map(str::trim)
        .filter(|uid| is_numeric_uid(uid))
    {
        uid
    } else if let Some(uid) = wire_sender_uid {
        owner_id_owned = uid;
        owner_id_owned.as_str()
    } else if is_numeric_uid(&msg.sender) {
        msg.sender.trim()
    } else if let Some(uid) = msg
        .sender_id
        .as_deref()
        .map(str::trim)
        .filter(|uid| !uid.is_empty())
    {
        uid
    } else {
        msg.sender.trim()
    };
    let wire_cli_id = ["cliMsgId", "clientId", "client_message_id"]
        .iter()
        .find_map(|key| {
            msg.wire_ref.fields.get(*key).and_then(|v| match v {
                Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
                Value::Number(n) => Some(n.to_string()),
                _ => None,
            })
        });
    let cli_id = if !msg.client_message_id.trim().is_empty() {
        msg.client_message_id.trim().to_string()
    } else if let Some(cid) = wire_cli_id {
        cid
    } else if msg.ts > 0 {
        msg.ts.to_string()
    } else {
        req_cli_msg_id.to_string()
    };

    let msgs_arr = json!([{
        "cliMsgId": cli_id,
        "globalMsgId": msg.id,
        "ownerId": owner_id,
        "destId": dest_id
    }]);

    let only_me = target.only_me_flag();
    if is_group {
        let body = obj(&[
            ("grid", json!(dest_id)),
            ("cliMsgId", json!(req_cli_msg_id)),
            ("msgs", msgs_arr),
            ("onlyMe", json!(only_me)),
        ]);
        Ok((registry::group::DELETE_MSG, body))
    } else {
        let body = obj(&[
            ("toid", json!(dest_id)),
            ("cliMsgId", json!(req_cli_msg_id)),
            ("msgs", msgs_arr),
            ("onlyMe", json!(only_me)),
            ("imei", json!(imei)),
        ]);
        Ok((registry::message::DELETE, body))
    }
}

pub async fn delete_message(
    s: &Session,
    to_id: &str,
    is_group: bool,
    msg: &ChatMessage,
    target: MessageDeleteTarget,
) -> Result<ActionAck> {
    let login = require_login(s)?;
    let now = now_ms();
    let (cmd, body) =
        build_delete_message_payload(&login.uin, &s.imei, to_id, is_group, msg, target, now)?;
    let dec = s.api_post(cmd, Some(&body)).await?;
    let mut ack = ActionAck::from_wire(&dec);
    if ack.is_ok() {
        if let Some(status) = crate::protocol::wire::unwrap_data(&dec)
            .get("status")
            .and_then(Value::as_i64)
            .filter(|code| *code != 0)
        {
            ack.error_code = Some(status);
            if ack.error_message.is_none() {
                ack.error_message = Some(format!("delete_message status {status}"));
            }
        }
    }
    Ok(ack)
}

pub async fn delete_message_for_me(
    s: &Session,
    to_id: &str,
    is_group: bool,
    msg: &ChatMessage,
) -> Result<ActionAck> {
    delete_message(s, to_id, is_group, msg, MessageDeleteTarget::ForMe).await
}

pub async fn recall_message(
    s: &Session,
    to_id: &str,
    is_group: bool,
    msg: &ChatMessage,
) -> Result<ActionAck> {
    require_login(s)?;
    let now = now_ms();
    let cli_id = if msg.ts > 0 {
        msg.ts.to_string()
    } else {
        now.to_string()
    };

    if is_group {
        let clean_grid = strip_group_prefix(to_id);
        let body = obj(&[
            ("msgId", json!(msg.id)),
            ("grid", json!(clean_grid)),
            ("clientId", json!(now)),
            ("visibility", json!(0)),
            ("cliMsgIdUndo", json!(cli_id)),
            ("imei", json!(s.imei)),
        ]);
        let dec = s.api_post(registry::group::UNDO_MSG, Some(&body)).await?;
        Ok(ActionAck::from_wire(&dec))
    } else {
        let body = obj(&[
            ("msgId", json!(msg.id)),
            ("toid", json!(to_id)),
            ("clientId", json!(now)),
            ("cliMsgIdUndo", json!(cli_id)),
        ]);
        let dec = s.api_post(registry::message::UNDO, Some(&body)).await?;
        Ok(ActionAck::from_wire(&dec))
    }
}

/// No-ops with `ActionAck::ok()` when Privacy Guard blocks typing indicators.
pub async fn send_typing_indicator(
    s: &Session,
    thread_id: &str,
    is_group: bool,
) -> Result<ActionAck> {
    require_login(s)?;
    if s.privacy.block_typing() {
        return Ok(ActionAck::ok());
    }
    let clean = strip_group_prefix(thread_id).trim_start_matches('u').trim();
    if clean.is_empty() {
        return Ok(ActionAck::ok());
    }
    let (spec, body) = if is_group {
        (
            registry::group::TYPING,
            json!({
                "grid": clean,
                "imei": s.imei,
            }),
        )
    } else {
        (
            registry::message::TYPING,
            json!({
                "toid": clean,
                "destType": 0,
                "imei": s.imei,
            }),
        )
    };
    let dec = s.api_post(spec, Some(&body)).await?;
    Ok(ActionAck::from_wire(&dec))
}

#[cfg(test)]
mod tests {
    use super::super::links::{send_link_message_with_client_id, LinkMetadata};
    use super::*;

    #[test]
    fn request_ids_are_unique_when_sends_share_a_clock_tick() {
        let ids: Vec<_> = (0..10_000).map(|_| next_client_message_id()).collect();
        assert!(ids.windows(2).all(|ids| ids[0] < ids[1]));
    }

    #[tokio::test]
    async fn request_client_id_survives_send_variants_and_fallbacks() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::time::Duration;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let host = format!("http://{}", listener.local_addr().unwrap());
        let fixture = std::thread::spawn(move || {
            let mut requests = Vec::new();
            for _ in 0..9 {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let mut headers = Vec::new();
                while !headers.ends_with(b"\r\n\r\n") {
                    let mut byte = [0];
                    stream.read_exact(&mut byte).unwrap();
                    headers.push(byte[0]);
                    assert!(headers.len() < 16_384);
                }
                let headers = String::from_utf8(headers).unwrap();
                let size: usize = headers
                    .lines()
                    .find_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        name.eq_ignore_ascii_case("content-length")
                            .then(|| value.trim().parse().unwrap())
                    })
                    .unwrap();
                let mut body = vec![0; size];
                stream.read_exact(&mut body).unwrap();
                let query = reqwest::Url::parse(&format!(
                    "http://fixture.invalid/?{}",
                    String::from_utf8(body).unwrap()
                ))
                .unwrap();
                let encrypted = query
                    .query_pairs()
                    .find(|(key, _)| key == "params")
                    .unwrap()
                    .1
                    .into_owned();
                let body: Value =
                    serde_json::from_str(&crate::crypto::decode_aes(&[7; 32], &encrypted).unwrap())
                        .unwrap();
                let path = headers
                    .lines()
                    .next()
                    .unwrap()
                    .split_whitespace()
                    .nth(1)
                    .unwrap()
                    .to_string();
                let fail = path.contains("/link?") || path.contains("/quote?");
                requests.push((path, body));
                let response = if fail {
                    r#"{"error_code":114}"#
                } else {
                    r#"{"error_code":0,"data":{"msgId":"server-a"}}"#
                };
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}",
                    response.len(),
                    response
                )
                .unwrap();
            }
            requests
        });
        let mut session = Session::new(
            crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        session.login = Some(crate::session::LoginInfo::default());
        session.secret_key = Some(vec![7; 32]);
        session.domains.chat = host.clone();
        session.domains.group = host;
        let client_id = 1_793_425_680_123;
        send_message_with_client_id(&session, "contact-1", "Text", client_id)
            .await
            .unwrap();
        send_group_message_with_client_id(&session, "group-1", "Text", client_id)
            .await
            .unwrap();
        send_link_message_with_client_id(
            &session,
            "contact-1",
            "Text",
            &LinkMetadata {
                url: "https://example.invalid/link".into(),
                title: "Title".into(),
                desc: String::new(),
                thumb: String::new(),
                src: String::new(),
            },
            false,
            client_id,
        )
        .await
        .unwrap();
        send_sticker_with_client_id(&session, "contact-1", 1, 2, 7, false, client_id)
            .await
            .unwrap();
        send_quote_message_with_client_id(
            &session,
            "contact-1",
            "Text",
            &ChatMessage {
                id: "server-quote".into(),
                ..Default::default()
            },
            false,
            client_id,
        )
        .await
        .unwrap();
        forward_message_with_client_id(
            &session,
            "contact-1",
            false,
            &ChatMessage {
                text: "Forward".into(),
                ..Default::default()
            },
            client_id,
        )
        .await
        .unwrap();
        forward_message_with_client_id(
            &session,
            "contact-1",
            false,
            &ChatMessage {
                sticker_id: Some(1),
                ..Default::default()
            },
            client_id,
        )
        .await
        .unwrap();
        let requests = fixture.join().unwrap();
        assert_eq!(requests.len(), 9);
        for (_, body) in requests {
            assert_eq!(body["clientId"], json!(client_id));
        }
    }

    #[tokio::test]
    async fn send_and_message_mutations_fail_over_on_404_and_decrypt() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::time::Duration;

        let spawn = |responses: Vec<(u16, String)>| {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let host = format!("http://{}", listener.local_addr().unwrap());
            let h = std::thread::spawn(move || {
                let mut paths = Vec::new();
                for (status, body) in responses {
                    let (mut stream, _) = listener.accept().unwrap();
                    stream
                        .set_read_timeout(Some(Duration::from_secs(3)))
                        .unwrap();
                    let mut raw = Vec::new();
                    while !raw.ends_with(b"\r\n\r\n") {
                        let mut b = [0u8];
                        stream.read_exact(&mut b).unwrap();
                        raw.push(b[0]);
                    }
                    let head = String::from_utf8(raw).unwrap();
                    let target = head
                        .lines()
                        .next()
                        .unwrap()
                        .split_whitespace()
                        .nth(1)
                        .unwrap()
                        .to_string();
                    let clen: usize = head
                        .lines()
                        .find_map(|l| {
                            let (k, v) = l.split_once(':')?;
                            k.eq_ignore_ascii_case("content-length")
                                .then(|| v.trim().parse().unwrap())
                        })
                        .unwrap_or(0);
                    if clen > 0 {
                        let mut buf = vec![0u8; clen];
                        stream.read_exact(&mut buf).unwrap();
                    }
                    paths.push(target);
                    let reason = if status == 404 { "Not Found" } else { "OK" };
                    write!(
                        stream,
                        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}",
                        body.len(),
                        body
                    )
                    .unwrap();
                }
                paths
            });
            (host, h)
        };

        let key = b"1234567890123456".to_vec();
        let ok_enc = serde_json::json!({
            "error_code": 0,
            "data": crate::crypto::encode_aes(&key, r#"{"error_code":0,"data":{"msgId":"m-1"}}"#).unwrap()
        })
        .to_string();

        let (bad_chat, bad_ch) = spawn(vec![(404, "missing".into())]);
        let (good_chat, good_ch) = spawn(vec![
            (200, ok_enc.clone()),
            (200, ok_enc.clone()),
            (200, ok_enc.clone()),
        ]);
        let (bad_group, bad_gh) = spawn(vec![(404, "missing".into())]);
        let (good_group, good_gh) = spawn(vec![(200, ok_enc.clone()), (200, ok_enc)]);

        let mut s = Session::new(
            crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        s.login = Some(crate::session::LoginInfo::default());
        s.secret_key = Some(key);
        s.domains.skip_builtin_candidates = true;
        s.domains.chat = bad_chat;
        s.domains
            .service_map_candidates
            .insert("chat".into(), vec![good_chat]);
        s.domains.group = bad_group;
        s.domains
            .service_map_candidates
            .insert("group".into(), vec![good_group]);

        let sample_msg = ChatMessage {
            id: "100".into(),
            ts: 1000,
            ..Default::default()
        };
        let r1 = send_message_with_client_id(&s, "u-1", "hi", 1001)
            .await
            .unwrap();
        assert_eq!(r1.msg_id, "m-1");
        assert!(delete_message_for_me(&s, "u-1", false, &sample_msg)
            .await
            .unwrap()
            .is_ok());
        assert!(recall_message(&s, "u-1", false, &sample_msg)
            .await
            .unwrap()
            .is_ok());

        let r2 = send_group_message_with_client_id(&s, "g9", "hi", 1002)
            .await
            .unwrap();
        assert_eq!(r2.msg_id, "m-1");
        assert!(recall_message(&s, "g9", true, &sample_msg)
            .await
            .unwrap()
            .is_ok());

        let _ = bad_ch.join().unwrap();
        let _ = bad_gh.join().unwrap();
        assert_eq!(good_ch.join().unwrap().len(), 3);
        assert_eq!(good_gh.join().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn group_mentions_route_to_mention_endpoint_and_attach_to_quote_and_link() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::time::Duration;

        use super::super::links::send_link_message_with_mentions;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let host = format!("http://{}", listener.local_addr().unwrap());
        let fixture = std::thread::spawn(move || {
            let mut requests = Vec::new();
            for _ in 0..3 {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let mut headers = Vec::new();
                while !headers.ends_with(b"\r\n\r\n") {
                    let mut byte = [0];
                    stream.read_exact(&mut byte).unwrap();
                    headers.push(byte[0]);
                }
                let headers = String::from_utf8(headers).unwrap();
                let size: usize = headers
                    .lines()
                    .find_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        name.eq_ignore_ascii_case("content-length")
                            .then(|| value.trim().parse().unwrap())
                    })
                    .unwrap();
                let mut body = vec![0; size];
                stream.read_exact(&mut body).unwrap();
                let query = reqwest::Url::parse(&format!(
                    "http://fixture.invalid/?{}",
                    String::from_utf8(body).unwrap()
                ))
                .unwrap();
                let encrypted = query
                    .query_pairs()
                    .find(|(key, _)| key == "params")
                    .unwrap()
                    .1
                    .into_owned();
                let body: Value =
                    serde_json::from_str(&crate::crypto::decode_aes(&[7; 32], &encrypted).unwrap())
                        .unwrap();
                let path = headers
                    .lines()
                    .next()
                    .unwrap()
                    .split_whitespace()
                    .nth(1)
                    .unwrap()
                    .to_string();
                requests.push((path, body));
                let response = r#"{"error_code":0,"data":{"msgId":"server-m1"}}"#;
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}",
                    response.len(),
                    response
                )
                .unwrap();
            }
            requests
        });

        let mut session = Session::new(
            crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .unwrap();
        session.login = Some(crate::session::LoginInfo::default());
        session.secret_key = Some(vec![7; 32]);
        session.domains.group = host.clone();
        session.domains.chat = host;

        let mentions = vec![
            OutgoingMention {
                pos: 0,
                len: 4,
                uid: "-1".into(),
                mention_type: 1,
            },
            OutgoingMention {
                pos: 5,
                len: 3,
                uid: "200002".into(),
                mention_type: 0,
            },
        ];

        send_group_message_with_mentions(&session, "group_99", "@all @An hop", &mentions, 5001)
            .await
            .unwrap();
        send_quote_message_with_mentions(
            &session,
            "group_99",
            "@all @An ok",
            &ChatMessage {
                id: "9001".into(),
                sender: "200002".into(),
                text: "orig".into(),
                ts: 1_700_000_000_000,
                ..Default::default()
            },
            true,
            &mentions,
            5002,
        )
        .await
        .unwrap();
        send_link_message_with_mentions(
            &session,
            "group_99",
            "@all @An https://example.com",
            &LinkMetadata {
                url: "https://example.com".into(),
                title: "Example".into(),
                desc: String::new(),
                thumb: String::new(),
                src: "example.com".into(),
            },
            true,
            &mentions,
            5003,
        )
        .await
        .unwrap();

        let requests = fixture.join().unwrap();
        assert_eq!(requests.len(), 3);
        assert!(requests[0].0.starts_with("/api/group/mention?"));
        assert!(requests[1].0.starts_with("/api/group/quote?"));
        assert!(requests[2].0.starts_with("/api/group/sendlink?"));
        let expected_info = serde_json::to_string(&mentions).unwrap();
        for (_, body) in &requests {
            assert_eq!(body["mentionInfo"], json!(expected_info));
            assert_eq!(body["grid"], json!("99"));
        }
    }

    #[tokio::test]
    async fn delete_message_for_me_sends_verified_1on1_and_group_payloads() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::time::Duration;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let host = format!("http://{}", listener.local_addr().unwrap());
        let key = b"1234567890123456".to_vec();
        let ok_enc = serde_json::json!({
            "error_code": 0,
            "data": crate::crypto::encode_aes(&key, r#"{"error_code":0,"data":{"status":0}}"#).unwrap()
        })
        .to_string();
        let bad_status_enc = serde_json::json!({
            "error_code": 0,
            "data": crate::crypto::encode_aes(&key, r#"{"error_code":0,"data":{"status":1}}"#).unwrap()
        })
        .to_string();

        let fixture = std::thread::spawn(move || {
            let mut captured = Vec::new();
            for i in 0..5 {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let mut headers = Vec::new();
                while !headers.ends_with(b"\r\n\r\n") {
                    let mut byte = [0];
                    stream.read_exact(&mut byte).unwrap();
                    headers.push(byte[0]);
                }
                let headers = String::from_utf8(headers).unwrap();
                let target = headers
                    .lines()
                    .next()
                    .unwrap()
                    .split_whitespace()
                    .nth(1)
                    .unwrap()
                    .to_string();
                let size: usize = headers
                    .lines()
                    .find_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        name.eq_ignore_ascii_case("content-length")
                            .then(|| value.trim().parse().unwrap())
                    })
                    .unwrap_or(0);
                let mut body = vec![0; size];
                if size > 0 {
                    stream.read_exact(&mut body).unwrap();
                }
                captured.push((target, String::from_utf8(body).unwrap()));
                let resp_body = if i == 4 { &bad_status_enc } else { &ok_enc };
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}",
                    resp_body.len(),
                    resp_body
                )
                .unwrap();
            }
            captured
        });

        let tmp_dir = tempfile::tempdir().unwrap();
        let mut s = Session::new(
            crate::common::data_dir::AppPaths::new(tmp_dir.path()),
            false,
            false,
        )
        .unwrap();
        let mut login = crate::session::LoginInfo::default();
        login.uin = "900001".into();
        s.login = Some(login);
        s.imei = "imei-test-81".into();
        s.secret_key = Some(key.clone());
        s.domains.skip_builtin_candidates = true;
        s.domains.chat = host.clone();
        s.domains.group = host;

        let decode_params = |raw_body: &str| -> Value {
            let parsed = reqwest::Url::parse(&format!("http://localhost/?{raw_body}")).unwrap();
            let enc = parsed
                .query_pairs()
                .find(|(k, _)| k == "params")
                .map(|(_, v)| v.into_owned())
                .expect("params field in form body");
            let plain = crate::crypto::decode_aes(&key, &enc).unwrap();
            serde_json::from_str(&plain).unwrap()
        };

        let dm_out = ChatMessage {
            id: "7001".into(),
            client_message_id: "1710000000111".into(),
            ts: 1710000000000,
            is_outgoing: true,
            ..Default::default()
        };
        let dm_in = ChatMessage {
            id: "7002".into(),
            client_message_id: "1710000000222".into(),
            sender: "Bob".into(),
            sender_id: Some("800002".into()),
            ts: 1710000000001,
            is_outgoing: false,
            ..Default::default()
        };
        let grp_in = ChatMessage {
            id: "7003".into(),
            client_message_id: "1710000000333".into(),
            sender: "Alice Display Name".into(),
            sender_id: Some("800003".into()),
            ts: 1710000000002,
            is_outgoing: false,
            ..Default::default()
        };
        let grp_out = ChatMessage {
            id: "7004".into(),
            client_message_id: String::new(),
            ts: 1710000000444,
            is_outgoing: true,
            ..Default::default()
        };

        assert!(delete_message_for_me(&s, "800002", false, &dm_out)
            .await
            .unwrap()
            .is_ok());
        assert!(delete_message_for_me(&s, "800002", false, &dm_in)
            .await
            .unwrap()
            .is_ok());
        assert!(delete_message_for_me(&s, "g555001", true, &grp_in)
            .await
            .unwrap()
            .is_ok());
        assert!(delete_message_for_me(&s, "group_555001", true, &grp_out)
            .await
            .unwrap()
            .is_ok());

        let rejected = delete_message_for_me(&s, "800002", false, &dm_out)
            .await
            .unwrap();
        assert!(!rejected.is_ok());
        assert_eq!(rejected.err_code(), Some(1));

        let captured = fixture.join().unwrap();
        assert_eq!(captured.len(), 5);

        // 1:1 outgoing
        assert!(captured[0].0.starts_with("/api/message/delete"));
        let p0 = decode_params(&captured[0].1);
        assert_eq!(p0["toid"], "800002");
        assert_eq!(p0["onlyMe"], 1);
        assert_eq!(p0["imei"], "imei-test-81");
        assert_eq!(p0["msgs"][0]["cliMsgId"], "1710000000111");
        assert_eq!(p0["msgs"][0]["globalMsgId"], "7001");
        assert_eq!(p0["msgs"][0]["ownerId"], "900001");
        assert_eq!(p0["msgs"][0]["destId"], "800002");

        // 1:1 incoming
        assert!(captured[1].0.starts_with("/api/message/delete"));
        let p1 = decode_params(&captured[1].1);
        assert_eq!(p1["toid"], "800002");
        assert_eq!(p1["msgs"][0]["ownerId"], "800002");
        assert_eq!(p1["msgs"][0]["destId"], "800002");
        assert_eq!(p1["msgs"][0]["cliMsgId"], "1710000000222");

        // Group incoming: strips g prefix for both grid and destId, uses numeric sender_id for ownerId
        assert!(captured[2].0.starts_with("/api/group/deletemsg"));
        let p2 = decode_params(&captured[2].1);
        assert_eq!(p2["grid"], "555001");
        assert_eq!(p2["onlyMe"], 1);
        assert!(p2.get("imei").is_none());
        assert_eq!(p2["msgs"][0]["cliMsgId"], "1710000000333");
        assert_eq!(p2["msgs"][0]["globalMsgId"], "7003");
        assert_eq!(p2["msgs"][0]["ownerId"], "800003");
        assert_eq!(p2["msgs"][0]["destId"], "555001");

        // Group outgoing without client_message_id: falls back to ts string and uses login.uin
        assert!(captured[3].0.starts_with("/api/group/deletemsg"));
        let p3 = decode_params(&captured[3].1);
        assert_eq!(p3["grid"], "555001");
        assert_eq!(p3["msgs"][0]["cliMsgId"], "1710000000444");
        assert_eq!(p3["msgs"][0]["ownerId"], "900001");
        assert_eq!(p3["msgs"][0]["destId"], "555001");
    }

    #[tokio::test]
    async fn delete_message_for_me_recovers_group_member_uid_and_cli_id_from_wire_ref() {
        use std::collections::BTreeMap;
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::time::Duration;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let host = format!("http://{}", listener.local_addr().unwrap());
        let key = b"1234567890123456".to_vec();
        let ok_enc = serde_json::json!({
            "error_code": 0,
            "data": crate::crypto::encode_aes(&key, r#"{"error_code":0,"data":{"status":0}}"#).unwrap()
        })
        .to_string();

        let fixture = std::thread::spawn(move || {
            listener.set_nonblocking(false).unwrap();
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let mut buf = [0u8; 8192];
            let n = stream.read(&mut buf).unwrap();
            let raw = String::from_utf8_lossy(&buf[..n]).to_string();
            let body = raw.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                ok_enc.len(),
                ok_enc
            );
            stream.write_all(resp.as_bytes()).unwrap();
            body
        });

        let tmp_dir = tempfile::tempdir().unwrap();
        let mut s = Session::new(
            crate::common::data_dir::AppPaths::new(tmp_dir.path()),
            false,
            false,
        )
        .unwrap();
        let mut login = crate::session::LoginInfo::default();
        login.uin = "900001".into();
        s.login = Some(login);
        s.imei = "imei-test-82".into();
        s.secret_key = Some(key.clone());
        s.domains.skip_builtin_candidates = true;
        s.domains.group = host;

        let mut fields = BTreeMap::new();
        fields.insert("uidFrom".to_string(), json!("800004"));
        fields.insert("cliMsgId".to_string(), json!("1710000000555"));
        let msg = ChatMessage {
            id: "7005".into(),
            client_message_id: String::new(),
            sender: "Alice Display Name".into(),
            sender_id: Some("Alice Display Name".into()),
            ts: 1710000000999,
            is_outgoing: false,
            wire_ref: crate::protocol::messaging::WireMessageRef {
                fields,
                ..Default::default()
            },
            ..Default::default()
        };

        assert!(delete_message_for_me(&s, "group_555001", true, &msg)
            .await
            .unwrap()
            .is_ok());

        let raw_body = fixture.join().unwrap();
        let parsed = reqwest::Url::parse(&format!("http://localhost/?{raw_body}")).unwrap();
        let enc = parsed
            .query_pairs()
            .find(|(k, _)| k == "params")
            .map(|(_, v)| v.into_owned())
            .unwrap();
        let plain = crate::crypto::decode_aes(&key, &enc).unwrap();
        let p: Value = serde_json::from_str(&plain).unwrap();
        assert_eq!(p["grid"], "555001");
        assert_eq!(p["onlyMe"], 1);
        assert_eq!(p["msgs"][0]["ownerId"], "800004");
        assert_eq!(p["msgs"][0]["destId"], "555001");
        assert_eq!(p["msgs"][0]["cliMsgId"], "1710000000555");
    }

    #[test]
    fn build_delete_message_payload_serializes_for_me_and_group_admin_targets() {
        let msg = ChatMessage {
            id: "8558233949971".into(),
            client_message_id: "1796304718676".into(),
            sender: "Member".into(),
            sender_id: Some("800004".into()),
            ts: 1_796_304_718_676,
            is_outgoing: false,
            ..Default::default()
        };

        let (cmd_for_me, body_for_me) = build_delete_message_payload(
            "100001",
            "imei-1",
            "g555001",
            true,
            &msg,
            MessageDeleteTarget::ForMe,
            1_796_304_799_000,
        )
        .unwrap();
        assert_eq!(cmd_for_me, registry::group::DELETE_MSG);
        assert_eq!(body_for_me["grid"], "555001");
        assert_eq!(body_for_me["onlyMe"], 1);
        assert_eq!(body_for_me["msgs"][0]["ownerId"], "800004");
        assert_eq!(body_for_me["msgs"][0]["destId"], "555001");
        assert_eq!(body_for_me["msgs"][0]["cliMsgId"], "1796304718676");
        assert_eq!(body_for_me["msgs"][0]["globalMsgId"], "8558233949971");

        let (cmd_admin, body_admin) = build_delete_message_payload(
            "100001",
            "imei-1",
            "group_555001",
            true,
            &msg,
            MessageDeleteTarget::GroupAdmin,
            1_796_304_799_001,
        )
        .unwrap();
        assert_eq!(cmd_admin, registry::group::DELETE_MSG);
        assert_eq!(body_admin["grid"], "555001");
        assert_eq!(body_admin["onlyMe"], 0);
        assert_eq!(body_admin["msgs"][0]["ownerId"], "800004");
    }

    #[test]
    fn build_delete_message_payload_rejects_group_admin_on_direct_or_recalled_messages() {
        let dm_msg = ChatMessage {
            id: "9001".into(),
            client_message_id: "1796304718676".into(),
            sender: "Peer".into(),
            ts: 1_796_304_718_676,
            ..Default::default()
        };
        assert!(build_delete_message_payload(
            "100001",
            "imei-1",
            "800002",
            false,
            &dm_msg,
            MessageDeleteTarget::GroupAdmin,
            1_796_304_799_000,
        )
        .is_err());

        let recalled = ChatMessage {
            id: "9002".into(),
            client_message_id: "1796304718677".into(),
            kind: crate::protocol::messaging::model::MessageKind::Recall,
            ..Default::default()
        };
        assert!(build_delete_message_payload(
            "100001",
            "imei-1",
            "g555001",
            true,
            &recalled,
            MessageDeleteTarget::GroupAdmin,
            1_796_304_799_000,
        )
        .is_err());
    }

    #[test]
    fn build_delete_message_payload_rejects_preserved_recalled_text_message() {
        let preserved_recalled = ChatMessage {
            id: "msg-99".into(),
            kind: crate::protocol::messaging::model::MessageKind::Text,
            text: "Original text".into(),
            is_recalled: true,
            ..Default::default()
        };
        assert!(build_delete_message_payload(
            "100",
            "imei-1",
            "group_1",
            true,
            &preserved_recalled,
            MessageDeleteTarget::GroupAdmin,
            1,
        )
        .is_err());
    }

    #[tokio::test]
    async fn forward_message_rejects_oa_messages() {
        let s = Session::new(
            crate::common::data_dir::AppPaths::new(std::env::temp_dir()),
            false,
            false,
        )
        .expect("session");
        let oa_msg = ChatMessage {
            kind: crate::protocol::messaging::model::MessageKind::Oa,
            text: "OA broadcast".into(),
            ..Default::default()
        };
        let err = forward_message_with_client_id(&s, "target-1", false, &oa_msg, 12345)
            .await
            .expect_err("OA must not be forwarded");
        assert!(err.to_string().contains("Official Account"));
    }

    #[test]
    fn format_incoming_zalo_rtf_preserves_combined_bold_italic_underline_strike_and_utf16_offsets()
    {
        let params = serde_json::json!({
            "styles": [
                { "start": 6, "len": 4, "st": "b,i" },
                { "start": 11, "len": 5, "st": "u" },
                { "start": 17, "len": 6, "st": "s" }
            ]
        })
        .to_string();
        let formatted = format_incoming_zalo_rtf("Hi 😀 bold under strike!", &params);
        assert_eq!(formatted, "Hi 😀 ***bold*** __under__ ~~strike~~!");
    }

    #[test]
    fn extract_zalo_rtf_text_properties_serializes_utf16_styles_and_strips_markers() {
        let (clean, props_opt) =
            extract_zalo_rtf_text_properties("Hi 😀 **bold** *ital* __under__ ~~strike~~");
        assert_eq!(clean, "Hi 😀 bold ital under strike");
        let props: serde_json::Value = serde_json::from_str(&props_opt.unwrap()).unwrap();
        assert_eq!(props["ver"], 0);
        let styles = props["styles"].as_array().unwrap();
        assert_eq!(styles.len(), 4);
        assert_eq!(
            styles[0],
            serde_json::json!({"start": 6, "len": 4, "st": "b"})
        );
        assert_eq!(
            styles[1],
            serde_json::json!({"start": 11, "len": 4, "st": "i"})
        );
        assert_eq!(
            styles[2],
            serde_json::json!({"start": 16, "len": 5, "st": "u"})
        );
        assert_eq!(
            styles[3],
            serde_json::json!({"start": 22, "len": 6, "st": "s"})
        );
    }

    #[test]
    fn extract_zalo_rtf_text_properties_supports_size_color_and_indent() {
        let (clean, props_opt) =
            extract_zalo_rtf_text_properties("[ind=20]- [size=18][color=0068FF]Hi[/color][/size]");
        assert_eq!(clean, "Hi");
        let props: serde_json::Value = serde_json::from_str(&props_opt.unwrap()).unwrap();
        let styles = props["styles"].as_array().unwrap();
        assert!(styles.contains(&serde_json::json!({"start": 0, "len": 2, "st": "c_0068ff"})));
        assert!(styles.contains(&serde_json::json!({"start": 0, "len": 2, "st": "f_18"})));
        assert!(styles.contains(&serde_json::json!({"start": 0, "len": 2, "st": "ind_20,lst_1"})));
    }

    #[test]
    fn extract_zalo_rtf_preserves_urls_math_combined_bold_italic_and_remaps_mentions() {
        let raw = "***Quan trọng*** xem https://example.com/my__file__name.png và 2 * 3 * 4 @An";
        let mention_pos_u16 = raw.split_once("@An").unwrap().0.encode_utf16().count() as u32;
        let mentions = vec![OutgoingMention {
            pos: mention_pos_u16,
            len: 3,
            uid: "u-an".into(),
            mention_type: 0,
        }];
        let (clean, props_opt, remapped) =
            extract_zalo_rtf_text_properties_with_mentions(raw, &mentions);
        assert_eq!(
            clean,
            "Quan trọng xem https://example.com/my__file__name.png và 2 * 3 * 4 @An"
        );
        let props: serde_json::Value = serde_json::from_str(&props_opt.unwrap()).unwrap();
        let styles = props["styles"].as_array().unwrap();
        assert_eq!(styles.len(), 1);
        assert_eq!(
            styles[0],
            serde_json::json!({"start": 0, "len": 10, "st": "b,i"})
        );
        let expected_mention_pos = clean.split_once("@An").unwrap().0.encode_utf16().count() as u32;
        assert_eq!(remapped[0].pos, expected_mention_pos);
        assert_eq!(remapped[0].len, 3);
    }

    #[test]
    fn format_incoming_zalo_rtf_merges_same_range_spans_and_handles_overflow_safely() {
        let params = serde_json::json!({
            "styles": [
                { "start": 0, "len": 4, "st": "b" },
                { "start": 0, "len": 4, "st": "i" },
                { "start": u64::MAX, "len": 2, "st": "u" }
            ]
        })
        .to_string();
        assert_eq!(
            format_incoming_zalo_rtf("Test ok", &params),
            "***Test*** ok"
        );
    }

    #[test]
    fn nested_rtf_formatting_roundtrips_cleanly_without_raw_markers() {
        let raw = "**sd*fs*d__ff~~fffff~~ff__f** dfdsf";
        let (clean, props_opt) = extract_zalo_rtf_text_properties(raw);
        assert_eq!(clean, "sdfsdffffffffff dfdsf");
        let props_str = props_opt.expect("nested styles");
        let props: serde_json::Value = serde_json::from_str(&props_str).unwrap();
        let styles = props["styles"].as_array().unwrap();
        assert_eq!(styles.len(), 4);
        let roundtrip = format_incoming_zalo_rtf(&clean, &props_str);
        assert!(roundtrip.contains("***fs***"));
        assert!(roundtrip.contains("~~__**fffff**__~~"));
        assert!(roundtrip.ends_with(" dfdsf"));
    }

    #[test]
    fn incoming_rtf_preserves_size_color_indent_and_lists() {
        let raw = "[ind=20]- [size=18][color=0068ff]**Hi**[/color][/size]\n1. one\n1. two";
        let (clean, props_opt) = extract_zalo_rtf_text_properties(raw);
        let props_str = props_opt.expect("styles");
        let roundtrip = format_incoming_zalo_rtf(&clean, &props_str);
        assert_eq!(roundtrip, raw);
    }
}
