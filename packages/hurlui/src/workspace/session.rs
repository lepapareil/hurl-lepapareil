use super::{Dirty, Document, Entry, Form, Row, Target, Workspace, basename, editor, runs};
use crate::model::{SavedSelection, SavedTab, TabKind};
use gpui_kit::component::input::InputEvent;
use gpui_kit::{AppContext, Context, Task, Window};
use hurlui_core::{collection, hurlfile, runner};
use std::path::Path;

pub(super) struct Loaded {
    raw: String,
    entry: Option<(Entry, editor::FormHints)>,
    warning: Option<String>,
}

pub(super) fn load(row: &Row, syntax: &runner::Hurlfmt, binary: &str) -> Result<Loaded, String> {
    load_existing(row, syntax, binary)?.ok_or_else(|| "Request not found".into())
}

fn load_existing(
    row: &Row,
    syntax: &runner::Hurlfmt,
    binary: &str,
) -> Result<Option<Loaded>, String> {
    let raw = collection::read_text(&row.path)?;
    let warning = syntax.try_syntax_error(binary, &raw).unwrap_or_else(Some);
    let entry = if let Target::Entry(index) = row.target {
        let entries = hurlfile::parse(&raw);
        let hints = editor::FormHints::from_entries(&entries, index);
        let Some(entry) = entries.into_iter().find(|e| e.index == index) else {
            return Ok(None);
        };
        Some((entry, hints))
    } else {
        None
    };
    Ok(Some(Loaded {
        raw,
        entry,
        warning,
    }))
}

enum Restored {
    Missing(Row, TabKind),
    Hurl(Row, Box<Loaded>),
    Runner(Row),
    Options(Row, String),
    VariableFile(String),
    VariableFiles,
    Preferences,
    Search,
}

impl SavedTab {
    fn load(&self, syntax: &runner::Hurlfmt, binary: &str) -> Result<Option<Restored>, String> {
        match self.kind {
            TabKind::Preferences => return Ok(Some(Restored::Preferences)),
            TabKind::Search => return Ok(Some(Restored::Search)),
            TabKind::VariableFiles => return Ok(Some(Restored::VariableFiles)),
            TabKind::VariableFile => return Ok(Some(Restored::VariableFile(self.path.clone()))),
            _ => {}
        }
        let path = Path::new(&self.path);
        let root = Path::new(&self.root);
        let missing = path.is_absolute()
            && path.strip_prefix(root).is_ok_and(|relative| {
                relative
                    .components()
                    .all(|c| matches!(c, std::path::Component::Normal(_)))
            })
            && matches!(path.try_exists(), Ok(false));
        if !missing {
            collection::check_collection_path(root, path)?;
        }
        let target = if missing {
            match self.kind {
                TabKind::Hurl if self.entry.is_some() => return Ok(None),
                TabKind::Hurl if path != root => Target::File,
                TabKind::Runner => Target::Folder,
                TabKind::Options if path.extension().is_some_and(|ext| ext == "hurl") => {
                    Target::File
                }
                TabKind::Options => Target::Folder,
                _ => return Err("Invalid saved document".into()),
            }
        } else if path.is_dir() {
            Target::Folder
        } else if path != root && path.is_file() && self.entry != Some(0) {
            self.entry.map_or(Target::File, Target::Entry)
        } else {
            return Err("Invalid saved path".into());
        };
        let row = Row {
            path: self.path.clone(),
            missing,
            has_requests: false,
            root: self.root.clone(),
            target,
            method: None,
            text: basename(&self.path).into(),
            depth: path.components().count() - root.components().count()
                + usize::from(matches!(target, Target::Entry(_))),
        };
        if missing {
            return Ok(Some(Restored::Missing(row, self.kind.clone())));
        }
        match &self.kind {
            TabKind::Hurl if target != Target::Folder => Ok(load_existing(&row, syntax, binary)?
                .map(|data| Restored::Hurl(row, Box::new(data)))),
            TabKind::Runner if target == Target::Folder => Ok(Some(Restored::Runner(row))),
            TabKind::Options => Ok(Some(Restored::Options(
                row,
                editor::read_options(&self.path)?,
            ))),
            _ => Err("Invalid saved document".into()),
        }
    }
}

