mod analyze;
mod attribution;
mod classifier;
mod dataflow;
mod json;
mod model;
mod report;
mod scan;
mod similar;
mod sqlite;
mod usage;

use anyhow::{Context, Result, bail};
use clap::{Args, Parser, Subcommand, ValueEnum};
use model::Harness;
use scan::{Discovery, State};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, ValueEnum)]
enum Agent {
    Claude,
    Codex,
    Grok,
    Agy,
    Devin,
}

impl From<Agent> for Harness {
    fn from(value: Agent) -> Self {
        match value {
            Agent::Claude => Self::Claude,
            Agent::Codex => Self::Codex,
            Agent::Grok => Self::Grok,
            Agent::Agy => Self::Agy,
            Agent::Devin => Self::Devin,
        }
    }
}

#[derive(Parser)]
#[command(version, about, args_conflicts_with_subcommands = true)]
struct Cli {
    #[command(subcommand)]
    command: Option<Task>,
    /// Version 1 JSON rules for journal-worthy failures.
    #[arg(long)]
    classifier: Option<PathBuf>,
    /// Check every classifier case and exit without scanning.
    #[arg(long, requires = "classifier")]
    check_classifier: bool,
    /// Combine failure sections from distinct hosts. Repeat for each report.
    #[arg(long,conflicts_with_all=["classifier","input","state","host","harness"])]
    merge_failures: Vec<PathBuf>,
    /// File or directory to scan. Repeat to scan multiple paths.
    #[arg(long)]
    input: Vec<PathBuf>,
    /// Limit discovery to this agent or identify an explicit input's format.
    #[arg(long, value_enum)]
    harness: Option<Agent>,
    /// Load and atomically update a local checkpoint of source cursors and summaries.
    #[arg(long)]
    state: Option<PathBuf>,
    /// Write the JSON summary to this file instead of standard output.
    #[arg(long)]
    report: Option<PathBuf>,
    /// Include files or sidecars modified at or after this Unix timestamp in seconds.
    #[arg(long, default_value_t = 0)]
    modified_since: u64,
    /// Maximum number of patterns in the report. Classifier failure groups are not limited.
    #[arg(long, default_value_t = 24)]
    limit: usize,
    /// Include low-support findings and all variants of closed tool chains.
    #[arg(long)]
    all: bool,
    /// Label the source machine on reports collected over SSH.
    #[arg(long)]
    host: Option<String>,
    /// Skip sources whose path contains this text. Repeat to skip several.
    #[arg(long)]
    exclude: Vec<String>,
    /// Leave out sessions that ran in a temporary directory, such as eval runs. Code-reviewer runs
    /// are kept.
    #[arg(long)]
    exclude_temporary: bool,
    /// Override automatic parallel worker sizing.
    #[arg(long)]
    jobs: Option<std::num::NonZeroUsize>,
}

#[derive(Subcommand)]
enum Task {
    /// Report tokens and list-price cost per harness.
    Usage(UsageArgs),
}

#[derive(Args)]
struct UsageArgs {
    /// JSON list prices per model. Without it, every model is unpriced.
    #[arg(long)]
    prices: Option<PathBuf>,
    /// Combine usage reports from distinct hosts. Repeat for each report.
    #[arg(long, conflicts_with_all = ["input", "harness", "host", "since", "exclude", "exclude_temporary", "jobs"])]
    merge: Vec<PathBuf>,
    /// File or directory to scan. Repeat to scan multiple paths.
    #[arg(long)]
    input: Vec<PathBuf>,
    /// Limit discovery to this agent or identify an explicit input's format.
    #[arg(long, value_enum)]
    harness: Option<Agent>,
    /// Count only requests made at or after this Unix timestamp in seconds.
    #[arg(long, default_value_t = 0)]
    since: u64,
    /// Label the source machine. Merging requires it.
    #[arg(long)]
    host: Option<String>,
    /// Write the JSON report to this file instead of standard output.
    #[arg(long)]
    report: Option<PathBuf>,
    /// Skip sources whose path contains this text. Repeat to skip several.
    #[arg(long)]
    exclude: Vec<String>,
    /// Leave out sessions that ran in a temporary directory. Code-reviewer runs are kept.
    #[arg(long)]
    exclude_temporary: bool,
    /// Override automatic parallel worker sizing.
    #[arg(long)]
    jobs: Option<std::num::NonZeroUsize>,
}

fn output_path(path: &Path) -> Result<PathBuf> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let name = path.file_name().context("output requires a file name")?;
    Ok(parent
        .canonicalize()
        .unwrap_or_else(|_| parent.to_owned())
        .join(name))
}

