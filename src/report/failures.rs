use super::*;
use anyhow::{Result, ensure};
use serde::Deserialize;

#[derive(Deserialize, Serialize)]
struct Pointer {
    host: String,
    #[serde(flatten)]
    example: Example,
}

#[derive(Deserialize, Serialize)]
struct LineCount {
    line: String,
    occurrences: u64,
}

#[derive(Default, Deserialize, Serialize)]
struct Group {
    label: String,
    signature: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    top_errors: Vec<LineCount>,
    // Only --all needs the tail to reconstruct exact global ranks.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    additional_errors: BTreeMap<String, u64>,
    occurrences: u64,
    sessions: u64,
    transcripts: u64,
    hosts: BTreeMap<String, u64>,
    harnesses: BTreeSet<Harness>,
    models_by_harness: BTreeMap<Harness, ModelCounts>,
    repositories: BTreeSet<String>,
    repository_unknown_occurrences: u64,
    examples: Vec<Pointer>,
}

#[derive(Serialize, Deserialize)]
struct Skip {
    kind: String,
    command: String,
    occurrences: u64,
}

#[derive(Serialize, Deserialize)]
pub struct Failures {
    classifier_id: String,
    /// Absent in reports written before the analyzer version existed (counts as 0).
    #[serde(default)]
    analyzer_version: u32,
    journal_failures: Vec<Group>,
    skipped_failures: Vec<Skip>,
    skipped_truncated: bool,
    errors_truncated: bool,
}
#[derive(Default)]
pub(super) struct Collector {
    groups: BTreeMap<(String, Option<String>), Group>,
    skips: BTreeMap<(String, String), u64>,
    last_path: BTreeMap<Pattern, PathBuf>,
    sessions: BTreeSet<(Pattern, Harness, String)>,
}

impl Collector {
    pub(super) fn add(
        &mut self,
        pattern: &Pattern,
        evidence: &Evidence,
        path: &Path,
        session: &str,
        harness: Harness,
        host: &str,
    ) {
        let label = pattern.operations[0].clone();
        if pattern.kind == Kind::Skipped {
            *self
                .skips
                .entry((label, pattern.operations[1].clone()))
                .or_default() += evidence.occurrences;
            return;
        }
        let mut a = Aggregate::default();
        a.add(evidence, path, session, harness);
        let transcripts = u64::from(
            self.last_path
                .insert(pattern.clone(), path.into())
                .as_deref()
                != Some(path),
        );
        let sessions = u64::from(
            self.sessions
                .insert((pattern.clone(), harness, session.into())),
        );
        self.combine(Group {
            label,
            signature: pattern.operations.get(1).cloned(),
            top_errors: Vec::new(),
            additional_errors: evidence.shell_lines.clone(),
            occurrences: a.occurrences,
            sessions,
            transcripts,
            hosts: BTreeMap::from([(host.into(), a.occurrences)]),
            harnesses: a.harnesses,
            models_by_harness: a.models_by_harness,
            repositories: a.repositories,
            repository_unknown_occurrences: a.repository_unknown_occurrences,
            examples: a
                .examples
                .into_iter()
                .map(|example| Pointer {
                    host: host.into(),
                    example,
                })
                .collect(),
        });
    }

    fn combine(&mut self, g: Group) {
        let dest = self
            .groups
            .entry((g.label.clone(), g.signature.clone()))
            .or_default();
        dest.label = g.label;
        dest.signature = g.signature;
        for (line, n) in g
            .additional_errors
            .into_iter()
            .chain(g.top_errors.into_iter().map(|e| (e.line, e.occurrences)))
        {
            *dest.additional_errors.entry(line).or_default() += n;
        }
        dest.sessions += g.sessions;
        dest.transcripts += g.transcripts;
        dest.occurrences += g.occurrences;
        dest.harnesses.extend(g.harnesses);
        dest.repositories.extend(g.repositories);
        dest.repository_unknown_occurrences += g.repository_unknown_occurrences;
        dest.examples
            .extend(g.examples.into_iter().take(3 - dest.examples.len()));
        for (host, n) in g.hosts {
            *dest.hosts.entry(host).or_default() += n;
        }
        for (h, counts) in g.models_by_harness {
            let models = dest.models_by_harness.entry(h).or_default();
            models.unknown_occurrences += counts.unknown_occurrences;
            for (model, n) in counts.models {
                *models.models.entry(model).or_default() += n;
            }
        }
    }

    pub(super) fn finish(self, classifier_id: String, all: bool) -> Failures {
        let mut journal_failures: Vec<_> = self.groups.into_values().collect();
        let mut errors_truncated = false;
        for group in &mut journal_failures {
            let mut lines: Vec<_> = std::mem::take(&mut group.additional_errors)
                .into_iter()
                .collect();
            lines.sort_by_key(|(_, n)| Reverse(*n));
            let mut ranked = lines.into_iter();
            group.top_errors = ranked
                .by_ref()
                .take(5)
                .map(|(line, occurrences)| LineCount { line, occurrences })
                .collect();
            if all {
                group.additional_errors = ranked.collect();
            } else {
                errors_truncated |= ranked.len() > 0;
            }
        }
        journal_failures.sort_by_key(|g| Reverse(g.occurrences));
        let mut skipped_failures: Vec<_> = self
            .skips
            .into_iter()
            .map(|((kind, command), occurrences)| Skip {
                kind,
                command,
                occurrences,
            })
            .collect();
        skipped_failures.sort_by_key(|s| Reverse(s.occurrences));
        let skipped_truncated = !all && skipped_failures.len() > 10;
        if skipped_truncated {
            skipped_failures.truncate(10);
        }
        Failures {
            classifier_id,
            analyzer_version: crate::scan::ANALYZER_VERSION,
            journal_failures,
            skipped_failures,
            skipped_truncated,
            errors_truncated,
        }
    }
}

#[derive(Deserialize)]
struct Input {
    host: String,
    #[serde(flatten)]
    failures: Failures,
}
pub fn merge(paths: &[PathBuf]) -> Result<Failures> {
    let mut hosts = BTreeSet::new();
    let mut collector = Collector::default();
    let mut id = None;
    let mut version = None;
    for path in paths {
        let Input { host, failures } =
            serde_json::from_reader(std::io::BufReader::new(std::fs::File::open(path)?))?;
        ensure!(
            !host.is_empty() && hosts.insert(host),
            "each report requires a distinct --host"
        );
        ensure!(
            !failures.skipped_truncated && !failures.errors_truncated,
            "collect host reports with --all for complete counts"
        );
        ensure!(
            id.get_or_insert_with(|| failures.classifier_id.clone()) == &failures.classifier_id,
            "classifier mismatch"
        );
        ensure!(
            *version.get_or_insert(failures.analyzer_version) == failures.analyzer_version,
            "analyzer version mismatch: reports come from different analyzer versions \
             (a report without a version counts as older); rerun every host with the same build"
        );
        for g in failures.journal_failures {
            collector.combine(g)
        }
        for s in failures.skipped_failures {
            *collector.skips.entry((s.kind, s.command)).or_default() += s.occurrences;
        }
    }
    let mut merged = collector.finish(id.unwrap(), false);
    merged.analyzer_version = version.unwrap();
    Ok(merged)
}

// Merging may replace only a file that an earlier merge or scan wrote.
pub fn is_failure_report(path: &std::path::Path) -> bool {
    std::fs::File::open(path)
        .ok()
        .and_then(|file| serde_json::from_reader::<_, Failures>(std::io::BufReader::new(file)).ok())
        .is_some()
}
