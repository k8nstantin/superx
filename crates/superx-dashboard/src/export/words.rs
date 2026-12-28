//! How the file says numbers and lines.

/// `27529` as `27,529`.
pub(super) fn grouped(n: u64) -> String {
    crate::say::count(n)
}

/// `1 line`, `2 lines`.
pub(super) fn lines_said(n: usize) -> String {
    crate::say::many(crate::len64(n), "line", "lines")
}

/// How long something took: `850 ms`, `5.7 s`, `4 min 30 s`.
pub(super) fn took(ms: u64) -> String {
    if ms < 1_000 {
        format!("{ms} ms")
    } else if ms < 60_000 {
        format!("{}.{} s", ms / 1_000, ms % 1_000 / 100)
    } else {
        format!("{} min {} s", ms / 60_000, ms % 60_000 / 1_000)
    }
}

/// `reasonType` as `reason type`.
pub(super) fn spaced(key: &str) -> String {
    let mut words = String::with_capacity(key.len());
    for letter in key.chars() {
        if letter.is_ascii_uppercase() {
            words.push(' ');
        }
        words.push(letter.to_ascii_lowercase());
    }
    words
}

/// The lines of a text, parted at `\n` alone: a `\r` before it is the text's
/// own and stays. The last `\n` ends the last line and begins no other.
pub(super) fn lines_of(text: &str) -> Vec<&str> {
    if text.is_empty() {
        return Vec::new();
    }
    let text = text.strip_suffix('\n').unwrap_or(text);
    text.split('\n').collect()
}

fn longest_run_of_ticks(text: &str) -> usize {
    let runs = text.split(|letter| letter != '`');
    runs.map(str::len).max().unwrap_or(0)
}

/// Inline code of Markdown that holds `text`, whatever ticks are in it.
pub(super) fn code(text: &str) -> String {
    let ticks = "`".repeat(longest_run_of_ticks(text) + 1);
    let is_edged = text.is_empty() || text.starts_with('`') || text.ends_with('`');
    let pad = if is_edged { " " } else { "" };
    format!("{ticks}{pad}{text}{pad}{ticks}")
}

/// A fence of Markdown longer than any run of ticks in `text`.
pub(super) fn fence(text: &str) -> String {
    "`".repeat((longest_run_of_ticks(text) + 1).max(3))
}

/// Every line of `text` moved in by `by`, an empty one kept empty.
pub(super) fn indented(text: &str, by: usize) -> String {
    let mut moved = String::with_capacity(text.len());
    for line in lines_of(text) {
        if !line.is_empty() {
            moved.push_str(&" ".repeat(by));
            moved.push_str(line);
        }
        moved.push('\n');
    }
    moved
}

/// JSON over several lines.
pub(super) fn pretty(json: &serde_json::Value) -> String {
    serde_json::to_string_pretty(json).unwrap_or_else(|_| json.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_and_names_are_said_in_words() {
        let said: Vec<_> = [850, 5_790, 270_000].map(took).to_vec();
        assert_eq!(said, ["850 ms", "5.7 s", "4 min 30 s"]);
        assert_eq!(spaced("reasonType"), "reason type");
        assert_eq!(grouped(27_529), "27,529");
    }

    #[test]
    fn a_text_keeps_every_byte_of_its_lines() {
        assert_eq!(lines_of("a\r\n\nb\n"), ["a\r", "", "b"]);
        assert_eq!(lines_of("\n\n"), ["", ""]);
        assert!(lines_of("").is_empty());
        assert_eq!(indented("a\n\n b\n", 4), "    a\n\n     b\n");
    }

    #[test]
    fn ticks_in_a_text_never_end_the_code_around_it() {
        assert_eq!(code("a"), "`a`");
        assert_eq!(code("a``b"), "```a``b```");
        assert_eq!(code("`a"), "`` `a ``");
        assert_eq!(fence("a"), "```");
        assert_eq!(fence("x ```` y"), "`````");
    }
}
