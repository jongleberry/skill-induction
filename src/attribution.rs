use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

#[derive(Clone, Debug, Default, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct Attribution {
    pub model: Option<String>,
    pub repository: Option<String>,
}

impl Attribution {
    pub fn set_model(&mut self, value: &str) {
        if !value.is_empty()
            && self.model.as_deref() != Some(value)
            && value.len() <= 100
            && value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-/:".contains(&b))
        {
            self.model = Some(value.to_owned());
        }
    }
}

pub fn remote_name(url: &str) -> Option<String> {
    let url = url.trim().trim_matches('"');
    let (host, path) = if let Some((scheme, rest)) = url.split_once("://") {
        if !matches!(scheme, "https" | "http" | "ssh" | "git") {
            return None;
        }
        let (authority, path) = rest.split_once('/')?;
        let host = authority.rsplit('@').next()?.split(':').next()?;
        (host, path)
    } else {
        let (authority, path) = url.split_once(':')?;
        (authority.rsplit('@').next()?, path)
    };
    let path = path.trim_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    if !host.contains('.')
        || !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
        || !path.contains('/')
        || path.split('/').any(|segment| {
            segment.is_empty()
                || matches!(segment, "." | "..")
                || !segment
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        })
    {
        return None;
    }
    let host = host.to_ascii_lowercase();
    let path = if host == "github.com" {
        path.to_ascii_lowercase()
    } else {
        path.to_owned()
    };
    Some(format!("{host}/{path}"))
}

pub fn checkout_repository(cwd: &Path) -> Option<String> {
    if !cwd.is_absolute() {
        return None;
    }
    // Claude Code keeps worktrees inside their checkout, so a deleted one still names it.
    let cwd = cwd.canonicalize().ok().or_else(|| {
        let (checkout, _) = cwd.to_str()?.split_once("/.claude/worktrees/")?;
        Path::new(checkout).canonicalize().ok()
    })?;
    let git = cwd
        .ancestors()
        .map(|path| path.join(".git"))
        .find(|marker| marker.exists())?;
    let git_dir = if git.is_dir() {
        git
    } else {
        let pointer = fs::read_to_string(&git).ok()?;
        git.parent()?
            .join(pointer.trim().strip_prefix("gitdir: ")?.trim())
    };
    let directory = match fs::read_to_string(git_dir.join("commondir")) {
        Ok(common) => git_dir.join(common.trim()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => git_dir,
        Err(_) => return None,
    };
    let config = fs::read_to_string(directory.join("config")).ok()?;
    let mut origin = false;
    for line in config.lines().map(str::trim) {
        if line.starts_with('[') {
            origin = line == "[remote \"origin\"]";
        } else if origin
            && let Some((key, value)) = line.split_once('=')
            && key.trim() == "url"
        {
            return remote_name(value);
        }
    }
    None
}

// Grok stores projects under an escaped working-directory segment.
pub fn grok_working_directory(transcript: &Path) -> Option<String> {
    let project = transcript.parent()?.parent()?;
    if project.parent()?.file_name()? != "sessions" {
        return None;
    }
    percent_decode(project.file_name()?.to_str()?).filter(|value| Path::new(value).is_absolute())
}

pub fn percent_decode(encoded: &str) -> Option<String> {
    let encoded = encoded.as_bytes();
    let mut source = encoded.iter().copied();
    let mut decoded = Vec::with_capacity(encoded.len());
    while let Some(byte) = source.next() {
        let byte = if byte == b'%' {
            let high = char::from(source.next()?).to_digit(16)?;
            let low = char::from(source.next()?).to_digit(16)?;
            (high * 16 + low) as u8
        } else {
            byte
        };
        decoded.push(byte);
    }
    String::from_utf8(decoded).ok()
}

#[cfg(test)]
mod tests;
