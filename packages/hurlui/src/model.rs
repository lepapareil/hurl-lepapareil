use hurlui_core::collection::{Collection, Node};
use hurlui_core::options;
use hurlui_core::runner::RunRequest;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::path::Path;

pub type Options = Map<String, Value>;

#[derive(Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub collections: Vec<String>,
    pub open_tabs: Vec<SavedTab>,
    pub prefs: Preferences,
    pub active_env: HashMap<String, String>,
    pub expanded: HashMap<String, bool>,
    pub sidebar_width: Option<f32>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedTab {
    pub root: String,
    pub path: String,
    pub entry: Option<usize>,
    pub active: bool,
}

#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Preferences {
    pub theme: String,
    pub layout: String,
    pub hurl_path: String,
    pub options: Options,
    pub chain_entries: bool,
    pub verbosity: String,
    pub extra_args: String,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            theme: "system".into(),
            layout: "horizontal".into(),
            hurl_path: String::new(),
            options: Options::new(),
            chain_entries: false,
            verbosity: "verbose".into(),
            extra_args: String::new(),
        }
    }
}

impl Settings {
    pub fn load(config: &Path) -> Result<Self, String> {
        let state = hurlui_core::store::load_state(config)?;
        if state.is_null() {
            return Ok(Self::default());
        }
        let mut settings: Self = serde_json::from_value(state.clone())
            .map_err(|e| format!("Invalid Hurl UI settings: {e}"))?;
        let old = &state["prefs"];
        let values = &mut settings.prefs.options;
        for (key, name) in [
            ("insecure", "insecure"),
            ("location", "location"),
            ("continueOnError", "continue-on-error"),
        ] {
            if old[key] == true {
                values.entry(name).or_insert(Value::Bool(true));
            }
        }
        if let Some(time) = old["maxTime"].as_f64().filter(|v| *v > 0.) {
            values
                .entry("max-time")
                .or_insert(Value::String(time.round().to_string()));
        }
        if let Some(proxy) = old["proxy"].as_str().filter(|v| !v.trim().is_empty()) {
            values
                .entry("proxy")
                .or_insert(Value::String(proxy.trim().into()));
        }
        values.retain(|name, _| options::find(name).is_some_and(|o| o.settable()));
        Ok(settings)
    }

    pub fn save(&self, config: &Path) -> Result<(), String> {
        let value = serde_json::to_value(self).map_err(|e| e.to_string())?;
        hurlui_core::store::save_state(config, &value)
    }

    fn options_for(&self, folder: &Collection, path: &str) -> Options {
        let mut options = self.prefs.options.clone();
        merge(&mut options, &folder.options);
        let mut nodes = &folder.children;
        while let Some(node) = nodes
            .iter()
            .find(|node| Path::new(path).starts_with(node_path(node)))
        {
            match node {
                Node::Folder {
                    children,
                    options: local,
                    ..
                } => {
                    merge(&mut options, local);
                    nodes = children;
                }
                Node::File { options: local, .. } => {
                    merge(&mut options, local);
                    break;
                }
            }
        }
        options
    }

    pub fn folder_jobs(&self, folder: &Collection, path: &str) -> Result<usize, String> {
        let options = self.options_for(folder, path);
        if let Some(value) = options.get("jobs").filter(|v| !v.is_null()) {
            let jobs = value
                .as_str()
                .map_or_else(|| value.to_string(), |s| s.trim().to_owned());
            if !jobs.is_empty() {
                return jobs
                    .parse::<u32>()
                    .ok()
                    .filter(|n| *n > 0)
                    .map(|n| n as usize)
                    .ok_or_else(|| format!("Invalid --jobs value: {jobs}"));
            }
        }
        std::thread::available_parallelism()
            .map(|n| n.get())
            .map_err(|e| e.to_string())
    }

    pub fn request(&self, folder: &Collection, file: &str, index: Option<usize>) -> RunRequest {
        let to_entry = index.map(|n| n as u32);
        RunRequest {
            file: file.into(),
            collection: folder.path.clone(),
            environment: self.active_env.get(&folder.path).cloned(),
            from_entry: if self.prefs.chain_entries {
                None
            } else {
                to_entry
            },
            to_entry,
            hurl_path: self.prefs.hurl_path.clone(),
            options: self.options_for(folder, file),
            verbosity: self.prefs.verbosity.clone(),
            extra_args: self.prefs.extra_args.clone(),
            ..Default::default()
        }
    }
}

fn merge(values: &mut Options, more: &Options) {
    for (key, value) in more {
        if options::find(key).is_some_and(|o| o.multi)
            && let (Some(Value::Array(list)), Value::Array(extra)) = (values.get_mut(key), value)
        {
            list.extend_from_slice(extra);
        } else {
            values.insert(key.clone(), value.clone());
        }
    }
}

pub fn basename(path: &str) -> &str {
    Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(path)
}

pub fn node_path(node: &Node) -> &str {
    match node {
        Node::File { path, .. } | Node::Folder { path, .. } => path,
    }
}