impl Workspace {
    pub(super) fn remember_session(&mut self) {
        if self.restoring || self.settings_error.is_some() {
            return;
        }
        let mut index = runs::Index::default();
        let tabs: Vec<_> = self
            .tabs
            .iter()
            .enumerate()
            .rev()
            .filter_map(|(i, tab)| {
                let (kind, entry) = match &tab.document {
                    Document::Missing(kind, _) => (kind.clone(), None),
                    Document::File(_) => (TabKind::Hurl, None),
                    Document::Entry(form) if form.entry.index > 0 => {
                        (TabKind::Hurl, Some(form.entry.index))
                    }
                    Document::Entry(_) => return None,
                    Document::Runner => (TabKind::Runner, None),
                    Document::Options(_) => (TabKind::Options, None),
                    Document::Environment { .. } => (TabKind::VariableFile, None),
                    Document::VariableFiles => (TabKind::VariableFiles, None),
                    Document::Preferences { .. } => (TabKind::Preferences, None),
                    Document::Search => (TabKind::Search, None),
                };
                let saved = SavedTab {
                    root: tab.root.clone(),
                    path: tab.path.clone(),
                    kind,
                    entry,
                    active: self.active == i,
                };
                if let Some(id) = tab.saved_run {
                    index.insert(&saved, id);
                }
                Some(saved)
            })
            .collect();
        if let Err(error) = self.run_index.update(&self.core.config_dir, index) {
            self.error = Some(format!("Could not update saved runs: {error}"));
        }
        let selection = self.selected.as_ref().map(|row| SavedSelection {
            root: row.root.clone(),
            path: row.path.clone(),
            target: row.target,
        });
        if tabs != self.settings.open_tabs || selection != self.settings.selection {
            self.settings.open_tabs = tabs;
            self.settings.selection = selection;
            self.persist();
        }
    }

