use super::{RunMode, Tab, Target, Workspace};
use crate::model::{SavedTab, TabKind};
use crate::results::{Results, summary};
use gpui_kit::{App, Window};
use hurlui_core::collection::Collection;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, BufWriter, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

// A tab carries its id across moves and renames. Only the small index changes
// when tabs are rearranged; other tabs' response bodies are never rewritten.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct Index(Vec<(SavedTab, u64)>);

#[derive(Serialize, Deserialize)]
pub(super) struct Snapshot<T = Value> {
    files: Vec<String>,
    // Keep the original slot of each file. A cleared result is stored as null.
    reports: Vec<Option<T>>,
    duration_ms: u64,
    selected: Option<usize>,
    parallel: bool,
}

impl Snapshot {
    pub(super) fn missing_items(&self, tab: &SavedTab) -> HashMap<String, Target> {
        let mut missing = HashMap::new();
        for file in &self.files {
            let path = Path::new(&tab.path).join(file);
            for item in path.ancestors().take_while(|p| *p != Path::new(&tab.root)) {
                let name = item.to_string_lossy();
                if missing.contains_key(name.as_ref()) || !matches!(item.try_exists(), Ok(false)) {
                    break;
                }
                let target = if item == path {
                    Target::File
                } else {
                    Target::Folder
                };
                missing.insert(name.into_owned(), target);
            }
        }
        missing
    }
}

impl Index {
    pub(super) fn load(config: &Path) -> io::Result<Self> {
        match read(&directory(config)?.join("index.json")) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            result => result,
        }
    }

    pub(super) fn insert(&mut self, tab: &SavedTab, id: u64) {
        let mut key = tab.clone();
        key.active = false;
        self.0.push((key, id));
    }

    pub(super) fn update(&mut self, config: &Path, next: Self) -> io::Result<()> {
        if *self == next {
            return Ok(());
        }
        let dir = directory(config)?;
        let mut result = if next.0.is_empty() {
            remove(&dir.join("index.json"))
        } else {
            write(&dir, "index.json", &next)
        };
        for (_, id) in &self.0 {
            if !next.0.iter().any(|(_, other)| other == id) {
                result = result.and(remove(&dir.join(format!("{id}.json"))));
            }
        }
        result?;
        *self = next;
        Ok(())
    }

    pub(super) fn id_for(&self, tab: &SavedTab) -> Option<u64> {
        let mut key = tab.clone();
        key.active = false;
        self.0
            .iter()
            .find(|(saved, _)| saved == &key)
            .map(|(_, id)| *id)
    }

    pub(super) fn read_run(
        &self,
        config: &Path,
        tab: &SavedTab,
    ) -> io::Result<Option<(u64, Snapshot)>> {
        if !matches!(tab.kind, TabKind::Hurl | TabKind::Runner) {
            return Ok(None);
        }
        let Some(id) = self.id_for(tab) else {
            return Ok(None);
        };
        let mut run: Snapshot = read(&directory(config)?.join(format!("{id}.json")))?;
        let folder = !run.files.is_empty();
        if (tab.kind == TabKind::Runner) != folder
            || run.reports.len() != run.files.len().max(1)
            || run.selected.map_or(!folder, |i| {
                !run.reports.get(i).is_some_and(Option::is_some)
            })
            || run.reports.iter().all(Option::is_none)
            || !run.reports.iter().flatten().all(complete)
        {
            return Err(io::Error::other("Invalid saved run"));
        }
        // Report paths are used by "Go to test". Resolve them from the
        // restored document, never from an absolute path in the cache.
        for (slot, report) in run.reports.iter_mut().enumerate() {
            let path = if let Some(file) = run.files.get(slot) {
                let relative = Path::new(file);
                if file.is_empty()
                    || !relative
                        .components()
                        .all(|c| matches!(c, Component::Normal(_)))
                {
                    return Err(io::Error::other("Invalid saved runner path"));
                }
                Path::new(&tab.path)
                    .join(relative)
                    .to_string_lossy()
                    .into_owned()
            } else {
                tab.path.clone()
            };
            if let Some(report) = report {
                report["file"] = Value::String(path);
            }
        }
        Ok(Some((id, run)))
    }
}

// Launch errors are UI-only synthetic results, not redacted core reports.
fn complete(report: &Value) -> bool {
    report["cancelled"] == false
        && report["success"].is_boolean()
        && report["durationMs"].is_u64()
        && report["entries"].is_array()
}

impl Workspace {
    pub(super) fn runner_file_missing(&self, tab: &Tab, file: usize) -> bool {
        self.missing_roots.contains(&tab.root)
            || self
                .settings
                .missing_items
                .get(&tab.root)
                .is_some_and(|items| {
                    let path = Path::new(&tab.path).join(&tab.results.files[file]);
                    items.contains_key(path.to_string_lossy().as_ref())
                })
    }

