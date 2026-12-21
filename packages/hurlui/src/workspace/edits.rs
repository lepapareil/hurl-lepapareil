use super::{Document, Form, Pair, Tab, Workspace, editor, model};
use gpui_kit::component::input::{Rope, RopeExt};
use gpui_kit::{AppContext, Context, Focusable, Window};
use hurlui_core::{collection::Variable, hurlfile, options};
use std::{collections::HashSet, ops::Range, time::Duration};

#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) enum Key {
    Hurl(String),
    Options(String),
    Environment(String),
    Preferences,
}

impl Key {
    pub fn path(&self) -> Option<&str> {
        match self {
            Self::Hurl(path) | Self::Options(path) | Self::Environment(path) => Some(path),
            Self::Preferences => None,
        }
    }

    pub fn relocate(&mut self, new: String) {
        match self {
            Self::Hurl(path) | Self::Options(path) | Self::Environment(path) => *path = new,
            Self::Preferences => (),
        }
    }
}

#[derive(Clone, PartialEq)]
pub(super) enum Version {
    Hurl(Rope),
    Options(model::Options),
    Environment(Vec<Variable>),
    Preferences {
        path: String,
        args: String,
        options: model::Options,
        verbosity: String,
    },
}

#[derive(Default)]
pub(super) struct History {
    versions: Vec<Version>,
    cursor: usize,
}

