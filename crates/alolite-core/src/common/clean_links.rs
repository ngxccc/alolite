//! Offline tracking-parameter removal for URLs in outgoing messages.
//!
//! Uses a built-in list of global and site-specific tracking query parameters
//! (zero network calls, zero external dependencies beyond `reqwest::Url`).

use crate::protocol::messaging::OutgoingMention;

/// Query keys removed on every HTTP(S) host.
const GLOBAL_KEYS: &[&str] = &[
    "fbclid",
    "gclid",
    "dclid",
    "gbraid",
    "wbraid",
    "msclkid",
    "yclid",
    "ttclid",
    "twclid",
    "li_fat_id",
    "srsltid",
    "mc_eid",
    "mc_cid",
    "igshid",
    "igsh",
    "_hsenc",
    "_hsmi",
    "mkt_tok",
    "vero_id",
    "vero_conv",
    "oly_anon_id",
    "oly_enc_id",
    "rb_clickid",
    "s_cid",
    "wickedid",
    "_ga",
    "_gl",
    "spm",
    "scm",
];

/// Query key prefixes removed on every HTTP(S) host (case-insensitive).
const GLOBAL_PREFIXES: &[&str] = &["utm_", "hsa_", "pk_", "mtm_"];

/// Site-specific tracking query keys matched against the host or its subdomains.
const SITE_KEYS: &[(&str, &[&str])] = &[
    ("youtube.com", &["si", "feature", "pp"]),
    ("youtu.be", &["si", "feature", "pp"]),
    ("open.spotify.com", &["si"]),
    ("twitter.com", &["s", "t", "ref_src", "ref_url"]),
    ("x.com", &["s", "t", "ref_src", "ref_url"]),
    ("instagram.com", &["img_index"]),
    (
        "tiktok.com",
        &[
            "_t",
            "_r",
            "is_from_webapp",
            "sender_device",
            "sender_web_id",
            "share_app_id",
            "share_link_id",
            "tt_from",
            "u_code",
        ],
    ),
    ("reddit.com", &["share_id", "rdt"]),
    ("facebook.com", &["__tn__", "__cft__", "mibextid"]),
    (
        "linkedin.com",
        &["trackingid", "refid", "lipi", "trk", "trkinfo"],
    ),
    (
        "shopee.vn",
        &[
            "sp_atk",
            "xptdk",
            "itm_campaign",
            "itm_medium",
            "itm_source",
        ],
    ),
    (
        "tiki.vn",
        &["spid", "itm_campaign", "itm_medium", "itm_source"],
    ),
    ("lazada.vn", &["spm", "clicktrackinfo"]),
];

/// Tracking keys shared across Amazon country storefronts (`amazon.*`).
const AMAZON_KEYS: &[&str] = &[
    "ref", "ref_", "psc", "qid", "sr", "keywords", "dib", "dib_tag", "tag",
];
const AMAZON_PREFIXES: &[&str] = &["pf_rd_", "pd_rd_"];

fn host_matches(host: &str, domain: &str) -> bool {
    if host.eq_ignore_ascii_case(domain) {
        return true;
    }
    if host.len() > domain.len() {
        let prefix_len = host.len() - domain.len();
        if let (Some(prefix), Some(suffix)) = (host.get(..prefix_len), host.get(prefix_len..)) {
            return prefix.ends_with('.') && suffix.eq_ignore_ascii_case(domain);
        }
    }
    false
}

fn is_amazon_host(host: &str) -> bool {
    let lower = host.to_ascii_lowercase();
    lower.split('.').any(|label| label == "amazon")
        && (lower.starts_with("amazon.") || lower.contains(".amazon."))
}

