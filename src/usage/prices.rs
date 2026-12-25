use super::{Context, Key, Tokens};
use anyhow::{Context as _, Result, ensure};
use serde::Deserialize;
use std::path::Path;

/// List prices in US dollars per million tokens. A missing rate makes a row that needs it unpriced.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rates {
    input: f64,
    output: f64,
    cache_read: Option<f64>,
    cache_write_5m: Option<f64>,
    cache_write_1h: Option<f64>,
    /// For harnesses that do not record how long a write lives.
    cache_write_unspecified: Option<f64>,
}

impl Rates {
    fn cost(&self, tokens: &Tokens) -> Option<f64> {
        [
            (tokens.uncached_input, Some(self.input)),
            (tokens.output, Some(self.output)),
            (tokens.cache_read, self.cache_read),
            (tokens.cache_write_5m, self.cache_write_5m),
            (tokens.cache_write_1h, self.cache_write_1h),
            (tokens.cache_write_unspecified, self.cache_write_unspecified),
        ]
        .into_iter()
        .filter(|(count, _)| *count > 0)
        .map(|(count, rate)| Some(count as f64 / 1e6 * rate?))
        .sum()
    }
}

/// Rates for a prompt larger than `above_context_tokens`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LongContext {
    above_context_tokens: u64,
    rates: Rates,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Model {
    model: String,
    rates: Rates,
    long_context: Option<LongContext>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Prices {
    version: u32,
    pub source: String,
    pub as_of: String,
    models: Vec<Model>,
}

impl Prices {
    pub fn load(path: &Path) -> Result<Self> {
        let file = std::fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
        let prices: Self = serde_json::from_reader(std::io::BufReader::new(file))
            .with_context(|| format!("invalid price file {}", path.display()))?;
        ensure!(prices.version == 1, "unsupported price file version");
        for limit in prices.models.iter().filter_map(|m| m.long_context.as_ref()) {
            // Rows keep only the bucket of a request's size.
            ensure!(
                Context::LIMITS.contains(&limit.above_context_tokens),
                "above_context_tokens must be one of {:?}",
                Context::LIMITS
            );
        }
        Ok(prices)
    }

    pub fn cost(&self, key: &Key, tokens: &Tokens) -> Option<f64> {
        let model = self.models.iter().find(|entry| {
            // A dated snapshot, such as `name-20260101`, has its model's price.
            key.model.strip_prefix(&entry.model).is_some_and(|rest| {
                rest.is_empty()
                    || rest.strip_prefix('-').is_some_and(|date| {
                        date.len() == 8 && date.bytes().all(|b| b.is_ascii_digit())
                    })
            })
        })?;
        let rates = match &model.long_context {
            None => &model.rates,
            Some(_) if key.context == Context::Unknown => return None,
            Some(long) if key.context > Context::of(Some(long.above_context_tokens)) => &long.rates,
            Some(_) => &model.rates,
        };
        rates.cost(tokens)
    }
}
