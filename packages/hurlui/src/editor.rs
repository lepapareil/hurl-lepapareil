mod console;
mod hurl;
pub use console::console;

use gpui_kit::component::highlighter::{GrammarConfig, LanguageRegistry};
use gpui_kit::component::input::{
    EditorState, InputEditsEvent, InputEvent, InputState, Rope, TextareaState,
};
use gpui_kit::{App, AppContext, Context, Entity, EntityId, Window};
use hurlui_core::collection::{self, Variable};
use hurlui_core::hurlfile::{self, Assert, Entry, KeyValue};
use hurlui_core::options;
use std::cell::Cell;
use std::collections::BTreeSet;
use std::rc::Rc;

use crate::model::{Options, Preferences};
use crate::workspace::Workspace;

pub fn register_xml() {
    LanguageRegistry::singleton().register(
        "xml",
        &GrammarConfig::new(
            "xml",
            tree_sitter_xml::LANGUAGE_XML.into(),
            vec![],
            tree_sitter_xml::XML_HIGHLIGHT_QUERY,
            "",
            "",
        ),
    );
}

pub use hurl::{FileIndex, Help, METHODS, QUERIES, diagnose, single_braces};

pub type Field = Entity<InputState>;
pub type Code = Entity<EditorState>;

// Several keystrokes can be dispatched before GPUI notifies observers. Use
// the event's own text for the changed control, not its later live value.
pub struct Inputs<'a> {
    pub cx: &'a App,
    pub change: Option<(EntityId, &'a Rope)>,
}

impl<'a> Inputs<'a> {
    pub fn live(cx: &'a App) -> Self {
        Self { cx, change: None }
    }
}

impl Inputs<'_> {
    fn text<'a>(&'a self, id: EntityId, current: &'a Rope) -> &'a Rope {
        match self.change {
            Some((field, value)) if field == id => value,
            _ => current,
        }
    }

    pub fn field(&self, field: &Field) -> String {
        self.text(field.entity_id(), field.read(self.cx).text())
            .to_string()
    }

    pub fn code<'a>(&'a self, code: &'a Code) -> &'a Rope {
        self.text(code.entity_id(), code.read(self.cx).text())
    }
}

pub fn field(text: &str, placeholder: &str, window: &mut Window, cx: &mut App) -> Field {
    cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(placeholder.to_owned())
            .default_value(text.to_owned())
    })
}

pub fn code(text: String, language: &str, window: &mut Window, cx: &mut App) -> Code {
    cx.new(|cx| {
        let mut state = EditorState::new(window, cx)
            .line_number(true)
            .language(language.to_owned())
            .default_value(text);
        if language == "hurl" {
            state = state.folding(false);
            state.set_highlighter_factory(Rc::new(|_| Some(Box::<hurl::Syntax>::default())), cx);
        }
        state
    })
}

#[derive(Clone, Default)]
pub struct Dirty {
    pending: Rc<Cell<bool>>,
    changed: Rc<Cell<bool>>,
}

