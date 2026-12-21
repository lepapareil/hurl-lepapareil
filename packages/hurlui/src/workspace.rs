mod assist;
mod edits;
mod history;
mod runs;
mod search;
mod session;
#[cfg(test)]
mod tests;
mod variables;
mod view;

use crate::editor::{self, Dirty, Document, Field, Form, Pair};
use crate::model::{self, FileFilter, Row, Settings, Target, basename};
use crate::results::Results;
use edits::{Key, Version};
use gpui_kit::component::dialog::DialogEntrance;
use gpui_kit::component::input::InputEvent;
use gpui_kit::component::{Theme, ThemeMode, WindowExt};
use gpui_kit::{
    App, AppContext, ClipboardItem, Context, Entity, FocusHandle, PathPromptOptions, Pixels, Point,
    ScrollHandle, ScrollStrategy, Task, UniformListScrollHandle, Window, actions, rgb,
};
use hurlui_core::collection::{self, Collection};
use hurlui_core::hurlfile::{self, Entry};
use hurlui_core::{Ctx, options, runner};
use serde_json::json;
use std::cell::{Cell, OnceCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

actions!(
    hurlui,
    [
        Open,
        FindRequest,
        FindHurlFolders,
        FindSource,
        ShowCommands,
        ChangeTheme,
        StopRun,
        Save,
        CloseTab,
        SendRequest,
        ToggleSidebar,
        ToggleLayout,
        Preferences,
        CopyPath,
        CopyQuery
    ]
);

struct Tab {
    root: String,
    path: String,
    title: String,
    document: Document,
    assist: Option<Box<assist::Assist>>,
    hide_response: bool,
    show_whitespace: bool,
    formatting: Option<Task<()>>,
    file_index: OnceCell<editor::FileIndex>,
    line_width: OnceCell<Pixels>,
    original: String,
    dirty: Dirty,
    staged: Vec<Version>,
    autosave: Option<Task<()>>,
    save_error: Option<String>,
    results: Results,
    saved_run: Option<u64>,
    run_mode: RunMode,
    running: Option<Running>,
    run_clock: Option<RunClock>,
    message: String,
    warning: Option<String>,
    syntax_message: Option<String>,
    syntax_check: Option<Task<()>>,
}

// Keep the visual transition independent of completion, cancellation and result delivery.
struct RunClock {
    started: Instant,
    initial: f32,
    fade_out: Option<Instant>,
}

impl RunClock {
    const FADE: Duration = Duration::from_millis(180);

    fn progress(&self, now: Instant) -> f32 {
        let elapsed = now.saturating_duration_since(self.started);
        let fading = self
            .fade_out
            .map_or(Duration::ZERO, |end| now.saturating_duration_since(end));
        let progress = (self.initial + elapsed.div_duration_f32(Self::FADE)).min(1.);
        (progress - fading.div_duration_f32(Self::FADE)).max(0.)
    }
}

impl Tab {
    fn preview_folder(&mut self, folder: &Collection, filter: &FileFilter) {
        if matches!(self.document, Document::Runner)
            && self.running.is_none()
            && self.results.reports.is_empty()
        {
            self.results = Results::default();
            self.results.prepare_folder(folder, &self.path, filter);
        }
    }

    fn check_draft(
        &mut self,
        syntax: Arc<runner::Hurlfmt>,
        binary: String,
        cx: &mut Context<Workspace>,
    ) {
        let Document::File(editor) = &self.document else {
            return;
        };
        self.file_index.take();
        self.line_width.take();
        self.syntax_message = None;
        let editor = editor.clone();
        let delay = cx
            .background_executor()
            .timer(std::time::Duration::from_millis(400));
        // Replacing this task on the next change cancels both the debounce and stale results.
        self.syntax_check = Some(cx.spawn(async move |this, cx| {
            delay.await;
            let raw = cx.read_entity(&editor, |state, _| state.value());
            let check = cx.background_spawn(async move { syntax.try_syntax_error(&binary, &raw) });
            let warning = match check.await {
                Ok(warning) => warning,
                Err(error) => Some(error),
            };
            let _ =
                this.update(cx, |ui, cx| {
                    if let Some(tab) = ui.tabs.iter_mut().find(
                        |tab| matches!(&tab.document, Document::File(state) if *state == editor),
                    ) {
                        tab.syntax_message = editor::diagnose(&editor, warning, cx);
                        cx.notify();
                    }
                });
        }));
        cx.notify();
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Operation {
    NewRoot,
    Rename,
    Move,
    Clone,
    Delete,
    Import,
}

struct Prompt {
    row: Row,
    destination: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RunMode {
    Sequential,
    Parallel,
}

struct ActiveFile {
    id: String,
    file: String,
}

struct Running {
    active: HashMap<usize, ActiveFile>,
    queue: VecDeque<(usize, runner::RunRequest)>,
    variable_scopes: HashMap<String, &'static str>,
    limit: usize,
    started: std::time::Instant,
    stopping: bool,
}

enum OpenAction {
    View(Option<usize>),
    Expand(usize),
    Assertion(assist::TestTarget),
    Run,
}

pub struct Workspace {
    focus: FocusHandle,
    core: Arc<Ctx>,
    watch_disk: bool,
    settings: Settings,
    settings_error: Option<String>,
    folders: HashMap<String, Collection>,
    missing_roots: HashSet<String>,
    pulse_start: Option<Instant>,
    pulse_frame: Option<Task<()>>,
    variable_keys: HashMap<String, Vec<String>>,
    scans: HashMap<String, usize>,
    rows: Vec<Row>,
    tree_scroll: UniformListScrollHandle,
    tree_focus: FocusHandle,
    logo_hovered: bool,
    folder_press: Option<(String, Task<()>)>,
    folder_menu: Option<(Row, Point<Pixels>)>,
    help_delay: Option<Task<()>>,
    file_help: Option<view::FileHelp>,
    selected: Option<Row>,
    search: Field,
    filter_save: Option<Task<()>>,
    file_filter: FileFilter,
    source_search: search::Search,
    option_search: Field,
    tabs: Vec<Tab>,
    run_index: runs::Index,
    edits: HashMap<edits::Key, edits::History>,
    restoring: bool,
    tab_scroll: ScrollHandle,
    tab_overflow: Rc<Cell<bool>>,
    dragged_tab: Option<Dirty>,
    active: usize,
    sidebar: bool,
    prompt: Option<Prompt>,
    quitting: bool,
    sequence: usize,
    error: Option<String>,
    syntax: Arc<runner::Hurlfmt>,
    pending: HashMap<String, OpenAction>,
    opening: Option<String>,
    revisions: HashMap<String, usize>,
}

impl Workspace {
    pub fn new(config: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        editor::register_xml();
        let (settings, error) = match Settings::load(&config) {
            Ok(settings) => (settings, None),
            Err(error) => (Settings::default(), Some(error)),
        };
        let (tx, rx) = async_channel::unbounded();
        let core = Ctx::new(
            config,
            Box::new(move |event, payload| {
                if event == "variables-changed" {
                    let _ = tx.try_send(None);
                } else if let Some(path) = payload["path"].as_str() {
                    let _ = tx.try_send(Some(path.to_owned()));
                }
            }),
        );
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(root) = rx.recv().await {
                if this
                    .update_in(cx, |ui, window, cx| match root {
                        Some(root) => ui.scan(root, window, cx),
                        None => {
                            ui.load_variable_files();
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        let search = editor::field(&settings.filter, settings.filter_hint(), window, cx);
        cx.subscribe_in(&search, window, |ui, _, event, w, cx| match event {
            InputEvent::Change => ui.filter_changed(cx),
            InputEvent::PressEnter { .. } => {
                ui.flush_filter();
                if let Some(row) = ui
                    .rows
                    .iter()
                    .find(|row| matches!(row.target, Target::Entry(_)))
                    .or_else(|| {
                        ui.rows
                            .iter()
                            .find(|row| row.target == Target::File && !row.missing)
                    })
                    .cloned()
                {
                    w.focus(&ui.focus, cx);
                    ui.select(row, w, cx);
                }
            }
            _ => (),
        })
        .detach();
        let option_search = editor::field("", "Filter options by flag or description", window, cx);
        cx.subscribe(&option_search, |_, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let mut ui = Self {
            focus,
            core,
            // Native watcher threads cannot wake GPUI's deterministic scheduler.
            watch_disk: !cx.is_test(),
            settings,
            settings_error: error.clone(),
            folders: HashMap::new(),
            missing_roots: HashSet::new(),
            pulse_start: None,
            pulse_frame: None,
            variable_keys: HashMap::new(),
            scans: HashMap::new(),
            rows: vec![],
            tree_scroll: UniformListScrollHandle::new(),
            tree_focus: cx.focus_handle(),
            folder_press: None,
            logo_hovered: false,
            folder_menu: None,
            help_delay: None,
            file_help: None,
            selected: None,
            search,
            filter_save: None,
            file_filter: FileFilter::All,
            source_search: search::Search::new(window, cx),
            option_search,
            tabs: vec![],
            run_index: runs::Index::default(),
            edits: HashMap::new(),
            restoring: false,
            tab_scroll: ScrollHandle::new(),
            tab_overflow: Rc::default(),
            dragged_tab: None,
            active: 0,
            sidebar: true,
            prompt: None,
            quitting: false,
            sequence: 0,
            error,
            syntax: Arc::new(runner::Hurlfmt::default()),
            pending: HashMap::new(),
            opening: None,
            revisions: HashMap::new(),
        };
        ui.theme(window, cx);
        let scans = ui
            .settings
            .collections
            .clone()
            .into_iter()
            .map(|path| ui.scan_task(path, window, cx))
            .collect();
        ui.restore_session(scans, window, cx);
        cx.observe_self(|ui, _| ui.remember_session()).detach();
        cx.observe_keystrokes(Self::assist_navigation).detach();
        cx.observe_in(&cx.entity(), window, |ui, _, w, cx| {
            ui.sync_assists(w, cx);
            ui.schedule_edits(w, cx);
        })
        .detach();
        ui.load_variable_files();
        ui.refresh_rows(cx);
        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            weak.upgrade()
                .is_none_or(|ui| Self::should_close(ui, window, cx))
        });
        ui
    }

    fn should_close(ui: Entity<Self>, window: &mut Window, cx: &mut App) -> bool {
        if ui.read(cx).quitting {
            return false;
        }
        ui.update(cx, |ui, cx| {
            for index in 0..ui.tabs.len() {
                ui.flush_pending(index, window, cx);
            }
            ui.flush_filter();
        });
        if !ui
            .read(cx)
            .tabs
            .iter()
            .any(|tab| tab.dirty.get() || tab.running.is_some())
        {
            return true;
        }
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let ui = ui.clone();
            dialog
                .entrance(DialogEntrance::Fade)
                .centered()
                .title("Quit Hurl UI?")
                .description("Stop active runs and discard any edits that could not be saved.")
                .show_cancel(true)
                .ok_text("Quit")
                .on_ok(move |_, window, cx| {
                    ui.update(cx, |ui, cx| {
                        if ui.has_runs() {
                            ui.quitting = true;
                            for index in 0..ui.tabs.len() {
                                ui.cancel(index);
                            }
                            cx.notify();
                        } else {
                            window.remove_window();
                        }
                    });
                    true
                })
        });
        false
    }

    fn theme(&self, window: &mut Window, cx: &mut App) {
        match self.settings.prefs.theme.as_str() {
            "dark" => Theme::change(ThemeMode::Dark, Some(window), cx),
            _ => Theme::change(ThemeMode::Light, Some(window), cx),
        }
        Theme::update(cx, |theme| {
            let dark = theme.is_dark();
            theme.background = rgb(if dark { 0x181a21 } else { 0xffffff }).into();
            theme.sidebar = rgb(if dark { 0x11131a } else { 0xf5f6fa }).into();
            theme.border = rgb(if dark { 0x303440 } else { 0xdfe2eb }).into();
            theme.muted_foreground = rgb(if dark { 0xa7aec1 } else { 0x596178 }).into();
            theme.ring = rgb(if dark { 0xff689d } else { 0xbf1257 }).into();
            theme.success = rgb(if dark { 0x54d9ac } else { 0x006c50 }).into();
            theme.info = rgb(if dark { 0x79baff } else { 0x1857ae }).into();
            theme.button_info = theme.info.opacity(0.16);
            theme.button_info_foreground = theme.info;
            theme.danger = rgb(if dark { 0xff8895 } else { 0xb42339 }).into();
            theme.button_primary = rgb(0xc9165b).into();
            theme.button_primary_hover = rgb(0xdf1a68).into();
            theme.button_primary_active = rgb(0xa50f48).into();
            theme.button_primary_foreground = rgb(0xffffff).into();
        });
    }

    fn persist(&mut self) {
        self.filter_save = None;
        if let Some(e) = &self.settings_error {
            self.error = Some(e.clone());
        } else if let Err(e) = self.settings.save(&self.core.config_dir) {
            self.error = Some(e);
        }
    }

    fn flush_filter(&mut self) {
        if self.filter_save.is_some() {
            self.persist();
        }
    }

    fn filter_changed(&mut self, cx: &mut Context<Self>) {
        self.settings.filter = self.search.read(cx).value().to_string();
        // Apply each keystroke immediately, but write the session only once typing pauses.
        let delay = cx
            .background_executor()
            .timer(std::time::Duration::from_millis(300));
        self.filter_save = Some(cx.spawn(async move |this, cx| {
            delay.await;
            let _ = this.update(cx, |ui, cx| {
                ui.persist();
                if ui.error.is_some() {
                    cx.notify();
                }
            });
        }));
        self.tree_scroll.scroll_to_item(0, ScrollStrategy::Top);
        self.refresh_rows(cx);
        for tab in &mut self.tabs {
            if let Some(folder) = self.folders.get(&tab.root) {
                tab.preview_folder(folder, &self.file_filter);
            }
        }
    }

    fn refresh_rows(&mut self, cx: &mut Context<Self>) {
        let missing: Vec<_> = self
            .tabs
            .iter()
            .filter_map(|tab| {
                let Document::Missing(_, target) = tab.document else {
                    return None;
                };
                if tab.root == tab.path {
                    return None;
                }
                Some((tab.root.as_str(), tab.path.as_str(), target))
            })
            .collect();
        let (rows, filter) =
            model::rows(&self.settings, &self.folders, &self.missing_roots, &missing);
        self.file_filter = filter;
        // A new file or subfolder only appears once its asynchronous scan has finished.
        if let Some(selected) = &self.selected
            && matches!(selected.target, Target::File | Target::Folder)
        {
            let matches = |row: &Row| {
                row.root == selected.root
                    && row.path == selected.path
                    && row.target == selected.target
            };
            if let Some(i) = rows.iter().position(matches) {
                let previous = self.rows.get(i).filter(|r| matches(r));
                if selected.target == Target::Folder
                    && previous.is_none_or(|r| r.text != rows[i].text)
                {
                    self.selected = Some(rows[i].clone());
                    self.tree_scroll
                        .scroll_to_item_strict(i, ScrollStrategy::Top);
                } else if selected.target == Target::File && !self.rows.iter().any(matches) {
                    self.tree_scroll.scroll_to_item(i, ScrollStrategy::Nearest);
                }
            }
        }
        self.rows = rows;
        cx.notify();
    }

    pub(crate) fn variable_names(&self) -> Vec<String> {
        let Some(tab) = self.tabs.get(self.active) else {
            return vec![];
        };
        self.settings
            .active_variables(&tab.root, &tab.path)
            .filter_map(|path| self.variable_keys.get(path))
            .flatten()
            .cloned()
            .collect()
    }

    fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pick_folder(false, window, cx);
    }

    fn pick_folder(&mut self, create: bool, window: &mut Window, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: !create,
            prompt: Some(
                if create {
                    "Choose parent folder"
                } else {
                    "Open folder"
                }
                .into(),
            ),
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = picker
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r.map_err(|e| e.to_string()));
            let _ = this.update_in(cx, |ui, window, cx| {
                match result {
                    Ok(Some(paths)) if create => {
                        if let Some(parent) = paths.first() {
                            let path = parent.display().to_string();
                            let row = Row {
                                root: path.clone(),
                                text: path.clone(),
                                method: None,
                                path,
                                depth: 0,
                                missing: false,
                                has_requests: false,
                                target: Target::Folder,
                            };
                            ui.name_dialog(row, Operation::NewRoot, window, cx);
                        }
                    }
                    Ok(Some(paths)) => {
                        let paths = paths
                            .iter()
                            .map(|path| path.display().to_string())
                            .collect();
                        ui.add_folders(paths, window, cx);
                    }
                    Ok(None) => (),
                    Err(e) => ui.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn pick_body(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        let tab = self.tabs.get(self.active).ok_or("Select a request")?;
        let form = tab.form().ok_or("Select a request")?;
        let body = form.body.clone();
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose request body".into()),
        });
        cx.spawn_in(window, async move |this,cx| {
            let result = picker.await.map_err(|e| e.to_string()).and_then(|r|r.map_err(|e|e.to_string()));
            let _=this.update_in(cx,|ui,w,cx| {
                match result {
                    Ok(Some(paths)) => {
                        let Some(path)=paths.first() else {return};
                        for tab in &mut ui.tabs {
                            if tab.form().is_some_and(|form| form.body == body) {
                                let (value,outside)=collection::body_file_path(&tab.path,&path.to_string_lossy());
                                body.update(cx,|s,cx| {s.set_highlighter("text",cx); s.set_value(value,w,cx);});
                                tab.edit_form().entry.body.mode="file".into();
                                tab.form_dirty().set(true);
                                if outside { ui.error=Some("Outside the request directory: check --file-root before sending".into()); }
                                break;
                            }
                        }
                    }
                    Ok(None)=>(),
                    Err(error)=>ui.error=Some(error),
                }
                cx.notify();
            });
        }).detach();
        Ok(())
    }

    fn add_folders(&mut self, mut paths: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(focus) = paths.last().cloned() else {
            return;
        };
        // A single selection can contain both a root and its descendants.
        paths.sort_by_key(|path| Path::new(path).components().count());
        let mut roots = HashSet::new();
        for path in paths {
            let root = match self.settings.collection_root(&path) {
                Some(root)
                    if collection::check_collection_path(Path::new(root), Path::new(&path))
                        .is_ok() =>
                {
                    root.clone()
                }
                _ => {
                    self.settings.collections.push(path.clone());
                    path.clone()
                }
            };
            for ancestor in Path::new(&path)
                .ancestors()
                .take_while(|p| p.starts_with(&root))
            {
                self.settings
                    .expanded
                    .insert(ancestor.display().to_string(), true);
            }
            if path != root {
                self.settings.added_folders.insert(path);
            }
            roots.insert(root);
        }
        self.sidebar = true;
        self.persist();
        self.refresh_rows(cx);
        let root = self.settings.collection_root(&focus).unwrap().clone();
        self.focus_folder(root, focus, window, cx);
        for root in roots {
            self.scan(root, window, cx);
        }
    }

    fn focus_folder(
        &mut self,
        root: String,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(i) = self.row_index(&root, &path, Target::Folder) {
            self.reveal_row(i);
        } else {
            self.selected = Some(Row {
                depth: Path::new(&path).components().count()
                    - Path::new(&root).components().count(),
                text: basename(&path).into(),
                path,
                root,
                target: Target::Folder,
                method: None,
                missing: false,
                has_requests: false,
            });
        }
        window.focus(&self.tree_focus, cx);
        cx.notify();
    }

    fn empty_folder(&self, root: &str, path: &str) -> bool {
        self.folders.get(root).is_some_and(|folder| {
            !model::any_file(&folder.children, Path::new(path), &mut |_, _| true)
        })
    }

    fn scan(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        if !self.settings.collections.contains(&path) {
            return;
        }
        self.scan_task(path, window, cx).detach();
    }

    fn scan_task(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) -> Task<()> {
        self.sequence += 1;
        let id = self.sequence;
        self.scans.insert(path.clone(), id);
        let core = self.core.clone();
        let root = path.clone();
        let previous = self.inventory(&root);
        let mut visible: HashSet<_> = self
            .settings
            .added_folders
            .iter()
            .map(PathBuf::from)
            .filter(|p| p.starts_with(&root))
            .collect();
        let task = cx.background_spawn(async move {
            visible.extend(previous.folders());
            let result = core.scan_with_folders(&root, Some(&visible));
            let missing = result.is_err() && matches!(Path::new(&root).try_exists(), Ok(false));
            let changes = history::removed_items(previous, result.as_ref().ok());
            (result, missing, changes)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (result, missing, changes) = task.await;
            let _ = this.update_in(cx, |ui, window, cx| {
                if ui.scans.get(&path) != Some(&id) {
                    return;
                }
                ui.scans.remove(&path);
                ui.missing_roots.remove(&path);
                match result {
                    Ok(folder) => {
                        ui.update_missing(&path, changes, false);
                        if ui.watch_disk
                            && let Err(e) = ui.core.watch(&path)
                        {
                            ui.error = Some(e);
                        }
                        for file in &folder.environments {
                            ui.settings.missing_variables.remove(&file.path);
                            ui.variable_keys.insert(
                                file.path.clone(),
                                file.variables.iter().map(|v| v.name.clone()).collect(),
                            );
                        }
                        ui.folders.insert(path.clone(), folder);
                        ui.reload_changed(&path, window, cx);
                    }
                    Err(e) => {
                        ui.folders.remove(&path);
                        if missing {
                            ui.missing_roots.insert(path.clone());
                            ui.core.unwatch(&path);
                            ui.update_missing(&path, changes, true);
                        } else {
                            ui.error = Some(e);
                        }
                    }
                }
                ui.refresh_rows(cx);
                if let Some(folder) = ui.folders.get(&path) {
                    for tab in ui.tabs.iter_mut().filter(|t| t.root == path) {
                        tab.preview_folder(folder, &ui.file_filter);
                    }
                }
                if !ui.restoring
                    && ui.selected.is_none()
                    && ui.prompt.is_none()
                    && ui.tabs.get(ui.active).is_some_and(|t| t.root == path)
                    && ui.opening.is_none()
                {
                    ui.sync_selection();
                }
            });
        })
    }

    fn reload_changed(&mut self, root: &str, window: &mut Window, cx: &mut Context<Self>) {
        let paths: HashSet<_> = self
            .tabs
            .iter()
            .filter(|t| {
                t.root == root
                    && !self.path_missing(t)
                    && matches!(t.document, Document::File(_) | Document::Entry(_))
            })
            .map(|t| t.path.clone())
            .collect();
        for path in paths {
            self.sequence += 1;
            let revision = self.sequence;
            self.revisions.insert(path.clone(), revision);
            let file = path.clone();
            let task = cx.background_spawn(async move { collection::read_text(&file) });
            cx.spawn_in(window, async move |this, cx| {
                let result = task.await;
                let _ = this.update_in(cx, |ui, window, cx| {
                    if ui.revisions.get(&path) != Some(&revision) {
                        return;
                    }
                    ui.revisions.remove(&path);
                    let raw = match result {
                        Ok(text) => text,
                        Err(e) => {
                            ui.error = Some(e);
                            cx.notify();
                            return;
                        }
                    };
                    let key = Key::Hurl(path.clone());
                    if ui.edits.get(&key).is_some_and(|history| !history.matches_text(&raw)) {
                        ui.edits.remove(&key);
                    }
                    for tab in ui
                        .tabs
                        .iter_mut()
                        .filter(|t| t.path == path && t.original != raw)
                    {
                        if !matches!(tab.document, Document::Entry(_) | Document::File(_)) {
                            continue;
                        }
                        if tab.dirty.get() {
                            tab.warning = Some(
                                "Changed on disk. Autosave paused; copy your edits or reopen the file."
                                    .into(),
                            );
                            continue;
                        }
                        match &mut tab.document {
                            Document::File(state) => {
                                tab.assist = None;
                                state.update(cx, |s, cx| s.set_value(raw.clone(), window, cx));
                                tab.check_draft(
                                    ui.syntax.clone(),
                                    ui.settings.prefs.hurl_path.clone(),
                                    cx,
                                );
                            }
                            Document::Entry(form) => {
                                let entries = hurlfile::parse(&raw);
                                let same = |e: &&Entry| {
                                    e.method == form.entry.method
                                        && e.url == form.entry.url
                                        && e.name() == form.entry.name()
                                };
                                let Some(next) = entries
                                    .iter()
                                    .filter(same)
                                    .min_by_key(|e| e.index.abs_diff(form.entry.index))
                                else {
                                    tab.warning = Some(
                                        "Request changed or removed. Reopen from the sidebar."
                                            .into(),
                                    );
                                    continue;
                                };
                                let section = form.section;
                                let hints = editor::FormHints::from_entries(&entries, next.index);
                                **form = Form::new(next.clone(), hints, &tab.dirty, window, cx);
                                form.section = section;
                                tab.title = format!("{} #{}", tab.path, next.index);
                            }
                            _ => continue,
                        }
                        tab.results.linked_test = None;
                        tab.original.clone_from(&raw);
                        tab.warning = None;
                    }
                    cx.notify();
                });
            })
            .detach();
        }
    }

    fn select(&mut self, row: Row, window: &mut Window, cx: &mut Context<Self>) {
        self.opening = None;
        self.selected = Some(row.clone());
        self.prompt = None;
        if row.target == Target::Folder {
            self.flush_pending(self.active, window, cx);
            self.preview_runner(&row);
        } else {
            self.open_file(row, OpenAction::View(None), window, cx);
        }
        cx.notify();
    }

    fn toggle_node(&mut self, row: &Row, cx: &mut Context<Self>) {
        let expanded = row.expanded(&self.settings);
        self.settings.expanded.insert(row.path.clone(), !expanded);
        self.persist();
        self.refresh_rows(cx);
    }

    // Tabs are appended in the model but displayed from newest to oldest.
    fn reveal_tab(&self, index: usize) {
        if index < self.tabs.len() {
            self.tab_scroll.scroll_to_item(self.tabs.len() - 1 - index);
        }
    }

    fn activate(&mut self, title: &str) -> bool {
        self.opening = None;
        if let Some(i) = self.tabs.iter().position(|t| t.title == title) {
            self.active = i;
            self.reveal_tab(i);
            return true;
        }
        false
    }

    fn push(&mut self, row: &Row, title: String, doc: Document, original: String, dirty: Dirty) {
        self.active = self.tabs.len();
        self.tabs.push(Tab {
            root: row.root.clone(),
            path: row.path.clone(),
            title,
            document: doc,
            assist: None,
            hide_response: false,
            show_whitespace: false,
            formatting: None,
            file_index: OnceCell::new(),
            line_width: OnceCell::new(),
            original,
            dirty,
            staged: Vec::new(),
            autosave: None,
            save_error: None,
            results: Results::default(),
            saved_run: None,
            run_mode: RunMode::Sequential,
            running: None,
            run_clock: None,
            message: "Ready".into(),
            warning: None,
            syntax_message: None,
            syntax_check: None,
        });
        self.reveal_tab(self.active);
    }

    fn open_file(
        &mut self,
        row: Row,
        action: OpenAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.flush_pending(self.active, window, cx);
        let title = row.tab_title();
        if self.activate(&title) {
            self.after_open(action, window, cx);
            return;
        }
        self.opening = Some(title.clone());
        if let Some(pending) = self.pending.get_mut(&title) {
            if !matches!(pending, OpenAction::Run) {
                *pending = action;
            }
            return;
        }
        self.pending.insert(title.clone(), action);
        let target = row.clone();
        let syntax = self.syntax.clone();
        let binary = self.settings.prefs.hurl_path.clone();
        let task = cx.background_spawn(async move { session::load(&target, &syntax, &binary) });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |ui, window, cx| {
                let Some(action) = ui.pending.remove(&title) else {
                    return;
                };
                let foreground = ui.opening.as_ref() == Some(&title);
                if foreground {
                    ui.opening = None;
                }
                if !ui.settings.collections.contains(&row.root)
                    || (!foreground && !matches!(action, OpenAction::Run))
                {
                    return;
                }
                match result {
                    Ok(loaded) => {
                        let previous = ui.active;
                        ui.push_loaded(&row, loaded, window, cx);
                        ui.after_open(action, window, cx);
                        // A requested run survives navigation without stealing the new tab's focus.
                        if !foreground {
                            ui.active = previous;
                            ui.reveal_tab(previous);
                        }
                    }
                    Err(e) => ui.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn after_open(&mut self, action: OpenAction, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            OpenAction::View(line) => self.reveal_match(line, window, cx),
            OpenAction::Expand(section) => {
                if let Document::Entry(form) = &mut self.tabs[self.active].document {
                    form.section = section;
                }
                self.sync_selection();
            }
            OpenAction::Assertion(target) => {
                if let Err(error) = self.tabs[self.active].focus_assertion(target, None, window, cx)
                {
                    self.error = Some(error);
                }
                self.sync_selection();
            }
            OpenAction::Run => {
                if self.tabs[self.active].running.is_none()
                    && let Err(error) = self.run(window, cx)
                {
                    self.error = Some(error);
                }
            }
        }
    }

    fn open_raw_request(
        &mut self,
        index: usize,
        action: OpenAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.save_tab(self.active, window, cx)?;
        let tab = &self.tabs[self.active];
        if !matches!(tab.document, Document::File(_))
            || collection::read_text(&tab.path)? != tab.original
        {
            return Err("File changed on disk. Reopen it before selecting a request.".into());
        }
        let row = Row::request(&tab.root, &tab.path, index);
        self.selected = Some(row.clone());
        self.open_file(row, action, window, cx);
        Ok(())
    }

    fn preview_runner(&mut self, row: &Row) {
        self.show_runner(row);
        if let Some(folder) = self.folders.get(&row.root) {
            self.tabs[self.active].preview_folder(folder, &self.file_filter);
        }
    }

    fn show_runner(&mut self, row: &Row) {
        let title = format!("{} runner", row.path);
        if !self.activate(&title) {
            self.push(
                row,
                title,
                Document::Runner,
                String::new(),
                Dirty::default(),
            );
        }
    }

    fn run_from_tree(
        &mut self,
        row: &Row,
        mode: RunMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.prompt = None;
        self.selected = Some(row.clone());
        if row.target != Target::Folder {
            self.open_file(row.clone(), OpenAction::Run, window, cx);
        } else {
            self.flush_pending(self.active, window, cx);
            self.show_runner(row);
            if self.tabs[self.active].running.is_none() {
                self.tabs[self.active].run_mode = mode;
                self.run(window, cx)?;
            }
        }
        Ok(())
    }

    fn edit_entry(
        &mut self,
        row: &Row,
        entry: Entry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.flush_pending(self.active, window, cx);
        let title = format!("{} #new", row.path);
        if self.activate(&title) {
            self.sync_selection();
            return Err("Finish the new request first".into());
        }
        let original = collection::read_text(&row.path)?;
        self.push_new_entry(row, entry, original, window, cx);
        Ok(())
    }

    fn push_new_entry(
        &mut self,
        row: &Row,
        entry: Entry,
        original: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dirty = Dirty::default();
        dirty.set(!entry.url.trim().is_empty());
        let form = Form::new(
            Entry { index: 0, ..entry },
            editor::FormHints::from_entries(&hurlfile::parse(&original), 0),
            &dirty,
            window,
            cx,
        );
        let url = form.url.clone();
        if row.target == Target::File {
            self.selected = Some(row.clone());
        }
        self.settings.expanded.insert(row.path.clone(), true);
        self.refresh_rows(cx);
        self.push(
            row,
            format!("{} #new", row.path),
            Document::Entry(Box::new(form)),
            original,
            dirty,
        );
        window.defer(cx, move |w, cx| {
            url.update(cx, |field, cx| field.focus(w, cx));
        });
    }

    fn create_child(
        &mut self,
        parent: &Row,
        name: &str,
        method: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("Enter a name".into());
        }
        collection::check_name(name)?;
        collection::check_collection_path(Path::new(&parent.root), Path::new(&parent.path))?;
        if let Some(method) = method {
            let method = method.trim().to_ascii_uppercase();
            if method.is_empty() || !method.chars().all(|c| c.is_ascii_uppercase()) {
                return Err("Enter a valid HTTP method".into());
            }
            let path = collection::create_file(&parent.path, name, None)?;
            let row = Row::file(&parent.root, &path);
            let entry = Entry {
                method,
                ..Entry::default()
            };
            if self.settings.missing_only || !self.settings.filter.is_empty() {
                for ancestor in Path::new(&parent.path)
                    .ancestors()
                    .take_while(|path| path.starts_with(&parent.root))
                {
                    self.settings
                        .expanded
                        .insert(ancestor.to_string_lossy().into_owned(), true);
                }
            }
            self.push_new_entry(&row, entry, String::new(), window, cx);
        } else {
            let path = collection::create_folder(&parent.path, name)?;
            self.settings.added_folders.insert(path);
        }
        self.opening = None;
        self.settings.expanded.insert(parent.path.clone(), true);
        self.persist();
        self.scan(parent.root.clone(), window, cx);
        Ok(())
    }

    fn preferences(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        if self.activate("Preferences") {
            return Ok(());
        }
        let dirty = Dirty::default();
        let doc = Document::preferences(&self.settings.prefs, &dirty, window, cx)?;
        self.open_tool("Preferences", doc, dirty);
        Ok(())
    }

    fn open_tool(&mut self, title: &str, doc: Document, dirty: Dirty) {
        self.prompt = None;
        if self.activate(title) {
            return;
        }
        let row = Row {
            path: String::new(),
            root: String::new(),
            text: String::new(),
            method: None,
            target: Target::Folder,
            depth: 0,
            missing: false,
            has_requests: false,
        };
        self.push(&row, title.into(), doc, String::new(), dirty);
    }

    fn options(
        &mut self,
        row: &Row,
        restored: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let title = format!("{} options", row.path);
        if self.activate(&title) {
            return Ok(());
        }
        let raw = match restored {
            Some(raw) => raw,
            None => editor::read_options(&row.path)?,
        };
        let dirty = Dirty::default();
        let (values, _) = options::parse_file(&raw);
        let doc = Document::Options(dirty.editor(
            options::format_file(&values, &[])?,
            "text",
            window,
            cx,
        ));
        self.push(row, title, doc, raw, dirty);
        Ok(())
    }

    fn manage_variables(&mut self) {
        self.open_tool("Variable files", Document::VariableFiles, Dirty::default());
    }

    fn edit_variable_file(
        &mut self,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if !self.variable_files().contains_key(path) {
            return Err(format!("Variable file unavailable: {path}"));
        }
        self.manage_variables();
        if self.tabs[self.active].path == path {
            return Ok(());
        }
        self.save_tab(self.active, window, cx)?;
        let variables = collection::read_variable_file(&self.core.config_dir, Path::new(path))?;
        let dirty = Dirty::default();
        let rows = variables
            .iter()
            .map(|v| Pair::new(&v.name, &v.value, v.secret, &dirty, window, cx))
            .collect();
        let filter = editor::field("", "Filter variable names", window, cx);
        cx.subscribe(&filter, |_, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        let tab = &mut self.tabs[self.active];
        tab.path = path.into();
        tab.dirty = dirty;
        tab.message = "Ready".into();
        tab.document = Document::Environment {
            filter,
            rows,
            original: variables,
        };
        Ok(())
    }

    fn commit(
        &mut self,
        index: usize,
        version: &Version,
        restore: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let tab = &self.tabs[index];
        if matches!(tab.document, Document::Entry(_) | Document::File(_))
            && self
                .tabs
                .iter()
                .filter_map(|t| t.running.as_ref())
                .flat_map(|run| run.active.values())
                .any(|r| r.file == tab.path)
        {
            return Err("Wait for this file's run to finish before saving changes".into());
        }
        let tab = &mut self.tabs[index];
        let dir = &self.core.config_dir;
        let mut before = None;
        match (&mut tab.document, version) {
            (
                Document::Preferences { .. },
                Version::Preferences {
                    path,
                    args,
                    options,
                    verbosity,
                },
            ) => {
                if let Some(error) = &self.settings_error {
                    return Err(error.clone());
                }
                if Settings::load(dir)?.prefs != self.settings.prefs {
                    return Err(
                        "Preferences changed on disk. Restart to load the external edits.".into(),
                    );
                }
                let mut prefs = self.settings.prefs.clone();
                prefs.hurl_path.clone_from(path);
                prefs.extra_args.clone_from(args);
                prefs.options.clone_from(options);
                prefs.verbosity.clone_from(verbosity);
                let old = std::mem::replace(&mut self.settings.prefs, prefs);
                if let Err(error) = self.settings.save(dir) {
                    self.settings.prefs = old;
                    return Err(error);
                }
                self.syntax.forget();
            }
            (Document::Options(_), Version::Options(values)) => {
                if editor::read_options(&tab.path)? != tab.original {
                    return Err("Options changed on disk".into());
                }
                collection::save_options(&tab.path, values)?;
                if let Some(folder) = self.folders.get_mut(&tab.root) {
                    model::update_options(folder, &tab.path, values.clone());
                }
                tab.original = editor::read_options(&tab.path)?;
            }
            (Document::Environment { original, .. }, Version::Environment(values)) => {
                let path = Path::new(&tab.path);
                if collection::read_variable_file(dir, path)? != *original {
                    return Err("Variable file changed on disk".into());
                }
                collection::save_variable_file(dir, path, values)?;
                *original = collection::read_variable_file(dir, path)?;
                self.variable_keys.insert(
                    tab.path.clone(),
                    original.iter().map(|v| v.name.clone()).collect(),
                );
            }
            (Document::File(_) | Document::Entry(_), Version::Hurl(text)) => {
                let current = collection::read_text(&tab.path)?;
                if current != tab.original {
                    return Err(
                        "File changed on disk. Reopen it to load the external edits.".into(),
                    );
                }
                let source = text.to_string();
                if source != current {
                    collection::write_text(&tab.path, &source)?;
                }
                self.revisions.remove(&tab.path);
                before = Some(current);
                if restore {
                    tab.refresh_hurl(&source, window, cx);
                } else if let Document::Entry(form) = &mut tab.document {
                    let index = if form.entry.index == 0 {
                        hurlfile::parse(&source).len()
                    } else {
                        form.entry.index
                    };
                    form.entry = form.read(&editor::Inputs::live(cx))?;
                    form.entry.index = index;
                    tab.title = format!("{} #{index}", tab.path);
                }
                tab.original = source;
                tab.warning = None;
                tab.syntax_check = None;
                let syntax = self.syntax.clone();
                let binary = self.settings.prefs.hurl_path.clone();
                let raw = tab.original.clone();
                let path = tab.path.clone();
                let check = cx.background_spawn(async move {
                    (
                        syntax.try_syntax_error(&binary, &raw).unwrap_or_else(Some),
                        raw,
                    )
                });
                cx.spawn(async move |this, cx| {
                    let (warning, raw) = check.await;
                    let _ = this.update(cx, |ui, cx| {
                        for tab in &mut ui.tabs {
                            if tab.path == path && tab.original == raw && !tab.dirty.get() {
                                tab.syntax_message = match &tab.document {
                                    Document::File(state) => {
                                        editor::diagnose(state, warning.clone(), cx)
                                    }
                                    _ => warning.clone(),
                                };
                            }
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            _ => return Err("Edit does not belong to this document".into()),
        }
        if restore && before.is_none() {
            tab.restore_controls(&self.settings.prefs, window, cx)?;
        }
        tab.dirty.set(false);
        tab.save_error = None;
        if let Some(before) = before {
            let (path, source) = (tab.path.clone(), tab.original.clone());
            for (other, sibling) in self.tabs.iter_mut().enumerate() {
                if other != index
                    && sibling.path == path
                    && sibling.original == before
                    && !sibling.dirty.get()
                {
                    sibling.refresh_hurl(&source, window, cx);
                }
            }
        }
        Ok(())
    }

    fn close(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.flush_pending(index, window, cx);
        let Some(tab) = self.tabs.get(index) else {
            return;
        };
        if tab.running.is_some() {
            self.error = Some("Stop the run before closing its tab".into());
        } else if tab.dirty.get() {
            let title = tab.title.clone();
            let message = tab.save_error.clone().unwrap_or_else(|| title.clone());
            let workspace = cx.entity();
            window.open_alert_dialog(cx, move |dialog, _, _| {
                let title = title.clone();
                let workspace = workspace.clone();
                dialog
                    .entrance(DialogEntrance::Fade)
                    .centered()
                    .title("Could not save changes. Discard them?")
                    .description(message.clone())
                    .show_cancel(true)
                    .ok_text("Discard")
                    .on_ok(move |_, _, cx| {
                        workspace.update(cx, |ui, cx| {
                            if let Some(i) = ui
                                .tabs
                                .iter()
                                .position(|tab| tab.title == title && tab.running.is_none())
                            {
                                ui.remove_tab(i);
                                cx.notify();
                            }
                        });
                        true
                    })
            });
        } else {
            let missing = self.missing_target(tab).is_some();
            if missing {
                if let Some(items) = self.settings.missing_items.get_mut(&tab.root) {
                    items.remove(&tab.path);
                }
                if self.scans.contains_key(&tab.root) {
                    self.scan(tab.root.clone(), window, cx);
                }
            }
            self.remove_tab(index);
            if missing {
                self.refresh_rows(cx);
            }
        }
        cx.notify();
    }

    fn move_tab(&mut self, document: &Dirty, slot: usize) {
        let Some(from) = self
            .tabs
            .iter()
            .position(|tab| tab.dirty.same_document(document))
        else {
            return;
        };
        // The insertion slot is measured before removing the dragged tab.
        let to = slot - usize::from(from < slot);
        if from == to {
            return;
        }
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        if self.active == from {
            self.active = to;
        } else if from < self.active && self.active <= to {
            self.active -= 1;
        } else if to <= self.active && self.active < from {
            self.active += 1;
        }
        self.reveal_tab(to);
    }

    fn remove_tab(&mut self, index: usize) {
        self.tabs.remove(index);
        if self.active > index {
            self.active -= 1;
        } else if self.active == index {
            self.active = self.active.min(self.tabs.len().saturating_sub(1));
            self.sync_selection();
        }
    }

    fn sync_selection(&mut self) {
        self.opening = None;
        self.prompt = None;
        let Some(tab) = self.tabs.get(self.active) else {
            return;
        };
        self.reveal_tab(self.active);
        let target = match &tab.document {
            Document::Entry(f) if f.entry.index == 0 => Target::File,
            Document::Entry(f) => Target::Entry(f.entry.index),
            Document::File(_) => Target::File,
            Document::Missing(_, target) => *target,
            _ => Target::Folder,
        };
        if !tab.root.is_empty() {
            if let Some(i) = self.row_index(&tab.root, &tab.path, target) {
                self.reveal_row(i);
            } else {
                self.selected = self.rows.iter().find(|r| r.path == tab.root).cloned();
            }
        }
    }

    fn row_index(&self, root: &str, path: &str, target: Target) -> Option<usize> {
        let position = |target| {
            self.rows
                .iter()
                .position(|r| r.root == root && r.path == path && r.target == target)
        };
        position(target).or_else(|| position(Target::File))
    }

    fn reveal_row(&mut self, index: usize) {
        self.selected = Some(self.rows[index].clone());
        self.tree_scroll
            .scroll_to_item(index, ScrollStrategy::Nearest);
    }

    fn has_runs(&self) -> bool {
        self.tabs.iter().any(|tab| tab.running.is_some())
    }

    fn run(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        if self.quitting
            || self
                .tabs
                .get(self.active)
                .is_some_and(|t| t.running.is_some())
        {
            return Err("This tab is already running or stopping".into());
        }
        if !self.tabs.get(self.active).is_some_and(|t| {
            matches!(
                t.document,
                Document::Entry(_) | Document::File(_) | Document::Runner
            )
        }) {
            return Err("Select a request or file".into());
        }
        let active = &self.tabs[self.active];
        if self.path_missing(active) {
            return Err("The file or folder is missing".into());
        }
        let folder_run = matches!(active.document, Document::Runner);
        if folder_run && let FileFilter::Invalid(error) = &self.file_filter {
            return Err(format!("Invalid filter: {error}"));
        }
        let relevant = |tab: &Tab| match &tab.document {
            Document::File(_) | Document::Entry(_) => {
                tab.path == active.path
                    || (folder_run
                        && Path::new(&tab.path).starts_with(&active.path)
                        && self.file_filter.includes(&active.root, &tab.path))
            }
            Document::Options(_) => {
                Path::new(&active.path).starts_with(&tab.path)
                    || (folder_run && Path::new(&tab.path).starts_with(&active.path))
            }
            Document::Environment { .. } => {
                self.settings.selected_variables.contains(&tab.path)
                    && self.variable_applies(&active.root, &active.path, folder_run, &tab.path)
            }
            Document::Preferences { .. } => true,
            _ => false,
        };
        let pending: Vec<_> = self
            .tabs
            .iter()
            .enumerate()
            .filter(|(_, tab)| tab.dirty.get() && relevant(tab))
            .map(|(index, _)| index)
            .collect();
        for index in pending {
            self.save_tab(index, window, cx)
                .map_err(|error| format!("{}: {error}", basename(&self.tabs[index].title)))?;
        }
        let tab = self
            .tabs
            .get_mut(self.active)
            .ok_or("Open a request or file first")?;
        let folder = self.folders.get(&tab.root).ok_or("Folder unavailable")?;
        let mut paths = Vec::new();
        let mut results = Results::default();
        let index = match &tab.document {
            Document::Runner => {
                paths = results.prepare_folder(folder, &tab.path, &self.file_filter);
                None
            }
            Document::File(_) => {
                paths.push(tab.path.clone());
                None
            }
            Document::Entry(f) if f.entry.index == 0 => {
                return Err("Enter a request URL first".into());
            }
            Document::Entry(f) => {
                paths.push(tab.path.clone());
                Some(f.entry.index)
            }
            _ => return Err("Select a request or file".into()),
        };
        if paths.is_empty() {
            if matches!(self.file_filter, FileFilter::Matching(_)) {
                return Err("No Hurl files match the filter in this folder".into());
            }
            return Err("No Hurl files to run".into());
        }
        if !matches!(tab.document, Document::Runner)
            && collection::read_text(&tab.path)? != tab.original
        {
            return Err("Request changed on disk. Reopen it before sending.".into());
        }
        let limit = if folder_run && tab.run_mode == RunMode::Parallel {
            self.settings.folder_jobs(folder, &tab.path)?
        } else {
            1
        };
        let queue = paths
            .iter()
            .map(|path| self.settings.request(folder, path, index))
            .enumerate()
            .collect();
        tab.results = results;
        tab.hide_response = false;
        let now = cx.background_executor().now();
        let progress = tab
            .run_clock
            .as_ref()
            .map_or(0., |clock| clock.progress(now));
        tab.run_clock = Some(RunClock {
            started: now,
            initial: progress,
            fade_out: None,
        });
        tab.running = Some(Running {
            active: HashMap::new(),
            queue,
            variable_scopes: self
                .settings
                .selected_variables
                .iter()
                .map(|path| {
                    let global = matches!(self.settings.variable_files.get(path), Some(None));
                    (path.clone(), if global { "Global" } else { "Private" })
                })
                .collect(),
            limit,
            started: std::time::Instant::now(),
            stopping: false,
        });
        self.next(self.active, window, cx);
        Ok(())
    }

    fn next(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let tab = &mut self.tabs[index];
        let Some(run) = &mut tab.running else { return };
        if run.active.is_empty() && run.queue.is_empty() {
            let stopped = run.stopping;
            tab.running = None;
            if let Some(clock) = &mut tab.run_clock {
                clock.fade_out = Some(
                    cx.background_executor()
                        .now()
                        .max(clock.started + Duration::from_millis(500)),
                );
            }
            if matches!(tab.document, Document::Runner) {
                tab.message = tab.results.folder_summary();
            }
            if matches!(tab.document, Document::Entry(_))
                && !tab.dirty.get()
                && self.path_missing(&self.tabs[index])
            {
                self.remove_tab(index);
                return;
            }
            if !stopped
                && self.settings_error.is_none()
                && let Err(error) = self.tabs[index].save_run(&self.core.config_dir)
            {
                self.error = Some(format!("Could not save last run: {error}"));
            }
            return;
        }
        while run.active.len() < run.limit {
            let Some((slot, mut request)) = run.queue.pop_front() else {
                break;
            };
            self.sequence += 1;
            request.run_id = self.sequence.to_string();
            run.active.insert(
                slot,
                ActiveFile {
                    id: request.run_id.clone(),
                    file: request.file.clone(),
                },
            );
            Self::launch(&self.core, slot, request, window, cx);
        }
        if !run.stopping {
            tab.message = if run.limit > 1 {
                format!(
                    "Parallel: {} running ({} queued)",
                    run.active.len(),
                    run.queue.len()
                )
            } else {
                let file = &run.active.values().next().unwrap().file;
                format!("Running {} ({} queued)", basename(file), run.queue.len())
            };
        }
    }

    fn launch(
        core: &Ctx,
        slot: usize,
        request: runner::RunRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = request.run_id.clone();
        let file = request.file.clone();
        let execute = core.prepare_run(request);
        let task = cx.background_spawn(async move {
            execute().unwrap_or_else(|error| {
                json!({
                    "file":file, "success":false, "durationMs":0, "errors":error
                })
            })
        });
        cx.spawn_in(window, async move |this, cx| {
            let mut report = task.await;
            let _ = this.update_in(cx, |ui, window, cx| {
                // Other tabs may have closed while this worker was running.
                let Some(index) = ui.tabs.iter().position(|tab| {
                    tab.running
                        .as_ref()
                        .and_then(|r| r.active.get(&slot))
                        .is_some_and(|file| file.id == id)
                }) else {
                    return;
                };
                let tab = &mut ui.tabs[index];
                let run = tab.running.as_mut().unwrap();
                let completed = run.active.remove(&slot).unwrap();
                if ui.quitting {
                    if run.active.is_empty() {
                        tab.running = None;
                    }
                    if !ui.has_runs() {
                        window.remove_window();
                    }
                    return;
                }
                if let Some(files) = report["variableFiles"].as_array() {
                    report["variableScopes"] = files
                        .iter()
                        .map(|path| {
                            let scope = path.as_str().and_then(|p| run.variable_scopes.get(p));
                            json!(scope.copied().unwrap_or("CLI"))
                        })
                        .collect();
                }
                tab.message = crate::results::summary(&report);
                tab.results.duration_ms = run.started.elapsed().as_millis() as u64;
                tab.results.insert(slot, report, window, cx);
                if index == ui.active
                    && matches!(tab.document, Document::Entry(_))
                    && tab.results.pane == crate::results::Pane::Console
                    && !window.has_active_dialog(cx)
                    && let Some(console) = &tab.results.output
                {
                    console.update(cx, |state, cx| state.focus(window, cx));
                }
                ui.next(index, window, cx);
                for tab in &ui.tabs {
                    if tab.path == completed.file && tab.dirty.get() && tab.save_error.is_some() {
                        tab.dirty.set(true);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn cancel(&mut self, index: usize) {
        if let Some(tab) = self.tabs.get_mut(index)
            && let Some(run) = &mut tab.running
        {
            run.queue.clear();
            run.stopping = true;
            for file in run.active.values() {
                self.core.cancel(&file.id);
            }
            tab.message = "Stopping...".into();
        }
    }

    fn forget_missing(
        &mut self,
        row: &Row,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if row.depth == 0 {
            return self.apply_operation(row.clone(), Operation::Delete, "", None, w, cx);
        }
        let affected =
            |tab: &Tab| tab.root == row.root && Path::new(&tab.path).starts_with(&row.path);
        if self
            .tabs
            .iter()
            .any(|t| affected(t) && (t.dirty.get() || t.running.is_some()))
        {
            return Err("Resolve pending edits and stop active runs first".into());
        }
        for i in (0..self.tabs.len()).rev() {
            if affected(&self.tabs[i]) {
                self.remove_tab(i);
            }
        }
        let mut hidden = HashSet::new();
        for tab in &self.tabs {
            if tab.root == row.root && tab.results.saved {
                for file in &tab.results.files {
                    let path = Path::new(&tab.path).join(file);
                    for item in path.ancestors().take_while(|p| p.starts_with(&row.path)) {
                        hidden.insert(item.to_string_lossy().into_owned());
                    }
                }
            }
        }
        if let Some(items) = self.settings.missing_items.get_mut(&row.root) {
            items
                .retain(|path, _| hidden.contains(path) || !Path::new(path).starts_with(&row.path));
        }
        if !hidden.is_empty() {
            self.settings
                .hidden_runner_items
                .entry(row.root.clone())
                .or_default()
                .extend(hidden);
        }
        self.settings.expanded.remove(&row.path);
        self.settings
            .added_folders
            .retain(|path| !Path::new(path).starts_with(&row.path));
        self.persist();
        // An older inventory must not bring back a reference that was just forgotten.
        if self.scans.contains_key(&row.root) {
            self.scan(row.root.clone(), w, cx);
        }
        self.refresh_rows(cx);
        Ok(())
    }

    fn prepare_move(&mut self, source: &Row, target: &Row) -> Result<(), String> {
        if target.root != source.root {
            return Err("Move within the same open folder only".into());
        }
        let path = Path::new(&source.path);
        let folder = Path::new(&target.path);
        if folder.starts_with(path) || path.parent() == Some(folder) {
            return Err("Choose another folder outside this item".into());
        }
        self.prompt = Some(Prompt {
            row: source.clone(),
            destination: target.path.clone(),
        });
        Ok(())
    }

    fn apply(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        let prompt = self.prompt.as_ref().ok_or("No pending move")?;
        let destination = prompt.destination.clone();
        self.apply_operation(
            prompt.row.clone(),
            Operation::Move,
            "",
            Some(&destination),
            window,
            cx,
        )
    }

    fn apply_operation(
        &mut self,
        row: Row,
        op: Operation,
        value: &str,
        snapshot: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let dir = &self.core.config_dir;
        let affected = |t: &Tab| Path::new(&t.path).starts_with(&row.path);
        let destructive = op == Operation::Delete;
        if (destructive || matches!(op, Operation::Move | Operation::Rename))
            && (self.has_runs() || self.tabs.iter().any(|t| affected(t) && t.dirty.get()))
        {
            return Err("Resolve pending edits and stop active runs first".into());
        }
        let mut scan_root = row.root.clone();
        let new_file = match op {
            Operation::NewRoot => {
                let path = collection::create_collection(&row.path, value)?;
                self.prompt = None;
                self.add_folders(vec![path], window, cx);
                return Ok(());
            }
            Operation::Clone => Some(collection::clone_file(&row.path, value)?),
            Operation::Move | Operation::Rename => {
                if self.restoring || !self.pending.is_empty() {
                    return Err("Wait for files to finish opening".into());
                }
                if !self.settings.collections.contains(&row.root) {
                    return Err("Folder is no longer open".into());
                }
                if self
                    .settings
                    .collections
                    .iter()
                    .any(|root| root != &row.root && Path::new(root).starts_with(&row.path))
                {
                    return Err("Close nested folders before moving or renaming this folder".into());
                }
                if Path::new(&row.path).is_dir() != (row.target == Target::Folder) {
                    return Err("The item changed on disk. Refresh the folder.".into());
                }
                let moved = if op == Operation::Move {
                    let destination = snapshot.ok_or("Missing move destination")?;
                    let path =
                        collection::move_with_secrets(dir, &row.root, &row.path, destination)?;
                    self.settings.expanded.insert(destination.to_owned(), true);
                    path
                } else {
                    collection::check_collection_path(Path::new(&row.root), Path::new(&row.path))?;
                    if row.target == Target::Folder {
                        let destination = Path::new(&row.path).with_file_name(value);
                        if self
                            .settings
                            .collections
                            .iter()
                            .any(|root| Path::new(root).starts_with(&destination))
                        {
                            return Err("The destination is already open".into());
                        }
                        collection::rename_folder(dir, &row.path, value)?
                    } else {
                        collection::rename_path(&row.path, value)?
                    }
                };
                if row.depth == 0 {
                    self.core.unwatch(&row.root);
                    self.scans.remove(&row.root);
                    self.missing_roots.remove(&row.root);
                    self.folders.remove(&row.root);
                    for root in &mut self.settings.collections {
                        if root == &row.root {
                            root.clone_from(&moved);
                        }
                    }
                    scan_root.clone_from(&moved);
                }
                let relocate = |path: &str| {
                    let suffix = Path::new(path).strip_prefix(&row.path).ok()?;
                    Some(if suffix.as_os_str().is_empty() {
                        moved.clone()
                    } else {
                        Path::new(&moved)
                            .join(suffix)
                            .to_string_lossy()
                            .into_owned()
                    })
                };
                self.relocate_variables(relocate);
                self.settings.added_folders = std::mem::take(&mut self.settings.added_folders)
                    .into_iter()
                    .map(|path| relocate(&path).unwrap_or(path))
                    .collect();
                if let Some(items) = self.settings.missing_items.remove(&row.root) {
                    let items = items
                        .into_iter()
                        .map(|(path, target)| (relocate(&path).unwrap_or(path), target))
                        .collect();
                    self.settings.missing_items.insert(scan_root.clone(), items);
                }
                if let Some(hidden) = self.settings.hidden_runner_items.remove(&row.root) {
                    let paths = hidden
                        .into_iter()
                        .map(|path| relocate(&path).unwrap_or(path))
                        .collect();
                    self.settings
                        .hidden_runner_items
                        .insert(scan_root.clone(), paths);
                }
                self.edits = std::mem::take(&mut self.edits)
                    .into_iter()
                    .map(|(mut key, history)| {
                        if let Some(path) = key.path()
                            && let Some(new) = relocate(path)
                        {
                            key.relocate(new);
                        }
                        (key, history)
                    })
                    .collect();
                for tab in &mut self.tabs {
                    if tab.root == row.root {
                        tab.root.clone_from(&scan_root);
                    }
                    if let Some(path) = relocate(&tab.path) {
                        tab.title = tab.title.replacen(&tab.path, &path, 1);
                        tab.path = path;
                    }
                }
                self.revisions
                    .retain(|path, _| !Path::new(path).starts_with(&row.path));
                let expanded = &mut self.settings.expanded;
                *expanded = std::mem::take(expanded)
                    .into_iter()
                    .map(|(path, open)| (relocate(&path).unwrap_or(path), open))
                    .collect();
                if let Some(selected) = &mut self.selected
                    && let Some(path) = relocate(&selected.path)
                {
                    if selected.root == row.root {
                        selected.root.clone_from(&scan_root);
                    }
                    if !matches!(selected.target, Target::Entry(_)) {
                        selected.text = basename(&path).into();
                    }
                    selected.depth = Path::new(&path).components().count()
                        - Path::new(&selected.root).components().count()
                        + usize::from(matches!(selected.target, Target::Entry(_)));
                    selected.path = path;
                }
                self.source_search.invalidate();
                None
            }
            Operation::Delete => {
                if self.restoring || !self.pending.is_empty() {
                    return Err("Wait for files to finish opening".into());
                }
                if let Target::Entry(index) = row.target {
                    let text = collection::read_text(&row.path)?;
                    if Some(text.as_str()) != snapshot {
                        return Err("File changed on disk".into());
                    }
                    let next = hurlfile::delete_entry(&text, index)?;
                    collection::write_text(&row.path, &next)?;
                    self.edits
                        .entry(Key::Hurl(row.path.clone()))
                        .or_default()
                        .record(vec![
                            Version::Hurl(text.as_str().into()),
                            Version::Hurl(next.as_str().into()),
                        ]);
                } else if row.depth == 0 {
                    self.core.unwatch(&row.root);
                    self.scans.remove(&row.root);
                    self.missing_roots.remove(&row.root);
                    self.settings.collections.retain(|p| p != &row.root);
                    self.settings.missing_items.remove(&row.root);
                    self.settings.hidden_runner_items.remove(&row.root);
                    self.folders.remove(&row.root);
                } else {
                    if Path::new(&row.path).is_dir() != (row.target == Target::Folder) {
                        return Err("The item changed on disk. Refresh the folder.".into());
                    }
                    collection::delete_path(&row.path)?;
                    if let Some(items) = self.settings.missing_items.get_mut(&row.root) {
                        items.retain(|path, _| !Path::new(path).starts_with(&row.path));
                    }
                    self.edits.retain(|key, _| {
                        !key.path()
                            .is_some_and(|path| Path::new(path).starts_with(&row.path))
                    });
                }
                None
            }
            Operation::Import => {
                let fmt = self.syntax.locate(&self.settings.prefs.hurl_path);
                let text = runner::curl_to_hurl(fmt.as_deref(), value)?;
                let entry = hurlfile::parse(&text)
                    .into_iter()
                    .next()
                    .ok_or("No request in command")?;
                self.edit_entry(&row, entry, window, cx)?;
                None
            }
        };
        if row.depth > 0
            && !matches!(row.target, Target::Entry(_))
            && matches!(op, Operation::Move | Operation::Rename | Operation::Delete)
        {
            for folder in self.folders.values_mut() {
                model::remove_item(&mut folder.children, Path::new(&row.path));
            }
        }
        if destructive {
            if row.target == Target::Folder {
                self.settings
                    .added_folders
                    .retain(|path| !Path::new(path).starts_with(&row.path));
            }
            let removed_before = self
                .tabs
                .iter()
                .take(self.active)
                .filter(|t| affected(t))
                .count();
            self.tabs.retain(|t| !affected(t));
            self.active = (self.active - removed_before).min(self.tabs.len().saturating_sub(1));
            self.selected = None;
            self.sync_selection();
        }
        self.persist();
        self.scan(scan_root, window, cx);
        self.refresh_rows(cx);
        self.prompt = None;
        if let Some(path) = new_file {
            self.select(Row::file(&row.root, &path), window, cx);
        }
        Ok(())
    }

    fn copy_path(&mut self, query: bool, cx: &mut Context<Self>) -> Result<(), String> {
        let results = &self.tabs.get(self.active).ok_or("No response")?.results;
        let editor = results.output.as_ref().ok_or("No body")?.read(cx);
        let offset = editor
            .context_menu_offset()
            .unwrap_or_else(|| editor.cursor());
        let mut path = crate::results::path_at(&editor.value(), results.language, offset)
            .ok_or("No path at this position")?;
        if query {
            path = if results.language == "xml" {
                format!("xpath {:?}", format!("string({path})"))
            } else {
                format!("jsonpath {path:?}")
            };
        }
        self.tabs[self.active].message = format!("Copied {path}");
        cx.write_to_clipboard(ClipboardItem::new_string(path));
        Ok(())
    }
}
