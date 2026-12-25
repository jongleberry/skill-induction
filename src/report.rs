mod failures;
use crate::model::{Evidence, Example, Harness, Kind, Pattern};
use crate::scan::{Entries, Format};
pub use failures::{is_failure_report, merge};
use serde::Serialize;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

#[derive(Default, Serialize)]
struct Coverage {
    files: u64,
    sessions: u64,
    turns: u64,
    calls: u64,
    usage_records: u64,
    skipped_records: u64,
}

#[derive(Default)]
struct Aggregate {
    occurrences: u64,
    attempts: u64,
    uncached_input_tokens: u64,
    sessions: u64,
    temporary_sessions: u64,
    code_review_sessions: u64,
    harnesses: BTreeSet<Harness>,
    models_by_harness: BTreeMap<Harness, ModelCounts>,
    repositories: BTreeSet<String>,
    repository_unknown_occurrences: u64,
    examples: Vec<Example>,
    activity: BTreeMap<String, Breakdown>,
    recovery: Recovery,
}

#[derive(Default, Serialize, serde::Deserialize)]
struct ModelCounts {
    models: BTreeMap<String, u64>,
    unknown_occurrences: u64,
}

#[derive(Default)]
struct Recovery {
    attempt_histogram: BTreeMap<u64, u64>,
    recovered: u64,
    timed_calls: u64,
    observed_ms: u64,
}

impl Recovery {
    fn add(&mut self, evidence: &Evidence) {
        *self.attempt_histogram.entry(evidence.attempts).or_default() += 1;
        self.recovered += evidence.recovered;
        self.timed_calls += evidence.timed_calls;
        self.observed_ms = self.observed_ms.saturating_add(evidence.observed_ms);
    }

    fn impact(self, sessions: u64) -> Impact {
        // Lower median, so one busy transcript does not dominate the rank.
        let mut rank = sessions.saturating_sub(1) / 2;
        let median_attempts = self
            .attempt_histogram
            .into_iter()
            .find_map(|(attempts, count)| {
                if rank < count {
                    Some(attempts)
                } else {
                    rank -= count;
                    None
                }
            })
            .unwrap_or_default();
        Impact {
            median_attempts,
            recovered: self.recovered,
            timed_calls: self.timed_calls,
            observed_ms: self.observed_ms,
        }
    }
}

#[derive(Serialize)]
struct Impact {
    median_attempts: u64,
    recovered: u64,
    timed_calls: u64,
    observed_ms: u64,
}

#[derive(Default, Serialize)]
struct Breakdown {
    operation: String,
    occurrences: u64,
    example: Option<Example>,
}

impl Aggregate {
    fn add(
        &mut self,
        evidence: &Evidence,
        path: &Path,
        session: &str,
        harness: Harness,
    ) -> Option<Example> {
        let new_harness = self.harnesses.insert(harness);
        self.occurrences += evidence.occurrences;
        self.attempts += evidence.attempts;
        self.uncached_input_tokens += evidence.uncached_input_tokens;
        let model_counts = self.models_by_harness.entry(harness).or_default();
        for (model, count) in &evidence.models {
            *model_counts.models.entry(model.clone()).or_default() += count;
        }
        model_counts.unknown_occurrences += evidence
            .occurrences
            .saturating_sub(evidence.models.values().sum());
        self.repositories
            .extend(evidence.repositories.keys().cloned());
        self.repository_unknown_occurrences += evidence
            .occurrences
            .saturating_sub(evidence.repositories.values().sum());
        let example = evidence.examples.first().map(|location| Example {
            source: path.to_string_lossy().into_owned(),
            session: session.to_owned(),
            location: location.clone(),
            harness,
            model: evidence.first_attribution.model.clone(),
            repository: evidence.first_attribution.repository.clone(),
            related_location: evidence.related_location.clone(),
        });
        if let Some(example) = &example {
            if self.examples.len() < 3 {
                self.examples.push(example.clone());
            } else if new_harness {
                self.examples[2] = example.clone();
            }
        }
        example
    }
}

