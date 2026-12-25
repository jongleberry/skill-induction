use crate::analyze::Analysis;
use crate::attribution::percent_decode;
use crate::json::{args, devin_message};
use crate::model::{Location, Session};
use crate::scan::{Format, stamps};
use anyhow::{Context, Result, ensure};
use prost::Message;
use rayon::prelude::*;
use rusqlite::{Connection, ErrorCode, OpenFlags};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tempfile::TempDir;

/// A read-only connection, and the private copy it reads when the original could not be opened.
pub struct Database {
    connection: Connection,
    copy: Option<TempDir>,
}

impl Database {
    /// What other connections must open to read the same data: the copy, when there is one.
    pub fn source(&self, original: &Path) -> PathBuf {
        self.copy
            .as_ref()
            .map_or(original.into(), |directory| directory.path().join(COPY))
    }
}

impl std::ops::Deref for Database {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        &self.connection
    }
}

fn open(target: &str, uri: OpenFlags) -> rusqlite::Result<Connection> {
    let connection = Connection::open_with_flags(
        target,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX | uri,
    )?;
    connection.busy_timeout(Duration::from_secs(2))?;
    // SQLite opens the files on first use.
    connection.pragma_query_value(None, "schema_version", |_| Ok(()))?;
    Ok(connection)
}

const COPY: &str = "copy.db";
// Copying a larger database would cost more disk than a report is worth.
const COPY_LIMIT: u64 = 256 << 20;

/// Reading a WAL database needs its shared-memory file, which SQLite cannot create or lock when a
/// sandbox makes the directory read-only.
pub fn read_only(path: &Path) -> Result<Database> {
    let name = path.to_str().context("database path is not UTF-8")?;
    let error = match open(name, OpenFlags::empty()) {
        Ok(connection) => {
            return Ok(Database {
                connection,
                copy: None,
            });
        }
        Err(error) => error,
    };
    if !matches!(
        error.sqlite_error_code(),
        Some(ErrorCode::CannotOpen | ErrorCode::ReadOnly)
    ) {
        return Err(error.into());
    }
    let before = stamps(path, Format::Agy)?;
    let [Some(_), wal] = before.as_slice() else {
        return Err(error.into());
    };
    if wal.as_ref().is_none_or(|wal| wal.bytes == 0) {
        // Everything is in the main file, so ignoring the WAL loses nothing.
        let escaped = name
            .replace('%', "%25")
            .replace('?', "%3f")
            .replace('#', "%23");
        let connection = open(
            &format!("file:{escaped}?immutable=1"),
            OpenFlags::SQLITE_OPEN_URI,
        )?;
        return Ok(Database {
            connection,
            copy: None,
        });
    }
    let bytes: u64 = before.iter().flatten().map(|stamp| stamp.bytes).sum();
    ensure!(bytes <= COPY_LIMIT, "too large to copy");
    let directory = tempfile::tempdir()?;
    let copy = directory.path().join(COPY);
    std::fs::copy(path, &copy)?;
    std::fs::copy(format!("{name}-wal"), directory.path().join("copy.db-wal"))?;
    ensure!(stamps(path, Format::Agy)? == before, "changed during copy");
    let connection = open(&copy.to_string_lossy(), OpenFlags::empty())?;
    Ok(Database {
        connection,
        copy: Some(directory),
    })
}

pub fn devin(path: &Path) -> Result<(Vec<Session>, u64)> {
    let connection = read_only(path)?;
    let source = connection.source(path);
    let has_directory = connection.column_exists(None, "sessions", "working_directory")?;
    let mut query = connection.prepare(if has_directory {
        "SELECT id, main_chain_id, working_directory FROM sessions WHERE main_chain_id IS NOT NULL ORDER BY id"
    } else {
        "SELECT id, main_chain_id, NULL FROM sessions WHERE main_chain_id IS NOT NULL ORDER BY id"
    })?;
    let heads = query
        .query_map([], |row| {
            Ok(DevinHead {
                id: row.get(0)?,
                head: row.get(1)?,
                cwd: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
            })
        })
        .and_then(|rows| rows.collect::<rusqlite::Result<Vec<_>>>())?;
    let records = heads
        .into_par_iter()
        .map_init(|| read_only(&source), read_devin_session)
        .collect::<Result<Vec<_>>>()?;
    let mut sessions = Vec::with_capacity(records.len());
    let mut skipped = 0;
    for (session, malformed) in records {
        sessions.push(session);
        skipped += malformed;
    }
    Ok((sessions, skipped))
}

