use crate::analyze::Analysis;
use crate::json::{args, devin_message};
use crate::model::{Location, Session};
use anyhow::Result;
use prost::Message;
use rayon::prelude::*;
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;
use std::path::Path;
use std::time::Duration;

fn read_only(path: &Path) -> Result<Connection> {
    let connection = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    connection.busy_timeout(Duration::from_secs(2))?;
    Ok(connection)
}

pub fn devin(path: &Path) -> Result<(Vec<Session>, u64)> {
    let connection = read_only(path)?;
    let has_directory: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('sessions') WHERE name = 'working_directory')",
        [], |row| row.get(0),
    )?;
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
        .map_init(|| read_only(path), read_devin_session)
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

fn read_devin_session(
    connection: &mut Result<Connection>,
    head: DevinHead,
) -> Result<(Session, u64)> {
    let connection = connection
        .as_ref()
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    devin_chain(connection, head)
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
struct AgyMetadata {
    #[prost(message, optional, tag = "4")]
    tool: Option<AgyTool>,
    #[prost(message, optional, tag = "9")]
    usage: Option<AgyUsage>,
}
#[derive(Message)]
struct AgyTool {
    #[prost(string, tag = "1")]
    id: String,
    #[prost(string, tag = "2")]
    name: String,
    #[prost(string, tag = "3")]
    arguments: String,
}
#[derive(Message)]
struct AgyUsage {
    #[prost(uint64, optional, tag = "2")]
    uncached_input: Option<u64>,
    #[prost(uint64, tag = "5")]
    cached_input: u64,
    #[prost(string, tag = "7")]
    model: String,
}
#[derive(Message)]
struct AgyError {
    #[prost(string, tag = "2")]
    message: String,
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

pub fn agy(path: &Path) -> Result<(Vec<Session>, u64)> {
    let connection = read_only(path)?;
    let mut query = connection.prepare(
        "SELECT idx, step_type, status, step_format, metadata, error_details, step_payload
         FROM steps ORDER BY idx",
    )?;
    let mut rows = query.query([])?;
    let mut analysis = Analysis::default();
    analysis.harness = Some(crate::model::Harness::Agy);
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
            analysis.identify(&usage.model, "", "");
            analysis.usage(
                "",
                &usage.model,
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