impl Dirty {
    pub fn get(&self) -> bool {
        self.pending.get()
    }
    pub fn set(&self, dirty: bool) {
        self.pending.set(dirty);
        self.changed.set(dirty);
    }
    pub fn take_change(&self) -> bool {
        self.changed.replace(false)
    }
    pub fn same_document(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.pending, &other.pending)
    }

    fn track<T: gpui_kit::EventEmitter<InputEditsEvent> + 'static>(
        &self,
        input: &Entity<T>,
        cx: &mut Context<Workspace>,
    ) {
        let dirty = self.clone();
        cx.subscribe(input, move |ui, field, event: &InputEditsEvent, cx| {
            if let Some((_, text)) = event.edits().last() {
                ui.stage_input(
                    &dirty,
                    Inputs {
                        cx,
                        change: Some((field.entity_id(), text)),
                    },
                );
            }
            dirty.set(true);
            cx.notify();
        })
        .detach();
    }

    pub fn input(
        &self,
        value: &str,
        label: &str,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Field {
        let input = field(value, label, window, cx);
        self.track(&input, cx);
        input
    }

    pub fn editor(
        &self,
        value: String,
        language: &str,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Code {
        let state = code(value, language, window, cx);
        self.track(&state, cx);
        state
    }

    pub fn hurl_editor(
        &self,
        value: String,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Code {
        let state = self.editor(value, "hurl", window, cx);
        hurl::complete(&state, cx);
        state
    }
}

pub struct Assertion {
    pub query: Field,
    pub predicate: Field,
    pub value: Entity<TextareaState>,
    original_raw: Option<String>,
}

impl Assertion {
    pub fn empty(&self, cx: &App) -> bool {
        self.query.read(cx).text().len() == 0
            && self.predicate.read(cx).text().len() == 0
            && self.value.read(cx).text().len() == 0
    }

    pub fn new(
        assertion: &Assert,
        dirty: &Dirty,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Self {
        let predicate = dirty.input(&assertion.predicate, "Operator", window, cx);
        let value = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 5)
                .placeholder(assertion_hint(&assertion.predicate))
                .default_value(assertion.value.clone())
        });
        dirty.track(&value, cx);
        let target = value.clone();
        cx.subscribe_in(&predicate, window, move |_, field, event, w, cx| {
            if matches!(event, InputEvent::Change) {
                let hint = assertion_hint(&field.read(cx).value());
                target.update(cx, |s, cx| s.set_placeholder(hint, w, cx));
            }
        })
        .detach();
        Self {
            query: dirty.input(&assertion.query, "Query", window, cx),
            predicate,
            value,
            original_raw: assertion
                .predicate
                .is_empty()
                .then(|| assertion.query.clone()),
        }
    }

    fn read(&self, inputs: &Inputs) -> Result<Option<Assert>, String> {
        let query = inputs.field(&self.query).trim().to_owned();
        let predicate = inputs.field(&self.predicate).trim().to_owned();
        let value = inputs
            .text(self.value.entity_id(), self.value.read(inputs.cx).text())
            .to_string()
            .trim()
            .to_owned();
        if query.is_empty() {
            return if predicate.is_empty() && value.is_empty() {
                Ok(None)
            } else {
                Err("missing query".into())
            };
        }
        // The tolerant reader keeps unrecognized expressions entirely in `query`.
        if predicate.is_empty()
            && (!value.is_empty() || self.original_raw.as_deref() != Some(query.as_str()))
        {
            return Err("missing operator".into());
        }
        match takes_value(&predicate) {
            Some(false) if !value.is_empty() => return Err(format!("{predicate} takes no value")),
            Some(true) if value.is_empty() => return Err(format!("{predicate} needs a value")),
            _ => {}
        }
        Ok(Some(Assert {
            query,
            predicate,
            value,
        }))
    }
}

fn takes_value(predicate: &str) -> Option<bool> {
    let op = predicate.strip_prefix("not ").unwrap_or(predicate);
    hurlfile::PREDICATES
        .contains(&op)
        .then(|| op != "exists" && !op.starts_with("is"))
}

fn assertion_hint(predicate: &str) -> &'static str {
    let predicate = predicate.trim();
    if takes_value(predicate) == Some(false) {
        return "No value";
    }
    match predicate.strip_prefix("not ").unwrap_or(predicate) {
        "matches" => "/regex/",
        "contains" | "startsWith" | "endsWith" => "\"text\"",
        _ => "Value",
    }
}

fn option_hint(name: &str) -> String {
    use options::SectionKind;
    let Some(option) = options::find(name.trim()).filter(|o| o.section) else {
        return "Value".into();
    };
    match option.section_kind {
        Some(SectionKind::Boolean) => "true / false".into(),
        Some(SectionKind::Choice) => option.choices.join(" / "),
        Some(SectionKind::Duration) => format!(
            "Duration ({})",
            options::catalog().duration_units.join(", ")
        ),
        Some(SectionKind::Integer) => option
            .section_min
            .map_or_else(|| "Integer".into(), |n| format!("Integer >= {n}")),
        _ => option.value.clone().unwrap_or_else(|| "Value".into()),
    }
}

pub struct Pair {
    pub name: Field,
    pub value: Field,
    pub secret: bool,
}

impl Pair {
    pub fn empty(&self, cx: &App) -> bool {
        self.name.read(cx).text().len() == 0 && self.value.read(cx).text().len() == 0
    }

    pub fn for_section(
        section: usize,
        name: &str,
        value: &str,
        dirty: &Dirty,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Self {
        let pair = Self::new(name, value, section == 3, dirty, window, cx);
        if section == 10 {
            let target = pair.value.clone();
            target.update(cx, |s, cx| s.set_placeholder(option_hint(name), window, cx));
            cx.subscribe_in(&pair.name, window, move |_, field, event, w, cx| {
                if matches!(event, InputEvent::Change) {
                    let hint = option_hint(&field.read(cx).value());
                    target.update(cx, |s, cx| s.set_placeholder(hint, w, cx));
                }
            })
            .detach();
        }
        pair
    }

    pub fn new(
        name: &str,
        value: &str,
        secret: bool,
        dirty: &Dirty,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Self {
        let name = dirty.input(name, "Name", window, cx);
        let value = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(secret)
                .placeholder("Value")
                .default_value(value.to_owned())
        });
        dirty.track(&value, cx);
        Self {
            name,
            value,
            secret,
        }
    }

