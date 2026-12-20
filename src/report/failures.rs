use super::*;
use anyhow::{Result, ensure};
use serde::Deserialize;

#[derive(Deserialize, Serialize)]
struct Pointer {
    host: String,
    #[serde(flatten)]
    example: Example,
}

#[derive(Default, Deserialize, Serialize)]
struct Group {
    label: String,
    signature: String,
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
    journal_failures: Vec<Group>,
    skipped_failures: Vec<Skip>,
    skipped_truncated: bool,
}
#[derive(Default)]
pub(super) struct Collector {
    groups: BTreeMap<(String, String), Group>,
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
        let key = (pattern.operations[0].clone(), pattern.operations[1].clone());
        if pattern.kind == Kind::Skipped {
            *self.skips.entry(key).or_default() += evidence.occurrences;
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
            label: key.0,
            signature: key.1,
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
            journal_failures,
            skipped_failures,
            skipped_truncated,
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
    for path in paths {
        let Input { host, failures } =
            serde_json::from_reader(std::io::BufReader::new(std::fs::File::open(path)?))?;
        ensure!(
            !host.is_empty() && hosts.insert(host),
            "each report requires a distinct --host"
        );
        ensure!(
            !failures.skipped_truncated,
            "collect host reports with --all for complete skipped counts"
        );
        ensure!(
            id.get_or_insert_with(|| failures.classifier_id.clone()) == &failures.classifier_id,
            "classifier mismatch"
        );
        for g in failures.journal_failures {
            collector.combine(g)
        }
        for s in failures.skipped_failures {
            *collector.skips.entry((s.kind, s.command)).or_default() += s.occurrences;
        }
    }
    Ok(collector.finish(id.unwrap(), false))
}
