use crate::model::{Harness, Session};
use crate::{json, sqlite};
use anyhow::{Context, Result, bail};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;
use walkdir::WalkDir;

#[derive(Clone, Copy, Deserialize, Eq, PartialEq, Serialize)]
pub enum Format {
    Claude,
    Codex,
    Grok,
    Agy,
    AgyLegacy,
    Devin,
    DevinExport,
}

impl Format {
    pub fn harness(self) -> Harness {
        match self {
            Self::Claude => Harness::Claude,
            Self::Codex => Harness::Codex,
            Self::Grok => Harness::Grok,
            Self::Agy | Self::AgyLegacy => Harness::Agy,
            Self::Devin | Self::DevinExport => Harness::Devin,
        }
    }
}

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
pub struct Stamp {
    pub bytes: u64,
    modified_seconds: u64,
    modified_nanos: u32,
    #[cfg(unix)]
    device: u64,
    #[cfg(unix)]
    inode: u64,
    #[cfg(unix)]
    changed_seconds: i64,
    #[cfg(unix)]
    changed_nanos: i64,
}

fn stamp(path: &Path) -> Result<Option<Stamp>> {
    let meta = match fs::metadata(path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let modified = meta.modified()?.duration_since(UNIX_EPOCH)?;
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;
    Ok(Some(Stamp {
        bytes: meta.len(),
        modified_seconds: modified.as_secs(),
        modified_nanos: modified.subsec_nanos(),
        #[cfg(unix)]
        device: meta.dev(),
        #[cfg(unix)]
        inode: meta.ino(),
        #[cfg(unix)]
        changed_seconds: meta.ctime(),
        #[cfg(unix)]
        changed_nanos: meta.ctime_nsec(),
    }))
}

pub fn stamps(path: &Path, format: Format) -> Result<Vec<Option<Stamp>>> {
    let mut stamps = vec![stamp(path)?];
    match format {
        Format::Grok => {
            stamps.push(stamp(&path.with_file_name("events.jsonl"))?);
            stamps.push(stamp(&path.with_file_name("usage.json"))?);
        }
        Format::Agy | Format::Devin => {
            let mut wal = path.as_os_str().to_owned();
            wal.push("-wal");
            stamps.push(stamp(Path::new(&wal))?);
        }
        _ => {}
    }
    Ok(stamps)
}

#[derive(Deserialize, Serialize)]
pub struct Entry {
    pub format: Format,
    stamps: Vec<Option<Stamp>>,
    pub skipped_records: u64,
    #[serde(with = "crate::model::sessions")]
    pub sessions: Vec<Session>,
}

pub type Entries = BTreeMap<PathBuf, Entry>;

#[derive(Default)]
pub struct Discovery {
    pub inputs: BTreeMap<PathBuf, Format>,
    pub issues: BTreeMap<PathBuf, String>,
}

pub(crate) fn auto_format(path: &Path) -> Option<Format> {
    let name = path.file_name()?.to_str()?;
    let extension = path.extension()?.to_str()?;
    let components = |name: &str| path.components().any(|part| part.as_os_str() == name);
    match (name, extension) {
        ("chat_history.jsonl", _) => Some(Format::Grok),
        ("sessions.db", _) if components("devin") => Some(Format::Devin),
        (_, "jsonl") if name.starts_with("rollout-") => Some(Format::Codex),
        (_, "jsonl") if components("projects") || components("subagents") => Some(Format::Claude),
        (_, "db") if components("conversations") => Some(Format::Agy),
        (_, "pb") if components("conversations") => Some(Format::AgyLegacy),
        (_, "json") if components("transcripts") => Some(Format::DevinExport),
        _ => None,
    }
}

fn file_format(path: &Path, harness: Harness) -> Option<Format> {
    let name = path.file_name()?.to_str()?;
    let extension = path.extension()?.to_str()?;
    match (harness, extension) {
        (Harness::Claude, "jsonl") if !matches!(name, "history.jsonl" | "sessions-index.jsonl") => {
            Some(Format::Claude)
        }
        (Harness::Codex, "jsonl") if !matches!(name, "session_index.jsonl" | "history.jsonl") => {
            Some(Format::Codex)
        }
        (Harness::Grok, "jsonl") if name == "chat_history.jsonl" => Some(Format::Grok),
        (Harness::Agy, "db") => Some(Format::Agy),
        (Harness::Agy, "pb") => Some(Format::AgyLegacy),
        (Harness::Devin, "db") if name == "sessions.db" => Some(Format::Devin),
        (Harness::Devin, "json") => Some(Format::DevinExport),
        _ => None,
    }
}

impl Discovery {
    fn add(&mut self, root: &Path, harness: Option<Harness>, explicit: bool) -> Result<()> {
        let root = match root.canonicalize() {
            Ok(root) => root,
            Err(error) if !explicit && error.kind() == ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error).with_context(|| format!("open {}", root.display())),
        };
        if root.is_file() {
            let format = match harness {
                Some(harness) => file_format(&root, harness),
                None => auto_format(&root),
            };
            let format =
                format.context("unrecognized transcript file; select its --harness explicitly")?;
            self.inputs.insert(root, format);
            return Ok(());
        }
        if !root.is_dir() {
            bail!("{} is neither a file nor a directory", root.display());
        }
        for entry in WalkDir::new(&root).min_depth(1) {
            self.consider_entry(entry, harness, &root);
        }
        Ok(())
    }

    fn consider_entry(
        &mut self,
        entry: walkdir::Result<walkdir::DirEntry>,
        harness: Option<Harness>,
        root: &Path,
    ) {
        match entry {
            Ok(entry) if entry.file_type().is_file() => {
                let path = entry.into_path();
                let format = match harness {
                    Some(harness) => file_format(&path, harness),
                    None => auto_format(&path),
                };
                if let Some(format) = format {
                    self.inputs.insert(path, format);
                }
            }
            Err(error) => {
                let path = error.path().unwrap_or(root);
                self.issues.insert(
                    path.to_owned(),
                    "could not traverse transcript directory".into(),
                );
            }
            _ => {}
        }
    }

    pub fn discover(paths: &[PathBuf], selected: Option<Harness>) -> Result<Self> {
        let mut discovery = Self::default();
        if !paths.is_empty() {
            for path in paths {
                discovery.add(path, selected, true)?;
            }
            return Ok(discovery);
        }
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .context("HOME is unset; use --input")?;
        let from_env = |name: &str, default: PathBuf| {
            std::env::var_os(name).map(PathBuf::from).unwrap_or(default)
        };
        let claude = from_env("CLAUDE_CONFIG_DIR", home.join(".claude"));
        let codex = from_env("CODEX_HOME", home.join(".codex"));
        let xdg = from_env("XDG_DATA_HOME", home.join(".local/share"));
        for (root, harness) in [
            (claude.join("projects"), Harness::Claude),
            (codex.join("sessions"), Harness::Codex),
            (codex.join("archived_sessions"), Harness::Codex),
            (home.join(".grok/sessions"), Harness::Grok),
            (
                home.join(".gemini/antigravity-cli/conversations"),
                Harness::Agy,
            ),
            (xdg.join("devin/cli/sessions.db"), Harness::Devin),
            (xdg.join("devin/cli/transcripts"), Harness::Devin),
        ] {
            if selected.is_none_or(|selected| selected == harness) {
                discovery.add(&root, Some(harness), false)?;
            }
        }
        Ok(discovery)
    }
}