    pub fn variable(&self, inputs: &Inputs) -> Variable {
        Variable {
            name: inputs.field(&self.name),
            value: inputs.field(&self.value),
            secret: self.secret,
        }
    }
}

pub const SECTIONS: [&str; 12] = [
    "Params",
    "Headers",
    "Cookies",
    "Auth",
    "Body",
    "Form",
    "Multipart",
    "Captures",
    "Asserts",
    "Expected headers",
    "Options",
    "Docs",
];

#[derive(Default)]
pub struct FormHints {
    pub parameters: BTreeSet<String>,
    pub captures: BTreeSet<String>,
}

impl FormHints {
    pub fn from_entries(entries: &[Entry], index: usize) -> Self {
        let mut hints = Self::default();
        for entry in entries {
            hints
                .parameters
                .extend(entry.query.iter().map(|p| p.name.clone()));
            if index == 0 || entry.index < index {
                hints
                    .captures
                    .extend(entry.captures.iter().map(|p| p.name.clone()));
            }
        }
        hints
    }
}

pub struct Form {
    pub marked: Option<EntityId>,
    pub entry: Entry,
    pub hints: FormHints,
    pub method: Field,
    pub url: Field,
    pub version: Field,
    pub status: Field,
    pub body: Code,
    pub docs: Code,
    pub asserts: Vec<Assertion>,
    pub expected: Code,
    pub pairs: Vec<Vec<Pair>>,
    pub section: usize,
    pub scroll: gpui_kit::ScrollHandle,
    pub panel: gpui_kit::ScrollHandle,
}

