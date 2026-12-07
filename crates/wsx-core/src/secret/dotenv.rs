//! `NAME=value` lines, as `wsx secret set` reads them and the web field parses them
//! (`web/secrets.js` keeps the same rules): an optional `export `, `#` comments and blank lines
//! skipped, one pair of surrounding quotes removed, a double-quoted value may span lines, and
//! a repeated name keeps its last line. A bad line is told by its number, never its text.
//! ref: docs/secrets.md "Web"

use super::{valid_name, Value};
use zeroize::Zeroizing;

#[derive(Default)]
pub struct Parsed {
    pub pairs: Vec<(String, Value)>,
    /// 1-based numbers of the lines that are not `NAME=value`.
    pub skipped: Vec<usize>,
}

pub fn parse(text: &str) -> Parsed {
    let mut parsed = Parsed::default();
    let lines: Vec<&str> = text.split('\n').collect();
    let mut index = 0;
    while index < lines.len() {
        let number = index + 1;
        let line = lines[index].trim_end_matches('\r');
        index += 1;
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let body = trimmed.strip_prefix("export ").unwrap_or(trimmed);
        let Some((name, rest)) = body.split_once('=') else {
            parsed.skipped.push(number);
            continue;
        };
        let name = name.trim();
        let rest = rest.trim_start();
        let value = if let Some(open) = rest.strip_prefix('"') {
            // ^ Up to the closing quote, on this line or a later one (a PEM key).
            let mut value = Zeroizing::new(String::new());
            let mut part = open;
            loop {
                if let Some(end) = part.find('"') {
                    value.push_str(&part[..end]);
                    break Some(Value::new(value));
                }
                value.push_str(part);
                if index >= lines.len() {
                    break None;
                }
                value.push('\n');
                part = lines[index].trim_end_matches('\r');
                index += 1;
            }
        } else if let Some(open) = rest.strip_prefix('\'') {
            open.trim_end()
                .strip_suffix('\'')
                .map(|value| Value::from(value.to_string()))
        } else {
            Some(Value::from(rest.trim_end().to_string()))
        };
        match value {
            Some(value) if valid_name(name) && !value.is_empty() => {
                parsed.pairs.retain(|(known, _)| known != name);
                parsed.pairs.push((name.to_string(), value));
            }
            _ => parsed.skipped.push(number),
        }
    }
    parsed
}
