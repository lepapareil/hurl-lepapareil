use base64::Engine;
use chrono::DateTime;
use gpui_kit::component::input::TextDecoration;
use gpui_kit::component::text::TextViewState;
use gpui_kit::component::tree::{TreeItem, TreeState};
use gpui_kit::{App, AppContext, Entity, HighlightStyle, Hsla, Image, ImageFormat, Window, rgb};
use html5ever::{parse_document, serialize, tendril::TendrilSink};
use markup5ever_rcdom::{NodeData, RcDom, SerializableHandle};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use tree_sitter::{Node, Parser};

use crate::editor::{Code, code};
use crate::model::basename;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Pane {
    Raw,
    #[default]
    PrettyBody,
    RawBody,
    Headers,
    Tests,
    Timeline,
    Console,
}

pub const PANES: [(Pane, &str); 7] = [
    (Pane::Raw, "Raw"),
    (Pane::PrettyBody, "Pretty body"),
    (Pane::RawBody, "Raw body"),
    (Pane::Headers, "Headers"),
    (Pane::Tests, "Tests"),
    (Pane::Timeline, "Timeline"),
    (Pane::Console, "Console"),
];
const MAX_FOLDER_PAYLOAD: usize = 256 * 1024 * 1024;

pub fn failure_red() -> Hsla {
    rgb(0x8e2943).into()
}