#[derive(Serialize)]
struct Finding {
    #[serde(flatten)]
    pattern: Pattern,
    score: u64,
    occurrences: u64,
    sessions: u64,
    #[serde(skip_serializing_if = "is_zero")]
    temporary_sessions: u64,
    #[serde(skip_serializing_if = "is_zero")]
    code_review_sessions: u64,
    attempts: u64,
    uncached_input_tokens: u64,
    harnesses: BTreeSet<Harness>,
    models_by_harness: BTreeMap<Harness, ModelCounts>,
    #[serde(skip_serializing_if = "Option::is_none")]
    repository: Option<String>,
    repository_count: usize,
    repository_unknown_occurrences: u64,
    examples: Vec<Example>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    activity: Vec<Breakdown>,
    #[serde(skip_serializing_if = "Option::is_none")]
    recovery: Option<Impact>,
}

fn is_zero(value: &u64) -> bool {
    *value == 0
}

#[derive(Serialize)]
pub struct Report {
    schema_version: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    host: Option<String>,
    coverage: BTreeMap<Harness, Coverage>,
    skipped_sources: usize,
    skipped_source_examples: Vec<(PathBuf, String)>,
    matched_patterns: usize,
    findings: Vec<Finding>,
    #[serde(flatten)]
    failures: Option<failures::Failures>,
}