struct DevinHead {
    id: String,
    head: i64,
    cwd: String,
}

/// A worker's own connection, which each item it handles checks.
pub fn opened(connection: &Result<Database>) -> Result<&Database> {
    connection
        .as_ref()
        .map_err(|error| anyhow::anyhow!("{error}"))
}

fn read_devin_session(
    connection: &mut Result<Database>,
    head: DevinHead,
) -> Result<(Session, u64)> {
    devin_chain(opened(connection)?, head)
}

fn devin_chain(
    connection: &Connection,
    DevinHead { id, head, cwd }: DevinHead,
) -> Result<(Session, u64)> {
    let mut query = connection.prepare_cached(
        "WITH RECURSIVE chain(node_id) AS (
            SELECT ?2
            UNION
            SELECT message_nodes.parent_node_id
            FROM chain JOIN message_nodes USING (node_id)
            WHERE message_nodes.session_id = ?1 AND message_nodes.parent_node_id IS NOT NULL
        )
        SELECT node_id, chat_message
        FROM chain JOIN message_nodes USING (node_id)
        WHERE session_id = ?1
        ORDER BY node_id",
    )?;
    let mut rows = query.query(rusqlite::params![id, head])?;
    let mut analysis = Analysis::default();
    analysis.harness = Some(crate::model::Harness::Devin);
    analysis.identify("", &cwd, "");
    let mut malformed = 0;
    while let Some(row) = rows.next()? {
        let message = row.get_ref(1)?.as_str()?;
        match serde_json::from_str(message) {
            Ok(value) => devin_message(
                &mut analysis,
                &value,
                &Location::DevinNode { node: row.get(0)? },
            ),
            Err(_) => malformed += 1,
        }
    }
    Ok((analysis.finish(id), malformed))
}

// These field numbers are the subset used by the observed trajectory schema, format 0.
#[derive(Message)]
pub struct AgyMetadata {
    #[prost(message, optional, tag = "1")]
    pub created: Option<AgyTime>,
    #[prost(message, optional, tag = "4")]
    pub tool: Option<AgyTool>,
    #[prost(message, optional, tag = "9")]
    pub usage: Option<AgyUsage>,
}
#[derive(Message)]
pub struct AgyTime {
    #[prost(int64, tag = "1")]
    pub seconds: i64,
}
#[derive(Message)]
pub struct AgyTool {
    #[prost(string, tag = "1")]
    pub id: String,
    #[prost(string, tag = "2")]
    pub name: String,
    #[prost(string, tag = "3")]
    pub arguments: String,
}
#[derive(Message)]
pub struct AgyUsage {
    #[prost(uint64, optional, tag = "2")]
    pub uncached_input: Option<u64>,
    // Includes thinking tokens.
    #[prost(uint64, tag = "3")]
    pub output: u64,
    #[prost(uint64, tag = "5")]
    pub cached_input: u64,
    #[prost(string, tag = "7")]
    pub response_id: String,
}
#[derive(Message)]
struct AgyGenerationRow {
    #[prost(message, optional, tag = "1")]
    generation: Option<AgyGeneration>,
}
#[derive(Message)]
struct AgyGeneration {
    #[prost(message, optional, tag = "4")]
    usage: Option<AgyUsage>,
    #[prost(string, tag = "19")]
    model: String,
}
#[derive(Message)]
struct AgyTrajectory {
    #[prost(message, optional, tag = "1")]
    workspace: Option<AgyWorkspace>,
}
#[derive(Message)]
struct AgyWorkspace {
    #[prost(string, tag = "1")]
    uri: String,
}
#[derive(Message)]
pub struct AgyError {
    #[prost(string, tag = "2")]
    pub message: String,
}
#[derive(Message)]
struct AgyStep {
    #[prost(message, optional, tag = "140")]
    tool: Option<AgyToolStep>,
}
#[derive(Message)]
struct AgyToolStep {
    #[prost(message, optional, tag = "2")]
    result: Option<AgyToolResult>,
}
#[derive(Message)]
struct AgyToolResult {
    #[prost(string, tag = "7")]
    output: String,
}

