use super::{Dirty, Document, Entry, Form, Row, Target, Workspace, basename, editor};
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
    let raw = collection::read_text(&row.path)?;
    let warning = syntax.try_syntax_error(binary, &raw).unwrap_or_else(Some);
    let entry = if let Target::Entry(index) = row.target {
        let entries = hurlfile::parse(&raw);
        let hints = editor::FormHints::from_entries(&entries, index);
        let entry = entries
            .into_iter()
            .find(|e| e.index == index)
            .ok_or("Request not found")?;
        Some((entry, hints))
    } else {
        None
    };
    Ok(Loaded {
        raw,
        entry,
        warning,
    })
}

enum Restored {
    Hurl(Row, Box<Loaded>),
    Runner(Row),
    Options(Row, String),
    Environment(Row, String),
    Preferences,
    Search,
}

impl SavedTab {
    fn load(&self, syntax: &runner::Hurlfmt, binary: &str) -> Result<Restored, String> {
        match self.kind {
            TabKind::Preferences => return Ok(Restored::Preferences),
            TabKind::Search => return Ok(Restored::Search),
            _ => {}
        }
        let path = Path::new(&self.path);
        let root = Path::new(&self.root);
        collection::check_collection_path(root, path)?;
        let target = if path.is_dir() {
            Target::Folder
        } else if path != root && path.is_file() && self.entry != Some(0) {
            self.entry.map_or(Target::File, Target::Entry)
        } else {
            return Err("Invalid saved path".into());
        };
        let row = Row {
            path: self.path.clone(),
            root: self.root.clone(),
            target,
            method: None,
            text: basename(&self.path).into(),
            depth: path.components().count() - root.components().count()
                + usize::from(matches!(target, Target::Entry(_))),
        };
        match &self.kind {
            TabKind::Hurl if target != Target::Folder => {
                let data = load(&row, syntax, binary)?;
                Ok(Restored::Hurl(row, Box::new(data)))
            }
            TabKind::Runner if target == Target::Folder => Ok(Restored::Runner(row)),
            TabKind::Options => Ok(Restored::Options(row, editor::read_options(&self.path)?)),
            TabKind::Environment(name) if path == root => {
                Ok(Restored::Environment(row, name.clone()))
            }
            _ => Err("Invalid saved document".into()),
        }
    }
}

impl Workspace {
    pub(super) fn remember_session(&mut self) {
        if self.restoring || self.settings_error.is_some() {
            return;
        }
        let tabs: Vec<_> = self
            .tabs
            .iter()
            .enumerate()
            .filter_map(|(i, tab)| {
                let (kind, entry) = match &tab.document {
                    Document::File(_) => (TabKind::Hurl, None),
                    Document::Entry(form) if form.entry.index > 0 => {
                        (TabKind::Hurl, Some(form.entry.index))
                    }
                    Document::Entry(_) => return None,
                    Document::Runner => (TabKind::Runner, None),
                    Document::Options(_) => (TabKind::Options, None),
                    Document::Environment { name, .. } => {
                        (TabKind::Environment(name.clone()), None)
                    }
                    Document::Preferences { .. } => (TabKind::Preferences, None),
                    Document::Search => (TabKind::Search, None),
                };
                Some(SavedTab {
                    root: tab.root.clone(),
                    path: tab.path.clone(),
                    kind,
                    entry,
                    active: self.active == i,
                })
            })
            .collect();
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
        if self.settings.open_tabs.is_empty() && self.settings.selection.is_none() {
            for scan in scans {
                scan.detach();
            }
            return;
        }
        self.restoring = true;
        let mut tabs = self.settings.open_tabs.clone();
        let mut seen = std::collections::HashSet::new();
        tabs.retain(|t| seen.insert((t.path.clone(), t.kind.clone(), t.entry)));
        let roots = self.settings.collections.clone();
        let syntax = self.syntax.clone();
        let binary = self.settings.prefs.hurl_path.clone();
        let task = cx.background_spawn(async move {
            tabs.into_iter()
                .filter(|t| {
                    matches!(t.kind, TabKind::Preferences | TabKind::Search)
                        || roots.contains(&t.root)
                })
                .map(|saved| {
                    let result = saved.load(&syntax, &binary);
                    (saved, result)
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
                for (saved, result) in loaded {
                    if !matches!(saved.kind, TabKind::Preferences | TabKind::Search)
                        && !ui.settings.collections.contains(&saved.root)
                    {
                        continue;
                    }
                    match result.and_then(|tab| ui.restore_tab(tab, w, cx)) {
                        Ok(()) => {
                            if saved.active {
                                active = Some(ui.active);
                            }
                        }
                        Err(error) => {
                            ui.error = Some(format!(
                                "Could not restore {}: {error}",
                                basename(&saved.path)
                            ));
                        }
                    }
                }
                ui.opening = opening;
                ui.prompt = prompt;
                if let Some(index) = current.or(active) {
                    ui.active = index;
                }
                ui.tab_scroll.scroll_to_item(ui.active);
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
            Restored::Hurl(row, data) => {
                let title = row.tab_title();
                if !self.pending.contains_key(&title) && !self.activate(&title) {
                    self.push_loaded(&row, *data, w, cx);
                }
            }
            Restored::Runner(row) => self.preview_runner(&row),
            Restored::Options(row, raw) => self.options(&row, Some(raw), w, cx)?,
            Restored::Environment(row, name) => self.environment(&row, &name, w, cx)?,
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
