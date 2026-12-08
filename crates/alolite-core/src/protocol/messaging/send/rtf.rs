use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::protocol::messaging::model::OutgoingMention;
use crate::protocol::wire::WireData;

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

pub(crate) fn format_incoming_zalo_rtf(title: &str, params_str: &str) -> String {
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
