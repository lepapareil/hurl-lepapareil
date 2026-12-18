use super::{Dirty, Document, Field, Row, Target, Workspace, basename, editor, model};
use gpui_kit::component::input::{InputEvent, RopeExt};
use gpui_kit::{AppContext, Context, Task, Window};
use hurlui_core::collection;
use std::collections::HashSet;
use std::path::Path;

const LIMIT: usize = 500;

pub(super) struct Hit {
    pub root: String,
    pub path: String,
    pub line: usize,
    pub preview: String,
}

pub(super) struct Search {
    pub input: Field,
    pub hits: Vec<Hit>,
    pub status: String,
    task: Option<Task<()>>,
}

impl Search {
    pub fn invalidate(&mut self) {
        self.task = None;
        self.hits.clear();
        self.status.clear();
    }

    pub fn new(window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let input = editor::field(
            "",
            "Search saved .hurl files across all collections",
            window,
            cx,
        );
        cx.subscribe(&input, |ui, _, event, cx| match event {
            InputEvent::PressEnter { .. } => ui.search_sources(cx),
            InputEvent::Change => {
                ui.source_search.invalidate();
                cx.notify();
            }
            _ => (),
        })
        .detach();
        Self {
            input,
            hits: vec![],
            status: String::new(),
            task: None,
        }
    }
}

fn find(files: Vec<(String, String)>, query: &str) -> (Vec<Hit>, String) {
    let mut hits = Vec::new();
    let mut errors = Vec::new();
    let mut seen = HashSet::new();
    'files: for (root, path) in files {
        if !seen.insert(path.clone()) {
            continue;
        }
        let text = match collection::read_text(&path) {
            Ok(text) => text,
            Err(e) => {
                errors.push(e);
                continue;
            }
        };
        for (line, source) in text.lines().enumerate() {
            if source.to_lowercase().contains(query) {
                hits.push(Hit {
                    root: root.clone(),
                    path: path.clone(),
                    line,
                    preview: source.trim().chars().take(200).collect(),
                });
                if hits.len() == LIMIT {
                    break 'files;
                }
            }
        }
    }
    let mut status = if hits.len() == LIMIT {
        format!("Showing the first {LIMIT} matching lines")
    } else {
        format!(
            "{} matching lines in {} files searched",
            hits.len(),
            seen.len()
        )
    };
    if let Some(error) = errors.first() {
        status.push_str(&format!(" · {} unreadable: {error}", errors.len()));
    }
    (hits, status)
}

impl Workspace {
    pub(super) fn find_source(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.open_tool("Search", Document::Search, Dirty::default());
        self.source_search.input.update(cx, |field, cx| {
            field.focus(w, cx);
            field.select_all(w, cx);
        });
        cx.notify();
    }

    pub(super) fn search_sources(&mut self, cx: &mut Context<Self>) {
        let search = &mut self.source_search;
        let query = search.input.read(cx).value().trim().to_lowercase();
        search.hits.clear();
        search.task = None;
        cx.notify();
        if query.is_empty() {
            search.status = "Enter search text".into();
            return;
        }
        let mut files = Vec::new();
        for root in &self.settings.collections {
            let Some(folder) = self.folders.get(root) else {
                continue;
            };
            let mut paths = vec![];
            model::files(&folder.children, Path::new(root), &mut paths);
            files.extend(paths.into_iter().map(|path| (root.clone(), path)));
        }
        let unavailable = self
            .settings
            .collections
            .iter()
            .filter(|root| !self.folders.contains_key(*root))
            .count();
        search.status = "Searching...".into();
        let work = cx.background_spawn(async move { find(files, &query) });
        search.task = Some(cx.spawn(async move |this, cx| {
            let (hits, mut status) = work.await;
            if unavailable > 0 {
                status.push_str(&format!(
                    " · {unavailable} collections unavailable or loading"
                ));
            }
            let _ = this.update(cx, |ui, cx| {
                ui.source_search.hits = hits;
                ui.source_search.status = status;
                cx.notify();
            });
        }));
    }

    pub(super) fn open_hit(
        &mut self,
        index: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let hit = self.source_search.hits.get(index).ok_or("Search again")?;
        if !self.settings.collections.contains(&hit.root) {
            return Err("Collection closed. Search again.".into());
        }
        let row = Row {
            root: hit.root.clone(),
            path: hit.path.clone(),
            target: Target::File,
            text: basename(&hit.path).into(),
            method: None,
            depth: Path::new(&hit.path).components().count()
                - Path::new(&hit.root).components().count(),
        };
        self.selected = Some(row.clone());
        self.open_file(row, Some(hit.line), w, cx);
        Ok(())
    }

    pub(super) fn reveal_match(
        &mut self,
        line: Option<usize>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(line), Document::File(editor)) = (line, &self.tabs[self.active].document) else {
            return;
        };
        let query = self
            .source_search
            .input
            .read(cx)
            .value()
            .trim()
            .to_lowercase();
        let text = editor.read(cx).text();
        if line >= text.lines_len()
            || !text
                .slice_line(line)
                .to_string()
                .to_lowercase()
                .contains(&query)
        {
            self.error = Some("Search result changed in the editor. Search again.".into());
            return;
        }
        let range = text.line_start_offset(line)..text.line_end_offset(line);
        editor.update(cx, |editor, cx| {
            if editor.display_map().is_buffer_line_hidden(line) {
                editor.unfold_all(cx);
            }
            editor.focus(w, cx);
            editor.set_selected_range(range, cx);
        });
    }
}
