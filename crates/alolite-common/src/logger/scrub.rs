use std::borrow::Cow;
use std::fmt;

const SENSITIVE_PARAM_KEYS: &[&str] = &[
    "password",
    "passw",
    "zpw_sek",
    "zpw_enk",
    "cookie",
    "token",
    "signkey",
    "params",
    "imei",
    "secret",
    "authorization",
    "bearer",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RedactedUrl(String);

impl RedactedUrl {
    #[must_use]
    pub fn redact(url: &str) -> Self {
        let Some((base, query)) = url.split_once('?') else {
            return Self(url.to_string());
        };
        let cleaned: Vec<String> = query
            .split('&')
            .map(|kv| {
                let raw_key = kv.split('=').next().unwrap_or("");
                let key_lower = raw_key.to_ascii_lowercase();
                if SENSITIVE_PARAM_KEYS.iter().any(|s| key_lower.contains(s)) {
                    format!("{raw_key}=<redacted>")
                } else {
                    kv.to_string()
                }
            })
            .collect();
        Self(format!("{base}?{}", cleaned.join("&")))
    }

    #[must_use]
    pub fn raw_for_dump(url: &str) -> Self {
        Self(url.to_string())
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for RedactedUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

fn is_key_boundary(byte: u8) -> bool {
    matches!(
        byte,
        b'?' | b'&'
            | b';'
            | b' '
            | b'\t'
            | b'('
            | b'['
            | b'{'
            | b'"'
            | b'\''
            | b','
            | b'\n'
            | b'\r'
    )
}

fn is_value_terminator(byte: u8) -> bool {
    matches!(
        byte,
        b'&' | b';' | b' ' | b'\t' | b')' | b']' | b'}' | b'"' | b'\'' | b',' | b'\n' | b'\r'
    )
}

fn is_header_value_terminator(byte: u8) -> bool {
    matches!(byte, b'\n' | b'\r' | b',' | b'}' | b']' | b')')
}

fn scan_quoted_value_end(bytes: &[u8], quote: u8, start: usize) -> usize {
    let mut j = start;
    while j < bytes.len() {
        if bytes[j] == b'\\' && j + 1 < bytes.len() {
            j += 2;
            continue;
        }
        if bytes[j] == quote || bytes[j] == b'\n' || bytes[j] == b'\r' {
            break;
        }
        j += 1;
    }
    j
}

pub fn scrub_sensitive_log_text(msg: &str) -> Cow<'_, str> {
    if !msg.contains('=')
        && !msg.contains(':')
        && !msg.contains("Bearer ")
        && !msg.contains("bearer ")
    {
        return Cow::Borrowed(msg);
    }
    let bytes = msg.as_bytes();
    let mut out = String::new();
    let mut cursor = 0;
    let mut i = 0;

    while i < bytes.len() {
        if (bytes[i] == b'B' || bytes[i] == b'b')
            && (i == cursor || is_key_boundary(bytes[i - 1]))
            && msg
                .get(i..i.saturating_add(7))
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case("bearer "))
        {
            let val_start = i + 7;
            let mut val_end = val_start;
            while val_end < bytes.len() && !is_value_terminator(bytes[val_end]) {
                val_end += 1;
            }
            if val_end > val_start {
                if out.is_empty() {
                    out.reserve(msg.len());
                }
                out.push_str(msg.get(cursor..val_start).unwrap_or_default());
                out.push_str("<redacted>");
                cursor = val_end;
                i = val_end;
                continue;
            }
        }

        if bytes[i] == b'=' || bytes[i] == b':' {
            let is_colon = bytes[i] == b':';
            let mut key_end = i;
            if is_colon && key_end > cursor && matches!(bytes[key_end - 1], b'"' | b'\'') {
                key_end -= 1;
            }
            let mut key_start = key_end;
            while key_start > cursor && !is_key_boundary(bytes[key_start - 1]) {
                key_start -= 1;
            }
            let key_lower = msg
                .get(key_start..key_end)
                .unwrap_or_default()
                .to_ascii_lowercase();
            if !key_lower.is_empty() && SENSITIVE_PARAM_KEYS.iter().any(|s| key_lower.contains(s)) {
                let mut val_start = i + 1;
                if is_colon {
                    while val_start < bytes.len() && matches!(bytes[val_start], b' ' | b'\t') {
                        val_start += 1;
                    }
                }
                if val_start < bytes.len() && matches!(bytes[val_start], b'"' | b'\'') {
                    let quote = bytes[val_start];
                    let val_end = scan_quoted_value_end(bytes, quote, val_start + 1);
                    if out.is_empty() {
                        out.reserve(msg.len());
                    }
                    out.push_str(msg.get(cursor..=val_start).unwrap_or_default());
                    out.push_str("<redacted>");
                    cursor = val_end;
                    i = val_end;
                    continue;
                }
                let mut val_end = val_start;
                if is_colon && (key_lower.contains("authorization") || key_lower.contains("cookie"))
                {
                    while val_end < bytes.len() && !is_header_value_terminator(bytes[val_end]) {
                        val_end += 1;
                    }
                } else {
                    while val_end < bytes.len() && !is_value_terminator(bytes[val_end]) {
                        val_end += 1;
                    }
                }
                if out.is_empty() {
                    out.reserve(msg.len());
                }
                out.push_str(msg.get(cursor..val_start).unwrap_or_default());
                out.push_str("<redacted>");
                cursor = val_end;
                i = val_end;
                continue;
            }
        }
        i += 1;
    }

    if cursor == 0 {
        Cow::Borrowed(msg)
    } else {
        out.push_str(msg.get(cursor..).unwrap_or_default());
        Cow::Owned(out)
    }
}