fn agy_blobs(connection: &Connection, table: &str) -> Result<Vec<Vec<u8>>> {
    if !connection.table_exists(None, table)? {
        return Ok(Vec::new());
    }
    let mut query =
        connection.prepare(&format!("SELECT data FROM {table} WHERE data IS NOT NULL"))?;
    let rows = query.query_map([], |row| row.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Steps name a response, and the generation table names the model that wrote it.
pub fn agy_models(connection: &Connection) -> Result<HashMap<String, String>> {
    Ok(agy_blobs(connection, "gen_metadata")?
        .iter()
        .filter_map(|data| {
            let generation = AgyGenerationRow::decode(data.as_slice()).ok()?.generation?;
            Some((generation.usage?.response_id, generation.model))
        })
        .collect())
}

pub fn agy_workspace(connection: &Connection) -> Result<String> {
    Ok(agy_blobs(connection, "trajectory_metadata_blob")?
        .iter()
        .find_map(|data| {
            let workspace = AgyTrajectory::decode(data.as_slice()).ok()?.workspace?;
            percent_decode(workspace.uri.strip_prefix("file://")?)
        })
        .unwrap_or_default())
}

pub fn agy(path: &Path) -> Result<(Vec<Session>, u64)> {
    let connection = read_only(path)?;
    let mut query = connection.prepare(
        "SELECT idx, step_type, status, step_format, metadata, error_details, step_payload
         FROM steps ORDER BY idx",
    )?;
    let mut rows = query.query([])?;
    let mut analysis = Analysis::default();
    analysis.harness = Some(crate::model::Harness::Agy);
    analysis.identify("", &agy_workspace(&connection)?, "");
    let models = agy_models(&connection)?;
    let mut unsupported = 0;
    let mut same_batch = false;
    while let Some(row) = rows.next()? {
        let location = Location::AgyStep { step: row.get(0)? };
        let step_type: i64 = row.get(1)?;
        let status: i64 = row.get(2)?;
        let format: i64 = row.get(3)?;
        if matches!(step_type, 14 | 15) {
            same_batch = false;
        }
        if format != 0 {
            unsupported += 1;
            continue;
        }
        if step_type == 14 {
            analysis.user();
        }
        let metadata = row.get_ref(4)?.as_blob_or_null()?.unwrap_or_default();
        let Ok(metadata) = AgyMetadata::decode(metadata) else {
            unsupported += 1;
            continue;
        };
        if let Some(usage) = metadata.usage
            && let Some(uncached) = usage.uncached_input
        {
            let model = models
                .get(&usage.response_id)
                .map(String::as_str)
                .unwrap_or_default();
            analysis.identify(model, "", "");
            analysis.usage(
                "",
                model,
                uncached.saturating_add(usage.cached_input),
                usage.cached_input,
                &location,
            );
        }
        let failed = status == 7;
        if let Some(tool) = metadata.tool {
            let arguments = args(&Value::String(tool.arguments));
            analysis.call_in_batch(&tool.id, &tool.name, &arguments, &location, same_batch);
            same_batch = true;
            let errors = row.get_ref(5)?.as_blob_or_null()?.unwrap_or_default();
            let error = AgyError::decode(errors).unwrap_or_default().message;
            let payload = row.get_ref(6)?.as_blob_or_null()?.unwrap_or_default();
            if failed || status == 3 {
                // An error message is independent evidence; the payload is read only without one.
                // A payload that cannot be decoded is unsupported, unlike a valid empty one.
                let output = if error.is_empty() {
                    match AgyStep::decode(payload) {
                        Ok(step) => step
                            .tool
                            .and_then(|tool| tool.result.map(|result| result.output))
                            .unwrap_or_default(),
                        Err(_) => {
                            unsupported += 1;
                            String::new()
                        }
                    }
                } else {
                    error
                };
                analysis.result(&tool.id, &output, failed);
            }
        } else if failed && step_type == 15 {
            let errors = row.get_ref(5)?.as_blob_or_null()?.unwrap_or_default();
            let error = AgyError::decode(errors).unwrap_or_default().message;
            analysis.turn_failure(&location, &error);
        }
    }
    let id = path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    Ok((vec![analysis.finish(id)], unsupported))
}

#[cfg(test)]
mod tests;
