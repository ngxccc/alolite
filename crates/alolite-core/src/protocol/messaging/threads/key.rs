use crate::protocol::wire::strip_group_prefix;

/// Canonical thread identity separating direct (`Direct`) and group (`Group`)
/// conversations so callers do not repeat ad-hoc `g`/`group_` prefix stripping,
/// canonical ID formatting, or alias expansion.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ThreadKey {
    Direct(String),
    Group(String),
}

impl ThreadKey {
    #[must_use]
    pub fn new(raw_id: &str, is_group: bool) -> Self {
        let trimmed = raw_id.trim();
        if is_group {
            Self::Group(strip_group_prefix(trimmed).trim().to_string())
        } else {
            Self::Direct(trimmed.to_string())
        }
    }

    #[must_use]
    pub fn direct(raw_id: &str) -> Self {
        Self::new(raw_id, false)
    }

    #[must_use]
    pub fn group(raw_id: &str) -> Self {
        Self::new(raw_id, true)
    }

    #[must_use]
    pub const fn is_group(&self) -> bool {
        matches!(self, Self::Group(_))
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.bare_id().is_empty()
    }

    /// Bare identifier without `g`/`G`/`group_` prefix for groups, or trimmed
    /// peer ID for direct conversations.
    #[must_use]
    pub fn bare_id(&self) -> &str {
        match self {
            Self::Direct(id) | Self::Group(id) => id.as_str(),
        }
    }

    /// Canonical wire/UI thread ID: `g<bare>` for non-empty groups, raw ID for direct.
    #[must_use]
    pub fn canonical_id(&self) -> String {
        match self {
            Self::Group(bare) if !bare.is_empty() => format!("g{bare}"),
            Self::Direct(id) | Self::Group(id) => id.clone(),
        }
    }

    /// All legacy and canonical storage/cache IDs corresponding to this thread.
    #[must_use]
    pub fn aliases(&self, original: Option<&str>) -> Vec<String> {
        let mut out = Vec::with_capacity(4);
        if let Some(orig) = original {
            if !orig.is_empty() {
                out.push(orig.to_string());
            }
        }
        match self {
            Self::Direct(id) => {
                if !id.is_empty() && !out.iter().any(|s| s == id) {
                    out.push(id.clone());
                }
            }
            Self::Group(bare) if !bare.is_empty() => {
                for cand in [bare.clone(), format!("g{bare}"), format!("group_{bare}")] {
                    if !out.contains(&cand) {
                        out.push(cand);
                    }
                }
            }
            Self::Group(_) => {}
        }
        out
    }

    /// Returns true if `(candidate_id, candidate_is_group)` refers to the same
    /// conversation as this key (allowing exact raw ID match for direct or
    /// prefix-insensitive match for groups).
    #[must_use]
    pub fn matches_thread(&self, candidate_id: &str, candidate_is_group: bool) -> bool {
        match self {
            Self::Group(bare) => {
                candidate_is_group
                    && !bare.is_empty()
                    && Self::group(candidate_id).bare_id() == bare
            }
            Self::Direct(id) => !candidate_is_group && candidate_id.trim() == id,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ThreadKey;

    #[test]
    fn group_key_normalizes_prefixes_and_expands_aliases() {
        let k1 = ThreadKey::group("group_987654");
        let k2 = ThreadKey::group("g987654");
        let k3 = ThreadKey::group("987654");
        assert_eq!(k1, k2);
        assert_eq!(k2, k3);
        assert_eq!(k1.bare_id(), "987654");
        assert_eq!(k1.canonical_id(), "g987654");
        assert_eq!(
            k1.aliases(Some("group_987654")),
            vec!["group_987654", "987654", "g987654"]
        );
        assert!(k1.matches_thread("g987654", true));
        assert!(k1.matches_thread("group_987654", true));
        assert!(k1.matches_thread("987654", true));
        assert!(!k1.matches_thread("987654", false));
    }

    #[test]
    fn direct_key_preserves_id_without_stripping_g_prefix() {
        let k = ThreadKey::direct("12345");
        assert!(!k.is_group());
        assert_eq!(k.bare_id(), "12345");
        assert_eq!(k.canonical_id(), "12345");
        assert_eq!(k.aliases(Some("12345")), vec!["12345"]);
        assert!(k.matches_thread("12345", false));
        assert!(!k.matches_thread("12345", true));
    }
}