pub fn success_green() -> Hsla {
    rgb(0x145942).into()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssertionTarget {
    Source(usize),
    Field(hurlui_core::hurlfile::Part, usize),
}

pub struct FolderRow {
    pub file: usize,
    pub request: Option<FolderRequest>,
}

pub struct FolderRequest {
    pub index: usize,
    pub method: String,
    pub label: String,
    pub exchange: Option<(usize, usize)>,
}

#[derive(Default)]
pub struct Results {
    pub files: Vec<String>,
    // A partial run can be displayed while the tab still owns an older saved run.
    pub saved: bool,
    // Unlike skipped files, explicitly cleared files are ready even after Stop.
    pub cleared: HashSet<String>,
    pub folder_rows: Vec<FolderRow>,
    pub folder_scroll: gpui_kit::UniformListScrollHandle,
    pub selected_entry: Option<usize>,
    pub passed: usize,
    pub failed: usize,
    pub no_entry: usize,
    passed_tests: usize,
    failed_tests: usize,
    cancelled: bool,
    pub duration_ms: u64,
    retained_bytes: usize,
    // Keep file order even when a later file completes first.
    pub reports: BTreeMap<usize, Value>,
    pub selected: Option<usize>,
    pub call: usize,
    pub show_request: bool,
    pub show_variables: bool,
    pub pane: Pane,
    pub output: Option<Code>,
    pub preview: Option<Preview>,
    pub formatted: bool,
    pub notice: Option<String>,
    pub language: &'static str,
    pub timeline: Timeline,
    pub timing_details: bool,
    pub test_lines: Rc<[usize]>,
    pub linked_test: Option<(usize, AssertionTarget)>,
    pub panel: gpui_kit::ScrollHandle,
}

pub enum Preview {
    Image(Arc<Image>),
    Html(Entity<TextViewState>),
    Json(Entity<TreeState>),
}

pub const PHASES: [(&str, &str); 6] = [
    ("DNS", "Resolve the host name to an IP address."),
    ("TCP", "Establish a TCP connection to the server or proxy."),
    (
        "TLS",
        "Negotiate encryption and authenticate the server for HTTPS.",
    ),
    ("Setup", "Finish protocol setup before sending the request."),
    (
        "Wait (TTFB)",
        "Send the request and wait for the first byte of the response.",
    ),
    (
        "Transfer",
        "Receive the rest of the response after the first byte.",
    ),
];

#[derive(Default)]
pub struct Timeline {
    pub elapsed: u64,
    pub rows: Vec<Exchange>,
}

pub struct Exchange {
    pub label: String,
    pub offset: Option<u64>,
    pub total: Option<u64>,
    pub phases: [Option<Phase>; 6],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Phase {
    pub start: u64,
    pub duration: u64,
}

impl Timeline {
    fn from_calls<'a>(calls: impl Iterator<Item = &'a Value>) -> Self {
        let calls: Vec<_> = calls
            .map(|call| {
                let begin = call["timings"]["begin_call"]
                    .as_str()
                    .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                    .map(|t| t.timestamp_micros());
                (begin, call)
            })
            .collect();
        let origin = calls.iter().filter_map(|(start, _)| *start).min();
        let mut timeline = Self::default();
        for (start, call) in calls {
            let timing = &call["timings"];
            let total = timing["total"].as_u64();
            let offset = start
                .zip(origin)
                .zip(total)
                .map(|((start, origin), _)| start.abs_diff(origin));
            let mut previous = Some(0);
            // Curl reports cumulative microseconds. Reused connections can have zero TLS time.
            let phases = [
                "name_lookup",
                "connect",
                "app_connect",
                "pre_transfer",
                "start_transfer",
                "total",
            ]
            .map(|key| {
                let start = previous;
                previous = timing[key]
                    .as_u64()
                    .zip(total)
                    .map(|(end, total)| end.clamp(start.unwrap_or(0), total));
                let start = start?;
                Some(Phase {
                    start,
                    duration: previous? - start,
                })
            });
            if let Some((offset, duration)) = offset.zip(total) {
                timeline.elapsed = timeline.elapsed.max(offset.saturating_add(duration));
            }
            timeline.rows.push(Exchange {
                label: format!(
                    "{}  {}  {}",
                    call["response"]["status"],
                    text(&call["request"]["method"]),
                    text(&call["request"]["url"])
                ),
                offset,
                total,
                phases,
            });
        }
        timeline
    }
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

fn headers(message: &Value) -> String {
    let mut output = String::new();
    for header in list(&message["headers"]) {
        writeln!(
            output,
            "{}: {}",
            text(&header["name"]),
            text(&header["value"])
        )
        .unwrap();
    }
    output
}

fn sent_request(entry: &Value, request: &Value) -> String {
    let mut output = format!(
        "{} {}\n{}",
        text(&request["method"]),
        text(&request["url"]),
        headers(request)
    );
    for (key, label) in [("query_string", "Query string"), ("cookies", "Cookies")] {
        let values = list(&request[key]);
        if !values.is_empty() {
            writeln!(output, "\n{label}").unwrap();
            for value in values {
                writeln!(output, "{}={}", text(&value["name"]), text(&value["value"])).unwrap();
            }
        }
    }
    // Hurl reports the payload via the entry's cURL command, not per redirect.
    if let Some(cmd) = entry["curl_cmd"].as_str().filter(|s| !s.is_empty()) {
        write!(output, "\ncURL (entry #{})\n{cmd}", entry["index"]).unwrap();
    }
    output
}

fn request_variables(report: &Value, entry: &Value) -> String {
    if !report["variableFiles"].is_array() {
        return "Variable information unavailable for this run.".into();
    }
    let mut output = String::new();
    match entry["variables"].as_array() {
        None => output.push_str("Variable information unavailable for this request."),
        Some(vars) if vars.is_empty() => output.push_str("No variables used."),
        Some(vars) => {
            for var in vars {
                let value = var["value"].as_str().unwrap_or("(unavailable)");
                writeln!(output, "{} = {value}", text(&var["name"])).unwrap();
            }
        }
    }
    output
}

fn raw_response(response: &Value) -> String {
    let mut output = format!(
        "{} {}\n{}\n",
        response["http_version"].as_str().unwrap_or("HTTP"),
        response["status"],
        headers(response)
    );
    let body = &response["body"];
    if let Some(raw) = body["text"].as_str() {
        output.push_str(raw);
    } else if body["redacted"] == true || body["size"].as_u64().is_some_and(|size| size > 0) {
        output.push_str(&body_description(body));
    }
    output
}

pub fn outcome(report: &Value) -> &'static str {
    if report["cancelled"] == true {
        "Cancelled"
    } else if report["success"] == true {
        "Passed"
    } else {
        "Failed"
    }
}

pub fn no_entry(report: &Value) -> bool {
    report["success"] == true
        && report["cancelled"] != true
        && report["entries"].as_array().is_some_and(Vec::is_empty)
}

pub fn summary(report: &Value) -> String {
    let status = outcome(report);
    format!(
        "{}  {status}  {} ms",
        basename(text(&report["file"])),
        report["durationMs"]
    )
}

impl Results {
    pub fn test_status(&self) -> Option<(bool, String)> {
        if self.cancelled || self.reports.len() + self.cleared.len() != self.files.len().max(1) {
            return None;
        }
        let (count, status) = if self.failed_tests > 0 {
            (self.failed_tests, "failed")
        } else if self.passed_tests > 0 {
            (self.passed_tests, "passed")
        } else {
            return None;
        };
        let unit = if count == 1 { "test" } else { "tests" };
        Some((self.failed_tests == 0, format!("{count} {unit} {status}")))
    }

    pub fn prepare_folder(
        &mut self,
        folder: &hurlui_core::collection::Collection,
        root: &str,
        filter: &crate::model::FileFilter,
    ) -> Vec<String> {
        let mut paths = Vec::new();
        let root = Path::new(root);
        crate::model::files(&folder.children, root, &mut |path, entries| {
            if !filter.includes(&folder.path, path) {
                return;
            }
            let file = paths.len();
            paths.push(path.to_owned());
            let path = Path::new(path);
            self.files.push(
                path.strip_prefix(root)
                    .unwrap_or(path)
                    .display()
                    .to_string(),
            );
            self.add_rows(file, entries);
        });
        paths
    }

    pub fn restore(
        &mut self,
        files: Vec<String>,
        reports: Vec<Option<Value>>,
        folder: Option<&hurlui_core::collection::Collection>,
        root: &str,
    ) {
        self.files = files;
        if !self.files.is_empty() {
            // Preserve the run's order and filter, even if the current scan differs.
            let root = Path::new(root);
            let mut slots: HashMap<_, _> = self
                .files
                .iter()
                .enumerate()
                .map(|(i, file)| (root.join(file), i))
                .collect();
            if let Some(folder) = folder {
                crate::model::files(&folder.children, root, &mut |path, entries| {
                    if let Some(file) = slots.remove(Path::new(path)) {
                        self.add_rows(file, entries);
                    }
                });
            }
            for file in slots.into_values() {
                self.add_rows(file, &[]);
            }
            self.folder_rows.sort_by_key(|row| row.file);
        }
        for (slot, report) in reports.into_iter().enumerate() {
            if let Some(report) = report {
                self.add_report(slot, report);
            } else {
                self.cleared.insert(self.files[slot].clone());
            }
        }
    }

    fn add_rows(&mut self, file: usize, entries: &[hurlui_core::collection::EntrySummary]) {
        self.folder_rows.push(FolderRow {
            file,
            request: None,
        });
        self.folder_rows
            .extend(entries.iter().map(|entry| FolderRow {
                file,
                request: Some(FolderRequest {
                    index: entry.index,
                    method: entry.method.clone(),
                    label: if entry.name.is_empty() {
                        entry.url.clone()
                    } else {
                        entry.name.clone()
                    },
                    exchange: None,
                }),
            }));
    }

    fn update_folder_rows(&mut self, file: usize, report: &Value) {
        let start = self.folder_rows.partition_point(|row| row.file < file);
        let end = self.folder_rows.partition_point(|row| row.file <= file);
        // Keep unexecuted requests in source order, even if Hurl skipped earlier entries.
        let mut requests = BTreeMap::new();
        for row in &mut self.folder_rows[start..end] {
            if let Some(request) = row.request.take() {
                requests.insert((request.index, 0), request);
            }
        }
        for (entry_id, entry) in list(&report["entries"]).iter().enumerate() {
            let index = entry["index"].as_u64().map_or(entry_id + 1, |i| i as usize);
            let calls = list(&entry["calls"]);
            if calls.is_empty()
                && let Some(request) = requests.get_mut(&(index, 0))
            {
                request.exchange = Some((entry_id, 0));
            }
            for (call_id, call) in calls.iter().enumerate() {
                let request = &call["request"];
                requests.insert(
                    (index, call_id),
                    FolderRequest {
                        index,
                        method: text(&request["method"]).to_owned(),
                        label: text(&request["url"]).to_owned(),
                        exchange: Some((entry_id, call_id)),
                    },
                );
            }
        }
        let header = FolderRow {
            file,
            request: None,
        };
        let rows = requests.into_values().map(|request| FolderRow {
            file,
            request: Some(request),
        });
        self.folder_rows
            .splice(start..end, std::iter::once(header).chain(rows));
    }

    pub fn folder_summary(&self) -> String {
        let stopped = self.cancelled || self.reports.len() + self.cleared.len() < self.files.len();
        format!(
            "{}{} files  {} passed  {} failed  {} no entry  {} ms",
            if stopped { "Stopped  " } else { "" },
            self.files.len(),
            self.passed,
            self.failed,
            self.no_entry,
            self.duration_ms
        )
    }

    pub fn clear_folder_file(
        &mut self,
        file: usize,
        missing: bool,
        selected: Option<usize>,
        folder: Option<&hurlui_core::collection::Collection>,
        root: &str,
    ) {
        self.folder_rows.retain_mut(|row| {
            if row.file == file {
                return false;
            }
            if missing && row.file > file {
                row.file -= 1;
            }
            true
        });
        if missing {
            self.cleared.remove(&self.files.remove(file));
        } else {
            self.cleared.insert(self.files[file].clone());
            let path = Path::new(root).join(&self.files[file]);
            let mut found = false;
            if let Some(folder) = folder {
                found = crate::model::any_file(&folder.children, &path, &mut |_, entries| {
                    self.add_rows(file, entries);
                    true
                });
            }
            if !found {
                self.add_rows(file, &[]);
            }
            self.folder_rows.sort_by_key(|row| row.file);
        }
        self.reports.remove(&file);
        let reports = std::mem::take(&mut self.reports);
        if self.selected == Some(file) {
            *self = Self {
                files: std::mem::take(&mut self.files),
                saved: self.saved,
                cleared: std::mem::take(&mut self.cleared),
                folder_rows: std::mem::take(&mut self.folder_rows),
                folder_scroll: self.folder_scroll.clone(),
                duration_ms: self.duration_ms,
                pane: self.pane,
                ..Self::default()
            };
        }
        self.selected = selected;
        self.passed = 0;
        self.failed = 0;
        self.no_entry = 0;
        self.cancelled = false;
        self.passed_tests = 0;
        self.failed_tests = 0;
        for (index, report) in reports {
            let index = if missing && index > file {
                index - 1
            } else {
                index
            };
            self.count_report(&report);
            self.reports.insert(index, report);
        }
    }

    pub fn selected_report(&self) -> Option<&Value> {
        self.reports.get(&self.selected?)
    }

    pub fn entries(&self) -> &[Value] {
        let Some(report) = self.selected_report() else {
            return &[];
        };
        let entries = list(&report["entries"]);
        match self.selected_entry {
            Some(i) => &entries[i..=i],
            None => entries,
        }
    }

    pub fn failed(&self) -> bool {
        if self.selected_entry.is_some() {
            self.entries()[0]["failed"] == true
        } else {
            self.selected_report()
                .is_some_and(|report| report["success"] == false)
        }
    }

    fn exchanges(&self) -> impl Iterator<Item = (&Value, &Value)> {
        self.entries()
            .iter()
            .flat_map(|entry| list(&entry["calls"]).iter().map(move |call| (entry, call)))
    }

    pub fn calls(&self) -> impl Iterator<Item = &Value> {
        self.exchanges().map(|(_, call)| call)
    }

    pub fn select_report(&mut self, index: usize, window: &mut Window, cx: &mut App) {
        self.select_exchange(index, None, window, cx);
    }

    pub fn select_exchange(
        &mut self,
        index: usize,
        exchange: Option<(usize, usize)>,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.selected = Some(index);
        self.selected_entry = exchange.map(|(entry, _)| entry);
        self.show_request = false;
        let count = self.calls().count();
        // Folder runs start with Pane::default() and keep the user's choice across reports.
        if self.files.is_empty() {
            self.pane = if self.reports[&index]["cancelled"] == true {
                Pane::Tests
            } else if self.failed() {
                Pane::Console
            } else if count == 0 {
                Pane::Tests
            } else {
                Pane::PrettyBody
            };
        }
        self.call = exchange.map_or_else(|| count.saturating_sub(1), |(_, call)| call);
        self.timeline = Timeline::default();
        self.timing_details = false;
        self.formatted = false;
        self.refresh(window, cx);
    }

    pub fn insert(&mut self, index: usize, mut report: Value, window: &mut Window, cx: &mut App) {
        if !self.files.is_empty() {
            limit_folder_payload(&mut report, &mut self.retained_bytes);
        }
        self.add_report(index, report);
        // A later completion must not replace the response the user is inspecting.
        if self.files.is_empty() || self.reports.len() == 1 {
            self.select_report(index, window, cx);
        }
    }

    fn add_report(&mut self, index: usize, report: Value) {
        self.count_report(&report);
        if !self.files.is_empty() {
            self.update_folder_rows(index, &report);
        }
        self.reports.insert(index, report);
    }

    fn count_report(&mut self, report: &Value) {
        // One test per Hurl entry, not per redirect or assertion.
        let entries = list(&report["entries"]);
        if report["cancelled"] == true {
            self.cancelled = true;
        } else if report["success"] == true {
            self.passed_tests += entries.len();
        } else {
            let failures = entries
                .iter()
                .filter(|entry| entry["failed"] == true)
                .count();
            self.failed_tests += failures.max(1);
        }
        if !self.files.is_empty() {
            if no_entry(report) {
                self.no_entry += 1;
            } else if report["success"] == true {
                self.passed += 1;
            } else if report["cancelled"] != true {
                self.failed += 1;
            }
        }
    }

    pub fn refresh(&mut self, window: &mut Window, cx: &mut App) {
        self.test_lines = Rc::default();
        self.linked_test = None;
        self.panel.set_offset(Default::default());
        self.preview = None;
        self.notice = None;
        self.output = None;
        self.language = "text";
        let Some(report) = self.selected.and_then(|i| self.reports.get(&i)) else {
            return;
        };
        if !self.show_request && self.pane == Pane::Timeline && self.timeline.rows.is_empty() {
            self.timeline = Timeline::from_calls(self.calls());
        }
        let (entry, call) = self
            .exchanges()
            .nth(self.call)
            .unwrap_or((&Value::Null, &Value::Null));
        if call.is_null() && !matches!(self.pane, Pane::Tests | Pane::Console) {
            self.notice = Some(if report["cancelled"] == true {
                "Execution cancelled. See Tests for details.".into()
            } else {
                "No HTTP exchange. See Tests or Console for details.".into()
            });
            return;
        }
        if self.show_request {
            let content = if self.show_variables {
                request_variables(report, entry)
            } else {
                sent_request(entry, &call["request"])
            };
            self.output = Some(code(content, "text", window, cx));
            return;
        }
        if self.pane == Pane::PrettyBody
            && let Some(encoded) = call["response"]["body"]["base64"].as_str()
            && let Some(format) = ImageFormat::from_mime_type(&mime(&call["response"]))
        {
            match base64::engine::general_purpose::STANDARD.decode(encoded) {
                Ok(bytes) => {
                    self.preview = Some(Preview::Image(Arc::new(Image::from_bytes(format, bytes))));
                }
                Err(error) => {
                    self.output = Some(code(
                        format!("Cannot decode image: {error}"),
                        "text",
                        window,
                        cx,
                    ));
                }
            }
            return;
        }
        let (content, language) = match self.pane {
            Pane::Raw => (raw_response(&call["response"]), "text"),
            Pane::PrettyBody | Pane::RawBody => {
                let response = &call["response"];
                let body = &response["body"];
                let Some(raw) = body["text"].as_str() else {
                    self.output = Some(code(body_description(body), "text", window, cx));
                    return;
                };
                let mime = mime(response);
                let html = matches!(mime.as_str(), "text/html" | "application/xhtml+xml")
                    || (mime.is_empty()
                        && ["<html", "<!doctype html"].iter().any(|tag| {
                            raw.trim_start()
                                .get(..tag.len())
                                .is_some_and(|s| s.eq_ignore_ascii_case(tag))
                        }));
                let json =
                    mime.contains("json") || (!html && raw.trim_start().starts_with(['{', '[']));
                let xml = !html && (mime.contains("xml") || raw.trim_start().starts_with('<'));
                if self.pane == Pane::RawBody
                    || body["truncated"] == true
                    || body["encoded"] == true
                    || body["omitted"] == true
                {
                    (
                        raw.to_owned(),
                        if json {
                            "json"
                        } else if xml {
                            "xml"
                        } else {
                            "text"
                        },
                    )
                } else if html {
                    match html_preview(raw) {
                        Ok(html) => {
                            self.preview =
                                Some(Preview::Html(cx.new(|cx| TextViewState::html(&html, cx))));
                            return;
                        }
                        Err(error) => {
                            let raw = raw.to_owned();
                            self.notice = Some(format!("HTML preview unavailable: {error}"));
                            (raw, "text")
                        }
                    }
                } else if json {
                    match serde_json::from_str::<Value>(raw) {
                        Ok(value) => {
                            let formatted = format!("{value:#}");
                            if let Some(root) = json_tree(&value) {
                                let tree = cx.new(|cx| TreeState::new(cx).items(vec![root]));
                                self.preview = Some(Preview::Json(tree));
                            } else {
                                self.notice =
                                    Some("Large JSON response: showing formatted text".into());
                            }
                            (formatted, "json")
                        }
                        Err(_) if !mime.contains("json") => (raw.to_owned(), "text"),
                        Err(error) => {
                            let raw = raw.to_owned();
                            self.notice = Some(format!("Invalid JSON: {error}"));
                            (raw, "text")
                        }
                    }
                } else {
                    (raw.to_owned(), if xml { "xml" } else { "text" })
                }
            }
            Pane::Headers => (headers(&call["response"]), "text"),
            Pane::Timeline => (
                format!(
                    "#{}  {}\n{} {}  HTTP {}\n{:#}\n",
                    entry["index"],
                    text(&entry["curl_cmd"]),
                    text(&call["request"]["method"]),
                    text(&call["request"]["url"]),
                    call["response"]["status"],
                    call["timings"]
                ),
                "text",
            ),
            Pane::Tests => {
                let mut output = String::new();
                let mut lines = Vec::new();
                let mut statuses = Vec::new();
                let mut start = 0;
                let mut line = 0;
                if report["cancelled"] == true {
                    output.push_str("Execution cancelled.\n");
                }
                for entry in self.entries() {
                    writeln!(
                        output,
                        "Request #{}  (line {})",
                        entry["index"], entry["line"]
                    )
                    .unwrap();
                    for check in list(&entry["asserts"]) {
                        // Messages from a previous check can span several editor lines.
                        line += output[start..].matches('\n').count();
                        start = output.len();
                        lines.push(line);
                        let (status, background) = if check["success"] == true {
                            ("PASS", success_green())
                        } else {
                            ("FAIL", failure_red())
                        };
                        statuses.push(TextDecoration::new(
                            start..start + status.len(),
                            HighlightStyle {
                                color: Some(rgb(0xffffff).into()),
                                background_color: Some(background),
                                ..Default::default()
                            },
                        ));
                        writeln!(
                            output,
                            "{status}  {}  {} {}",
                            check["line"],
                            text(&check["source"]),
                            text(&check["message"])
                        )
                        .unwrap();
                    }
                    for cap in list(&entry["captures"]) {
                        writeln!(output, "{} = {}", text(&cap["name"]), cap["value"]).unwrap();
                    }
                    for error in list(&entry["errors"]) {
                        writeln!(output, "{}", text(error)).unwrap();
                    }
                }
                if self.selected_entry.is_none() {
                    output.push_str(text(&report["errors"]));
                }
                self.test_lines = lines.into();
                let editor = code(output, "text", window, cx);
                if !statuses.is_empty() {
                    editor.update(cx, |state, cx| {
                        state.create_decorations_collection(statuses, cx)
                    });
                }
                self.output = Some(editor);
                return;
            }
            Pane::Console => {
                let trace = text(&report["stderr"]);
                if self.failed() {
                    self.panel.scroll_to_bottom();
                }
                self.output = Some(crate::editor::console(
                    text(&report["command"]),
                    if trace.is_empty() {
                        text(&report["errors"])
                    } else {
                        trace
                    },
                    self.failed(),
                    window,
                    cx,
                ));
                return;
            }
        };
        self.language = language;
        self.output = Some(code(content, language, window, cx));
    }
}

// Keep the assertions, headers and timings for every file, regardless of folder size.
fn limit_folder_payload(report: &mut Value, used: &mut usize) {
    for entry in report["entries"].as_array_mut().into_iter().flatten() {
        for call in entry["calls"].as_array_mut().into_iter().flatten() {
            let Some(body) = call.pointer_mut("/response/body").filter(|v| v.is_object()) else {
                continue;
            };
            let size = text(&body["text"]).len() + text(&body["base64"]).len();
            if *used + size > MAX_FOLDER_PAYLOAD {
                body["text"] = Value::Null;
                body["base64"] = Value::Null;
                body["folderOmitted"] = Value::Bool(true);
            } else {
                *used += size;
            }
        }
    }
    let size = text(&report["stderr"]).len();
    if *used + size > MAX_FOLDER_PAYLOAD {
        report["stderr"] = Value::String("Trace omitted (folder memory limit)".into());
    } else {
        *used += size;
    }
}

fn mime(response: &Value) -> String {
    list(&response["headers"])
        .iter()
        .find(|h| text(&h["name"]).eq_ignore_ascii_case("content-type"))
        .map(|h| {
            text(&h["value"])
                .split(';')
                .next()
                .unwrap_or_default()
                .trim()
                .to_lowercase()
        })
        .unwrap_or_default()
}

fn body_description(body: &Value) -> String {
    let size = body["size"].as_u64().unwrap_or(0);
    let label = if body["redacted"] == true {
        "Body redacted by Hurl UI"
    } else if body["folderOmitted"] == true {
        "Body omitted (folder memory limit)"
    } else if body["omitted"] == true {
        "Body omitted (run limit: 100 MB)"
    } else if size == 0 {
        "No body"
    } else {
        "Binary response"
    };
    format!("{label} ({size} bytes)")
}

fn html_preview(raw: &str) -> Result<String, String> {
    if raw.len() > 2 * 1024 * 1024 {
        return Err("document exceeds 2 MiB".into());
    }
    // GPUI walks HTML recursively. Limit nesting before handing it the visible document.
    let dom = parse_document(RcDom::default(), Default::default()).one(raw);
    let mut pending = vec![(dom.document.clone(), 0)];
    while let Some((node, depth)) = pending.pop() {
        if depth > 64 {
            return Err("document nested too deeply".into());
        }
        let mut children = node.children.borrow_mut();
        children.retain(|child| {
            !matches!(&child.data, NodeData::Element { name, .. }
            if matches!(name.local.as_ref(), "head" | "script" | "style" | "iframe" | "template"))
        });
        pending.extend(children.iter().map(|child| (child.clone(), depth + 1)));
    }
    let mut bytes = Vec::new();
    serialize(
        &mut bytes,
        &SerializableHandle::from(dom.document),
        Default::default(),
    )
    .map_err(|e| e.to_string())?;
    String::from_utf8(bytes).map_err(|e| e.to_string())
}

fn json_step(key: &str) -> String {
    if !key.is_empty()
        && key
            .chars()
            .enumerate()
            .all(|(i, c)| c == '_' || c.is_ascii_alphabetic() || (i > 0 && c.is_ascii_digit()))
    {
        format!(".{key}")
    } else {
        format!("['{}']", key.replace('\\', "\\\\").replace('\'', "\\'"))
    }
}

fn json_tree(value: &Value) -> Option<TreeItem> {
    // Bound the extra tree allocation, including repeated paths under long keys.
    fn node(
        value: &Value,
        path: String,
        name: &str,
        depth: usize,
        budget: &mut usize,
    ) -> Option<TreeItem> {
        *budget = budget.checked_sub(path.len() + name.len() + 128)?;
        let mut children = Vec::new();
        let summary = match value {
            Value::Object(map) => {
                for (key, value) in map {
                    children.push(node(
                        value,
                        format!("{path}{}", json_step(key)),
                        key,
                        depth + 1,
                        budget,
                    )?);
                }
                format!("Object {{ {} }}", map.len())
            }
            Value::Array(items) => {
                for (i, value) in items.iter().enumerate() {
                    children.push(node(
                        value,
                        format!("{path}[{i}]"),
                        &format!("[{i}]"),
                        depth + 1,
                        budget,
                    )?);
                }
                format!("Array [ {} ]", items.len())
            }
            _ => value.to_string(),
        };
        *budget = budget.checked_sub(summary.len())?;
        Some(
            TreeItem::new(path, format!("{name}: {summary}"))
                .children(children)
                .expanded(depth < 2),
        )
    }
    let mut budget = 4 * 1024 * 1024;
    node(value, "$".into(), "$", 0, &mut budget)
}

fn child<'a>(node: Node<'a>, kind: &str) -> Option<Node<'a>> {
    node.named_children(&mut node.walk())
        .find(|n| n.kind() == kind)
}

