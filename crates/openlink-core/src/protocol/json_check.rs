//! Byte-level checks that run before JSON parsing (specification §3).
//!
//! The scan bounds nesting depth without relying on parser recursion limits, which differ between
//! implementations, and rejects raw control characters inside strings. Both checks are identical
//! in the Kotlin implementation, so both sides classify the same inputs the same way.

use super::limits::MAX_JSON_DEPTH;

/// Why a payload failed the pre-parse scan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScanError {
    TooDeep,
    ControlCharacter,
}

pub(crate) fn scan(payload: &[u8]) -> Result<(), ScanError> {
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    for &byte in payload {
        if in_string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            } else if byte < 0x20 {
                return Err(ScanError::ControlCharacter);
            }
            continue;
        }
        match byte {
            b'"' => in_string = true,
            b'{' | b'[' => {
                depth += 1;
                if depth > MAX_JSON_DEPTH {
                    return Err(ScanError::TooDeep);
                }
            }
            b'}' | b']' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn depth_limit_is_inclusive() {
        let ok = format!(
            "{}{}",
            "[".repeat(MAX_JSON_DEPTH),
            "]".repeat(MAX_JSON_DEPTH)
        );
        assert_eq!(scan(ok.as_bytes()), Ok(()));
        let deep = format!(
            "{}{}",
            "[".repeat(MAX_JSON_DEPTH + 1),
            "]".repeat(MAX_JSON_DEPTH + 1)
        );
        assert_eq!(scan(deep.as_bytes()), Err(ScanError::TooDeep));
    }

    #[test]
    fn brackets_inside_strings_do_not_count() {
        let s = format!("{{\"a\":\"{}\"}}", "[".repeat(100));
        assert_eq!(scan(s.as_bytes()), Ok(()));
    }

    #[test]
    fn escaped_quote_does_not_end_string() {
        let s = format!("{{\"a\":\"\\\"{}\"}}", "{".repeat(100));
        assert_eq!(scan(s.as_bytes()), Ok(()));
    }

    #[test]
    fn raw_control_characters_in_strings_are_rejected() {
        assert_eq!(scan(b"{\"a\":\"x\ny\"}"), Err(ScanError::ControlCharacter));
        assert_eq!(scan(b"{\n\"a\":\t1\r\n}"), Ok(()));
    }

    #[test]
    fn one_mebibyte_of_brackets_is_rejected_quickly() {
        let deep = vec![b'['; 1 << 20];
        assert_eq!(scan(&deep), Err(ScanError::TooDeep));
    }
}
