//! Text measured and cut as Python does it: by characters, and with what it calls whitespace. Keys of the translation memory and prompts were
//! made with its rules, so they stay.

/// `str.isspace` of Python: what Unicode calls whitespace, and four control characters.
pub fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\x1c'..='\x1f').contains(&c)
}

/// `text.strip()`.
pub fn strip(text: &str) -> &str {
    text.trim_matches(is_space)
}

/// `" ".join(text.split())`: every run of whitespace is one space, and none is left at the ends.
pub fn one_line(text: &str) -> String {
    text.split(is_space).filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ")
}

/// `text` without any whitespace.
pub fn squeeze(text: &str) -> String {
    text.chars().filter(|c| !is_space(*c)).collect()
}

/// The first `limit` characters.
pub fn first(text: &str, limit: usize) -> &str {
    text.char_indices().nth(limit).map_or(text, |(end, _)| &text[..end])
}

/// At most `limit` characters, marked when something was cut off.
pub fn clip(text: &str, limit: usize) -> String {
    let text = strip(text);
    let start = first(text, limit);
    if start.len() == text.len() { text.to_owned() } else { format!("{} […]", start.trim_end_matches(is_space)) }
}

/// Puts `values` in place of their `{name}` in `template`. What a value contains is never filled in again.
pub fn fill(template: &str, values: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len() + values.iter().map(|(_, value)| value.len()).sum::<usize>());
    let mut rest = template;
    while let Some(at) = rest.find('{') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let found = values.iter().find_map(|(name, value)| Some((rest[1..].strip_prefix(name)?.strip_prefix('}')?, value)));
        match found {
            Some((after, value)) => {
                out.push_str(value);
                rest = after;
            }
            None => {
                out.push('{');
                rest = &rest[1..];
            }
        }
    }
    out + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whitespace_is_that_of_python() {
        assert_eq!(strip("\u{1f}\u{a0} a b\u{3000}\n"), "a b");
        assert_eq!(strip("\u{200b}a"), "\u{200b}a", "a zero-width space is no whitespace");
        assert_eq!(one_line(" a \n\u{a0} b\t"), "a b");
        assert_eq!(squeeze("参 考\u{3000}文献 1"), "参考文献1");
    }

    #[test]
    fn characters_are_counted() {
        assert_eq!(first("đường", 2), "đư");
        assert_eq!(first("đường", 9), "đường");
        assert_eq!(clip("  đường dài ", 20), "đường dài");
        assert_eq!(clip("đường dài", 6), "đường […]");
    }

    #[test]
    fn a_value_is_not_read_as_a_template() {
        assert_eq!(fill("{a} {\"id\": 1} {b}{", &[("a", "{b}"), ("b", "x")]), "{b} {\"id\": 1} x{");
    }
}