fn guard_output(path: &Path, protected: bool) -> Result<()> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    if protected
        || matches!(name, "events.jsonl" | "usage.json")
        || name.ends_with(".db-wal")
        || name.ends_with(".db-shm")
    {
        bail!(
            "choose an output path outside transcript files and their sidecars, classifier and input reports"
        );
    }
    Ok(())
}

// Atomic replacement can remove a source symlink or overwrite its target.
fn aliases(source: &Path, output: &Path) -> Result<bool> {
    Ok(output_path(source)? == output || source.canonicalize()? == output)
}

// Call only after the output guard, so an excluded transcript is still protected.
fn exclude(discovery: &mut Discovery, texts: &[String]) {
    discovery.inputs.retain(|path, _| {
        let path = path.to_string_lossy();
        !texts.iter().any(|text| path.contains(text.as_str()))
    });
}

fn in_pool<T: Send>(
    jobs: Option<std::num::NonZeroUsize>,
    work: impl FnOnce() -> T + Send,
) -> Result<T> {
    Ok(match jobs {
        Some(jobs) => rayon::ThreadPoolBuilder::new()
            .num_threads(jobs.get())
            .build()?
            .install(work),
        None => work(),
    })
}

fn run_usage(args: UsageArgs) -> Result<()> {
    let report = args.report.as_deref().map(output_path).transpose()?;
    let prices = usage::load_prices(args.prices.as_deref())?;
    let mut discovery = Discovery::default();
    if args.merge.is_empty() {
        discovery = Discovery::discover(&args.input, args.harness.map(Into::into))?;
    }
    if let Some(path) = &report {
        let foreign = path.exists() && !usage::is_usage_report(path);
        guard_output(path, foreign || discovery.inputs.contains_key(path))?;
        for input in args.merge.iter().chain(&args.prices) {
            guard_output(path, aliases(input, path)?)?;
        }
    }
    if !args.merge.is_empty() {
        return output(report, &usage::merge(&args.merge, prices.as_ref())?);
    }
    exclude(&mut discovery, &args.exclude);
    let selection = usage::Selection {
        since: args.since,
        exclude_temporary: args.exclude_temporary,
    };
    let summary = in_pool(args.jobs, || {
        usage::collect(discovery, &selection, args.host, prices.as_ref())
    })?;
    output(report, &summary)
}

fn run(cli: Cli) -> Result<()> {
    if let Some(Task::Usage(args)) = cli.command {
        return run_usage(args);
    }
    let report = cli.report.as_deref().map(output_path).transpose()?;
    if !cli.merge_failures.is_empty() {
        if let Some(path) = &report {
            guard_output(path, path.exists() && !report::is_failure_report(path))?;
            for input in &cli.merge_failures {
                guard_output(path, aliases(input, path)?)?;
            }
        }
        return output(report, &report::merge(&cli.merge_failures)?);
    }
    if let Some(path) = &cli.classifier {
        let rules = classifier::Rules::load(path)?;
        if cli.check_classifier {
            return rules.check();
        }
        classifier::POLICY.set(rules).ok().unwrap();
    }
    let mut discovery = Discovery::discover(&cli.input, cli.harness.map(Into::into))?;
    let state = cli.state.as_deref().map(output_path).transpose()?;
    if state.is_some() && state == report {
        bail!("--state and --report require different files");
    }
    for path in state.iter().chain(report.iter()) {
        let classifier = match &cli.classifier {
            Some(source) => aliases(source, path)?,
            None => false,
        };
        guard_output(path, classifier || discovery.inputs.contains_key(path))?;
    }
    exclude(&mut discovery, &cli.exclude);
    let previous = state
        .as_deref()
        .map(State::load)
        .transpose()?
        .unwrap_or_default();
    let scan = || scan::scan(discovery, previous, cli.modified_since);
    let (entries, issues) = in_pool(cli.jobs, scan)?;
    let summary = report::build(
        &entries,
        issues,
        cli.host,
        cli.limit,
        cli.all,
        cli.exclude_temporary,
    );
    output(report, &summary)?;
    if let Some(path) = state {
        State::store(&path, entries).with_context(|| format!("write {}", path.display()))?;
    }
    Ok(())
}
fn output(report: Option<PathBuf>, summary: &impl serde::Serialize) -> Result<()> {
    if let Some(path) = report {
        scan::write_json(&path, &summary).with_context(|| format!("write {}", path.display()))?;
    } else {
        let mut stdout = io::stdout().lock();
        serde_json::to_writer(&mut stdout, &summary)?;
        stdout.write_all(b"\n")?;
    }
    Ok(())
}

fn main() -> std::process::ExitCode {
    match run(Cli::parse()) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("skill-induction: {error:#}");
            std::process::ExitCode::FAILURE
        }
    }
}
