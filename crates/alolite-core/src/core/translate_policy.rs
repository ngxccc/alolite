//! Validation and normalization helpers for custom chat typography and inline message translation.

use std::fmt;

/// Allowed discrete chat font size identifiers persisted in `AppSettings`.
pub const ALLOWED_FONT_SIZES: &[&str] = &["small", "medium", "large"];

/// Maximum length (in Unicode scalar values) accepted for a custom CSS font family string.
pub const MAX_FONT_FAMILY_CHARS: usize = 128;

/// Maximum message length (in Unicode scalar values) accepted for inline translation requests.
pub const MAX_TRANSLATE_CHARS: usize = 4_000;

/// Reason a message is skipped before issuing an inline translation request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TranslationSkipReason {
    Empty,
    NoAlphanumericContent,
    TooLong { char_count: usize, max_chars: usize },
}

impl fmt::Display for TranslationSkipReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("Tin nhắn trống, không cần dịch."),
            Self::NoAlphanumericContent => {
                f.write_str("Tin nhắn chỉ chứa biểu tượng hoặc ký tự đặc biệt, bỏ qua dịch.")
            }
            Self::TooLong {
                char_count,
                max_chars,
            } => write!(
                f,
                "Tin nhắn quá dài để dịch ({char_count} ký tự; giới hạn {max_chars} ký tự)."
            ),
        }
    }
}

impl std::error::Error for TranslationSkipReason {}

/// Normalizes a requested font size string to one of [`ALLOWED_FONT_SIZES`], defaulting to `"medium"`.
pub fn normalize_font_size(raw: &str) -> &'static str {
    let trimmed = raw.trim();
    if trimmed.eq_ignore_ascii_case("small") {
        "small"
    } else if trimmed.eq_ignore_ascii_case("large") {
        "large"
    } else {
        "medium"
    }
}

/// Sanitizes a user-provided font family string by stripping control and CSS-breaking characters.
///
/// Returns an empty string when the input is blank or contains only disallowed characters,
/// signaling the UI to fall back to the default system font stack.
pub fn normalize_font_family(raw: &str) -> String {
    raw.chars()
        .filter(|&c| !c.is_control() && !matches!(c, ';' | '{' | '}' | '<' | '>' | '`' | '$'))
        .take(MAX_FONT_FAMILY_CHARS)
        .collect::<String>()
        .trim()
        .to_string()
}

/// Validates message text before dispatching an inline translation request.
///
/// Returns the trimmed slice when translatable, or a [`TranslationSkipReason`] for empty,
/// emoji/punctuation-only, or oversized messages.
pub fn validate_translation_input(text: &str) -> Result<&str, TranslationSkipReason> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(TranslationSkipReason::Empty);
    }
    let char_count = trimmed.chars().count();
    if char_count > MAX_TRANSLATE_CHARS {
        return Err(TranslationSkipReason::TooLong {
            char_count,
            max_chars: MAX_TRANSLATE_CHARS,
        });
    }
    if !trimmed.chars().any(char::is_alphanumeric) {
        return Err(TranslationSkipReason::NoAlphanumericContent);
    }
    Ok(trimmed)
}

/// Returns `true` if `text` should be sent to an inline translation backend.
pub fn is_translatable_message_text(text: &str) -> bool {
    validate_translation_input(text).is_ok()
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "unit test assertions"
)]
mod tests {
    use super::*;

    #[test]
    fn normalize_font_size_accepts_known_values_and_defaults_to_medium() {
        assert_eq!(normalize_font_size("small"), "small");
        assert_eq!(normalize_font_size(" LARGE "), "large");
        assert_eq!(normalize_font_size("medium"), "medium");
        assert_eq!(normalize_font_size("huge"), "medium");
        assert_eq!(normalize_font_size(""), "medium");
    }

    #[test]
    fn normalize_font_family_strips_css_injection_and_caps_length() {
        assert_eq!(
            normalize_font_family("  Inter; background:url(x){}\n"),
            "Inter background:url(x)"
        );
        assert_eq!(
            normalize_font_family(
                "Noto Sans
	;<>`$`"
            ),
            "Noto Sans"
        );
        assert_eq!(normalize_font_family("   ;;;  "), "");
        let long = "A".repeat(MAX_FONT_FAMILY_CHARS + 50);
        assert_eq!(
            normalize_font_family(&long).chars().count(),
            MAX_FONT_FAMILY_CHARS
        );
    }

    #[test]
    fn validate_translation_input_handles_multilingual_and_skips_non_text() {
        assert_eq!(
            validate_translation_input("  Xin chào thế giới!  "),
            Ok("Xin chào thế giới!")
        );
        assert_eq!(validate_translation_input("こんにちは"), Ok("こんにちは"));
        assert_eq!(
            validate_translation_input(""),
            Err(TranslationSkipReason::Empty)
        );

        assert_eq!(
            validate_translation_input(
                "   
	  "
            ),
            Err(TranslationSkipReason::Empty)
        );
        assert_eq!(
            validate_translation_input("😀🔥👍 ❤️"),
            Err(TranslationSkipReason::NoAlphanumericContent)
        );
        assert_eq!(
            validate_translation_input("...!!!???"),
            Err(TranslationSkipReason::NoAlphanumericContent)
        );
        assert!(!is_translatable_message_text("🎉🎉"));
        assert!(is_translatable_message_text("Hello world"));

        let oversized = "a".repeat(MAX_TRANSLATE_CHARS + 1);
        assert_eq!(
            validate_translation_input(&oversized),
            Err(TranslationSkipReason::TooLong {
                char_count: MAX_TRANSLATE_CHARS + 1,
                max_chars: MAX_TRANSLATE_CHARS,
            })
        );
    }
}