fn tag(node: Node<'_>) -> Option<Node<'_>> {
    child(node, "STag").or_else(|| child(node, "EmptyElemTag"))
}

fn name<'a>(node: Node<'_>, source: &'a str) -> Option<&'a str> {
    Some(&source[child(node, "Name")?.byte_range()])
}

fn default_namespace<'a>(node: Node<'_>, source: &'a str) -> Option<&'a str> {
    let tag = tag(node)?;
    let attr = tag
        .named_children(&mut tag.walk())
        .find(|n| n.kind() == "Attribute" && name(*n, source) == Some("xmlns"))?;
    Some(source[child(attr, "AttValue")?.byte_range()].trim_matches(['"', '\'']))
}

pub fn path_at(source: &str, language: &str, offset: usize) -> Option<String> {
    let mut parser = Parser::new();
    let grammar = match language {
        "json" => tree_sitter_json::LANGUAGE,
        "xml" => tree_sitter_xml::LANGUAGE_XML,
        _ => return None,
    };
    parser.set_language(&grammar.into()).ok()?;
    let tree = parser.parse(source, None)?;
    let root = tree.root_node();
    let mut node = root.named_descendant_for_byte_range(offset, offset + 1)?;
    let mut steps = Vec::new();
    loop {
        if language == "json" {
            if node.kind() == "pair" {
                let key: String =
                    serde_json::from_str(&source[node.child_by_field_name("key")?.byte_range()])
                        .ok()?;
                steps.push(json_step(&key));
            }
            if let Some(parent) = node.parent().filter(|p| p.kind() == "array") {
                let i = parent
                    .named_children(&mut parent.walk())
                    .position(|n| n == node)?;
                steps.push(format!("[{i}]"));
            }
        } else if node.kind() == "Attribute" {
            let attr = name(node, source)?;
            if attr != "xmlns" && !attr.starts_with("xmlns:") {
                steps.push(format!("/@{attr}"));
            }
        } else if node.kind() == "element" {
            let local = name(tag(node)?, source)?;
            let mut step = format!("/{local}");
            if !local.contains(':')
                && let Some(ns) = std::iter::successors(Some(node), |n| n.parent())
                    .find_map(|n| default_namespace(n, source))
                    .filter(|ns| !ns.is_empty())
            {
                let mut cursor = root.walk();
                let first = 'walk: loop {
                    if let Some(value) = default_namespace(cursor.node(), source) {
                        break Some(value);
                    }
                    if cursor.goto_first_child() {
                        continue;
                    }
                    while !cursor.goto_next_sibling() {
                        if !cursor.goto_parent() {
                            break 'walk None;
                        }
                    }
                };
                step = if first == Some(ns) {
                    format!("/_:{local}")
                } else {
                    format!("/*[local-name()='{local}']")
                };
            }
            let parent = node.parent()?;
            let siblings: Vec<_> = parent
                .named_children(&mut parent.walk())
                .filter(|n| {
                    n.kind() == "element" && tag(*n).and_then(|t| name(t, source)) == Some(local)
                })
                .collect();
            if siblings.len() > 1 {
                write!(step, "[{}]", siblings.iter().position(|&n| n == node)? + 1).unwrap();
            }
            steps.push(step);
        }
        let Some(parent) = node.parent() else { break };
        node = parent;
    }
    steps.reverse();
    if language == "json" {
        Some(format!("${}", steps.concat()))
    } else if steps.is_empty() {
        None
    } else {
        Some(steps.concat())
    }
}

