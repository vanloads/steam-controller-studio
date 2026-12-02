//! Shared name cleanup for user-given names (profiles, presets, snippets).

/// Default length limit (in characters) for a user-given name.
pub const MAX_NAME: usize = 60;

/// Trims `name`, optionally drops control characters, and keeps at most `max` characters.
/// `None` when nothing is left.
pub fn clean_name(name: &str, max: usize, strip_control: bool) -> Option<String> {
    let n: String = name.trim().chars().filter(|c| !(strip_control && c.is_control())).take(max).collect();
    (!n.is_empty()).then_some(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trims_limits_and_strips() {
        assert_eq!(clean_name("  Bob  ", 60, false).as_deref(), Some("Bob"));
        assert_eq!(clean_name("   ", 60, false), None);
        assert_eq!(clean_name("abcdef", 3, false).as_deref(), Some("abc"));
        assert_eq!(clean_name("a\u{7}b", 60, true).as_deref(), Some("ab"));
        assert_eq!(clean_name("a\u{7}b", 60, false).as_deref(), Some("a\u{7}b"));
    }
}
