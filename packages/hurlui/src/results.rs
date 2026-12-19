use base64::Engine;
use chrono::DateTime;
use gpui_kit::component::text::TextViewState;
use gpui_kit::component::tree::{TreeItem, TreeState};
use gpui_kit::{App, AppContext, Entity, Image, ImageFormat, Window};
use html5ever::{parse_document, serialize, tendril::TendrilSink};
use markup5ever_rcdom::{NodeData, RcDom, SerializableHandle};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fmt::Write;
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

#[derive(Default)]
pub struct Results {
    pub files: Vec<String>,
    pub passed: usize,
    pub failed: usize,
    pub duration_ms: u64,
    retained_bytes: usize,
    // Keep file order even when a later file completes first.
    pub reports: BTreeMap<usize, Value>,
    pub selected: usize,
    pub call: usize,
    pub show_request: bool,
    pub pane: Pane,
    pub output: Option<Code>,
    pub preview: Option<Preview>,
    pub formatted: bool,
    pub notice: Option<String>,
    pub language: &'static str,
    pub timeline: Timeline,
    pub timing_details: bool,
}

pub enum Preview {
    Image(Arc<Image>),
    Html(Entity<TextViewState>),
    Json(Entity<TreeState>),
}

pub const PHASES: [&str; 6] = ["DNS", "TCP", "TLS", "Setup", "Wait (TTFB)", "Transfer"];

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

pub fn summary(report: &Value) -> String {
    let status = outcome(report);
    format!(
        "{}  {status}  {} ms",
        basename(text(&report["file"])),
        report["durationMs"]
    )
}

impl Results {
    pub fn folder_summary(&self) -> String {
        let stopped = self.passed + self.failed < self.files.len();
        format!(
            "{}{} files  {} passed  {} failed  {} ms",
            if stopped { "Stopped  " } else { "" },
            self.files.len(),
            self.passed,
            self.failed,
            self.duration_ms
        )
    }

    fn exchanges(&self) -> impl Iterator<Item = (&Value, &Value)> {
        self.reports
            .get(&self.selected)
            .into_iter()
            .flat_map(|report| list(&report["entries"]))
            .flat_map(|entry| list(&entry["calls"]).iter().map(move |call| (entry, call)))
    }

    pub fn calls(&self) -> impl Iterator<Item = &Value> {
        self.exchanges().map(|(_, call)| call)
    }

    pub fn select_report(&mut self, index: usize, window: &mut Window, cx: &mut App) {
        self.selected = index;
        self.show_request = false;
        let count = self.calls().count();
        self.pane = if count == 0 || self.reports[&index]["cancelled"] == true {
            Pane::Tests
        } else {
            Pane::PrettyBody
        };
        self.call = count.saturating_sub(1);
        self.timeline = Timeline::default();
        self.timing_details = false;
        self.formatted = false;
        self.refresh(window, cx);
    }

    pub fn insert(&mut self, index: usize, mut report: Value, window: &mut Window, cx: &mut App) {
        if !self.files.is_empty() {
            if report["success"] == true {
                self.passed += 1;
            } else if report["cancelled"] != true {
                self.failed += 1;
            }
            limit_folder_payload(&mut report, &mut self.retained_bytes);
        }
        self.reports.insert(index, report);
        // A later completion must not replace the response the user is inspecting.
        if self.files.is_empty() || self.reports.len() == 1 {
            self.select_report(index, window, cx);
        }
    }

    pub fn refresh(&mut self, window: &mut Window, cx: &mut App) {
        self.preview = None;
        self.notice = None;
        self.output = None;
        self.language = "text";
        let Some(report) = self.reports.get(&self.selected) else {
            return;
        };
        if !self.show_request && self.pane == Pane::Timeline && self.timeline.rows.is_empty() {
            self.timeline = Timeline::from_calls(self.calls());
        }
        let (entry, call) = self
            .exchanges()
            .nth(self.call)
            .unwrap_or((&Value::Null, &Value::Null));
        if self.show_request {
            self.output = Some(code(
                sent_request(entry, &call["request"]),
                "text",
                window,
                cx,
            ));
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
            Pane::Timeline if call.is_null() => (text(&report["errors"]).to_owned(), "text"),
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
                if report["cancelled"] == true {
                    output.push_str("Execution cancelled.\n");
                }
                for entry in list(&report["entries"]) {
                    writeln!(
                        output,
                        "Request #{}  (line {})",
                        entry["index"], entry["line"]
                    )
                    .unwrap();
                    for check in list(&entry["asserts"]) {
                        let status = if check["success"] == true {
                            "PASS"
                        } else {
                            "FAIL"
                        };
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
                output.push_str(text(&report["errors"]));
                (output, "text")
            }
            Pane::Console => (
                format!(
                    "{}\n\n{}",
                    text(&report["command"]),
                    text(&report["stderr"])
                ),
                "text",
            ),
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