#[cfg(test)]
mod tests {
    use super::{Results, Timeline, path_at};
    use serde_json::json;

    #[gpui_kit::test]
    fn folder_methods_keep_skipped_entries_and_separate_redirects(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update(crate::init);
        cx.add_empty_window().update(|w, cx| {
            let mut results = Results {
                files: vec!["redirect.hurl".into()],
                ..Default::default()
            };
            for index in 1..=3 {
                results.folder_rows.push(super::FolderRow {
                    file: 0,
                    request: Some(super::FolderRequest {
                        index,
                        method: "GET".into(),
                        label: format!("/{index}"),
                        exchange: None,
                    }),
                });
            }
            results.insert(0, json!({"success":false, "entries":[
                {"index":2,"calls":[
                    {"request":{"method":"GET","url":"/2"},"response":{"body":{"text":"redirect"}}},
                    {"request":{"method":"GET","url":"/users"},"response":{"body":{"text":"users"}}}
                ]},
                {"index":3,"failed":true,"calls":[]}
            ]}), w, cx);
            let methods: Vec<_> = results
                .folder_rows
                .iter()
                .filter_map(|row| row.request.as_ref())
                .collect();
            assert_eq!(methods.len(), 4);
            assert_eq!(methods[0].exchange, None);
            assert_eq!(methods[2].label, "/users");
            for (row, body) in [(1, "redirect"), (2, "users")] {
                let exchange = results.folder_rows[row + 1]
                    .request
                    .as_ref()
                    .unwrap()
                    .exchange;
                results.select_exchange(0, exchange, w, cx);
                assert_eq!(
                    results.output.as_ref().unwrap().read(cx).value().as_ref(),
                    body
                );
            }
            let failed = results.folder_rows[4].request.as_ref().unwrap().exchange;
            results.select_exchange(0, failed, w, cx);
            assert!(results.pane == super::Pane::PrettyBody);
            assert!(
                results
                    .notice
                    .as_ref()
                    .unwrap()
                    .contains("No HTTP exchange")
            );
            assert!(results.output.is_none());
            assert_eq!(results.calls().count(), 0);
        });
    }

