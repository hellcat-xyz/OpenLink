//! Untrusted file names to safe single path components (THREAT_MODEL T11, specification §11.7).
//!
//! The result never contains a separator, drive prefix, alternate-data-stream colon, control or
//! bidirectional-override character, never names a Windows device and never ends in a dot or a
//! space. Collisions are resolved by the caller with [`candidates`] and an atomic
//! no-replace finalization, so an existing file is never overwritten.

/// Longest sanitized name in UTF-8 bytes, leaving room for ` (999)` and long folder paths.
pub const MAX_SAFE_NAME_LEN: usize = 200;

const FORBIDDEN: &[char] = &['<', '>', ':', '"', '/', '\\', '|', '?', '*'];

fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

fn is_reserved(stem: &str) -> bool {
    let upper = stem.trim_end_matches([' ', '.']).to_ascii_uppercase();
    match upper.as_str() {
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$" => true,
        _ => {
            let (Some(prefix), Some(rest)) = (upper.get(..3), upper.get(3..)) else {
                return false;
            };
            (prefix == "COM" || prefix == "LPT")
                && matches!(
                    rest,
                    "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9"
                )
                || (prefix == "COM" || prefix == "LPT")
                    && matches!(rest, "\u{00B9}" | "\u{00B2}" | "\u{00B3}")
        }
    }
}

/// Cuts `text` to at most `max` bytes at a character boundary.
fn cut(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// Splits `name` into stem and extension (with the dot). A leading dot is part of the stem.
fn split_extension(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i > 0 && name.len() - i <= 16 => (&name[..i], &name[i..]),
        _ => (name, ""),
    }
}

/// Reduces an untrusted name to one safe path component.
pub fn sanitize(untrusted: &str) -> String {
    // Only the last component of anything that looks like a path.
    let last = untrusted.rsplit(['/', '\\']).next().unwrap_or_default();
    let mut clean: String = last
        .chars()
        .filter(|c| !c.is_control() && !FORBIDDEN.contains(c) && !is_bidi_control(*c))
        .collect();
    clean = clean.trim().trim_end_matches(['.', ' ']).to_owned();
    if clean.is_empty() || clean.chars().all(|c| c == '.') {
        clean = "file".to_owned();
    }
    let (stem, ext) = split_extension(&clean);
    let first_stem = stem.split('.').next().unwrap_or(stem);
    let mut stem = stem.to_owned();
    if is_reserved(first_stem) {
        stem.insert(0, '_');
    }
    let ext_len = ext.len();
    let stem = cut(&stem, MAX_SAFE_NAME_LEN.saturating_sub(ext_len)).trim_end_matches(['.', ' ']);
    let stem = if stem.is_empty() { "file" } else { stem };
    format!("{stem}{ext}")
}

/// `name`, then `stem (1).ext`, `stem (2).ext`, …: the names to try in order.
pub fn candidates(name: &str) -> impl Iterator<Item = String> + '_ {
    let (stem, ext) = split_extension(name);
    std::iter::once(name.to_owned()).chain((1..1000).map(move |n| format!("{stem} ({n}){ext}")))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn traversal_and_absolute_paths_keep_only_the_last_component() {
        assert_eq!(sanitize("../../Windows/System32/evil.dll"), "evil.dll");
        assert_eq!(sanitize("..\\..\\boot.ini"), "boot.ini");
        assert_eq!(sanitize("C:\\Users\\x\\a.txt"), "a.txt");
        assert_eq!(sanitize("\\\\server\\share\\b.txt"), "b.txt");
        assert_eq!(sanitize(".."), "file");
        assert_eq!(sanitize("../"), "file");
        assert_eq!(sanitize("/"), "file");
    }

    #[test]
    fn streams_devices_and_trailing_dots_are_neutralized() {
        assert_eq!(sanitize("report.txt:hidden"), "report.txthidden");
        assert_eq!(sanitize("CON"), "_CON");
        assert_eq!(sanitize("con.txt"), "_con.txt");
        assert_eq!(sanitize("LPT1.tar.gz"), "_LPT1.tar.gz");
        assert_eq!(sanitize("COM\u{00B9}.log"), "_COM\u{00B9}.log");
        assert_eq!(sanitize("console.txt"), "console.txt");
        assert_eq!(sanitize("name. . ."), "name");
        assert_eq!(sanitize("a\u{0}b\u{7}c\n.txt"), "abc.txt");
        assert_eq!(sanitize("photo\u{202E}gpj.exe"), "photogpj.exe");
        assert_eq!(sanitize("<>:\"|?*"), "file");
    }

    #[test]
    fn unicode_is_kept_and_length_is_bounded_at_a_boundary() {
        assert_eq!(sanitize("Grüße 日本語 🎉.pdf"), "Grüße 日本語 🎉.pdf");
        let long = format!("{}.bin", "é".repeat(300));
        let clean = sanitize(&long);
        assert!(clean.len() <= MAX_SAFE_NAME_LEN && clean.ends_with(".bin"));
        assert!(clean.is_char_boundary(clean.len()));
    }

    #[test]
    fn candidates_number_before_the_extension() {
        let names: Vec<String> = candidates("a.tar").take(3).collect();
        assert_eq!(names, ["a.tar", "a (1).tar", "a (2).tar"]);
        let names: Vec<String> = candidates(".env").take(2).collect();
        assert_eq!(names, [".env", ".env (1)"]);
    }

    proptest::proptest! {
        #[test]
        fn any_input_becomes_one_safe_component(input in "\\PC{0,300}") {
            let out = sanitize(&input);
            proptest::prop_assert!(!out.is_empty() && out.len() <= MAX_SAFE_NAME_LEN);
            proptest::prop_assert!(!out.contains(FORBIDDEN) && !out.chars().any(char::is_control));
            proptest::prop_assert!(!out.ends_with('.') && !out.ends_with(' '));
            proptest::prop_assert!(out != "." && out != "..");
        }
    }
}
