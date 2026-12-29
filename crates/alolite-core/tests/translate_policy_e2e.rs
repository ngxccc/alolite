//! Tier 1 Rust E2E tests for chat typography normalization and inline translation policy.

use alolite_core::core::translate_policy::{
    is_translatable_message_text, normalize_font_family, normalize_font_size,
    validate_translation_input, TranslationSkipReason, ALLOWED_FONT_SIZES, MAX_FONT_FAMILY_CHARS,
    MAX_TRANSLATE_CHARS,
};

#[test]
fn typography_policy_normalizes_sizes_and_sanitizes_font_families_end_to_end() {
    assert_eq!(ALLOWED_FONT_SIZES, &["small", "medium", "large"]);

    for allowed in ALLOWED_FONT_SIZES {
        assert_eq!(normalize_font_size(allowed), *allowed);
        assert_eq!(
            normalize_font_size(&format!("  {}  ", allowed.to_uppercase())),
            *allowed
        );
    }
    assert_eq!(normalize_font_size("extra-large"), "medium");
    assert_eq!(normalize_font_size(""), "medium");

    assert_eq!(
        normalize_font_family("  Be Vietnam Pro, sans-serif; color: red {}<>`$\n\t  "),
        "Be Vietnam Pro, sans-serif color: red"
    );
    assert_eq!(normalize_font_family(";\n\t{}<>`$"), "");

    let overlong = format!("{}Z", "a".repeat(MAX_FONT_FAMILY_CHARS));
    assert_eq!(
        normalize_font_family(&overlong).chars().count(),
        MAX_FONT_FAMILY_CHARS
    );
}

#[test]
fn translation_policy_filters_invalid_inputs_and_preserves_multilingual_text() {
    assert_eq!(
        validate_translation_input("   Xin chào từ Alolite!   "),
        Ok("Xin chào từ Alolite!")
    );
    assert!(is_translatable_message_text("こんにちは世界"));
    assert!(is_translatable_message_text("12345"));

    let empty = validate_translation_input(" \n\t ").unwrap_err();
    assert_eq!(empty, TranslationSkipReason::Empty);
    assert!(empty.to_string().contains("trống"));
    assert!(!is_translatable_message_text("   "));

    let symbols = validate_translation_input("😀🎉 ... !!! ???").unwrap_err();
    assert_eq!(symbols, TranslationSkipReason::NoAlphanumericContent);
    assert!(symbols.to_string().contains("bỏ qua"));
    assert!(!is_translatable_message_text("🔥🔥"));

    let exact_limit = "é".repeat(MAX_TRANSLATE_CHARS);
    assert_eq!(
        validate_translation_input(&exact_limit),
        Ok(exact_limit.as_str())
    );

    let oversized = "é".repeat(MAX_TRANSLATE_CHARS + 1);
    let err = validate_translation_input(&oversized).unwrap_err();
    assert_eq!(
        err,
        TranslationSkipReason::TooLong {
            char_count: MAX_TRANSLATE_CHARS + 1,
            max_chars: MAX_TRANSLATE_CHARS,
        }
    );
    assert!(err
        .to_string()
        .contains(&(MAX_TRANSLATE_CHARS + 1).to_string()));
}
