use super::{Dirty, Document, Key, Workspace};
use hurlui_core::{collection, store};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

impl Workspace {
    fn watch_variables(&mut self) {
        if !self.watch_disk {
            return;
        }
        let folders = self
            .settings
            .variable_files
            .keys()
            .filter_map(|path| Path::new(path).parent())
            .filter(|dir| dir.is_dir())
            .map(Path::to_owned)
            .collect();
        if let Err(error) = self.core.watch_variable_folders(&folders) {
            self.error = Some(error);
        }
    }

    pub(super) fn mark_variable_missing(&mut self, file: String) {
        self.variable_keys.remove(&file);
        let scope = Path::new(&file)
            .parent()
            .map(|dir| dir.display().to_string());
        self.settings
            .variable_files
            .entry(file.clone())
            .or_insert(scope);
        if let Some(tab) = self.tabs.iter_mut().find(|tab| {
            tab.path == file
                && matches!(tab.document, Document::Environment { .. })
                && !tab.dirty.get()
        }) {
            tab.path.clear();
            tab.document = Document::VariableFiles;
            tab.dirty = Dirty::default();
            tab.message = "Ready".into();
        }
        self.settings.missing_variables.insert(file);
    }

    pub(super) fn load_variable_files(&mut self) {
        let settings = &mut self.settings;
        // A selected or edited .env may originally have been discovered by a scan.
        let files = settings
            .variable_files
            .keys()
            .chain(&settings.selected_variables)
            .chain(
                settings
                    .open_tabs
                    .iter()
                    .filter(|tab| tab.kind == crate::model::TabKind::VariableFile)
                    .map(|tab| &tab.path),
            )
            .cloned()
            .collect::<std::collections::BTreeSet<_>>();
        let mut missing = Vec::new();
        settings.missing_variables.clear();
        for file in files {
            let path = Path::new(&file);
            if settings.hidden_variable_files.contains(&file) {
                continue;
            }
            match collection::read_variable_file(&self.core.config_dir, path) {
                Ok(rows) => {
                    self.variable_keys
                        .insert(file, rows.into_iter().map(|v| v.name).collect());
                }
                Err(_)
                    if matches!(path.try_exists(), Ok(false))
                        && collection::variable_file_key(path).is_ok() =>
                {
                    missing.push(file);
                }
                Err(error) => self.error = Some(error),
            }
        }
        for file in missing {
            self.mark_variable_missing(file);
        }
        self.watch_variables();
    }

    pub(super) fn variable_applies(
        &self,
        root: &str,
        target: &str,
        runner: bool,
        file: &str,
    ) -> bool {
        if !runner {
            return self.settings.variable_available(root, target, file);
        }
        // A private scope may cover only part of a runner's filtered subtree.
        self.folders.get(root).is_some_and(|folder| {
            let mut under = Path::new(target);
            if matches!(self.settings.variable_files.get(file), Some(Some(_)))
                && let Some(scope) = Path::new(file).parent()
            {
                if scope.starts_with(under) {
                    under = scope;
                } else if !under.starts_with(scope) {
                    return false;
                }
            }
            crate::model::any_file(&folder.children, under, &mut |path, _| {
                self.file_filter.includes(root, path)
                    && self.settings.variable_available(root, path, file)
            })
        })
    }

    pub(super) fn variable_files(&self) -> BTreeMap<String, Option<String>> {
        let mut files = self.settings.variable_files.clone();
        for folder in self.folders.values() {
            for file in &folder.environments {
                if !self.settings.hidden_variable_files.contains(&file.path) {
                    files.entry(file.path.clone()).or_insert_with(|| {
                        Path::new(&file.path)
                            .parent()
                            .map(|p| p.display().to_string())
                    });
                }
            }
        }
        files
    }

    pub(super) fn relocate_variables(&mut self, relocate: impl Fn(&str) -> Option<String>) {
        let update = |path: String| relocate(&path).unwrap_or(path);
        let settings = &mut self.settings;
        settings.variable_files = std::mem::take(&mut settings.variable_files)
            .into_iter()
            .map(|(path, scope)| (update(path), scope.map(update)))
            .collect();
        settings.hidden_variable_files = std::mem::take(&mut settings.hidden_variable_files)
            .into_iter()
            .map(update)
            .collect();
        settings.missing_variables = std::mem::take(&mut settings.missing_variables)
            .into_iter()
            .map(update)
            .collect();
        for path in &mut settings.selected_variables {
            if let Some(new) = relocate(path) {
                *path = new;
            }
        }
        self.variable_keys = std::mem::take(&mut self.variable_keys)
            .into_iter()
            .map(|(path, keys)| (update(path), keys))
            .collect();
        self.watch_variables();
    }

    pub(super) fn register_variables(&mut self, path: String, global: bool) -> Result<(), String> {
        let values = collection::read_variable_file(&self.core.config_dir, Path::new(&path))?;
        self.variable_keys
            .insert(path.clone(), values.into_iter().map(|v| v.name).collect());
        self.settings.hidden_variable_files.remove(&path);
        self.settings.missing_variables.remove(&path);
        let scope = if global {
            None
        } else {
            Some(crate::model::variable_directory(&path)?)
        };
        self.settings.variable_files.insert(path, scope);
        self.watch_variables();
        self.persist();
        Ok(())
    }

    fn check_variable_change(&self, path: &str) -> Result<(), String> {
        if self.has_runs()
            || self
                .tabs
                .iter()
                .any(|tab| tab.path == path && tab.dirty.get())
        {
            return Err("Resolve pending edits and stop active runs first".into());
        }
        Ok(())
    }

    pub(super) fn move_variables(&mut self, from: &str, to: &str) -> Result<(), String> {
        self.check_variable_change(from)?;
        if self.variable_files().contains_key(to) {
            return Err("The destination is already registered".into());
        }
        collection::move_variable_file(&self.core.config_dir, Path::new(from), Path::new(to))?;
        self.relocate_variables(|path| (path == from).then(|| to.to_owned()));
        self.settings.hidden_variable_files.insert(from.into());
        if let Some(history) = self.edits.remove(&Key::Environment(from.into())) {
            self.edits.insert(Key::Environment(to.into()), history);
        }
        for tab in &mut self.tabs {
            if tab.path == from {
                tab.path = to.into();
            }
        }
        Ok(())
    }

    pub(super) fn remove_variables(&mut self, path: &str, from_disk: bool) -> Result<(), String> {
        self.check_variable_change(path)?;
        if from_disk {
            let (folder, name) = collection::variable_file_key(Path::new(path))?;
            let config = &self.core.config_dir;
            store::check_secrets(config)?;
            fs::remove_file(path).map_err(|e| format!("{path}: {e}"))?;
            store::set_secrets(config, folder, name, None)?;
        }
        if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.path == path) {
            tab.path.clear();
            tab.document = Document::VariableFiles;
            tab.dirty = Dirty::default();
            tab.message = "Ready".into();
        }
        self.edits.remove(&Key::Environment(path.into()));
        self.variable_keys.remove(path);
        self.settings.variable_files.remove(path);
        if self.settings.missing_variables.remove(path) {
            for folder in self.folders.values_mut() {
                folder.environments.retain(|file| file.path != path);
            }
        } else {
            self.settings.hidden_variable_files.insert(path.into());
        }
        self.settings.selected_variables.retain(|p| p != path);
        self.watch_variables();
        self.persist();
        Ok(())
    }
}