pub fn scan(
    discovery: Discovery,
    mut previous: Entries,
    modified_since: u64,
) -> (Entries, BTreeMap<PathBuf, String>) {
    let work: Vec<_> = discovery
        .inputs
        .into_iter()
        .map(|(path, format)| {
            let prior = previous.remove(&path);
            (path, format, prior)
        })
        .collect();
    let results: Vec<_> = work
        .into_par_iter()
        .filter_map(|(path, format, prior)| {
            let result = scan_one(&path, format, prior, modified_since);
            match result {
                Ok(None) => None,
                Ok(Some(entry)) => Some((path, Ok(entry))),
                Err(error) => Some((path, Err(error.to_string()))),
            }
        })
        .collect();
    let mut entries = BTreeMap::new();
    let mut issues = discovery.issues;
    for (path, result) in results {
        match result {
            Ok(entry) => {
                entries.insert(path, entry);
            }
            Err(error) => {
                issues.insert(path, error);
            }
        }
    }
    (entries, issues)
}

fn scan_one(
    path: &Path,
    format: Format,
    prior: Option<Entry>,
    modified_since: u64,
) -> Result<Option<Entry>> {
    let before = stamps(path, format)?;
    if !modified(&before, modified_since) {
        return Ok(None);
    }
    if let Some(prior) = prior
        && prior.format == format
        && prior.stamps == before
        && !before.is_empty()
    {
        return Ok(Some(prior));
    }
    let (sessions, skipped_records) = match format {
        Format::Agy => sqlite::agy(path).context("could not read Antigravity trajectory")?,
        Format::AgyLegacy => {
            bail!("legacy Antigravity protobuf trajectory has no supported SQLite schema")
        }
        Format::Devin => sqlite::devin(path).context("could not read Devin session database")?,
        Format::DevinExport => json::devin_export(path).context("could not read Devin export")?,
        Format::Claude => json::transcript(path, json::JsonFormat::Claude)?,
        Format::Codex => json::transcript(path, json::JsonFormat::Codex)?,
        Format::Grok => json::transcript(path, json::JsonFormat::Grok)?,
    };
    // An active writer may change a source while it is being read. Retain this report,
    // but leave its checkpoint invalid so the next scan reads the source again.
    let stamps = verified_stamps(before, stamps(path, format)?);
    Ok(Some(Entry {
        format,
        stamps,
        sessions,
        skipped_records,
    }))
}

