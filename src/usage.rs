//! Totals the tokens each harness recorded, and prices them from a file.
mod prices;
mod read;

use crate::model::Harness;
use crate::scan::Discovery;
use anyhow::{Result, ensure};
use prices::Prices;
use rayon::prelude::*;
use read::Transcript;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionType {
    Interactive,
    Headless,
    Subagent,
    ApprovalReviewer,
    Unknown,
}

#[derive(Clone, Copy, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Directory {
    Project,
    Temporary,
    CodeReview,
    Unknown,
}

#[derive(Clone, Copy, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub enum Context {
    #[serde(rename = "up_to_50k")]
    UpTo50k,
    #[serde(rename = "up_to_100k")]
    UpTo100k,
    #[serde(rename = "up_to_200k")]
    UpTo200k,
    #[serde(rename = "up_to_272k")]
    UpTo272k,
    #[serde(rename = "up_to_400k")]
    UpTo400k,
    #[serde(rename = "over_400k")]
    Over400k,
    /// The harness totals several requests in one record.
    #[serde(rename = "unknown")]
    Unknown,
}

impl Context {
    pub const LIMITS: [u64; 5] = [50_000, 100_000, 200_000, 272_000, 400_000];

    pub fn of(tokens: Option<u64>) -> Self {
        let Some(tokens) = tokens else {
            return Self::Unknown;
        };
        let sizes = [
            Self::UpTo50k,
            Self::UpTo100k,
            Self::UpTo200k,
            Self::UpTo272k,
            Self::UpTo400k,
            Self::Over400k,
        ];
        sizes[Self::LIMITS.partition_point(|limit| *limit < tokens)]
    }
}

#[derive(Clone, Copy, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
enum Idle {
    #[serde(rename = "under_5m")]
    Under5m,
    #[serde(rename = "5m_to_1h")]
    Under1h,
    #[serde(rename = "over_1h")]
    Over1h,
    #[serde(rename = "unknown")]
    Unknown,
}

impl Idle {
    fn between(before: Option<f64>, after: Option<f64>) -> Self {
        match before.zip(after).map(|(before, after)| after - before) {
            None => Self::Unknown,
            Some(gap) if gap < 300.0 => Self::Under5m,
            Some(gap) if gap < 3600.0 => Self::Under1h,
            Some(_) => Self::Over1h,
        }
    }
}

#[derive(Clone, Copy, Default, Deserialize, Serialize)]
pub struct Tokens {
    pub calls: u64,
    pub uncached_input: u64,
    pub cache_write_5m: u64,
    pub cache_write_1h: u64,
    pub cache_write_unspecified: u64,
    pub cache_read: u64,
    pub output: u64,
}

impl Tokens {
    fn add(&mut self, other: &Self) {
        self.calls += other.calls;
        self.uncached_input += other.uncached_input;
        self.cache_write_5m += other.cache_write_5m;
        self.cache_write_1h += other.cache_write_1h;
        self.cache_write_unspecified += other.cache_write_unspecified;
        self.cache_read += other.cache_read;
        self.output += other.output;
    }

    fn written(&self) -> u64 {
        self.cache_write_5m + self.cache_write_1h + self.cache_write_unspecified
    }

    /// The prompt size of a single request.
    pub fn context(&self) -> u64 {
        self.uncached_input + self.written() + self.cache_read
    }
}

#[derive(Clone, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct Key {
    host: String,
    harness: Harness,
    model: String,
    repository: String,
    session_type: SessionType,
    directory: Directory,
    context: Context,
}

/// Which records to read.
pub struct Selection {
    pub since: u64,
    pub exclude_temporary: bool,
}

impl Selection {
    pub fn includes(&self, at: Option<f64>) -> bool {
        at.is_none_or(|at| at >= self.since as f64)
    }
}

#[derive(Deserialize, Serialize)]
struct Row {
    #[serde(flatten)]
    key: Key,
    #[serde(flatten)]
    tokens: Tokens,
    // Priced again on every merge, so a stored value is never read back.
    #[serde(skip_deserializing)]
    list_price_usd: Value,
}

#[derive(Default, Deserialize, Serialize)]
struct Escalated {
    requests: u64,
    denied: u64,
}

