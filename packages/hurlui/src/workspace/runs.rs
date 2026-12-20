use super::{RunMode, Tab, Workspace};
use crate::model::{SavedTab, TabKind};
use crate::results::{Results, summary};
use gpui_kit::{App, Window};
use hurlui_core::collection::Collection;
use serde::{Deserialize, Serialize};
use serde_json::Value;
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
    reports: Vec<T>,
    duration_ms: u64,
    selected: usize,
    parallel: bool,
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
            || run.selected >= run.reports.len()
            || !run.reports.iter().all(complete)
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
            report["file"] = Value::String(path);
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
    pub(super) fn save_run(&mut self, config: &Path) -> io::Result<()> {
        let results = &self.results;
        if self.running.is_some()
            || results.reports.len() != results.files.len().max(1)
            || !results.reports.values().all(complete)
        {
            return Ok(());
        }
        // In particular, never serialize the editor or preview rows: they
        // can contain source URLs and labels that did not pass through Hurl.
        let snapshot = Snapshot {
            files: results.files.clone(),
            reports: results.reports.values().collect(),
            duration_ms: results.duration_ms,
            selected: results.selected,
            parallel: self.run_mode == RunMode::Parallel,
        };
        let dir = directory(config)?;
        let mut id = self.saved_run.unwrap_or_else(unique_id);
        while self.saved_run.is_none() && dir.join(format!("{id}.json")).try_exists()? {
            id = unique_id();
        }
        write(&dir, &format!("{id}.json"), &snapshot)?;
        self.saved_run = Some(id);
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
        results.duration_ms = run.duration_ms;
        results.restore(run.files, run.reports, folder, &self.path);
        results.select_report(run.selected, window, cx);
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
