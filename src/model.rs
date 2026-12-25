use crate::attribution::Attribution;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Harness {
    Claude,
    Codex,
    Grok,
    Agy,
    Devin,
}

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Location {
    Line { line: u64 },
    GrokEvent { line: u64 },
    GrokUsage { turn: u64 },
    AgyStep { step: i64 },
    DevinNode { node: i64 },
    DevinStep { step: u64 },
}

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Journal,
    Skipped,
    MissingCli,
    BadParameters,
    MissingInput,
    Sandbox,
    ToolFailure,
    TurnFailure,
    HarnessStop,
    Retry,
    NearRetry,
    Cycle,
    RepeatedWorkflow,
    GappedWorkflow,
    ToolDependency,
    ParallelCandidate,
    CacheMiss,
}

impl Kind {
    /// Classifier groups have their own report section and no friction score.
    pub fn weight(&self) -> Option<u64> {
        Some(match self {
            Self::Journal | Self::Skipped => return None,
            Self::TurnFailure => 9,
            Self::MissingCli | Self::BadParameters => 6,
            Self::Sandbox | Self::Retry | Self::NearRetry | Self::Cycle => 4,
            Self::CacheMiss | Self::ToolFailure | Self::MissingInput => 2,
            Self::RepeatedWorkflow
            | Self::GappedWorkflow
            | Self::ToolDependency
            | Self::ParallelCandidate
            | Self::HarnessStop => 1,
        })
    }
    pub fn measures_recovery(&self) -> bool {
        matches!(self, Self::Retry | Self::NearRetry | Self::Cycle)
    }
}

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct Pattern {
    pub kind: Kind,
    pub operations: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct Example {
    pub source: String,
    pub session: String,
    pub location: Location,
    pub harness: Harness,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repository: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub related_location: Option<Location>,
}

#[derive(Default, Deserialize, Serialize)]
pub struct Evidence {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub shell_lines: BTreeMap<String, u64>,
    pub occurrences: u64,
    pub attempts: u64,
    pub uncached_input_tokens: u64,
    pub examples: Vec<Location>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub models: BTreeMap<String, u64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub repositories: BTreeMap<String, u64>,
    #[serde(default)]
    pub first_attribution: Attribution,
    pub related_location: Option<Location>,
    pub recovered: u64,
    pub timed_calls: u64,
    pub observed_ms: u64,
}

impl Evidence {
    pub fn add_attributed(
        &mut self,
        location: &Location,
        context: &Attribution,
        attempts: u64,
        tokens: u64,
    ) {
        if self.examples.is_empty() {
            self.first_attribution.clone_from(context);
        }
        if let Some(model) = &context.model {
            *self.models.entry(model.clone()).or_default() += 1;
        }
        if let Some(repository) = &context.repository {
            *self.repositories.entry(repository.clone()).or_default() += 1;
        }
        self.add(location, attempts, tokens);
    }

    pub fn add(&mut self, location: &Location, attempts: u64, tokens: u64) {
        self.occurrences += 1;
        self.attempts += attempts;
        self.uncached_input_tokens += tokens;
        if self.examples.len() < 3 && !self.examples.contains(location) {
            self.examples.push(location.clone());
        }
    }
}

#[derive(Default, Deserialize, Serialize)]
pub struct Session {
    pub id: String,
    /// The session ran in a temporary directory, as eval runs and scratch work do.
    pub temporary: bool,
    /// The session is a code-reviewer run. Such a run is never counted as temporary.
    pub code_review: bool,
    pub turns: u64,
    pub calls: u64,
    pub usage_records: u64,
    pub patterns: BTreeMap<Pattern, Evidence>,
}

// JSON maps require string keys. Keep structured pattern keys in a sorted sequence on disk.
pub mod sessions {
    use super::*;
    use serde::{Deserializer, Serializer};

    #[derive(Deserialize, Serialize)]
    struct Record {
        id: String,
        // Older checkpoints lack it; parse them so the version check can name the problem.
        #[serde(default)]
        temporary: bool,
        #[serde(default)]
        code_review: bool,
        turns: u64,
        calls: u64,
        usage_records: u64,
        patterns: Vec<(Pattern, Evidence)>,
    }

    pub fn serialize<S: Serializer>(
        sessions: &[Session],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Borrowed<'a> {
            id: &'a str,
            temporary: bool,
            code_review: bool,
            turns: u64,
            calls: u64,
            usage_records: u64,
            patterns: Vec<(&'a Pattern, &'a Evidence)>,
        }
        sessions
            .iter()
            .map(|s| Borrowed {
                id: &s.id,
                temporary: s.temporary,
                code_review: s.code_review,
                turns: s.turns,
                calls: s.calls,
                usage_records: s.usage_records,
                patterns: s.patterns.iter().collect(),
            })
            .collect::<Vec<_>>()
            .serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<Session>, D::Error> {
        Ok(Vec::<Record>::deserialize(deserializer)?
            .into_iter()
            .map(|r| Session {
                id: r.id,
                temporary: r.temporary,
                code_review: r.code_review,
                turns: r.turns,
                calls: r.calls,
                usage_records: r.usage_records,
                patterns: r.patterns.into_iter().collect(),
            })
            .collect())
    }
}