fn should_strip_param(host: &str, key: &str) -> bool {
    let key_low = key.to_ascii_lowercase();
    if GLOBAL_KEYS.contains(&key_low.as_str())
        || GLOBAL_PREFIXES.iter().any(|p| key_low.starts_with(p))
    {
        return true;
    }
    for &(domain, keys) in SITE_KEYS {
        if host_matches(host, domain) && keys.contains(&key_low.as_str()) {
            return true;
        }
    }
    is_amazon_host(host)
        && (AMAZON_KEYS.contains(&key_low.as_str())
            || AMAZON_PREFIXES.iter().any(|p| key_low.starts_with(p)))
}

/// Cleans a single HTTP(S) URL. Returns `Some(cleaned)` only when at least one
/// tracking parameter was removed, preserving untouched URLs verbatim.
pub fn clean_url(raw_url: &str) -> Option<String> {
    if !crate::common::is_http_url(raw_url) {
        return None;
    }
    if !raw_url.contains('?') {
        return None;
    }
    let mut parsed = reqwest::Url::parse(raw_url).ok()?;
    let host = parsed.host_str()?.to_string();

    let pairs: Vec<(String, String)> = parsed
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    if pairs.is_empty() {
        return None;
    }

    let kept: Vec<(String, String)> = pairs
        .iter()
        .filter(|(k, _)| !should_strip_param(&host, k))
        .cloned()
        .collect();

    if kept.len() == pairs.len() {
        return None;
    }

    if kept.is_empty() {
        parsed.set_query(None);
    } else {
        let mut ser = parsed.query_pairs_mut();
        ser.clear();
        for (k, v) in &kept {
            ser.append_pair(k, v);
        }
    }

    Some(parsed.to_string())
}

fn trim_trailing_punctuation(token: &str) -> (&str, &str) {
    let mut end = token.len();
    while let Some(head) = token.get(..end) {
        let Some(last) = head.chars().next_back() else {
            break;
        };
        let should_trim = match last {
            '.' | ',' | ';' | ':' | '!' | '?' | '"' | '\'' | '>' | '`' => true,
            ')' => {
                head.chars().filter(|&c| c == '(').count()
                    < head.chars().filter(|&c| c == ')').count()
            }
            ']' => {
                head.chars().filter(|&c| c == '[').count()
                    < head.chars().filter(|&c| c == ']').count()
            }
            _ => false,
        };
        if !should_trim {
            break;
        }
        end = end.saturating_sub(last.len_utf8());
    }
    let url_part = token.get(..end).unwrap_or(token);
    let trail_part = token.get(end..).unwrap_or("");
    (url_part, trail_part)
}

