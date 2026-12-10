use serde_json::Value;

pub struct Signature {
    anchor: String,
    options: String,
}

const MAX_BYTES: usize = 160;
const MAX_EDITS: usize = 2;

pub fn signature(shell: bool, target: &str, args: &Value) -> Option<Signature> {
    if shell {
        // A shell expression can conceal control flow or argument expansion.
        if target
            .bytes()
            .any(|byte| b"\n;&|<>$\\`\"'()".contains(&byte))
        {
            return None;
        }
        let (options, anchor): (Vec<_>, Vec<_>) = target
            .split_whitespace()
            .partition(|word| word.starts_with("--"));
        if options.is_empty() || anchor.is_empty() {
            return None;
        }
        return Some(Signature {
            anchor: anchor.join(" "),
            options: options.join(" "),
        });
    }
    let fields = args.as_object()?;
    let (options, anchor): (Vec<_>, Vec<_>) = fields.iter().partition(|(key, _)| {
        matches!(
            key.as_str(),
            "limit" | "offset" | "timeout_ms" | "yield_time_ms" | "format" | "max_lines"
        )
    });
    if options.is_empty() {
        return None;
    }
    // Serialize only these known option fields for distance. Require exact
    // equality on every other field, including file and session IDs.
    Some(Signature {
        anchor: Value::Object(
            anchor
                .into_iter()
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect(),
        )
        .to_string(),
        options: Value::Object(
            options
                .into_iter()
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect(),
        )
        .to_string(),
    })
}

impl Signature {
    pub fn same_target(&self, other: &Self) -> bool {
        self.anchor == other.anchor
    }

    pub fn options_are_close(&self, other: &Self) -> bool {
        let left = self.options.as_bytes();
        let right = other.options.as_bytes();
        if left == right
            || left.len().max(right.len()) > MAX_BYTES
            || left.len().abs_diff(right.len()) > MAX_EDITS
        {
            return false;
        }
        // Compute only the band that could still produce a distance of 2.
        let mut previous = [MAX_EDITS + 1; MAX_BYTES + 1];
        for (column, score) in previous
            .iter_mut()
            .take(right.len().min(MAX_EDITS) + 1)
            .enumerate()
        {
            *score = column;
        }
        for (row, &byte) in left.iter().enumerate() {
            let row = row + 1;
            let mut current = [MAX_EDITS + 1; MAX_BYTES + 1];
            current[0] = row;
            for column in row.saturating_sub(MAX_EDITS).max(1)..=(row + MAX_EDITS).min(right.len())
            {
                current[column] = (previous[column] + 1)
                    .min(current[column - 1] + 1)
                    .min(previous[column - 1] + usize::from(byte != right[column - 1]));
            }
            previous = current;
        }
        previous[right.len()] <= MAX_EDITS
    }
}

#[cfg(test)]
mod tests;