#[derive(Deserialize, Serialize)]
struct Rewrite {
    model: String,
    idle_before: Idle,
    rewrites: u64,
    /// Prompt tokens sent again at the uncached or cache-write price.
    tokens: u64,
}

#[derive(Default, Deserialize, Serialize)]
struct Activity {
    /// Transcripts with at least one counted request.
    sessions: u64,
    sessions_without_usage: u64,
    skipped_records: u64,
    /// Null when the harness does not record compactions.
    compactions: Option<u64>,
    sandbox_escalations: Escalated,
    escalations_by_command: BTreeMap<String, Escalated>,
    cache_rewrites: Vec<Rewrite>,
}

#[derive(Default, Deserialize, Serialize)]
pub struct Usage {
    usage_schema_version: u32,
    analyzer_version: u32,
    hosts: BTreeSet<String>,
    since: u64,
    skipped_sources: usize,
    skipped_source_examples: Vec<(PathBuf, String)>,
    #[serde(skip_deserializing)]
    prices: Value,
    #[serde(skip_deserializing)]
    totals: BTreeMap<&'static str, Vec<Value>>,
    harnesses: BTreeMap<Harness, Activity>,
    rows: Vec<Row>,
}

const SCHEMA_VERSION: u32 = 1;

/// Rows and rewrites keyed for addition; the report stores them as lists.
#[derive(Default)]
struct Sums {
    rows: BTreeMap<Key, Tokens>,
    rewrites: BTreeMap<(Harness, String, Idle), (u64, u64)>,
    harnesses: BTreeMap<Harness, Activity>,
    seen: HashSet<(Harness, String)>,
}

fn known(value: &str) -> String {
    if value.is_empty() { "unknown" } else { value }.into()
}

impl Sums {
    // Forked sessions copy earlier records, so an ID counts once across every transcript.
    fn first(&mut self, harness: Harness, id: &str) -> bool {
        id.is_empty() || self.seen.insert((harness, id.into()))
    }

    fn add(&mut self, transcript: Transcript, host: &str) {
        let harness = transcript.harness;
        let mut counted = false;
        // Each model's previous request: its time, prompt size, and how much of it was cached.
        let mut previous = HashMap::<String, (Option<f64>, u64, u64)>::new();
        for call in transcript.calls {
            // A copied request is still the one that filled the cache for the next.
            let first = self.first(harness, &call.id);
            counted |= first;
            let key = Key {
                host: host.into(),
                harness,
                model: known(&call.model),
                repository: known(transcript.repository.as_deref().unwrap_or_default()),
                session_type: transcript.session_type,
                directory: transcript.directory,
                context: Context::of(call.context),
            };
            if first {
                self.rows.entry(key).or_default().add(&call.tokens);
            }
            let Some(context) = call.context else {
                previous.remove(&call.model);
                continue;
            };
            let read = call.tokens.cache_read;
            if first
                && let Some((at, size, cached)) = previous.get(&call.model)
                && *cached >= 8192
                && *cached >= size / 2
                // A much smaller prompt was compacted, so its cache could not have matched.
                && context >= size - size / 4
                && read < cached / 5
            {
                let idle = Idle::between(*at, call.at);
                let sum = self
                    .rewrites
                    .entry((harness, known(&call.model), idle))
                    .or_default();
                sum.0 += 1;
                sum.1 += context - read;
            }
            let cached = read + call.tokens.written();
            previous.insert(call.model, (call.at, context, cached));
        }
        let escalations: Vec<_> = transcript
            .escalations
            .into_iter()
            .filter(|request| self.first(harness, &request.id))
            .collect();
        let compactions = transcript
            .compactions
            .map(|ids| ids.iter().filter(|id| self.first(harness, id)).count() as u64);
        let activity = self.harnesses.entry(harness).or_default();
        activity.sessions += u64::from(counted);
        activity.sessions_without_usage += u64::from(!counted);
        activity.skipped_records += transcript.skipped_records;
        if let Some(count) = compactions {
            *activity.compactions.get_or_insert_default() += count;
        }
        for request in escalations {
            let command = activity
                .escalations_by_command
                .entry(request.operation)
                .or_default();
            for total in [command, &mut activity.sandbox_escalations] {
                total.requests += 1;
                total.denied += u64::from(request.denied);
            }
        }
    }