/// Cleans all HTTP(S) URLs embedded in `text` while keeping any `OutgoingMention`
/// UTF-16 `pos` offsets aligned if a URL before a mention shrinks.
pub fn clean_text_urls(text: &str, mentions: &mut [OutgoingMention]) -> String {
    if !text.contains("http://") && !text.contains("https://") {
        return text.to_string();
    }

    // Track (utf16_start, old_utf16_len, new_utf16_len) for each replaced URL.
    let mut replacements: Vec<(usize, usize, usize)> = Vec::new();
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0usize;
    let mut utf16_cursor = 0usize;

    while let Some(rest) = text.get(cursor..) {
        let next_http = rest.find("http://");
        let next_https = rest.find("https://");
        let rel_start = match (next_http, next_https) {
            (Some(a), Some(b)) => a.min(b),
            (Some(a), None) => a,
            (None, Some(b)) => b,
            (None, None) => {
                out.push_str(rest);
                break;
            }
        };

        if let Some(prefix) = rest.get(..rel_start) {
            out.push_str(prefix);
            utf16_cursor += prefix.encode_utf16().count();
        }
        cursor += rel_start;

        let token_rest = text.get(cursor..).unwrap_or("");
        let token_len = token_rest
            .find(|c: char| c.is_whitespace())
            .unwrap_or(token_rest.len());
        let token = token_rest.get(..token_len).unwrap_or("");
        let (url_part, trail_part) = trim_trailing_punctuation(token);

        let url_utf16_start = utf16_cursor;
        let old_utf16_len = url_part.encode_utf16().count();

        if let Some(cleaned) = clean_url(url_part) {
            let new_utf16_len = cleaned.encode_utf16().count();
            out.push_str(&cleaned);
            replacements.push((url_utf16_start, old_utf16_len, new_utf16_len));
        } else {
            out.push_str(url_part);
        }
        out.push_str(trail_part);

        utf16_cursor += token.encode_utf16().count();
        cursor += token_len;
    }

    if !replacements.is_empty() && !mentions.is_empty() {
        for mention in mentions.iter_mut() {
            let orig_pos = mention.pos as usize;
            let mut delta: isize = 0;
            for &(url_start, old_len, new_len) in &replacements {
                if orig_pos >= url_start.saturating_add(old_len) {
                    delta += new_len as isize - old_len as isize;
                }
            }
            if delta != 0 {
                let adjusted = (orig_pos as isize + delta).max(0) as usize;
                if let Ok(pos_u32) = u32::try_from(adjusted) {
                    mention.pos = pos_u32;
                }
            }
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_global_and_site_specific_tracking_params() {
        assert_eq!(
            clean_url("https://example.com/post?id=42&utm_source=zalo&fbclid=IwAR123#top")
                .as_deref(),
            Some("https://example.com/post?id=42#top")
        );
        assert_eq!(
            clean_url("https://youtu.be/dQw4w9WgXcQ?si=abc123&t=43").as_deref(),
            Some("https://youtu.be/dQw4w9WgXcQ?t=43")
        );
        assert_eq!(
            clean_url("https://www.tiktok.com/@user/video/123?_r=1&_t=8abc&is_from_webapp=1")
                .as_deref(),
            Some("https://www.tiktok.com/@user/video/123")
        );
        assert_eq!(
            clean_url("https://shopee.vn/item-i.1.2?sp_atk=xyz&xptdk=abc").as_deref(),
            Some("https://shopee.vn/item-i.1.2")
        );
        assert_eq!(
            clean_url("https://www.amazon.co.jp/dp/B001?qid=123&pf_rd_r=abc&th=1").as_deref(),
            Some("https://www.amazon.co.jp/dp/B001?th=1")
        );
    }

    #[test]
    fn leaves_clean_urls_and_non_http_untouched() {
        assert_eq!(clean_url("https://example.com/docs?page=2"), None);
        assert_eq!(clean_url("https://example.com/plain"), None);
        assert_eq!(clean_url("mailto:test@example.com?utm_source=x"), None);
    }

    #[test]
    fn cleans_embedded_urls_preserves_punctuation_and_shifts_mentions() {
        let mut mentions = vec![OutgoingMention {
            uid: "123".into(),
            pos: 52,
            len: 5,
            mention_type: 0,
        }];
        let input = "Xem (https://youtu.be/abc?si=deadbeef&t=9)! @Ngoc";
        // Verify original mention pos points to "@Ngoc"
        let orig_utf16: Vec<u16> = input.encode_utf16().collect();
        let at_pos = input.find("@Ngoc").unwrap_or(0);
        let orig_utf16_pos = input.get(..at_pos).unwrap_or("").encode_utf16().count();
        mentions[0].pos = u32::try_from(orig_utf16_pos).unwrap_or(0);
        assert_eq!(
            orig_utf16.get(mentions[0].pos as usize),
            Some(&(b'@' as u16))
        );

        let cleaned = clean_text_urls(input, &mut mentions);
        assert_eq!(cleaned, "Xem (https://youtu.be/abc?t=9)! @Ngoc");
        let cleaned_utf16: Vec<u16> = cleaned.encode_utf16().collect();
        let pos = mentions[0].pos as usize;
        let len = mentions[0].len as usize;
        let slice = cleaned_utf16.get(pos..pos + len).unwrap_or(&[]);
        assert_eq!(String::from_utf16_lossy(slice), "@Ngoc");
    }
}