impl Form {
    pub fn new(
        entry: Entry,
        hints: FormHints,
        dirty: &Dirty,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Self {
        let mut pairs: Vec<Vec<Pair>> = SECTIONS.iter().map(|_| Vec::new()).collect();
        for (i, values) in [
            (0, &entry.query),
            (1, &entry.headers),
            (2, &entry.cookies),
            (5, &entry.form),
            (6, &entry.multipart),
            (7, &entry.captures),
            (9, &entry.response_headers),
            (10, &entry.options),
        ] {
            for v in values {
                pairs[i].push(Pair::for_section(i, &v.name, &v.value, dirty, window, cx));
            }
        }
        if let Some(auth) = &entry.basic_auth {
            pairs[3].push(Pair::new(&auth.name, &auth.value, true, dirty, window, cx));
        }
        let asserts = entry
            .asserts
            .iter()
            .map(|a| Assertion::new(a, dirty, window, cx))
            .collect();
        let method = dirty.input(&entry.method, "Method", window, cx);
        Self {
            method,
            url: dirty.input(&entry.url, "Request URL", window, cx),
            version: dirty.input(&entry.version, "HTTP", window, cx),
            status: dirty.input(&entry.status, "Status", window, cx),
            body: dirty.editor(entry.body.content.clone(), &entry.body.mode, window, cx),
            docs: dirty.editor(entry.docs.clone(), "text", window, cx),
            expected: dirty.editor(entry.response_body.clone(), "hurl", window, cx),
            asserts,
            entry,
            hints,
            pairs,
            marked: None,
            section: 0,
            scroll: Default::default(),
            panel: Default::default(),
        }
    }

    pub fn ensure_empty_row(&mut self, dirty: &Dirty, w: &mut Window, cx: &mut Context<Workspace>) {
        match self.section {
            4 | 11 => {}
            8 => {
                if needs_row(&mut self.asserts, |row| row.empty(cx)) {
                    self.asserts
                        .push(Assertion::new(&Assert::default(), dirty, w, cx));
                }
            }
            section => {
                let rows = &mut self.pairs[section];
                if (section != 3 || rows.is_empty()) && needs_row(rows, |row| row.empty(cx)) {
                    rows.push(Pair::for_section(section, "", "", dirty, w, cx));
                }
            }
        }
    }

    pub fn read(&self, inputs: &Inputs) -> Result<Entry, String> {
        let mut entry = self.entry.clone();
        entry.url = inputs.field(&self.url);
        entry.method = inputs.field(&self.method);
        if entry.method.trim().is_empty() {
            return Err("Enter a request method".into());
        }
        entry.status = inputs.field(&self.status);
        entry.version = inputs.field(&self.version);
        entry.docs = inputs.code(&self.docs).to_string();
        entry.response_body = inputs.code(&self.expected).to_string();
        entry.body.content = inputs.code(&self.body).to_string();
        if entry.body.mode == "none" && !entry.body.content.is_empty() {
            entry.body.mode = "hurl".into();
        }
        entry.asserts.clear();
        for (i, row) in self.asserts.iter().enumerate() {
            if let Some(assertion) = row
                .read(inputs)
                .map_err(|e| format!("Asserts, row {}: {e}", i + 1))?
            {
                entry.asserts.push(assertion);
            }
        }
        let read = |section: usize| -> Result<Vec<KeyValue>, String> {
            let mut values = Vec::new();
            for row in &self.pairs[section] {
                let var = row.variable(inputs);
                if var.name.trim().is_empty() {
                    if !var.value.is_empty() {
                        return Err(format!("{}: missing name", SECTIONS[section]));
                    }
                } else {
                    values.push(KeyValue {
                        name: var.name,
                        value: var.value,
                    });
                }
            }
            Ok(values)
        };
        entry.query = read(0)?;
        entry.headers = read(1)?;
        entry.cookies = read(2)?;
        entry.basic_auth = read(3)?.pop();
        entry.form = read(5)?;
        entry.multipart = read(6)?;
        if (!entry.form.is_empty() && !entry.multipart.is_empty())
            || ((!entry.form.is_empty() || !entry.multipart.is_empty())
                && !entry.body.content.is_empty())
        {
            return Err("Choose one request body: Body, Form or Multipart.".into());
        }
        if matches!(entry.body.mode.as_str(), "form" | "multipart") {
            entry.body.mode = if entry.body.content.is_empty() {
                "none"
            } else {
                "hurl"
            }
            .into();
        }
        entry.captures = read(7)?;
        entry.response_headers = read(9)?;
        entry.options = read(10)?;
        Ok(entry)
    }
}

// When the last edited row is cleared, keep its inputs (and focus) as the placeholder.
pub(crate) fn needs_row<T>(rows: &mut Vec<T>, empty: impl Fn(&T) -> bool) -> bool {
    if !rows.last().is_some_and(&empty) {
        return true;
    }
    while rows.len() > 1 && empty(&rows[rows.len() - 2]) {
        rows.pop();
    }
    false
}

pub enum Document {
    Search,
    Missing(crate::model::TabKind, crate::model::Target),
    File(Code),
    Entry(Box<Form>),
    Runner,
    VariableFiles,
    Environment {
        filter: Field,
        rows: Vec<Pair>,
        original: Vec<Variable>,
    },
    Options(Code),
    Preferences {
        path: Field,
        args: Field,
        options: Code,
        verbosity: String,
    },
}

pub fn option_values(editor: &Code, inputs: &Inputs) -> Result<Options, String> {
    let (values, other) = options::parse_file(&inputs.code(editor).to_string());
    if let Some(line) = other.iter().find(|s| !s.trim_start().starts_with('#')) {
        return Err(format!("Invalid or unavailable option: {line}"));
    }
    options::arguments(&values)?;
    Ok(values)
}

pub fn automatic_hurl_path() -> String {
    hurlui_core::runner::locate("hurl", "")
        .map(|path| format!("{} (automatic)", path.display()))
        .unwrap_or_else(|| "Path to hurl (not found)".into())
}

impl Document {
    pub fn preferences(
        prefs: &Preferences,
        dirty: &Dirty,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Result<Self, String> {
        Ok(Self::Preferences {
            path: dirty.input(&prefs.hurl_path, &automatic_hurl_path(), window, cx),
            args: dirty.input(&prefs.extra_args, "Extra arguments", window, cx),
            verbosity: prefs.verbosity.clone(),
            options: dirty.editor(
                options::format_file(&prefs.options, &[])?,
                "text",
                window,
                cx,
            ),
        })
    }

    pub fn source(&self, original: &str, cx: &App) -> Result<String, String> {
        self.source_for(original, &Inputs::live(cx))
    }

    pub fn source_for(&self, original: &str, inputs: &Inputs) -> Result<String, String> {
        match self {
            Self::File(editor) => {
                let text = inputs.code(editor).to_string();
                Ok(if original.contains("\r\n") {
                    text.replace("\r\n", "\n").replace('\n', "\r\n")
                } else {
                    text
                })
            }
            Self::Entry(form) => {
                let entry = form.read(inputs)?;
                if entry.index == 0 {
                    hurlfile::insert_entry(original, None, &entry)
                } else {
                    hurlfile::edit_draft(original, &entry).map(|(source, _)| source)
                }
            }
            _ => Err("Not a Hurl document".into()),
        }
    }
}

pub fn read_options(path: &str) -> Result<String, String> {
    let file = collection::options_path(path);
    match std::fs::read_to_string(&file) {
        Ok(text) => Ok(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(format!("{}: {e}", file.display())),
    }
}