    fn merge(&mut self, harness: Harness, other: Activity) {
        for rewrite in other.cache_rewrites {
            let sum = self
                .rewrites
                .entry((harness, rewrite.model, rewrite.idle_before))
                .or_default();
            sum.0 += rewrite.rewrites;
            sum.1 += rewrite.tokens;
        }
        let activity = self.harnesses.entry(harness).or_default();
        activity.sessions += other.sessions;
        activity.sessions_without_usage += other.sessions_without_usage;
        activity.skipped_records += other.skipped_records;
        if let Some(count) = other.compactions {
            *activity.compactions.get_or_insert_default() += count;
        }
        for (command, other) in other.escalations_by_command {
            let command = activity.escalations_by_command.entry(command).or_default();
            for total in [command, &mut activity.sandbox_escalations] {
                total.requests += other.requests;
                total.denied += other.denied;
            }
        }
    }

    fn finish(self, prices: Option<&Prices>) -> Usage {
        let mut harnesses = self.harnesses;
        for ((harness, model, idle_before), (rewrites, tokens)) in self.rewrites {
            let activity = harnesses.entry(harness).or_default();
            activity.cache_rewrites.push(Rewrite {
                model,
                idle_before,
                rewrites,
                tokens,
            });
        }
        let rows: Vec<_> = self
            .rows
            .into_iter()
            .map(|(key, tokens)| {
                let cost = prices.and_then(|prices| prices.cost(&key, &tokens));
                (key, tokens, cost)
            })
            .collect();
        Usage {
            usage_schema_version: SCHEMA_VERSION,
            analyzer_version: crate::scan::ANALYZER_VERSION,
            prices: prices.map_or(
                Value::Null,
                |prices| json!({ "source": prices.source, "as_of": prices.as_of }),
            ),
            totals: totals(&rows),
            harnesses,
            rows: rows
                .into_iter()
                .map(|(key, tokens, cost)| Row {
                    key,
                    tokens,
                    list_price_usd: price(cost),
                })
                .collect(),
            ..Usage::default()
        }
    }
}

fn price(cost: Option<f64>) -> Value {
    cost.map_or("unpriced".into(), |usd| ((usd * 1e4).round() / 1e4).into())
}

fn totals(rows: &[(Key, Tokens, Option<f64>)]) -> BTreeMap<&'static str, Vec<Value>> {
    let mut totals = BTreeMap::new();
    for (name, fields) in [
        ("by_harness", &["harness"][..]),
        ("by_host", &["host", "harness"]),
        ("by_model", &["harness", "model"]),
        ("by_repository", &["harness", "repository"]),
        ("by_session_type", &["harness", "session_type"]),
        ("by_directory", &["harness", "directory"]),
        ("by_context", &["harness", "context"]),
    ] {
        // Tokens, dollars when any row has a price, and calls without one.
        let mut groups = BTreeMap::<Vec<String>, (Tokens, Option<f64>, u64)>::new();
        for (key, tokens, cost) in rows {
            let key = json!(key);
            let group = fields
                .iter()
                .map(|field| crate::json::string(&key, field).to_owned())
                .collect();
            let sum = groups.entry(group).or_default();
            sum.0.add(tokens);
            match cost {
                Some(cost) => *sum.1.get_or_insert_default() += cost,
                None => sum.2 += tokens.calls,
            }
        }
        let mut groups: Vec<_> = groups.into_iter().collect();
        groups.sort_by_key(|(_, (tokens, cost, _))| {
            let cents = cost.map(|usd| (usd * 100.0) as u64);
            Reverse((cents, tokens.context() + tokens.output))
        });
        let groups = groups
            .into_iter()
            .map(|(group, (tokens, cost, unpriced))| {
                let mut value = json!(tokens);
                for (field, name) in fields.iter().zip(group) {
                    value[field] = name.into();
                }
                value["list_price_usd"] = price(cost);
                value["unpriced_calls"] = unpriced.into();
                value
            })
            .collect();
        totals.insert(name, groups);
    }
    totals
}