    pub(super) fn restore_session(
        &mut self,
        scans: Vec<Task<()>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let config = self.core.config_dir.clone();
        match runs::Index::load(&config) {
            Ok(index) => self.run_index = index,
            Err(error) => self.error = Some(format!("Could not read saved runs: {error}")),
        }
        if self.settings.open_tabs.is_empty() && self.settings.selection.is_none() {
            for scan in scans {
                scan.detach();
            }
            return;
        }
        self.restoring = true;
        let mut tabs = self.settings.open_tabs.clone();
        // Older sessions could contain several independent variable editors.
        if let Some(path) = tabs
            .iter()
            .filter(|t| t.kind == TabKind::VariableFile)
            .max_by_key(|t| t.active)
            .map(|t| t.path.clone())
        {
            tabs.retain(|t| t.kind != TabKind::VariableFile || t.path == path);
        }
        let mut seen = std::collections::HashSet::new();
        tabs.retain(|t| seen.insert((t.path.clone(), t.kind.clone(), t.entry)));
        let roots = self.settings.collections.clone();
        let syntax = self.syntax.clone();
        let binary = self.settings.prefs.hurl_path.clone();
        let index = self.run_index.clone();
        let task = cx.background_spawn(async move {
            tabs.into_iter()
                .filter(|t| {
                    matches!(
                        t.kind,
                        TabKind::Preferences
                            | TabKind::Search
                            | TabKind::VariableFiles
                            | TabKind::VariableFile
                    ) || roots.contains(&t.root)
                })
                .filter_map(|saved| {
                    let result = match saved.load(&syntax, &binary) {
                        Ok(None) => return None,
                        Ok(Some(tab @ Restored::Missing(..))) if saved.kind != TabKind::Runner => {
                            Ok((tab, Ok(None)))
                        }
                        Ok(Some(tab)) => {
                            let run = index.read_run(&config, &saved).map(|run| {
                                run.map(|(id, run)| {
                                    let missing = run.missing_items(&saved);
                                    (id, run, missing)
                                })
                            });
                            Ok((tab, run))
                        }
                        Err(error) => Err(error),
                    };
                    Some((saved, result))
                })
                .collect::<Vec<_>>()
        });
        cx.spawn_in(window, async move |this, cx| {
            // Environments, filtered runners and row positions depend on the scanned trees.
            for scan in scans {
                scan.await;
            }
            let loaded = task.await;
            let _ = this.update_in(cx, |ui, w, cx| {
                ui.restoring = false;
                // Do not steal focus from a tab opened while files were loading.
                let current = (!ui.tabs.is_empty()).then_some(ui.active);
                let opening = ui.opening.take();
                let prompt = ui.prompt.take();
                let mut active = None;
                let mut history_changed = false;
                // Saved sessions list tabs in their visual, left-to-right order.
                for (saved, result) in loaded.into_iter().rev() {
                    if saved.kind == TabKind::VariableFile
                        && ui
                            .tabs
                            .iter()
                            .any(|t| matches!(t.document, Document::Environment { .. }))
                    {
                        continue;
                    }
                    if !matches!(
                        saved.kind,
                        TabKind::Preferences
                            | TabKind::Search
                            | TabKind::VariableFiles
                            | TabKind::VariableFile
                    ) && !ui.settings.collections.contains(&saved.root)
                    {
                        continue;
                    }
                    let previous = ui.tabs.len();
                    let run = match result.and_then(|(tab, run)| {
                        ui.restore_tab(tab, w, cx)?;
                        Ok(run)
                    }) {
                        Ok(run) => run,
                        Err(error) => {
                            ui.error = Some(format!(
                                "Could not restore {}: {error}",
                                basename(&saved.path)
                            ));
                            continue;
                        }
                    };
                    if saved.active {
                        active = Some(ui.active);
                    }
                    // Never overwrite a tab the user already opened or ran during startup.
                    if ui.tabs.len() == previous {
                        continue;
                    }
                    if matches!(ui.tabs[ui.active].document, Document::Missing(..)) {
                        ui.tabs[ui.active].saved_run = ui.run_index.id_for(&saved);
                    }
                    match run {
                        Ok(Some((id, run, missing))) => {
                            let tab = &mut ui.tabs[ui.active];
                            if !missing.is_empty() {
                                let items = ui
                                    .settings
                                    .missing_items
                                    .entry(tab.root.clone())
                                    .or_default();
                                for (path, target) in missing {
                                    history_changed |= items.insert(path, target) != Some(target);
                                }
                            }
                            if matches!(tab.document, Document::Missing(TabKind::Runner, _)) {
                                tab.document = Document::Runner;
                            }
                            let folder = ui.folders.get(&tab.root);
                            tab.restore_run(id, run, folder, w, cx);
                        }
                        Ok(None) => {}
                        Err(error) => {
                            ui.error = Some(format!(
                                "Could not restore run for {}: {error}",
                                basename(&saved.path)
                            ));
                        }
                    }
                }
                ui.opening = opening;
                ui.prompt = prompt;
                if history_changed {
                    ui.persist();
                }
                ui.refresh_rows(cx);
                if let Some(index) = current.or(active) {
                    ui.active = index;
                }
                ui.reveal_tab(ui.active);
                if ui.opening.is_none() && ui.selected.is_none() && ui.prompt.is_none() {
                    if let Some(i) = ui
                        .settings
                        .selection
                        .as_ref()
                        .and_then(|s| ui.row_index(&s.root, &s.path, s.target))
                    {
                        ui.reveal_row(i);
                    } else if current.is_none() {
                        ui.sync_selection();
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn restore_tab(
        &mut self,
        tab: Restored,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        match tab {
            Restored::Missing(row, kind) => {
                let title = match kind {
                    TabKind::Runner => format!("{} runner", row.path),
                    TabKind::Options => format!("{} options", row.path),
                    _ => row.path.clone(),
                };
                if !self.activate(&title) {
                    self.push(
                        &row,
                        title,
                        Document::Missing(kind, row.target),
                        String::new(),
                        Dirty::default(),
                    );
                    self.tabs[self.active].message = "Missing".into();
                }
            }
            Restored::Hurl(row, data) => {
                let title = row.tab_title();
                if !self.pending.contains_key(&title) && !self.activate(&title) {
                    self.push_loaded(&row, *data, w, cx);
                }
            }
            Restored::Runner(row) => self.preview_runner(&row),
            Restored::Options(row, raw) => self.options(&row, Some(raw), w, cx)?,
            Restored::VariableFile(path) if self.settings.missing_variables.contains(&path) => {
                self.manage_variables();
            }
            Restored::VariableFile(path) => self.edit_variable_file(&path, w, cx)?,
            Restored::VariableFiles => self.manage_variables(),
            Restored::Preferences => self.preferences(w, cx)?,
            Restored::Search => self.open_tool("Search", Document::Search, Dirty::default()),
        }
        Ok(())
    }

    pub(super) fn push_loaded(
        &mut self,
        row: &Row,
        loaded: Loaded,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Loaded {
            raw,
            entry,
            warning,
        } = loaded;
        let dirty = Dirty::default();
        let doc = if let Some((entry, hints)) = entry {
            Document::Entry(Box::new(Form::new(entry, hints, &dirty, window, cx)))
        } else {
            let editor = dirty.hurl_editor(raw.clone(), window, cx);
            cx.subscribe_in(&editor, window, |ui, editor, event, w, cx| {
                if !matches!(event, InputEvent::Change) {
                    return;
                }
                let tab = ui
                    .tabs
                    .iter_mut()
                    .find(|tab| matches!(&tab.document, Document::File(state) if state == editor));
                if let Some(tab) = tab {
                    if let Some(assist) = &tab.assist
                        && assist.source != editor.read(cx).value()
                    {
                        let state = editor.read(cx);
                        tab.assist = super::assist::Assist::from_line(
                            state.value(),
                            state.cursor_position().line as usize,
                            super::assist::FieldTarget::Section(assist.linked),
                            w,
                            cx,
                        );
                    }
                    let binary = ui.settings.prefs.hurl_path.clone();
                    tab.check_draft(ui.syntax.clone(), binary, cx);
                }
            })
            .detach();
            Document::File(editor)
        };
        self.push(row, row.tab_title(), doc, raw, dirty);
        let tab = &mut self.tabs[self.active];
        tab.syntax_message = match &tab.document {
            Document::File(state) => editor::diagnose(state, warning, cx),
            _ => warning,
        };
    }
}