    pub(super) fn clear_runner_file(&mut self, file: usize) -> Result<(), String> {
        let tab = &self.tabs[self.active];
        if tab.running.is_some() || self.quitting {
            return Err("Stop the run before clearing its results".into());
        }
        if file >= tab.results.files.len() {
            return Err("Runner file not found".into());
        }
        let missing = self.runner_file_missing(tab, file);
        if !missing && !tab.results.reports.contains_key(&file) {
            return Err("No result to clear for this file".into());
        }
        let selected = tab
            .results
            .selected
            .filter(|&i| i != file)
            .map(|i| if missing && i > file { i - 1 } else { i });
        if tab.results.saved {
            let id = tab.saved_run.ok_or("No saved folder run")?;
            let mut snapshot = tab.snapshot();
            snapshot.selected = selected;
            if missing {
                snapshot.files.remove(file);
                snapshot.reports.remove(file);
            } else {
                snapshot.reports[file] = None;
            }
            if snapshot.reports.iter().any(Option::is_some) {
                directory(&self.core.config_dir)
                    .and_then(|dir| write(&dir, &format!("{id}.json"), &snapshot))
                    .map_err(|e| format!("Could not update saved run: {e}"))?;
            }
        }
        let tab = &mut self.tabs[self.active];
        tab.results.clear_folder_file(
            file,
            missing,
            selected,
            self.folders.get(&tab.root),
            &tab.path,
        );
        if tab.results.reports.is_empty() {
            if tab.results.saved {
                tab.saved_run = None;
                tab.results.saved = false;
            }
            tab.results.duration_ms = 0;
            tab.message = "Ready".into();
        } else {
            tab.message = tab.results.folder_summary();
        }
        Ok(())
    }

    pub(super) fn clear_results(&mut self, index: usize) -> Result<(), String> {
        let tab = &mut self.tabs[index];
        if tab.running.is_some() {
            return Err("Stop the run before clearing its results".into());
        }
        tab.results = Results::default();
        tab.saved_run = None;
        tab.message = "Ready".into();
        if let Some(folder) = self.folders.get(&tab.root) {
            tab.preview_folder(folder, &self.file_filter);
        }
        Ok(())
    }
}

impl Tab {
    fn snapshot(&self) -> Snapshot<&Value> {
        // In particular, never serialize the editor or preview rows: they
        // can contain source URLs and labels that did not pass through Hurl.
        Snapshot {
            files: self.results.files.clone(),
            reports: (0..self.results.files.len().max(1))
                .map(|i| self.results.reports.get(&i))
                .collect(),
            duration_ms: self.results.duration_ms,
            selected: self.results.selected,
            parallel: self.run_mode == RunMode::Parallel,
        }
    }

    pub(super) fn save_run(&mut self, config: &Path) -> io::Result<()> {
        let results = &self.results;
        if self.running.is_some()
            || results.reports.len() != results.files.len().max(1)
            || !results.reports.values().all(complete)
        {
            return Ok(());
        }
        let snapshot = self.snapshot();
        let dir = directory(config)?;
        let mut id = self.saved_run.unwrap_or_else(unique_id);
        while self.saved_run.is_none() && dir.join(format!("{id}.json")).try_exists()? {
            id = unique_id();
        }
        write(&dir, &format!("{id}.json"), &snapshot)?;
        self.saved_run = Some(id);
        self.results.saved = true;
        Ok(())
    }

    pub(super) fn restore_run(
        &mut self,
        id: u64,
        run: Snapshot,
        folder: Option<&Collection>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let mut results = Results::default();
        results.saved = true;
        results.duration_ms = run.duration_ms;
        results.restore(run.files, run.reports, folder, &self.path);
        if let Some(selected) = run.selected {
            results.select_report(selected, window, cx);
        }
        self.message = if results.files.is_empty() {
            summary(&results.reports[&0])
        } else {
            results.folder_summary()
        };
        self.run_mode = if run.parallel {
            RunMode::Parallel
        } else {
            RunMode::Sequential
        };
        self.results = results;
        self.saved_run = Some(id);
    }
}

fn directory(config: &Path) -> io::Result<PathBuf> {
    let dir = config.join("runs");
    if dir.is_symlink() {
        return Err(io::Error::other("Saved runs directory is a symbolic link"));
    }
    Ok(dir)
}

fn read<T: serde::de::DeserializeOwned>(path: &Path) -> io::Result<T> {
    if !path.symlink_metadata()?.is_file() {
        return Err(io::Error::other("Expected a regular saved runs file"));
    }
    let file = File::open(path)?;
    Ok(serde_json::from_reader(BufReader::new(file))?)
}

fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

fn unique_id() -> u64 {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    (u64::from(std::process::id()) << 32) | u64::from(COUNTER.fetch_add(1, Ordering::Relaxed))
}

fn write(dir: &Path, name: &str, data: &impl Serialize) -> io::Result<()> {
    hurlui_core::store::create_config_dir(dir)?;
    let pending = dir.join(format!("{name}.{}.tmp", unique_id()));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut writer = BufWriter::new(options.open(&pending)?);
    let written = serde_json::to_writer(&mut writer, data)
        .map_err(io::Error::from)
        .and_then(|()| writer.flush());
    drop(writer);
    let result = written.and_then(|()| fs::rename(&pending, dir.join(name)));
    if result.is_err() {
        let _ = fs::remove_file(&pending);
    }
    result
}
