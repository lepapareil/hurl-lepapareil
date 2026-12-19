use super::{Dirty, Document, Entry, Form, Row, Target, Workspace, basename, editor};
use crate::model::SavedTab;
use gpui_kit::component::input::InputEvent;
use gpui_kit::{AppContext, Context, Window};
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

impl SavedTab {
    fn row(&self) -> Result<Row, String> {
        let path = Path::new(&self.path);
        let root = Path::new(&self.root);
        collection::check_collection_path(root, path)?;
        if path == root || !path.is_file() || self.entry == Some(0) {
            return Err("Invalid saved document".into());
        }
        Ok(Row {
            path: self.path.clone(),
            root: self.root.clone(),
            target: self.entry.map_or(Target::File, Target::Entry),
            method: None,
            text: basename(&self.path).into(),
            depth: path.components().count() - root.components().count(),
        })
    }
}

impl Workspace {
    pub(super) fn remember_tabs(&mut self) {
        if self.restoring || self.settings_error.is_some() {
            return;
        }
        let tabs: Vec<_> = self
            .tabs
            .iter()
            .enumerate()
            .filter_map(|(i, tab)| {
                let entry = match &tab.document {
                    Document::File(_) => None,
                    Document::Entry(form) if form.entry.index > 0 => Some(form.entry.index),
                    _ => return None,
                };
                Some(SavedTab {
                    root: tab.root.clone(),
                    path: tab.path.clone(),
                    entry,
                    active: self.active == i,
                })
            })
            .collect();
        if tabs != self.settings.open_tabs {
            self.settings.open_tabs = tabs;
            self.persist();
        }
    }

    pub(super) fn restore_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.open_tabs.is_empty() {
            return;
        }
        self.restoring = true;
        let mut tabs = self.settings.open_tabs.clone();
        let mut seen = std::collections::HashSet::new();
        tabs.retain(|t| seen.insert((t.path.clone(), t.entry)));
        let roots = self.settings.collections.clone();
        let syntax = self.syntax.clone();
        let binary = self.settings.prefs.hurl_path.clone();
        let task = cx.background_spawn(async move {
            tabs.into_iter()
                .filter(|t| roots.contains(&t.root))
                .map(|saved| {
                    let result = saved
                        .row()
                        .and_then(|row| load(&row, &syntax, &binary).map(|loaded| (row, loaded)));
                    (saved, result)
                })
                .collect::<Vec<_>>()
        });
        cx.spawn_in(window, async move |this, cx| {
            let loaded = task.await;
            let _ = this.update_in(cx, |ui, w, cx| {
                ui.restoring = false;
                // Do not steal focus from a tab opened while files were loading.
                let current = (!ui.tabs.is_empty()).then_some(ui.active);
                let mut active = None;
                for (saved, result) in loaded {
                    if !ui.settings.collections.contains(&saved.root) {
                        continue;
                    }
                    match result {
                        Ok((row, data)) => {
                            let title = row.tab_title();
                            if ui.pending.contains_key(&title)
                                || ui.tabs.iter().any(|t| t.title == title)
                            {
                                continue;
                            }
                            ui.push_loaded(&row, data, w, cx);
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
                if let Some(index) = current.or(active) {
                    ui.active = index;
                }
                if ui.opening.is_none()
                    && current.is_none()
                    && ui.selected.is_none()
                    && ui.prompt.is_none()
                    && ui
                        .tabs
                        .get(ui.active)
                        .is_some_and(|tab| ui.folders.contains_key(&tab.root))
                {
                    ui.sync_selection();
                } else {
                    ui.tab_scroll.scroll_to_item(ui.active);
                }
                cx.notify();
            });
        })
        .detach();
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
                    if tab
                        .assist
                        .as_ref()
                        .is_some_and(|a| a.source != editor.read(cx).value())
                    {
                        let state = editor.read(cx);
                        tab.assist = super::assist::Assist::from_line(
                            state.value(),
                            state.cursor_position().line as usize,
                            None,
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