pub fn build(
    entries: &Entries,
    issues: BTreeMap<PathBuf, String>,
    host: Option<String>,
    limit: usize,
    all: bool,
    exclude_temporary: bool,
) -> Report {
    let mut failures = failures::Collector::default();
    let mut coverage = BTreeMap::<Harness, Coverage>::new();
    let mut aggregate = BTreeMap::<Pattern, Aggregate>::new();
    // One Devin session can exist as both native history and an exported copy.
    let mut devin_ids = BTreeSet::new();
    let entries = entries
        .iter()
        .filter(|(_, entry)| entry.format != Format::DevinExport)
        .chain(
            entries
                .iter()
                .filter(|(_, entry)| entry.format == Format::DevinExport),
        );
    for (path, entry) in entries {
        let harness = entry.format.harness();
        let stats = coverage.entry(harness).or_default();
        stats.files += 1;
        stats.skipped_records += entry.skipped_records;
        for session in &entry.sessions {
            if harness == Harness::Devin && !devin_ids.insert(&session.id) {
                continue;
            }
            if (session.turns + session.calls + session.usage_records == 0
                && session.patterns.is_empty())
                || (exclude_temporary && session.temporary)
            {
                continue;
            }
            stats.sessions += 1;
            stats.turns += session.turns;
            stats.calls += session.calls;
            stats.usage_records += session.usage_records;
            let mut sandbox_seen = false;
            for (pattern, evidence) in &session.patterns {
                if pattern.kind.weight().is_none() {
                    failures.add(
                        pattern,
                        evidence,
                        path,
                        &session.id,
                        harness,
                        host.as_deref().unwrap_or("unknown"),
                    );
                } else if pattern.kind == Kind::Sandbox {
                    let group = Pattern {
                        kind: Kind::Sandbox,
                        operations: vec![],
                    };
                    let finding = aggregate.entry(group).or_default();
                    finding.sessions += u64::from(!sandbox_seen);
                    finding.temporary_sessions += u64::from(!sandbox_seen && session.temporary);
                    finding.code_review_sessions += u64::from(!sandbox_seen && session.code_review);
                    sandbox_seen = true;
                    let example = finding.add(evidence, path, &session.id, harness);
                    let name = pattern
                        .operations
                        .first()
                        .map(String::as_str)
                        .unwrap_or("unknown_tool");
                    let operation = finding.activity.entry(name.to_owned()).or_default();
                    operation.occurrences += evidence.occurrences;
                    operation.operation = name.to_owned();
                    if operation.example.is_none() {
                        operation.example = example;
                    }
                } else {
                    let finding = aggregate.entry(pattern.clone()).or_default();
                    finding.sessions += 1;
                    finding.temporary_sessions += u64::from(session.temporary);
                    finding.code_review_sessions += u64::from(session.code_review);
                    finding.add(evidence, path, &session.id, harness);
                    if pattern.kind.measures_recovery() {
                        finding.recovery.add(evidence);
                    }
                }
            }
        }
    }
    remove_non_closed_workflows(&mut aggregate);
    let mut findings: Vec<_> = aggregate
        .into_iter()
        .filter_map(|(pattern, finding)| {
            let visible = match pattern.kind {
                Kind::RepeatedWorkflow
                | Kind::GappedWorkflow
                | Kind::ToolDependency
                | Kind::ParallelCandidate => finding.sessions >= 3,
                Kind::CacheMiss => finding.occurrences >= 2,
                Kind::ToolFailure | Kind::MissingInput => {
                    finding.sessions >= 2 || finding.occurrences >= 3
                }
                Kind::Sandbox => finding.sessions >= 2 || finding.occurrences >= 3,
                _ => true,
            };
            if !visible && !all {
                return None;
            }
            let recovery = pattern
                .kind
                .measures_recovery()
                .then(|| finding.recovery.impact(finding.sessions));
            let effort = recovery.as_ref().map_or(0, |impact| {
                finding.sessions * impact.median_attempts.min(8)
                    + u64::from((impact.observed_ms / 1000 + 1).ilog2())
            });
            let score = pattern.kind.weight()?
                * (finding.sessions * 2
                    + u64::from(finding.occurrences.max(1).ilog2())
                    + 1
                    + effort)
                + u64::from((finding.uncached_input_tokens / 8192 + 1).ilog2());
            let mut activity: Vec<_> = finding.activity.into_values().collect();
            activity.sort_by(|a, b| {
                (Reverse(a.occurrences), &a.operation).cmp(&(Reverse(b.occurrences), &b.operation))
            });
            activity.truncate(5);
            let repository_count = finding.repositories.len();
            let repository = if repository_count == 1 && finding.repository_unknown_occurrences == 0
            {
                finding.repositories.into_iter().next()
            } else {
                None
            };
            Some(Finding {
                pattern,
                score,
                occurrences: finding.occurrences,
                sessions: finding.sessions,
                temporary_sessions: finding.temporary_sessions,
                code_review_sessions: finding.code_review_sessions,
                attempts: finding.attempts,
                uncached_input_tokens: finding.uncached_input_tokens,
                harnesses: finding.harnesses,
                models_by_harness: finding.models_by_harness,
                repository,
                repository_count,
                repository_unknown_occurrences: finding.repository_unknown_occurrences,
                examples: finding.examples,
                activity,
                recovery,
            })
        })
        .collect();
    findings.sort_by(|a, b| {
        (Reverse(a.score), Reverse(a.sessions), &a.pattern).cmp(&(
            Reverse(b.score),
            Reverse(b.sessions),
            &b.pattern,
        ))
    });
    let matched_patterns = findings.len();
    if !all {
        let mut shown_operations = BTreeSet::new();
        findings.retain(|finding| {
            !matches!(
                finding.pattern.kind,
                Kind::RepeatedWorkflow | Kind::GappedWorkflow
            ) || shown_operations.insert((
                finding.pattern.kind.clone(),
                finding
                    .pattern
                    .operations
                    .iter()
                    .cloned()
                    .collect::<BTreeSet<_>>(),
            ))
        });
    }
    findings.truncate(limit);
    Report {
        schema_version: 4,
        failures: crate::classifier::fingerprint().map(|id| failures.finish(id, all)),
        host,
        coverage,
        skipped_sources: issues.len(),
        skipped_source_examples: issues.into_iter().take(5).collect(),
        matched_patterns,
        findings,
    }
}

fn remove_non_closed_workflows(aggregate: &mut BTreeMap<Pattern, Aggregate>) {
    let support: BTreeMap<_, _> = aggregate
        .iter()
        .filter(|(pattern, _)| {
            pattern.kind == Kind::RepeatedWorkflow && pattern.operations.len() >= 2
        })
        .map(|(pattern, finding)| (pattern.operations.as_slice(), finding.sessions))
        .collect();
    let redundant: BTreeSet<_> = support
        .iter()
        .flat_map(|(sequence, sessions)| {
            // A longer chain only occurs in sessions supporting each contiguous fragment.
            // Equal support for any supersequence implies equal support for a one-step extension.
            [&sequence[..sequence.len() - 1], &sequence[1..]]
                .into_iter()
                .filter(|fragment| support.get(fragment) == Some(sessions))
                .map(<[String]>::to_vec)
        })
        .collect();
    aggregate.retain(|pattern, _| {
        pattern.kind != Kind::RepeatedWorkflow || !redundant.contains(&pattern.operations)
    });
}

#[cfg(test)]
mod tests;
