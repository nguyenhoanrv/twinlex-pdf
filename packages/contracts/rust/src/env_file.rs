//! The `KEY=value` file with the models and keys: the app writes and checks it, the engine reads it.

use std::sync::LazyLock;

use regex::Regex;

static LINE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*(?:export\s+)?([A-Za-z_][A-Za-z0-9_]*)\s*=\s*(.*?)\s*$").expect("a valid pattern"));

/// The variables in the order of the file, without the quotes around a value. Lines that set nothing (comments too) are skipped.
/// When a name comes more than once, its first value counts: the reader must not let a later one replace it.
pub fn variables(text: &str) -> impl Iterator<Item = (&str, &str)> {
    text.split(['\n', '\r']).filter_map(|line| {
        let (_, [name, value]) = LINE.captures(line)?.extract();
        let quoted = ['"', '\''].iter().find_map(|quote| value.strip_prefix(*quote)?.strip_suffix(*quote));
        Some((name, quoted.unwrap_or(value)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_written_by_hand() {
        let text = "# comment\r\n\r\n export A_A = \"x y\" \r\nB='q'\nB=second\nC=\"\nnot a line\n#D=off\n1E=x\nexportF=f\nG=\nH=a=b==\nI='x\"";
        let found: Vec<_> = variables(text).collect();
        let expected = [("A_A", "x y"), ("B", "q"), ("B", "second"), ("C", "\""), ("exportF", "f"), ("G", ""), ("H", "a=b=="), ("I", "'x\"")];
        assert_eq!(found, expected);
    }
}
