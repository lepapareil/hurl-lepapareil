use hurlui_core::collection::{Collection, EntrySummary, Node};
use hurlui_core::options;
use hurlui_core::runner::RunRequest;
use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

pub type Options = Map<String, Value>;

#[derive(Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub collections: Vec<String>,
    /// Explicitly added subfolders stay visible before their first Hurl file.
    #[serde(skip_serializing_if = "HashSet::is_empty")]
    pub added_folders: HashSet<String>,
    #[serde(skip_serializing_if = "HashMap::is_empty")]
    pub missing_items: HashMap<String, HashMap<String, Target>>,
    /// Paths dismissed in Folders but still referenced by a saved runner.
    #[serde(skip_serializing_if = "HashMap::is_empty")]
    pub hidden_runner_items: HashMap<String, HashSet<String>>,
    pub open_tabs: Vec<SavedTab>,
    pub filter: String,
    pub regex_mode: bool,
    pub missing_only: bool,
    pub selection: Option<SavedSelection>,
    pub prefs: Preferences,
    /// Absolute file path -> private folder, or None for a global file.
    pub variable_files: BTreeMap<String, Option<String>>,
    #[serde(skip)]
    pub missing_variables: HashSet<String>,
    pub hidden_variable_files: HashSet<String>,
    pub selected_variables: Vec<String>,
    pub expanded: HashMap<String, bool>,
    pub hide_files: bool,
    pub show_requests: bool,
    pub sidebar_width: Option<f32>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedTab {
    pub root: String,
    pub path: String,
    #[serde(default)]
    pub kind: TabKind,
    pub entry: Option<usize>,
    pub active: bool,
}

#[derive(Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TabKind {
    #[default]
    Hurl,
    Runner,
    Options,
    Environment(String),
    VariableFiles,
    VariableFile,
    Preferences,
    Search,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedSelection {
    pub root: String,
    pub path: String,
    pub target: Target,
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
            theme: "light".into(),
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
    pub fn collection_root(&self, path: &str) -> Option<&String> {
        let path = Path::new(path);
        self.collections
            .iter()
            .filter(|root| path.starts_with(root))
            .max_by_key(|root| Path::new(root).components().count())
    }

    pub fn filter_hint(&self) -> &'static str {
        if self.missing_only {
            "Filter missing items"
        } else if self.hide_files {
            "Filter folders"
        } else {
            "Filter files and requests"
        }
    }

    pub fn load(config: &Path) -> Result<Self, String> {
        let mut state = hurlui_core::store::load_state(config)?;
        if state.is_null() {
            return Ok(Self::default());
        }
        // Older sessions kept a separate ordered selection for each open root.
        let mut by_root: HashMap<String, Vec<String>> = if state["selectedVariables"].is_object() {
            let legacy = std::mem::replace(&mut state["selectedVariables"], Value::Array(vec![]));
            serde_json::from_value(legacy)
                .map_err(|e| format!("Invalid variable selection: {e}"))?
        } else {
            HashMap::new()
        };
        let mut settings: Self = serde_json::from_value(state.clone())
            .map_err(|e| format!("Invalid Hurl UI settings: {e}"))?;
        for (path, scope) in &mut settings.variable_files {
            if scope.is_some() {
                *scope = Some(variable_directory(path)?);
            }
        }
        if settings.prefs.theme != "dark" {
            settings.prefs.theme = "light".into();
        }
        for tab in &mut settings.open_tabs {
            if let TabKind::Environment(name) = &tab.kind {
                hurlui_core::collection::check_name(name)?;
                tab.path = hurlui_core::collection::environment_file(&tab.root, name)
                    .to_string_lossy()
                    .into_owned();
                tab.root.clear();
                tab.kind = TabKind::VariableFile;
            }
        }
        if let Some(legacy) = state["activeEnv"].as_object() {
            for (root, value) in legacy {
                if let Some(name) = value.as_str().filter(|name| !name.is_empty()) {
                    hurlui_core::collection::check_name(name)?;
                    let file = hurlui_core::collection::environment_file(root, name);
                    by_root
                        .entry(root.clone())
                        .or_insert_with(|| vec![file.to_string_lossy().into_owned()]);
                }
            }
        }
        for root in &settings.collections {
            for path in by_root.remove(root).into_iter().flatten() {
                if !settings.selected_variables.contains(&path) {
                    settings.selected_variables.push(path);
                }
            }
        }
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

    pub fn variable_available(&self, root: &str, target: &str, file: &str) -> bool {
        if self.hidden_variable_files.contains(file) || self.missing_variables.contains(file) {
            return false;
        }
        if matches!(self.variable_files.get(file), Some(None)) {
            return true;
        }
        Path::new(file).parent().is_some_and(|dir| {
            let discovered = if dir.ends_with(hurlui_core::collection::LEGACY_ENVIRONMENTS_DIR) {
                dir.parent().unwrap_or(dir)
            } else {
                dir
            };
            Path::new(target).starts_with(dir)
                && (self.variable_files.contains_key(file)
                    || discovered == Path::new(root)
                    || self
                        .collections
                        .iter()
                        .any(|path| Path::new(path) == discovered))
        })
    }

    pub fn active_variables<'a>(
        &'a self,
        root: &'a str,
        target: &'a str,
    ) -> impl Iterator<Item = &'a String> {
        self.selected_variables
            .iter()
            .filter(move |file| self.variable_available(root, target, file))
    }

    pub fn request(&self, folder: &Collection, file: &str, index: Option<usize>) -> RunRequest {
        let to_entry = index.map(|n| n as u32);
        RunRequest {
            file: file.into(),
            collection: folder.path.clone(),
            variable_files: self.active_variables(&folder.path, file).cloned().collect(),
            from_entry: if self.prefs.chain_entries {
                None
            } else {
                to_entry
            },
            to_entry,
            hurl_path: self.prefs.hurl_path.clone(),
            options: self.options_for(folder, file),
            verbosity: self.prefs.verbosity.clone(),
            color: true,
            extra_args: self.prefs.extra_args.clone(),
            ..Default::default()
        }
    }
}