pub fn collect(
    discovery: Discovery,
    selection: &Selection,
    host: Option<String>,
    prices: Option<&Prices>,
) -> Usage {
    let results: Vec<_> = discovery
        .inputs
        .into_par_iter()
        .map(|(path, format)| {
            let result = read::read(&path, format, selection);
            (path, format, result)
        })
        .collect();
    let mut issues = discovery.issues;
    let mut sums = Sums::default();
    let name = host.as_deref().unwrap_or("unknown");
    // One Devin session can exist as both native history and an exported copy.
    let mut devin = HashSet::new();
    // A deleted worktree takes the repository that another transcript shows for its name.
    let mut names = HashMap::<String, BTreeSet<String>>::new();
    for repository in results
        .iter()
        .flat_map(|(_, _, result)| result.iter().flatten())
        .filter_map(|transcript| transcript.repository.as_ref())
    {
        let name = repository.rsplit('/').next().unwrap_or_default();
        names
            .entry(name.into())
            .or_default()
            .insert(repository.clone());
    }
    let (exports, native): (Vec<_>, Vec<_>) = results
        .into_iter()
        .partition(|(_, format, _)| *format == crate::scan::Format::DevinExport);
    for (path, _, result) in native.into_iter().chain(exports) {
        match result {
            Ok(transcripts) => {
                for mut transcript in transcripts {
                    if let Some(worktree) = transcript.worktree.take() {
                        transcript.repository = Some(match names.get(&worktree) {
                            Some(found) if found.len() == 1 => found.first().unwrap().clone(),
                            _ => worktree,
                        });
                    }
                    let copied = transcript.harness == Harness::Devin
                        && !devin.insert(transcript.session.clone());
                    let left_out =
                        selection.exclude_temporary && transcript.directory == Directory::Temporary;
                    if !copied && !left_out && !transcript.outside() {
                        sums.add(transcript, name);
                    }
                }
            }
            Err(error) => {
                issues.insert(path, format!("{error:#}"));
            }
        }
    }
    Usage {
        hosts: host.into_iter().collect(),
        since: selection.since,
        skipped_sources: issues.len(),
        skipped_source_examples: issues.into_iter().take(5).collect(),
        ..sums.finish(prices)
    }
}

pub fn load_prices(path: Option<&Path>) -> Result<Option<Prices>> {
    path.map(Prices::load).transpose()
}

fn load(path: &Path) -> Result<Usage> {
    let file = std::fs::File::open(path)?;
    Ok(serde_json::from_reader(std::io::BufReader::new(file))?)
}

/// Whether a new report may replace this file. A report from an older build counts.
pub fn is_usage_report(path: &Path) -> bool {
    std::fs::File::open(path)
        .ok()
        .and_then(|file| serde_json::from_reader::<_, Value>(std::io::BufReader::new(file)).ok())
        .is_some_and(|report| report["usage_schema_version"].is_u64())
}

pub fn merge(paths: &[PathBuf], prices: Option<&Prices>) -> Result<Usage> {
    let mut sums = Sums::default();
    let mut hosts = BTreeSet::new();
    let mut scope = None;
    let mut skipped_sources = 0;
    let mut examples = Vec::new();
    for path in paths {
        let report = load(path)?;
        ensure!(
            !report.hosts.is_empty() && report.hosts.is_disjoint(&hosts),
            "each report requires a distinct --host"
        );
        let version = (report.usage_schema_version, report.analyzer_version);
        let (first_version, since) = *scope.get_or_insert((version, report.since));
        ensure!(
            first_version == version,
            "analyzer version mismatch; rerun every host with the same build"
        );
        ensure!(
            since == report.since,
            "reports cover different periods; rerun every host with the same --since"
        );
        hosts.extend(report.hosts);
        skipped_sources += report.skipped_sources;
        examples.extend(report.skipped_source_examples);
        for row in report.rows {
            sums.rows.entry(row.key).or_default().add(&row.tokens);
        }
        for (harness, activity) in report.harnesses {
            sums.merge(harness, activity);
        }
    }
    examples.truncate(5);
    let ((usage_schema_version, analyzer_version), since) = scope.unwrap_or_default();
    Ok(Usage {
        usage_schema_version,
        analyzer_version,
        hosts,
        since,
        skipped_sources,
        skipped_source_examples: examples,
        ..sums.finish(prices)
    })
}
