//! Small text and JSON formatting helpers.

/// A human-readable size such as `1.5 KiB`.
#[expect(clippy::cast_precision_loss, reason = "sizes are shown rounded to one decimal")]
pub(crate) fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["KiB", "MiB", "GiB", "TiB", "PiB", "EiB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64 / 1024.0;
    let mut unit = UNITS[0];
    for next in &UNITS[1..] {
        if value < 1024.0 {
            break;
        }
        value /= 1024.0;
        unit = next;
    }
    format!("{value:.1} {unit}")
}

/// Size change as a signed percentage, such as `-42%`.
#[expect(clippy::cast_precision_loss, reason = "a rounded float percentage for display")]
pub(crate) fn format_change(before: u64, after: u64) -> String {
    if before == 0 {
        return String::from("n/a");
    }
    let percent = (after as f64 - before as f64) / before as f64 * 100.0;
    format!("{percent:+.0}%")
}

/// `value` as a quoted, escaped JSON string.
pub(crate) fn json_string(value: &str) -> String {
    use std::fmt::Write as _;

    let mut escaped = String::with_capacity(value.len().saturating_add(2));
    escaped.push('"');
    for c in value.chars() {
        match c {
            '"' => escaped.push_str("\\\""),
            '\\' => escaped.push_str("\\\\"),
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            '\t' => escaped.push_str("\\t"),
            c if u32::from(c) < 0x20 => {
                let _ = write!(escaped, "\\u{:04x}", u32::from(c));
            }
            c => escaped.push(c),
        }
    }
    escaped.push('"');
    escaped
}

#[cfg(test)]
mod tests {
    use super::{format_change, format_size, json_string};

    #[test]
    fn formats_sizes() {
        assert_eq!(format_size(0), "0 B");
        assert_eq!(format_size(1023), "1023 B");
        assert_eq!(format_size(1536), "1.5 KiB");
        assert_eq!(format_size(5 * 1024 * 1024), "5.0 MiB");
        assert_eq!(format_size(u64::MAX), "16.0 EiB");
    }

    #[test]
    fn formats_changes() {
        assert_eq!(format_change(200, 100), "-50%");
        assert_eq!(format_change(100, 112), "+12%");
        assert_eq!(format_change(0, 5), "n/a");
    }

    #[test]
    fn escapes_json() {
        assert_eq!(json_string(r#"C:\a "b"	"#), r#""C:\\a \"b\"\t""#);
        assert_eq!(json_string("\u{1}"), "\"\\u0001\"");
    }
}