pub(super) fn text_change<'a>(old: &str, new: &'a str) -> (Range<usize>, &'a str) {
    let start: usize = old
        .chars()
        .zip(new.chars())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum();
    let suffix: usize = old[start..]
        .chars()
        .rev()
        .zip(new[start..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum();
    (start..old.len() - suffix, &new[start..new.len() - suffix])
}

impl History {
    pub fn matches_text(&self, source: &str) -> bool {
        matches!(self.versions.get(self.cursor), Some(Version::Hurl(text)) if text == source)
    }

    pub fn record(&mut self, versions: Vec<Version>) {
        if versions.len() < 2 {
            return;
        }
        let mut steps = versions.into_iter();
        let before = steps.next().expect("edit baseline");
        if self.versions.get(self.cursor) != Some(&before) {
            self.versions = vec![before];
            self.cursor = 0;
        }
        self.versions.truncate(self.cursor + 1);
        self.versions.extend(steps);
        self.cursor = self.versions.len() - 1;
    }

    fn target(&self, redo: bool) -> Option<usize> {
        if redo {
            (self.cursor + 1 < self.versions.len()).then_some(self.cursor + 1)
        } else {
            self.cursor.checked_sub(1)
        }
    }
}

impl Version {
    fn text(source: &str, previous: Option<&Self>) -> Self {
        // Share untouched text across revisions, including edits from a form.
        let Some(Self::Hurl(old)) = previous else {
            return Self::Hurl(Rope::from(source));
        };
        let mut text = old.clone();
        if old != source {
            let (range, replacement) = text_change(&old.to_string(), source);
            text.replace(range, replacement);
        }
        Self::Hurl(text)
    }
}

impl Tab {
    pub fn edit_key(&self) -> Option<Key> {
        match &self.document {
            Document::File(_) | Document::Entry(_) => Some(Key::Hurl(self.path.clone())),
            Document::Options(_) => Some(Key::Options(self.path.clone())),
            Document::Environment { .. } => Some(Key::Environment(self.path.clone())),
            Document::Preferences { .. } => Some(Key::Preferences),
            Document::Missing(..)
            | Document::Runner
            | Document::Search
            | Document::VariableFiles => None,
        }
    }

    fn version(&self, prefs: &model::Preferences, previous: Option<&Version>) -> Version {
        match &self.document {
            Document::File(_) | Document::Entry(_) => Version::text(&self.original, previous),
            Document::Environment { original, .. } => Version::Environment(original.clone()),
            Document::Options(_) => Version::Options(options::parse_file(&self.original).0),
            Document::Preferences { .. } => Version::Preferences {
                path: prefs.hurl_path.clone(),
                args: prefs.extra_args.clone(),
                options: prefs.options.clone(),
                verbosity: prefs.verbosity.clone(),
            },
            Document::Missing(..)
            | Document::Runner
            | Document::Search
            | Document::VariableFiles => {
                unreachable!("not an editable document")
            }
        }
    }

    fn input_version(
        &self,
        previous: &Version,
        inputs: &editor::Inputs,
        assisted: bool,
    ) -> Result<Version, String> {
        if assisted && let Some(assist) = &self.assist {
            let entry = assist.form.read(inputs)?;
            let (text, _) = hurlfile::edit_draft(&assist.source, &entry)?;
            return Ok(Version::text(&text, Some(previous)));
        }
        if let Some(error) = self.assist.as_ref().and_then(|a| a.error.as_ref()) {
            return Err(error.clone());
        }
        Ok(match &self.document {
            Document::File(code) if !self.original.contains("\r\n") => {
                Version::Hurl(inputs.code(code).clone())
            }
            Document::File(_) | Document::Entry(_) => Version::text(
                &self.document.source_for(&self.original, inputs)?,
                Some(previous),
            ),
            Document::Options(code) => Version::Options(editor::option_values(code, inputs)?),
            Document::Preferences {
                path,
                args,
                options,
                verbosity,
            } => Version::Preferences {
                path: inputs.field(path).trim().into(),
                args: inputs.field(args),
                options: editor::option_values(options, inputs)?,
                verbosity: verbosity.clone(),
            },
            Document::Environment { rows, .. } => {
                let values: Vec<_> = rows
                    .iter()
                    .map(|row| row.variable(inputs))
                    .filter(|v| !v.name.is_empty() || !v.value.is_empty())
                    .collect();
                let mut names = HashSet::new();
                for variable in &values {
                    let key = variable.name.trim();
                    if key.is_empty() && !variable.value.is_empty() {
                        return Err("Missing variable name".into());
                    }
                    if !key.is_empty() && !names.insert(key) {
                        return Err(format!("Duplicate variable: {key}"));
                    }
                }
                Version::Environment(values)
            }
            Document::Missing(..)
            | Document::Runner
            | Document::Search
            | Document::VariableFiles => {
                unreachable!("not an editable document")
            }
        })
    }

    pub fn restore_controls(
        &mut self,
        prefs: &model::Preferences,
        w: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Result<(), String> {
        match &mut self.document {
            Document::Preferences {
                path,
                args,
                options,
                verbosity,
            } => {
                let text = options::format_file(&prefs.options, &[])?;
                path.update(cx, |s, cx| s.set_value(prefs.hurl_path.clone(), w, cx));
                args.update(cx, |s, cx| s.set_value(prefs.extra_args.clone(), w, cx));
                options.update(cx, |s, cx| s.set_value(text, w, cx));
                verbosity.clone_from(&prefs.verbosity);
            }
            Document::Environment { rows, original, .. } => {
                *rows = original
                    .iter()
                    .map(|v| Pair::new(&v.name, &v.value, v.secret, &self.dirty, w, cx))
                    .collect();
            }
            Document::Options(code) => {
                let text = options::format_file(&options::parse_file(&self.original).0, &[])?;
                code.update(cx, |s, cx| s.set_value(text, w, cx));
            }
            Document::File(_) | Document::Entry(_) => {
                self.refresh_hurl(&self.original.clone(), w, cx);
            }
            _ => return Ok(()),
        }
        self.dirty.set(false);
        self.save_error = None;
        self.autosave = None;
        Ok(())
    }

    pub fn refresh_hurl(&mut self, source: &str, w: &mut Window, cx: &mut Context<Workspace>) {
        self.results.linked_test = None;
        match &mut self.document {
            Document::File(code) => {
                self.file_index.take();
                self.line_width.take();
                code.update(cx, |state, cx| {
                    let position = state.cursor();
                    let (range, inserted) = text_change(&state.value(), source);
                    let position = if position < range.start {
                        position
                    } else {
                        range.start + inserted.len() + position.saturating_sub(range.end)
                    };
                    let offset = state.scroll_offset();
                    state.set_value(source.to_owned(), w, cx);
                    let pos = state
                        .text()
                        .floor_char_boundary(position.min(state.text().len()));
                    state.set_selected_range(pos..pos, cx);
                    state.set_scroll_offset(offset, cx);
                });
                self.assist = self.assist.as_ref().and_then(|assist| {
                    super::assist::Assist::from_line(
                        code.read(cx).value(),
                        assist.line,
                        super::assist::FieldTarget::Section(assist.linked),
                        w,
                        cx,
                    )
                });
            }
            Document::Entry(form) => {
                let entries = hurlfile::parse(source);
                let old_count = hurlfile::parse(&self.original).len();
                let index = form.entry.index;
                let next = if index == 0 {
                    (entries.len() > old_count)
                        .then(|| entries.last())
                        .flatten()
                } else if old_count != entries.len() {
                    entries
                        .iter()
                        .filter(|e| e.method == form.entry.method && e.url == form.entry.url)
                        .min_by_key(|e| e.index.abs_diff(index))
                } else {
                    entries.get(index - 1)
                };
                let entry = next.cloned().unwrap_or_else(|| hurlfile::Entry {
                    method: form.entry.method.clone(),
                    ..Default::default()
                });
                let section = form.section;
                self.title = if entry.index == 0 {
                    format!("{} #new", self.path)
                } else {
                    format!("{} #{}", self.path, entry.index)
                };
                let hints = editor::FormHints::from_entries(&entries, entry.index);
                **form = Form::new(entry, hints, &self.dirty, w, cx);
                form.section = section;
            }
            _ => return,
        }
        self.original = source.to_owned();
        self.warning = None;
    }
}

impl Workspace {
    pub(super) fn format_file(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let i = self.active;
        self.save_tab(i, w, cx)?;
        let tab = &mut self.tabs[i];
        let Document::File(editor) = &tab.document else {
            return Err("Select a Hurl file to format".into());
        };
        let editor = editor.clone();
        let path = tab.path.clone();
        let source = tab.original.clone();
        let syntax = self.syntax.clone();
        let binary = self.settings.prefs.hurl_path.clone();
        let task = cx.background_spawn(async move {
            let formatted = syntax.format(&binary, &source);
            (source, formatted)
        });
        tab.formatting = Some(cx.spawn_in(w, async move |this, cx| {
            let (source, formatted) = task.await;
            let _ = this.update_in(cx, |ui, w, cx| {
                let Some(i) = ui.tabs.iter().position(
                    |tab| matches!(&tab.document, Document::File(code) if *code == editor),
                ) else {
                    return;
                };
                ui.tabs[i].formatting = None;
                let result = formatted.and_then(|formatted| {
                    let tab = &ui.tabs[i];
                    if tab.path != path || tab.original != source || tab.dirty.get() {
                        return Err("File changed while formatting. Try again.".into());
                    }
                    if source != formatted {
                        let before = Version::text(&source, None);
                        let after = Version::text(&formatted, Some(&before));
                        ui.commit(i, &after, true, w, cx)?;
                        ui.edits
                            .entry(Key::Hurl(path))
                            .or_default()
                            .record(vec![before, after]);
                    }
                    Ok(())
                });
                if let Err(error) = result {
                    ui.error = Some(error);
                }
                cx.notify();
            });
        }));
        Ok(())
    }

    pub(crate) fn stage_input(&mut self, dirty: &editor::Dirty, inputs: editor::Inputs) {
        if let Some(i) = self
            .tabs
            .iter()
            .position(|tab| tab.dirty.same_document(dirty) || tab.form_dirty().same_document(dirty))
        {
            let assisted = !self.tabs[i].dirty.same_document(dirty);
            // Only valid versions can become undo targets. The timer reports validation errors.
            let _ = self.stage_edit(i, &inputs, assisted);
        }
    }

    // Keep individual input changes separate from the timer that batches disk writes.
    // The first version is the disk baseline; only publish the steps on a successful write.
    fn stage_edit(
        &mut self,
        i: usize,
        inputs: &editor::Inputs,
        assisted: bool,
    ) -> Result<(), String> {
        let tab = &mut self.tabs[i];
        if tab.staged.is_empty() {
            let previous = tab
                .edit_key()
                .and_then(|key| self.edits.get(&key))
                .and_then(|history| history.versions.get(history.cursor));
            tab.staged.push(tab.version(&self.settings.prefs, previous));
        }
        let last = tab.staged.last().expect("edit baseline");
        let input = tab.input_version(last, inputs, assisted)?;
        if *last != input {
            tab.staged.push(input);
        }
        Ok(())
    }

    pub(super) fn schedule_edits(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        for i in 0..self.tabs.len() {
            let tab = &mut self.tabs[i];
            let changed = tab.dirty.take_change();
            if changed {
                tab.results.linked_test = None;
            }
            if i != self.active && (changed || tab.autosave.is_some()) {
                self.flush_pending(i, w, cx);
            } else if changed {
                // Incomplete fields are validated again and reported when the timer fires.
                let _ = self.stage_edit(i, &editor::Inputs::live(cx), false);
                let tab = &mut self.tabs[i];
                tab.save_error = None;
                let id = tab.dirty.clone();
                let delay = cx.background_executor().timer(Duration::from_millis(300));
                tab.autosave = Some(cx.spawn_in(w, async move |this, cx| {
                    delay.await;
                    let _ = this.update_in(cx, |ui, w, cx| {
                        if let Some(i) = ui.tabs.iter().position(|t| t.dirty.same_document(&id)) {
                            ui.flush_pending(i, w, cx);
                        }
                    });
                }));
            }
        }
    }

    pub(super) fn flush_pending(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.get(i).is_some_and(|tab| tab.dirty.get()) {
            let _ = self.save_tab(i, w, cx);
            cx.notify();
        }
    }

    pub(super) fn save_tab(
        &mut self,
        i: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let Some(tab) = self.tabs.get_mut(i) else {
            return Ok(());
        };
        tab.autosave = None;
        if !tab.dirty.get() {
            return Ok(());
        }
        let Some(key) = tab.edit_key() else {
            return Ok(());
        };
        let result = self
            .stage_edit(i, &editor::Inputs::live(cx), false)
            .and_then(|()| {
                let input = self.tabs[i].staged.last().expect("current edit").clone();
                self.commit(i, &input, false, w, cx)
            });
        let tab = &mut self.tabs[i];
        tab.save_error = result.as_ref().err().cloned();
        result?;
        let mut staged = std::mem::take(&mut tab.staged);
        if let Some(last) = staged.last_mut() {
            *last = tab.version(&self.settings.prefs, Some(last));
        }
        self.edits.entry(key).or_default().record(staged);
        Ok(())
    }

    pub(super) fn can_step(&self, tab: &Tab, redo: bool) -> bool {
        if tab.dirty.get() {
            return !redo;
        }
        tab.edit_key()
            .and_then(|key| self.edits.get(&key))
            .is_some_and(|history| history.target(redo).is_some())
    }

    pub(super) fn step(
        &mut self,
        redo: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let i = self.active;
        let Some(key) = self.tabs.get(i).and_then(Tab::edit_key) else {
            return Ok(());
        };
        if self.tabs[i].dirty.get() {
            if redo {
                return Ok(());
            }
            // Skip the cancelled keystroke on disk. An invalid edit wasn't staged,
            // so undoing it restores the last valid input rather than skipping it.
            let valid = self.stage_edit(i, &editor::Inputs::live(cx), false).is_ok();
            let staged = &self.tabs[i].staged;
            let undo = valid && staged.len() > 1;
            let target = staged.len() - 1 - usize::from(undo);
            if target == 0 {
                self.tabs[i].restore_controls(&self.settings.prefs, w, cx)?;
            } else {
                let version = staged[target].clone();
                self.commit(i, &version, true, w, cx)?;
            }
            let tab = &mut self.tabs[i];
            tab.autosave = None;
            let history = self.edits.entry(key).or_default();
            history.record(std::mem::take(&mut tab.staged));
            if undo {
                history.cursor -= 1;
            }
            tab.message = "Edit cancelled".into();
            self.focus_after_step(w, cx);
            return Ok(());
        }
        let Some(history) = self.edits.get(&key) else {
            return Ok(());
        };
        let Some(target) = history.target(redo) else {
            return Ok(());
        };
        if self.tabs[i].version(&self.settings.prefs, None) != history.versions[history.cursor] {
            self.edits.remove(&key);
            return Err("The document changed outside this session. Undo history cleared.".into());
        }
        let version = history.versions[target].clone();
        self.commit(i, &version, true, w, cx)?;
        let history = self.edits.get_mut(&key).expect("active edit history");
        // A pending edit redone for the first time may have been normalized by storage.
        history.versions[target] = self.tabs[i].version(&self.settings.prefs, Some(&version));
        history.cursor = target;
        self.focus_after_step(w, cx);
        Ok(())
    }

    fn focus_after_step(&self, w: &mut Window, cx: &mut Context<Self>) {
        // Rebuilding a form drops its focused field. Keep consecutive shortcuts routed here.
        let tab = &self.tabs[self.active];
        match &tab.document {
            Document::File(code) if !code.read(cx).focus_handle(cx).is_focused(w) => {
                w.focus(&self.focus, cx);
            }
            Document::Entry(_) | Document::Environment { .. } => w.focus(&self.focus, cx),
            _ => (),
        }
    }
}
