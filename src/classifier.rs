mod shell;
use crate::model::{Harness, Kind, Pattern};
use anyhow::{Context, Result, ensure};
use regex::Regex;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    path::Path,
    sync::{LazyLock, OnceLock},
};

pub const ERROR_LIMIT: usize = 8192;

// One immutable policy per CLI invocation, shared by all Rayon workers.
pub static POLICY: OnceLock<Rules> = OnceLock::new();

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
pub fn fingerprint() -> Option<String> {
    POLICY.get().map(|r| r.id.clone())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rules {
    version: u32,
    normalize: shell::Normalize,
    shell: Shell,
    mcp: Mcp,
    cases: Vec<Case>,
    #[serde(skip)]
    id: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Shell {
    skip_exit_codes: Vec<i64>,
    skip_error_patterns: Vec<Matcher>,
    skip_if_any_part: Vec<Matcher>,
    skip_if_last_part: Vec<Matcher>,
    journal: Vec<Rule>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Mcp {
    skip_servers: Vec<String>,
    skip_error_patterns: Vec<Matcher>,
}
#[derive(Deserialize)]
#[serde(try_from = "String")]
struct Matcher(Regex);
impl TryFrom<String> for Matcher {
    type Error = regex::Error;
    fn try_from(s: String) -> Result<Self, Self::Error> {
        Regex::new(&s).map(Self)
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    label: String,
    pattern: Matcher,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    name: String,
    failure: Failure,
    #[serde(deserialize_with = "Option::deserialize")]
    label: Option<String>,
}
#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Type {
    Shell,
    Mcp,
    Other,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Failure {
    kind: Type,
    #[serde(rename = "harness")]
    _harness: Option<Harness>,
    #[serde(default)]
    tool: String,
    mcp_server: Option<String>,
    command: Option<String>,
    exit_code: Option<i64>,
    #[serde(default)]
    error: String,
    #[serde(default)]
    interrupted: bool,
}

static SLOT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{(\w+)\}").unwrap());
static VARIABLE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)"(?:\\.|[^"\\])*"|\B'(?:\\.|[^'\\])*'|`[^`]*`|[^\s]*[/\\]\S*|\b[0-9a-f]{7,}\b|\d+"#,
    )
    .unwrap()
});
pub(crate) static INTERRUPT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^\s*\[?(?:(?:request|tool call|operation) )?(?:interrupted|aborted|cancell?ed)\b",
    )
    .unwrap()
});

static NOISE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:(?:process exited with code|exit code:?)\s+-?\d+$|chunk id:|wall time:|original token count:|output:$|\$\s|(?:\[?warn(?:ing)?\b|npm warn\b|⚠))").unwrap()
});

fn signature(error: &str) -> String {
    let line = error
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !NOISE.is_match(line))
        .unwrap_or_default();
    VARIABLE
        .replace_all(line, "#")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(120)
        .collect()
}

impl Rules {
    pub fn load(path: &Path) -> Result<Self> {
        let bytes =
            std::fs::read(path).with_context(|| format!("read classifier {}", path.display()))?;
        let mut de = serde_json::Deserializer::from_slice(&bytes);
        let mut rules: Self = serde_path_to_error::deserialize(&mut de)?;
        de.end()?;
        ensure!(
            rules.version == 1,
            "unsupported classifier version {}",
            rules.version
        );
        for rule in &rules.shell.journal {
            for slot in SLOT.captures_iter(&rule.label) {
                ensure!(
                    rule.pattern
                        .0
                        .capture_names()
                        .flatten()
                        .any(|name| name == &slot[1]),
                    "shell.journal.label unknown capture {}",
                    &slot[1]
                );
            }
        }
        // Separate these summaries from older whole-error fingerprints.
        rules.id = format!("first-line-v3:{}", digest(&bytes));
        Ok(rules)
    }
    pub fn check(&self) -> Result<()> {
        let mut errors = Vec::new();
        for case in &self.cases {
            let actual = self.decide(&case.failure).0;
            if actual != case.label {
                errors.push(format!(
                    "{} expected {:?}, got {:?}",
                    case.name, case.label, actual
                ));
            }
        }
        ensure!(errors.is_empty(), "{}", errors.join("\n"));
        Ok(())
    }
    fn decide(&self, f: &Failure) -> (Option<String>, String) {
        let parts = self
            .normalize
            .parts(f.command.as_deref().unwrap_or_default());
        let skipped = || {
            (
                None,
                parts
                    .first()
                    .and_then(|p| p.split_whitespace().next())
                    .unwrap_or_default()
                    .to_owned(),
            )
        };
        if f.interrupted || f.kind == Type::Other {
            return skipped();
        }
        if f.kind == Type::Mcp {
            if f.mcp_server
                .as_ref()
                .is_some_and(|s| self.mcp.skip_servers.contains(s))
                || matches_any(&self.mcp.skip_error_patterns, &f.error)
            {
                return skipped();
            }
            return (Some(f.tool.clone()), String::new());
        }
        let s = &self.shell;
        if f.exit_code.is_none_or(|c| s.skip_exit_codes.contains(&c))
            || matches_any(&s.skip_error_patterns, &f.error)
            || parts.iter().any(|p| matches_any(&s.skip_if_any_part, p))
            || parts
                .last()
                .is_some_and(|p| matches_any(&s.skip_if_last_part, p))
        {
            return skipped();
        }
        for part in &parts {
            for rule in &s.journal {
                if let Some(caps) = rule.pattern.0.captures(part) {
                    let label = SLOT.replace_all(&rule.label, |slot: &regex::Captures| {
                        caps.name(&slot[1]).map_or("", |m| m.as_str()).to_owned()
                    });
                    return (Some(label.into_owned()), String::new());
                }
            }
        }
        skipped()
    }

    pub fn pattern(
        &self,
        harness: Harness,
        tool: &str,
        command: Option<&str>,
        exit_code: Option<i64>,
        error: &str,
        interrupted: bool,
    ) -> (Pattern, Option<String>) {
        let server = tool
            .strip_prefix("mcp__")
            .and_then(|s| s.split_once("__"))
            .map(|(s, _)| s.to_owned());
        let kind = if command.is_some() {
            Type::Shell
        } else if server.is_some() {
            Type::Mcp
        } else {
            Type::Other
        };
        let f = Failure {
            kind,
            _harness: Some(harness),
            tool: tool.into(),
            mcp_server: server,
            command: command.map(String::from),
            exit_code,
            interrupted: interrupted || INTERRUPT.is_match(error),
            error: error.chars().take(ERROR_LIMIT).collect(),
        };
        match self.decide(&f) {
            (Some(label), _) => {
                let line = signature(&f.error);
                let mut operations = vec![label];
                let shell_line = if f.kind == Type::Mcp {
                    operations.push(line);
                    None
                } else {
                    (!line.is_empty()).then_some(line)
                };
                (
                    Pattern {
                        kind: Kind::Journal,
                        operations,
                    },
                    shell_line,
                )
            }
            (_, word) => {
                let kind = match f.kind {
                    Type::Shell => "shell",
                    Type::Mcp => "mcp",
                    Type::Other => "other",
                };
                let safe = if crate::analyze::identifier(&word) {
                    word
                } else {
                    String::new()
                };
                (
                    Pattern {
                        kind: Kind::Skipped,
                        operations: vec![kind.into(), safe],
                    },
                    None,
                )
            }
        }
    }
}
fn matches_any(patterns: &[Matcher], text: &str) -> bool {
    patterns.iter().any(|p| p.0.is_match(text))
}
