use regex::Regex;
use serde::Deserialize;
use std::sync::LazyLock;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Normalize {
    wrappers: Vec<String>,
    wrappers_with_value: Vec<String>,
    wrapper_prefixes: Vec<String>,
}

// Consume quoted spans and escapes before interpreting separators or heredocs.
static TOKEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r#"(?s)\\\n|<<<|<<-?|&&|\|\||[;|\n]|(?:[^\s;|&<'"\\`]+|\\.|'[^']*'|"(?:\\.|[^"\\])*"|`[^`]*`)+|\S"#
).unwrap()
});
static ASSIGN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z_]\w*=").unwrap());
fn base(word: &str) -> &str {
    word.rsplit('/').next().unwrap()
}
impl Normalize {
    pub(super) fn parts(&self, command: &str) -> Vec<String> {
        let mut parts = Vec::new();
        let mut words = Vec::new();
        let mut docs: Vec<(&str, bool)> = Vec::new();
        let mut marker = None;
        let mut cursor = 0;
        while let Some(token) = TOKEN.find_at(command, cursor) {
            cursor = token.end();
            let word = token.as_str();
            // Heredoc bodies are opaque, even when they contain unbalanced quotes.
            if word == "\n" {
                for (delimiter, tabs) in docs.drain(..) {
                    for line in command[cursor..].split_inclusive('\n') {
                        cursor += line.len();
                        let line = line.trim_end_matches('\n');
                        let line = if tabs {
                            line.trim_start_matches('\t')
                        } else {
                            line
                        };
                        if line == delimiter {
                            break;
                        }
                    }
                }
            }
            if let Some(tabs) = marker.take() {
                docs.push((word.trim_matches(['\'', '"', '\\']), tabs));
            } else if matches!(word, "<<" | "<<-") {
                marker = Some(word == "<<-");
            } else if matches!(word, ";" | "&&" | "||" | "|" | "\n") {
                self.push(&mut parts, &words);
                words.clear();
            } else if word != "\\\n" {
                words.push(word);
            }
        }
        self.push(&mut parts, &words);
        parts
    }
    fn push(&self, parts: &mut Vec<String>, words: &[&str]) {
        let mut words = words.to_vec();
        for word in &mut words {
            *word = word.trim_start_matches(['(', '{']);
            if !matches!(
                *word,
                "" | "do" | "then" | "else" | "while" | "until" | "if" | "!"
            ) {
                break;
            }
            *word = "";
        }
        let mut rest = words.as_slice();
        while let Some(first) = rest.first() {
            let name = base(first);
            if first.is_empty() || ASSIGN.is_match(first) || self.wrappers.iter().any(|w| w == name)
            {
                rest = &rest[1..];
            } else if self.wrappers_with_value.iter().any(|w| w == name) {
                rest = rest.get(2..).unwrap_or_default();
            } else if let Some(n) = self.wrapper_prefixes.iter().find_map(|prefix| {
                let prefix = prefix.split_whitespace().collect::<Vec<_>>();
                (!prefix.is_empty() && rest.starts_with(&prefix)).then_some(prefix.len())
            }) {
                rest = &rest[n..];
            } else {
                let mut normalized = rest.to_vec();
                normalized[0] = name;
                parts.push(normalized.join(" "));
                break;
            }
        }
    }
}