pub fn modified(stamps: &[Option<Stamp>], since: u64) -> bool {
    stamps
        .iter()
        .flatten()
        .any(|stamp| stamp.modified_seconds >= since)
}

fn verified_stamps(before: Vec<Option<Stamp>>, after: Vec<Option<Stamp>>) -> Vec<Option<Stamp>> {
    if before == after { before } else { Vec::new() }
}

/// Identifies the parsing and classification behavior that produced a summary.
/// Bump it whenever a change alters what a transcript yields (readers, attribution,
/// failure classification), so cached checkpoints and merged reports from an older
/// binary are not mixed with the new behavior.
pub const ANALYZER_VERSION: u32 = 7;

#[derive(Deserialize, Serialize)]
pub struct State {
    version: u32,
    /// Absent in checkpoints written before the analyzer version existed (counts as 0).
    #[serde(default)]
    analyzer_version: u32,
    #[serde(default)]
    classifier: Option<String>,
    entries: Entries,
}

impl State {
    const VERSION: u32 = 9;

    pub fn load(path: &Path) -> Result<Entries> {
        let file = match File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Entries::new()),
            Err(error) => return Err(error.into()),
        };
        let state: Self = serde_json::from_reader(std::io::BufReader::new(file))
            .context("invalid checkpoint JSON")?;
        if state.version != Self::VERSION {
            bail!(
                "unsupported checkpoint version {}; use a fresh --state path",
                state.version
            );
        }
        Ok(
            if state.analyzer_version == ANALYZER_VERSION
                && state.classifier == crate::classifier::fingerprint()
            {
                state.entries
            } else {
                Entries::new()
            },
        )
    }

    pub fn store(path: &Path, entries: Entries) -> Result<()> {
        write_json(
            path,
            &Self {
                version: Self::VERSION,
                analyzer_version: ANALYZER_VERSION,
                classifier: crate::classifier::fingerprint(),
                entries,
            },
        )
    }
}

pub fn write_json(path: &Path, value: &impl Serialize) -> Result<()> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    use std::io::Write;
    let mut writer = std::io::BufWriter::new(file.as_file_mut());
    serde_json::to_writer(&mut writer, value)?;
    writer.flush()?;
    drop(writer);
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

#[cfg(test)]
mod tests;
