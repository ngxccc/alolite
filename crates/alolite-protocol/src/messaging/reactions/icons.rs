//! Reaction emoji/icon mapping and deterministic custom reaction hashing.

pub fn emoji_for_type(r_type: i32) -> &'static str {
    match r_type {
        3 => "👍",
        5 => "❤️",
        0 => "😆",
        32 => "😮",
        2 => "😢",
        20 => "😠",
        46 => "👏",
        120 => "🌹",
        65 => "💔",
        4 => "👎",
        68 => "👌",
        69 => "✌️",
        70 => "🙏",
        66 => "💩",
        101 => "🎉",
        _ => "◦",
    }
}

pub fn type_for_icon(icon: &str) -> Option<i32> {
    match icon.trim() {
        "/-strong" | "👍" => Some(3),
        "/-heart" | "❤" | "❤️" => Some(5),
        ":>" | "😆" => Some(0),
        ":o" | "😮" => Some(32),
        ":-((" | ":-(( " | "😢" => Some(2),
        ":-h" | "😠" => Some(20),
        ":handclap" | "👏" => Some(46),
        "/-rose" | "🌹" => Some(120),
        "/-break" | "💔" => Some(65),
        "/-weak" | "👎" => Some(4),
        "/-ok" | "👌" => Some(68),
        "/-v" | "✌️" | "✌" => Some(69),
        "/-thanks" | "🙏" => Some(70),
        "/-shit" | "💩" => Some(66),
        "🎉" => Some(101),
        _ => None,
    }
}

pub fn icon_to_emoji(icon: &str) -> &str {
    match icon.trim() {
        "/-strong" => "👍",
        "/-heart" => "❤️",
        ":>" => "😆",
        ":o" => "😮",
        ":-((" | ":-(( " => "😢",
        ":-h" => "😠",
        ":handclap" => "👏",
        "/-rose" => "🌹",
        "/-break" => "💔",
        "/-weak" => "👎",
        "/-ok" => "👌",
        "/-v" => "✌️",
        "/-thanks" => "🙏",
        "/-shit" => "💩",
        "" => "❤️",
        other => other,
    }
}

/// Deterministic positive 32-bit UTF-16 hash used for custom reaction `rType`.
pub fn simple_hash(s: &str) -> i32 {
    let mut hash: i32 = 0;
    for c in s.encode_utf16() {
        hash = (hash.wrapping_shl(5))
            .wrapping_sub(hash)
            .wrapping_add(c as i32);
    }
    (hash as i64).abs() as i32
}

pub fn reaction_code_and_type(emoji_or_code: &str) -> (std::borrow::Cow<'static, str>, i32) {
    let trimmed = emoji_or_code.trim();
    if let Some(t) = type_for_icon(trimmed) {
        let icon = match t {
            3 => "/-strong",
            5 => "/-heart",
            0 => ":>",
            32 => ":o",
            2 => ":-((",
            20 => ":-h",
            46 => ":handclap",
            120 => "/-rose",
            65 => "/-break",
            4 => "/-weak",
            68 => "/-ok",
            69 => "/-v",
            70 => "/-thanks",
            66 => "/-shit",
            101 => "🎉",
            _ => "/-heart",
        };
        return (std::borrow::Cow::Borrowed(icon), t);
    }
    (
        std::borrow::Cow::Owned(trimmed.to_string()),
        simple_hash(trimmed),
    )
}
