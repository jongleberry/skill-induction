use crate::model::Location;
use serde_json::Value;
use std::path::{Component, Path};

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub enum Resource {
    Cell(String),
    ShellSession(String),
    File(String),
    Board(String),
}

fn handle(value: &Value) -> Option<String> {
    if let Some(number) = value.as_u64() {
        return Some(number.to_string());
    }
    value
        .as_str()
        .filter(|value| valid_handle(value))
        .map(str::to_owned)
}

fn valid_handle(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 80
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b":_-".contains(&byte))
}

fn file(args: &Value) -> Option<Resource> {
    ["file_path", "Path", "path", "absolute_path"]
        .iter()
        .find_map(|key| args[key].as_str())
        .filter(|value| {
            let path = Path::new(value);
            path.is_absolute() && !path.components().any(|part| part == Component::ParentDir)
        })
        .map(|value| Resource::File(value.into()))
}

pub struct Access {
    pub resource: Resource,
    pub read_only_file: bool,
}

pub fn access(operation: &str, args: &Value) -> Option<Access> {
    let resource = match operation {
        "wait" => handle(&args["cell_id"]).map(Resource::Cell),
        "write_stdin" => handle(&args["session_id"]).map(Resource::ShellSession),
        "read_board" | "swarm_wait" => handle(&args["board_id"]).map(Resource::Board),
        "Read" | "read_file" | "view_file" | "Grep" | "edit_file" | "write_file" => file(args),
        _ => None,
    }?;
    let read_only_file = matches!(operation, "Read" | "read_file" | "view_file")
        && args.as_object().is_some_and(|fields| {
            fields.keys().all(|key| {
                matches!(
                    key.as_str(),
                    "file_path"
                        | "Path"
                        | "path"
                        | "absolute_path"
                        | "offset"
                        | "limit"
                        | "StartLine"
                        | "EndLine"
                        | "start_line"
                        | "end_line"
                        | "startLine"
                        | "endLine"
                )
            })
        });
    Some(Access {
        resource,
        read_only_file,
    })
}

#[derive(Clone)]
pub struct Producer {
    pub operation: String,
    pub location: Location,
}

pub fn receipt(operation: &str, text: &str) -> Option<Resource> {
    match operation {
        "exec" => text.lines().take(12).find_map(|line| {
            line.trim()
                .strip_prefix("Script running with cell ID ")
                .filter(|value| valid_handle(value))
                .map(|value| Resource::Cell(value.into()))
        }),
        "exec_command" | "functions__exec_command" => shell_receipt(text),
        _ => None,
    }
}

// Shell operation labels are the executable name, so the caller invokes this
// parser by the registered tool identity rather than by the label.
pub fn shell_receipt(text: &str) -> Option<Resource> {
    text.lines()
        .take(12)
        .take_while(|line| {
            line.trim() != "Output:"
                && !line.starts_with("Process exited with code ")
                && !line.starts_with("Exit code:")
        })
        .find_map(|line| {
            line.trim()
                .strip_prefix("Process running with session ID ")
                .filter(|value| {
                    !value.is_empty()
                        && value.len() <= 20
                        && value.bytes().all(|b| b.is_ascii_digit())
                })
                .map(|value| Resource::ShellSession(value.into()))
        })
}

pub fn consumes_handle(access: &Access) -> bool {
    matches!(
        access.resource,
        Resource::Cell(_) | Resource::ShellSession(_)
    )
}

pub fn codex_duration_ms(text: &str) -> Option<u64> {
    let mut lines = text.lines();
    if !lines.next()?.starts_with("Chunk ID: ") {
        return None;
    }
    let value = lines
        .next()?
        .strip_prefix("Wall time: ")?
        .strip_suffix(" seconds")?;
    duration_ms(value.parse().ok()?)
}

// Seconds since the Unix epoch for a UTC RFC 3339 time such as `2026-12-12T08:31:45.183Z`.
pub fn utc_seconds(text: &str) -> Option<f64> {
    let (date, time) = text.strip_suffix('Z')?.split_once('T')?;
    let mut date = date.splitn(3, '-').map(str::parse::<i64>);
    let (year, month, day) = (date.next()?.ok()?, date.next()?.ok()?, date.next()?.ok()?);
    let mut time = time.splitn(3, ':');
    let hour: i64 = time.next()?.parse().ok()?;
    let minute: i64 = time.next()?.parse().ok()?;
    let second: f64 = time.next()?.parse().ok()?;
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || !(0..24).contains(&hour)
        || !(0..60).contains(&minute)
        || !(0.0..61.0).contains(&second)
    {
        return None;
    }
    // Days from civil date, after Howard Hinnant's algorithm.
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;
    Some((days * 86_400 + hour * 3_600 + minute * 60) as f64 + second)
}

pub fn duration_ms(seconds: f64) -> Option<u64> {
    (seconds.is_finite() && seconds >= 0.0 && seconds <= u32::MAX as f64)
        .then(|| (seconds * 1_000.0).round() as u64)
}

// Only strip the leading transport envelope. A command can print header-like text too.
pub fn terminal_output(mut text: &str) -> &str {
    for line in text.split_inclusive('\n') {
        let header = line.trim();
        if header == "Output:" {
            return &text[line.len()..];
        }
        if ![
            "Chunk ID:",
            "Wall time:",
            "Process running with session ID ",
            "Process exited with code ",
            "Original token count:",
            "Exit code:",
        ]
        .iter()
        .any(|prefix| header.starts_with(prefix))
        {
            break;
        }
        text = &text[line.len()..];
    }
    text
}

#[cfg(test)]
mod tests {
    use super::utc_seconds;

    #[test]
    fn reads_utc_times_as_unix_seconds() {
        assert_eq!(utc_seconds("1970-01-01T00:00:00Z"), Some(0.0));
        assert_eq!(utc_seconds("2000-03-01T00:00:00Z"), Some(951_868_800.0));
        assert_eq!(
            utc_seconds("2026-12-12T08:31:45.183Z"),
            Some(1_797_064_305.183)
        );
        assert_eq!(utc_seconds("2026-12-12T08:31:45+00:00"), None);
        assert_eq!(utc_seconds("2026-13-12T08:31:45Z"), None);
        assert_eq!(utc_seconds(""), None);
    }
}