// A run immediately after Save must not wait for a filesystem event.
pub fn update_options(folder: &mut Collection, path: &str, values: Options) {
    if folder.path == path {
        folder.options = values;
        return;
    }
    let mut nodes = &mut folder.children;
    while let Some(node) = nodes
        .iter_mut()
        .find(|n| Path::new(path).starts_with(node_path(n)))
    {
        match node {
            Node::Folder {
                path: parent,
                children,
                ..
            } if parent != path => nodes = children,
            Node::Folder { options, .. } | Node::File { options, .. } => {
                *options = values;
                return;
            }
        }
    }
}

pub fn files(nodes: &[Node], under: &Path, result: &mut Vec<String>) {
    for node in nodes {
        match node {
            Node::Folder { children, .. } => files(children, under, result),
            Node::File { path, .. } if Path::new(path).starts_with(under) => {
                result.push(path.clone());
            }
            _ => {}
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Folder,
    File,
    Entry(usize),
}

#[derive(Clone)]
pub struct Row {
    pub root: String,
    pub path: String,
    pub target: Target,
    pub text: String,
    pub method: Option<String>,
    pub depth: usize,
}

impl Row {
    pub fn tab_title(&self) -> String {
        match self.target {
            Target::Entry(index) => format!("{} #{index}", self.path),
            _ => self.path.clone(),
        }
    }
}

pub fn rows(settings: &Settings, folders: &HashMap<String, Collection>, search: &str) -> Vec<Row> {
    let mut rows = Vec::new();
    let search = search.trim().to_lowercase();
    for root in &settings.collections {
        let folder = folders.get(root);
        let text = match folder {
            Some(f) => f.name.clone(),
            None => format!("{} (unavailable)", basename(root)),
        };
        rows.push(Row {
            root: root.clone(),
            path: root.clone(),
            text,
            method: None,
            target: Target::Folder,
            depth: 0,
        });
        if let Some(folder) = folder
            && (!search.is_empty() || *settings.expanded.get(root).unwrap_or(&true))
        {
            children(&mut rows, settings, root, &folder.children, &search, 1);
        }
    }
    rows
}

fn children(
    rows: &mut Vec<Row>,
    settings: &Settings,
    root: &str,
    nodes: &[Node],
    search: &str,
    depth: usize,
) {
    for node in nodes {
        let path = node_path(node);
        let show = !search.is_empty() || settings.expanded.get(path) == Some(&true);
        let matches = path.to_lowercase().contains(search);
        let at = rows.len();
        rows.push(Row {
            root: root.into(),
            path: path.into(),
            text: basename(path).into(),
            method: None,
            depth,
            target: if matches!(node, Node::File { .. }) {
                Target::File
            } else {
                Target::Folder
            },
        });
        if show {
            match node {
                Node::Folder {
                    children: nested, ..
                } => children(rows, settings, root, nested, search, depth + 1),
                Node::File { entries, .. } => {
                    for entry in entries {
                        let label = if entry.name.is_empty() {
                            &entry.url
                        } else {
                            &entry.name
                        };
                        if matches
                            || format!("{} {label}", entry.method)
                                .to_lowercase()
                                .contains(search)
                            || entry.url.to_lowercase().contains(search)
                        {
                            rows.push(Row {
                                root: root.into(),
                                path: path.into(),
                                text: label.clone(),
                                method: Some(entry.method.clone()),
                                target: Target::Entry(entry.index),
                                depth: depth + 1,
                            });
                        }
                    }
                }
            }
        }
        if !matches && rows.len() == at + 1 {
            rows.pop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Settings;
    use hurlui_core::{collection, store};
    use serde_json::json;
    use std::fs;

    #[test]
    fn legacy_preferences_and_nested_options_apply_to_chained_requests() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("api");
        let folder = root.join("users");
        let file = folder.join("get.hurl");
        fs::create_dir_all(&folder).unwrap();
        fs::write(&file, "GET http://localhost\n").unwrap();
        fs::write(
            root.join("api.options"),
            "--max-time 5s\n--header X-A: root\n",
        )
        .unwrap();
        fs::write(folder.join("users.options"), "--header X-B: users\n").unwrap();
        fs::write(
            folder.join("get.hurl.options"),
            "--max-time 1s\n--header X-C: file\n",
        )
        .unwrap();
        let root = root.to_str().unwrap();
        store::save_state(dir.path(),&json!({
            "prefs":{"chainEntries":true,"location":true,"maxTime":12,"options":{"header":["X-D: prefs"]}},
            "collections":[root], "activeEnv":{(root):"local"}
        })).unwrap();
        let settings = Settings::load(dir.path()).unwrap();
        let collection =
            collection::scan(dir.path(), root, &mut collection::ScanCache::default()).unwrap();
        let req = settings.request(&collection, file.to_str().unwrap(), Some(2));
        assert_eq!((req.from_entry, req.to_entry), (None, Some(2)));
        assert_eq!(req.environment.as_deref(), Some("local"));
        assert_eq!(req.options["location"], true);
        assert_eq!(req.options["max-time"], "1s");
        assert_eq!(
            req.options["header"],
            json!(["X-D: prefs", "X-A: root", "X-B: users", "X-C: file"])
        );
    }
}