    #[gpui_kit::test]
    fn large_folder_keeps_first_response_and_limits_payload_not_metadata(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update(crate::init);
        cx.add_empty_window().update(|w, cx| {
            let mut results = Results {
                files: (0..52).map(|i| format!("{i}.hurl")).collect(),
                ..Default::default()
            };
            let report = json!({"success": true, "entries":[{"calls":[{"response":{
                "status":200, "body":{"text":"ok"}
            }}]}]});
            for i in 0..51 {
                results.insert(i, report.clone(), w, cx);
            }
            results.retained_bytes = super::MAX_FOLDER_PAYLOAD;
            results.insert(51, report, w, cx);
            results.select_report(0, w, cx);
            assert_eq!(
                results.output.as_ref().unwrap().read(cx).value().as_ref(),
                "ok"
            );
            results.select_report(51, w, cx);
            assert_eq!(results.calls().next().unwrap()["response"]["status"], 200);
            assert!(
                results
                    .output
                    .as_ref()
                    .unwrap()
                    .read(cx)
                    .value()
                    .starts_with("Body omitted")
            );
        });
    }

    #[test]
    fn timeline_keeps_idle_gaps_and_reused_connections() {
        let calls = [
            json!({"timings":{"begin_call":"2026-01-01T00:00:00.999500Z", "name_lookup":20,
                "connect":50, "app_connect":0, "pre_transfer":65, "start_transfer":90, "total":100}}),
            json!({"timings":{"begin_call":"2026-01-01T00:00:01.000500Z","total":400}}),
            json!({"timings":{"total":1300}}),
        ];
        let chart = Timeline::from_calls(calls.iter());
        assert_eq!(
            chart.rows[0].phases.map(|p| p.unwrap().duration),
            [20, 30, 0, 15, 25, 10]
        );
        assert_eq!(
            chart.rows[0].phases.map(|p| p.unwrap().start),
            [0, 20, 50, 50, 65, 90]
        );
        assert!(chart.rows[1].phases.iter().all(Option::is_none));
        assert_eq!(chart.rows[1].offset, Some(1000));
        assert_eq!(chart.elapsed, 1400);
        assert_eq!(chart.rows[2].offset, None);
    }

    #[test]
    fn copy_paths_from_the_rendered_source() {
        let json = r#"{"my.items":["one","two"]}"#;
        assert_eq!(
            path_at(json, "json", json.find("two").unwrap()).unwrap(),
            "$['my.items'][1]"
        );
        let xml = r#"<root xmlns="urn:a"><item/><item id="2"/></root>"#;
        assert_eq!(
            path_at(xml, "xml", xml.find("id").unwrap()).unwrap(),
            "/_:root/_:item[2]/@id"
        );
    }
}
