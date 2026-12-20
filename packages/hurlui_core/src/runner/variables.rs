//! Snapshot request inputs at execution, never from the editor or a later file read.

use super::{Redaction, RunRequest};
use crate::hurlfile::Entry;
use crate::{collection, options};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};
use std::path::Path;

pub(super) struct Inputs {
    files: Vec<String>,
    values: HashMap<String, String>,
}

impl Inputs {
    pub(super) fn new(
        req: &RunRequest,
        args: &[String],
        mut public: Option<HashMap<String, String>>,
        redaction: &Redaction,
    ) -> Result<Self, String> {
        let mut files = Vec::new();
        let mut values = HashMap::new();
        let variable = options::cli("variable")?;
        let file = options::cli(options::VARIABLES_FILE)?;
        let mut overrides = Vec::new();
        let mut selected = req.variable_files.iter().peekable();
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let (flag, inline) = arg
                .split_once('=')
                .map_or((arg.as_str(), None), |(k, v)| (k, Some(v)));
            if flag != variable && flag != file {
                continue;
            }
            let Some(value) = inline.or_else(|| args.next().map(String::as_str)) else {
                continue;
            };
            if flag == file {
                files.push(value.to_owned());
                if public.is_some() && selected.next_if(|p| *p == value).is_some() {
                    // The selected files were already read together with their secret store.
                    if selected.peek().is_none()
                        && let Some(public) = public.take()
                    {
                        values.extend(public);
                    }
                } else {
                    let path = Path::new(&req.collection).join(value);
                    let text = collection::read_text(&path.to_string_lossy())?;
                    for kv in collection::parse_variables(&text) {
                        values.insert(kv.name, kv.value);
                    }
                }
            } else if let Some((name, value)) = value.split_once('=') {
                overrides.push((name.to_owned(), value.to_owned()));
            }
        }
        // Hurl applies individual --variable arguments after all files, then secrets.
        values.extend(overrides);
        if redaction.unknown_secrets {
            values.clear();
        }
        for value in values.values_mut() {
            if value.starts_with('"') {
                *value = unquote(value).to_owned();
            }
        }
        for name in &redaction.secret_names {
            values.insert(name.clone(), "***".into());
        }
        Ok(Self { files, values })
    }

    pub(super) fn record(
        mut self,
        requests: &[Entry],
        entries: &mut Value,
        redaction: &Redaction,
    ) -> Value {
        for entry in entries.as_array_mut().into_iter().flatten() {
            let request = entry["index"]
                .as_u64()
                .and_then(|n| n.checked_sub(1))
                .and_then(|i| requests.get(i as usize));
            if let Some(request) = request {
                for kv in &request.options {
                    if kv.name == "variable"
                        && let Some((name, value)) = kv.value.split_once('=')
                    {
                        let value = unquote(value.trim());
                        // Hurl evaluates filters and functions. Never substitute a stale value.
                        if value.contains("{{") || redaction.unknown_secrets {
                            self.values.remove(name.trim());
                        } else {
                            self.values.insert(name.trim().into(), value.into());
                        }
                    }
                }
                let mut variables = Vec::new();
                for name in references(request) {
                    let mut variable = json!({"name": name, "value": self.values.get(name)});
                    redaction.mask_fields(&mut variable);
                    variables.push(variable);
                }
                entry["variables"] = Value::Array(variables);
            }
            // Captures belong to the response, so only subsequent requests can use them.
            for capture in entry["captures"].as_array().into_iter().flatten() {
                if let Some(name) = capture["name"].as_str() {
                    let value = &capture["value"];
                    self.values.insert(
                        name.into(),
                        value
                            .as_str()
                            .map_or_else(|| value.to_string(), str::to_owned),
                    );
                }
            }
        }
        for path in &mut self.files {
            redaction.mask(path);
        }
        Value::Array(self.files.into_iter().map(Value::String).collect())
    }
}

fn unquote(value: &str) -> &str {
    value
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(value)
}

fn references(request: &Entry) -> BTreeSet<&str> {
    let fields = request
        .headers
        .iter()
        .chain(&request.query)
        .chain(&request.form)
        .chain(&request.multipart)
        .chain(&request.cookies)
        .chain(&request.basic_auth)
        .chain(&request.options)
        .flat_map(|kv| [&kv.name, &kv.value]);
    let mut names = BTreeSet::new();
    for text in [&request.url, &request.body.content]
        .into_iter()
        .chain(fields)
        .chain(request.request_extra.iter().map(|s| &s.content))
    {
        for (i, _) in text.match_indices("{{") {
            if text[..i].bytes().rev().take_while(|&b| b == b'\\').count() % 2 == 1 {
                continue;
            }
            let expr = text[i + 2..].trim_start();
            let name = expr
                .split(|c: char| !(c.is_alphanumeric() || c == '-' || c == '_'))
                .next()
                .unwrap_or_default();
            if !matches!(name, "" | "getEnv" | "newUuid" | "newDate") {
                names.insert(name);
            }
        }
    }
    names
}