pub fn variable_directory(path: &str) -> Result<String, String> {
    Path::new(path)
        .parent()
        .filter(|p| p.is_absolute())
        .map(|p| p.display().to_string())
        .ok_or_else(|| format!("Invalid variable file path: {path}"))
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

pub fn visit_items(nodes: &[Node], visit: &mut impl FnMut(&str, Target)) {
    for node in nodes {
        match node {
            Node::Folder { path, children, .. } => {
                visit(path, Target::Folder);
                visit_items(children, visit);
            }
            Node::File { path, .. } => visit(path, Target::File),
        }
    }
}

// A change made through the UI is intentional, not a disappearance on disk.
pub fn remove_item(nodes: &mut Vec<Node>, path: &Path) {
    nodes.retain(|node| Path::new(node_path(node)) != path);
    for node in nodes {
        if let Node::Folder {
            path: folder,
            children,
            ..
        } = node
            && path.starts_with(folder.as_str())
        {
            remove_item(children, path);
        }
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

pub fn any_file(
    nodes: &[Node],
    under: &Path,
    matches: &mut impl FnMut(&str, &[EntrySummary]) -> bool,
) -> bool {
    nodes.iter().any(|node| match node {
        Node::Folder { path, children, .. } => {
            (under.starts_with(path) || Path::new(path).starts_with(under))
                && any_file(children, under, matches)
        }
        Node::File { path, entries, .. } => {
            Path::new(path).starts_with(under) && matches(path, entries)
        }
    })
}

pub fn files(nodes: &[Node], under: &Path, visit: &mut impl FnMut(&str, &[EntrySummary])) {
    any_file(nodes, under, &mut |path, entries| {
        visit(path, entries);
        false
    });
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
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
    pub missing: bool,
    pub has_requests: bool,
}

impl Row {
    pub fn file(root: &str, path: &str) -> Self {
        Self {
            root: root.into(),
            path: path.into(),
            target: Target::File,
            missing: false,
            has_requests: false,
            method: None,
            text: basename(path).into(),
            depth: Path::new(path).components().count() - Path::new(root).components().count(),
        }
    }

    pub fn request(root: &str, path: &str, index: usize) -> Self {
        let mut row = Self::file(root, path);
        row.target = Target::Entry(index);
        row.depth += 1;
        row
    }

    pub fn expanded(&self, settings: &Settings) -> bool {
        settings
            .expanded
            .get(&self.path)
            .copied()
            .unwrap_or(self.depth == 0 || self.target == Target::File)
    }

    pub fn tab_title(&self) -> String {
        match self.target {
            Target::Entry(index) => format!("{} #{index}", self.path),
            _ => self.path.clone(),
        }
    }
}

pub enum FileFilter {
    All,
    Matching(HashMap<String, HashSet<String>>),
    Invalid(String),
}

impl FileFilter {
    pub fn includes(&self, root: &str, path: &str) -> bool {
        match self {
            Self::All => true,
            Self::Matching(roots) => roots.get(root).is_some_and(|paths| paths.contains(path)),
            Self::Invalid(_) => false,
        }
    }
}

pub fn rows(
    settings: &Settings,
    folders: &HashMap<String, Collection>,
    missing_roots: &HashSet<String>,
    missing: &[(&str, &str, Target)],
) -> (Vec<Row>, FileFilter) {
    let mut rows = Vec::new();
    let search = settings.filter.trim();
    let search = if search.is_empty() {
        None
    } else {
        let pattern = if settings.regex_mode {
            search.to_owned()
        } else {
            regex::escape(search)
        };
        match RegexBuilder::new(&pattern).case_insensitive(true).build() {
            Ok(regex) => Some(regex),
            Err(e) => return (rows, FileFilter::Invalid(e.to_string())),
        }
    };
    let mut paths = HashMap::new();
    for root in &settings.collections {
        let folder = folders.get(root);
        let missing_root = missing_roots.contains(root);
        let first = rows.len();
        let text = match folder {
            Some(f) => f.name.clone(),
            None if missing_root => basename(root).to_owned(),
            None => format!("{} (unavailable)", basename(root)),
        };
        let matched = search.as_ref().is_none_or(|re| re.is_match(&text));
        rows.push(Row {
            root: root.clone(),
            path: root.clone(),
            text,
            method: None,
            target: Target::Folder,
            depth: 0,
            missing: missing_root,
            has_requests: false,
        });
        if missing_root
            || (folder.is_some()
                && (settings.missing_only || search.is_some() || rows[first].expanded(settings)))
        {
            if let Some(folder) = folder
                && !settings.missing_only
            {
                children(
                    &mut rows,
                    settings,
                    root,
                    &folder.children,
                    search.as_ref(),
                    1,
                    matched,
                );
            }
            if search.is_some() && !settings.missing_only {
                // Collect before applying View, keeping overlapping roots independent.
                let files = rows[first..]
                    .iter()
                    .filter(|r| r.target == Target::File)
                    .map(|r| r.path.clone())
                    .collect();
                paths.insert(root.clone(), files);
            }
            // Merge history only after collecting runnable files from the scan.
            let hidden = settings.hidden_runner_items.get(root);
            let history = settings
                .missing_items
                .get(root)
                .into_iter()
                .flatten()
                .filter(|(path, _)| !hidden.is_some_and(|paths| paths.contains(*path)))
                .map(|(path, target)| (path.as_str(), *target));
            let tabs = missing
                .iter()
                .filter(|(collection, _, _)| *collection == root)
                .map(|&(_, path, target)| (path, target));
            let mut history = history.chain(tabs).peekable();
            if history.peek().is_some() {
                let scanned = rows.len();
                let mut seen: HashSet<_> = rows[first..].iter().map(|r| r.path.clone()).collect();
                for (path, target) in history {
                    if !(settings.hide_files && target == Target::File) {
                        insert_missing(
                            &mut rows,
                            first,
                            folder,
                            (path, target),
                            settings,
                            search.as_ref(),
                            &mut seen,
                        );
                    }
                }
                if rows.len() != scanned {
                    // A stable sort keeps the requests of a file in source order.
                    rows[first + 1..].sort_by_cached_key(|row| {
                        let mut key = Vec::new();
                        for path in Path::new(&row.path)
                            .ancestors()
                            .take_while(|p| *p != Path::new(root))
                        {
                            let name = path.file_name().unwrap_or_default().to_string_lossy();
                            let folder = !key.is_empty() || row.target == Target::Folder;
                            key.push((folder, name.to_lowercase(), name.into_owned()));
                        }
                        key.reverse();
                        key
                    });
                }
            }
        }
        if rows.len() == first + 1
            && ((settings.missing_only && !missing_root)
                || (missing_root
                    && !matched
                    && !search.as_ref().is_some_and(|re| re.is_match(root))))
        {
            rows.pop();
        }
    }
    if settings.hide_files && search.is_some() {
        rows.retain(|r| r.target == Target::Folder);
    }
    if search.is_none() && !settings.missing_only {
        return (rows, FileFilter::All);
    }
    (rows, FileFilter::Matching(paths))
}

fn insert_missing(
    rows: &mut Vec<Row>,
    root: usize,
    folder: Option<&Collection>,
    (path, target): (&str, Target),
    settings: &Settings,
    search: Option<&Regex>,
    seen: &mut HashSet<String>,
) {
    let branch: Vec<_> = Path::new(path)
        .ancestors()
        .take_while(|p| *p != Path::new(&rows[root].path))
        .filter_map(Path::to_str)
        .collect();
    if search.is_some_and(|re| {
        !re.is_match(&rows[root].text)
            && !branch
                .iter()
                .any(|p| re.is_match(p) || re.is_match(basename(p)))
    }) {
        return;
    }
    // A refresh may have found the file again. Check before adding any parent rows.
    let mut nodes = folder.map_or(&[][..], |folder| folder.children.as_slice());
    let mut existing = 0;
    for &item in branch.iter().rev() {
        match nodes.iter().find(|n| node_path(n) == item) {
            Some(Node::Folder { children, .. }) if item != path => {
                existing += 1;
                nodes = children;
            }
            Some(_) => return,
            None => break,
        };
    }
    for (index, item) in branch.into_iter().rev().enumerate() {
        let kind = if item == path { target } else { Target::Folder };
        let missing = rows[root].missing
            || (index >= existing
                && settings
                    .missing_items
                    .get(&rows[root].path)
                    .is_none_or(|items| !items.contains_key(path) || items.contains_key(item)));
        if seen.insert(item.into()) {
            rows.push(Row {
                root: rows[root].path.clone(),
                path: item.into(),
                text: basename(item).into(),
                target: kind,
                depth: index + 1,
                method: None,
                missing,
                has_requests: false,
            });
        }
        if search.is_none()
            && !settings.missing_only
            && !missing
            && !settings.expanded.get(item).copied().unwrap_or(false)
        {
            return;
        }
    }
}

fn children(
    rows: &mut Vec<Row>,
    settings: &Settings,
    root: &str,
    nodes: &[Node],
    search: Option<&Regex>,
    depth: usize,
    parent_matches: bool,
) {
    for node in nodes {
        if settings.hide_files && search.is_none() && matches!(node, Node::File { .. }) {
            continue;
        }
        let path = node_path(node);
        let mut matches = parent_matches
            || search.is_none_or(|re| re.is_match(path) || re.is_match(basename(path)));
        let at = rows.len();
        rows.push(Row {
            root: root.into(),
            path: path.into(),
            text: basename(path).into(),
            method: None,
            depth,
            missing: false,
            has_requests: matches!(node, Node::File { entries, .. } if !entries.is_empty()),
            target: if matches!(node, Node::File { .. }) {
                Target::File
            } else {
                Target::Folder
            },
        });
        if search.is_some() || rows[at].expanded(settings) {
            match node {
                Node::Folder {
                    children: nested, ..
                } => children(rows, settings, root, nested, search, depth + 1, matches),
                Node::File { entries, .. } if settings.show_requests || !matches => {
                    for entry in entries {
                        let label = if entry.name.is_empty() {
                            &entry.url
                        } else {
                            &entry.name
                        };
                        if matches
                            || search.is_some_and(|re| {
                                re.is_match(&entry.method)
                                    || re.is_match(label)
                                    || re.is_match(&entry.url)
                                    || re.is_match(&format!("{} {label}", entry.method))
                            })
                        {
                            if !settings.show_requests {
                                matches = true;
                                break;
                            }
                            rows.push(Row {
                                root: root.into(),
                                path: path.into(),
                                text: label.clone(),
                                method: Some(entry.method.clone()),
                                target: Target::Entry(entry.index),
                                depth: depth + 1,
                                missing: false,
                                has_requests: false,
                            });
                        }
                    }
                }
                Node::File { .. } => {}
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
    fn missing_parent_is_shared_and_refresh_removes_recovered_paths_from_filter() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        let folder = dir.path().join("users");
        let a = folder.join("a.hurl");
        let b = folder.join("b.hurl");
        let settings = Settings {
            collections: vec![root.into()],
            missing_only: true,
            ..Settings::default()
        };
        let rows = || {
            let scan =
                collection::scan(dir.path(), root, &mut collection::ScanCache::default()).unwrap();
            let missing = [b.as_path(), a.as_path()]
                .map(|p| (root, p.to_str().unwrap(), super::Target::File));
            super::rows(
                &settings,
                &[(root.into(), scan)].into(),
                &Default::default(),
                &missing,
            )
            .0
        };
        let absent = rows();
        assert_eq!(absent.len(), 4);
        assert_eq!(absent[1].text, "users");
        assert!(absent[1..].iter().all(|row| row.missing));
        assert_eq!(absent[2].text, "a.hurl");
        fs::create_dir(&folder).unwrap();
        fs::write(&a, "GET https://example.org\n").unwrap();
        let partial = rows();
        assert_eq!(partial.len(), 3);
        assert!(!partial[1].missing);
        assert_eq!(partial[2].text, "b.hurl");
        fs::write(&b, "GET https://example.org\n").unwrap();
        assert!(rows().is_empty());
    }

    #[test]
    fn variable_files_are_scoped_to_each_file_in_a_folder_run() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        let folder =
            collection::scan(dir.path(), root, &mut collection::ScanCache::default()).unwrap();
        let path = |name: &str| dir.path().join(name).display().to_string();
        let mut settings = Settings::default();
        settings
            .variable_files
            .insert(path("api/private.env"), Some(path("api")));
        settings.variable_files.insert(path("global.env"), None);
        settings.selected_variables = vec![path("global.env"), path("api/private.env")];
        let files = |target: &str| {
            settings
                .request(&folder, &path(target), None)
                .variable_files
        };
        assert_eq!(
            files("api/sub/get.hurl"),
            [path("global.env"), path("api/private.env")]
        );
        assert_eq!(files("api-v2/get.hurl"), [path("global.env")]);
        assert_eq!(files("get.hurl"), [path("global.env")]);
        assert!(settings.variable_available("other", "other", &path("global.env")));
        assert!(!settings.variable_available("other", "other", &path("api/private.env")));
    }

    #[test]
    fn migrate_variable_selection_to_physical_folders_and_shared_globals() {
        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name).display().to_string();
        let root = path("one");
        let other = path("two");
        let private = path("one/sub/private.env");
        let global = path("outside/global.env");
        store::save_state(
            dir.path(),
            &json!({
                "collections":[root, other],
                "variableFiles":{(private.clone()):root, (global.clone()):null},
                "selectedVariables":{(root.clone()):[private,global]}
            }),
        )
        .unwrap();
        let settings = Settings::load(dir.path()).unwrap();
        assert_eq!(settings.variable_files[&private], Some(path("one/sub")));
        let active = |root: &str, file: &str| {
            settings
                .active_variables(root, &path(file))
                .cloned()
                .collect::<Vec<_>>()
        };
        assert_eq!(active(&root, "one/a.hurl"), std::slice::from_ref(&global));
        assert_eq!(active(&other, "two/b.hurl"), std::slice::from_ref(&global));
        assert_eq!(active(&root, "one/sub/c.hurl"), [private, global]);
    }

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
            "prefs":{"theme":"system","chainEntries":true,"location":true,"maxTime":12,"options":{"header":["X-D: prefs"]}},
            "collections":[root], "activeEnv":{(root):"local"}
        })).unwrap();
        let settings = Settings::load(dir.path()).unwrap();
        let collection =
            collection::scan(dir.path(), root, &mut collection::ScanCache::default()).unwrap();
        let req = settings.request(&collection, file.to_str().unwrap(), Some(2));
        assert_eq!((req.from_entry, req.to_entry), (None, Some(2)));
        assert_eq!(settings.prefs.theme, "light");
        assert_eq!(
            req.variable_files,
            [collection::environment_path(root, "local")
                .display()
                .to_string()]
        );
        assert_eq!(req.options["location"], true);
        assert_eq!(req.options["max-time"], "1s");
        assert_eq!(
            req.options["header"],
            json!(["X-D: prefs", "X-A: root", "X-B: users", "X-C: file"])
        );
    }
}
