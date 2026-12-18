use super::{Code, Workspace};
use gpui_kit::component::input::{
    CompletionProvider, EditorState, FoldRange, HighlightStyleResolver, InputEdit,
    InputHighlighter, Rope, RopeExt,
};
use gpui_kit::{App, Context, HighlightStyle, SharedString, Task, WeakEntity, Window};
use hurlui_core::hurlfile::{PREDICATES, comment_start_quoted, tokens};
use hurlui_core::options;
use lsp_types::{
    CompletionContext, CompletionItem, CompletionResponse, CompletionTextEdit, TextEdit,
};
use std::ops::Range;
use std::rc::Rc;

pub const METHODS: &[&str] = &["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"];
const SECTIONS: &[&str] = &[
    "[Query]",
    "[Form]",
    "[Multipart]",
    "[Cookies]",
    "[BasicAuth]",
    "[Options]",
    "[Captures]",
    "[Asserts]",
];
pub const QUERIES: &[&str] = &[
    "status",
    "version",
    "url",
    "header",
    "cookie",
    "body",
    "xpath",
    "jsonpath",
    "regex",
    "variable",
    "duration",
    "bytes",
    "rawbytes",
    "sha256",
    "md5",
    "certificate",
    "ip",
    "redirects",
];
const HEADERS: &[&str] = &[
    "Accept",
    "Accept-Encoding",
    "Accept-Language",
    "Authorization",
    "Cache-Control",
    "Content-Type",
    "Content-Length",
    "User-Agent",
];

fn boundary(word: &str) -> bool {
    word.starts_with("HTTP/") || (!word.is_empty() && word.bytes().all(|c| c.is_ascii_uppercase()))
}

pub fn diagnose(editor: &super::Code, warning: Option<String>, cx: &mut App) -> Option<String> {
    editor.update(cx, |state, cx| {
        cx.notify();
        let text = state.text().clone();
        let diagnostics = state.diagnostics_mut()?;
        diagnostics.clear();
        let warning = warning?;
        // hurlfmt reads stdin and reports one-based character positions as "--> -:line:column".
        let location = warning.lines().find_map(|line| {
            let (row, col) = line.trim().strip_prefix("--> -:")?.split_once(':')?;
            Some((
                row.parse::<usize>().ok()?.checked_sub(1)?,
                col.parse::<usize>().ok()?.checked_sub(1)?,
            ))
        });
        let Some((row, col)) = location.filter(|(row, _)| *row < text.lines_len()) else {
            return Some(warning);
        };
        let summary = warning.lines().next().unwrap_or("Syntax error");
        let detail = warning
            .lines()
            .find_map(|s| {
                s.split_once("| ").and_then(|(_, line)| {
                    line.trim_start()
                        .strip_prefix('^')
                        .map(|s| s.trim_start_matches('^').trim())
                })
            })
            .unwrap_or_default();
        let message = format!("{}:{}  {summary}  {detail}", row + 1, col + 1);
        let len = text.slice_line(row).len_chars();
        let start = col.min(len.saturating_sub(1));
        let mut diagnostic = lsp_types::Diagnostic::new_simple(
            lsp_types::Range::new(
                lsp_types::Position::new(row as u32, start as u32),
                lsp_types::Position::new(row as u32, (start + 1).min(len) as u32),
            ),
            message.clone(),
        );
        diagnostic.severity = Some(lsp_types::DiagnosticSeverity::ERROR);
        diagnostic.source = Some("hurlfmt".into());
        diagnostics.push(diagnostic);
        Some(message)
    })
}

#[derive(Default)]
pub(super) struct Syntax(Rope);

fn spans(line: &str, mut emit: impl FnMut(Range<usize>, &'static str)) {
    let comment = comment_start_quoted(line).unwrap_or(line.len());
    let code = &line[..comment];
    let mut method = false;
    let mut covered = 0;
    for (i, (start, end)) in tokens(code).into_iter().enumerate() {
        if end <= covered {
            continue;
        }
        let word = &code[start..end];
        let kind = if i == 0 && boundary(word) {
            method = !word.starts_with("HTTP");
            "keyword"
        } else if i == 0 && word.starts_with('[') && word.ends_with(']') {
            "type"
        } else if i == 0 && word.ends_with(':') {
            "property"
        } else if method || word.starts_with(['"', '`', '/']) {
            "string"
        } else if QUERIES.contains(&word) {
            "function"
        } else if PREDICATES.contains(&word) || word == "not" {
            "operator"
        } else if matches!(word, "true" | "false" | "null") {
            "constant"
        } else if word.parse::<f64>().is_ok() {
            "number"
        } else {
            ""
        };
        let mut cursor = start.max(covered);
        while let Some(open) = code[cursor..end].find("{{") {
            let open = cursor + open;
            let Some(close) = code[open + 2..].find("}}") else {
                break;
            };
            if !kind.is_empty() && cursor < open {
                emit(cursor..open, kind);
            }
            cursor = open + 2 + close + 2;
            emit(open..cursor, "variable");
            covered = cursor;
            if cursor >= end {
                break;
            }
        }
        if !kind.is_empty() && cursor < end {
            emit(cursor..end, kind);
        }
    }
    if comment < line.len() {
        emit(comment..line.len(), "comment");
    }
}

impl InputHighlighter for Syntax {
    fn language(&self) -> SharedString {
        "hurl".into()
    }

    fn update(
        &mut self,
        _: Option<InputEdit>,
        text: &Rope,
        _: bool,
        _: &mut Window,
        _: &mut Context<EditorState>,
    ) {
        self.0 = text.clone();
    }

    fn fold_ranges(&self, text: &Rope) -> Vec<FoldRange> {
        folds(text, 0..text.lines_len())
    }

    fn fold_ranges_for_edit(&self, range: Range<usize>, text: &Rope) -> Vec<FoldRange> {
        let mut start = text.offset_to_point(range.start).row;
        let mut end = text.offset_to_point(range.end).row + 1;
        while start > 0 && text.line_len(start - 1) > 0 {
            start -= 1;
        }
        while end < text.lines_len() && text.line_len(end) > 0 {
            end += 1;
        }
        folds(text, start..end)
    }

    fn styles(
        &self,
        range: &Range<usize>,
        resolver: &dyn HighlightStyleResolver,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        let mut styles = Vec::new();
        let mut cursor = range.start;
        let first = self.0.offset_to_point(range.start).row;
        let last = self.0.offset_to_point(range.end).row;
        for row in first..=last {
            let offset = self.0.line_start_offset(row);
            if offset >= range.end {
                break;
            }
            spans(&self.0.slice_line(row).to_string(), |span, kind| {
                let start = (offset + span.start).max(range.start);
                let end = (offset + span.end).min(range.end);
                if start < end {
                    if cursor < start {
                        styles.push((cursor..start, HighlightStyle::default()));
                    }
                    styles.push((start..end, resolver.style(kind).unwrap_or_default()));
                    cursor = end;
                }
            });
        }
        if cursor < range.end {
            styles.push((cursor..range.end, HighlightStyle::default()));
        }
        styles
    }
}

fn folds(text: &Rope, rows: Range<usize>) -> Vec<FoldRange> {
    let mut ranges = Vec::new();
    let mut section = None;
    let end = rows.end;
    for row in rows {
        let line = text.slice_line(row).to_string();
        let first = line.split_whitespace().next().unwrap_or_default();
        let header = SECTIONS.contains(&first);
        if first.is_empty() || header || boundary(first) {
            if let Some(start) = section.take()
                && row > start + 1
            {
                // GPUI keeps both boundary lines visible.
                ranges.push(FoldRange::new(start, row));
            }
            if header {
                section = Some(row);
            }
        }
    }
    if let Some(start) = section
        && end > start + 1
    {
        ranges.push(FoldRange::new(start, end));
    }
    ranges
}

struct Suggestions {
    workspace: WeakEntity<Workspace>,
}

pub(super) fn complete(editor: &Code, cx: &mut Context<Workspace>) {
    let workspace = cx.weak_entity();
    editor.update(cx, |state, _| {
        state.lsp_mut().completion_provider = Some(Rc::new(Suggestions { workspace }));
    });
}

fn section_before(text: &Rope, row: usize) -> String {
    for i in (0..row).rev() {
        let line = text.slice_line(i).to_string();
        let first = line.split_whitespace().next().unwrap_or_default();
        if first.is_empty() || first.starts_with('[') || boundary(first) {
            return first.to_owned();
        }
    }
    String::new()
}

fn suggestions(
    text: &Rope,
    offset: usize,
    variables: impl FnOnce() -> Vec<String>,
) -> Vec<CompletionItem> {
    let row = text.offset_to_point(offset).row;
    let start = text.line_start_offset(row);
    let line = text.slice_line(row).to_string();
    let (before, after) = line.split_at(offset - start);
    if comment_start_quoted(before).is_some() {
        return vec![];
    }
    let prefix = before.trim_start();
    let mut items = Vec::new();
    let mut offer = |typed: &str, label: &str, suffix: &str, detail: &str| {
        if !label
            .get(..typed.len())
            .is_some_and(|s| s.eq_ignore_ascii_case(typed))
        {
            return;
        }
        // Replace the remainder of a partially typed name as well as GPUI's closing pair.
        let remaining = &label[typed.len()..];
        let after = if typed.is_empty() {
            after
        } else {
            after.strip_prefix(remaining).unwrap_or(after)
        };
        let name_end = line.len() - after.len();
        let consume = match suffix {
            "}}" if after.starts_with("}}") => 2,
            "}}" if after.starts_with('}') => 1,
            "" if label.ends_with(']') && after.starts_with(']') => 1,
            _ => 0,
        };
        let suffix = match suffix {
            ": " if after.starts_with(':') => "",
            " " if after.starts_with(char::is_whitespace) => "",
            _ => suffix,
        };
        let replacement = format!("{label}{suffix}");
        if replacement == typed {
            return;
        }
        let range = lsp_types::Range::new(
            text.offset_to_position(offset - typed.len()),
            text.offset_to_position(start + name_end + consume),
        );
        items.push(CompletionItem {
            label: label.to_owned(),
            detail: Some(detail.to_owned()),
            filter_text: Some(typed.to_owned()),
            text_edit: Some(CompletionTextEdit::Edit(TextEdit::new(range, replacement))),
            ..CompletionItem::default()
        });
    };
    if let Some((_, name)) = prefix.rsplit_once("{{")
        && !name.contains('}')
    {
        for variable in variables() {
            offer(name.trim_start(), &variable, "}}", "Environment");
        }
    } else if prefix.starts_with('[') {
        for section in SECTIONS {
            offer(prefix, section, "", "Section");
        }
    } else {
        let section = section_before(text, row);
        let word = tokens(prefix)
            .last()
            .filter(|(_, end)| *end == prefix.len())
            .map_or("", |&(start, end)| &prefix[start..end]);
        if section == "[Asserts]" && prefix != word {
            for &predicate in PREDICATES {
                offer(word, predicate, "", "Predicate");
            }
        } else if section == "[Asserts]"
            || section == "[Captures]"
                && prefix
                    .split_once(':')
                    .is_some_and(|(_, value)| value.trim_start() == word)
        {
            for &query in QUERIES {
                offer(word, query, " ", "Query");
            }
        } else if section == "[Options]" && prefix == word {
            for option in &options::catalog().options {
                if option.section && !option.deprecated {
                    offer(word, &option.long, ": ", "Option");
                }
            }
        } else if prefix == word && !section.starts_with('[') {
            for &header in HEADERS {
                offer(prefix, header, ": ", "Header");
            }
        }
        if prefix == word {
            for &method in METHODS {
                offer(prefix, method, " ", "Method");
            }
            offer(prefix, "HTTP", " ", "Response");
        }
    }

    items
}

impl CompletionProvider for Suggestions {
    fn completions(
        &self,
        text: &Rope,
        offset: usize,
        _: CompletionContext,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<anyhow::Result<CompletionResponse>> {
        let items = suggestions(text, offset, || {
            self.workspace
                .upgrade()
                .map(|ui| ui.read(cx).variable_names())
                .unwrap_or_default()
        });
        Task::ready(Ok(CompletionResponse::Array(items)))
    }

    fn is_completion_trigger(&self, _: usize, input: &str, _: &mut App) -> bool {
        input.len() == 1
            && (input.as_bytes()[0].is_ascii_alphanumeric()
                || matches!(input, "[" | "{" | "-" | "_"))
    }
}

#[cfg(test)]
mod tests {
    use super::{spans, suggestions};
    use gpui_kit::component::input::{Rope, RopeExt};
    use lsp_types::CompletionTextEdit;

    #[test]
    fn query_choices_match_hurl_parser() {
        let source = include_str!("../../../hurl_core/src/ast/section.rs");
        let identifiers: Vec<_> = source
            .lines()
            .filter_map(|line| line.trim().strip_prefix("QueryValue::"))
            .filter_map(|line| line.split_once("=> \""))
            .filter_map(|(_, name)| name.strip_suffix("\","))
            .collect();
        assert_eq!(super::QUERIES, identifiers);
    }

    #[test]
    fn color_templates_and_keep_quoted_hashes_out_of_comments() {
        let line = "GET {{ base }}/café/{{id}} # list";
        let mut colors = vec![];
        spans(line, |range, kind| colors.push((&line[range], kind)));
        assert_eq!(
            colors,
            [
                ("GET", "keyword"),
                ("{{ base }}", "variable"),
                ("/café/", "string"),
                ("{{id}}", "variable"),
                ("# list", "comment"),
            ]
        );
        let line = "jsonpath \"$.#key\" == 1 # count";
        spans(line, |range, kind| colors.push((&line[range], kind)));
        assert_eq!(
            &colors[5..],
            [
                ("jsonpath", "function"),
                ("\"$.#key\"", "string"),
                ("==", "operator"),
                ("1", "number"),
                ("# count", "comment"),
            ]
        );
    }

    #[test]
    fn skip_comments_and_quoted_assertion_values() {
        for source in ["# {{us", "[Asserts]\nbody == \"text isInt"] {
            assert!(
                suggestions(&Rope::from_str(source), source.len(), || vec![
                    "user".into()
                ])
                .is_empty()
            );
        }
    }

    #[test]
    fn replace_only_the_contextual_prefix_and_paired_delimiters() {
        for (before, after, choice, expected) in [
            ("[Ass", "]", "[Asserts]", "[Asserts]"),
            ("[Ass", "erts]", "[Asserts]", "[Asserts]"),
            (
                "Content-T",
                "ype: text/plain",
                "Content-Type",
                "Content-Type: text/plain",
            ),
            ("[Options]\nmax-ti", "", "max-time", "[Options]\nmax-time: "),
            (
                "[Asserts]\njsonpath \"$.clé\" isInt",
                "",
                "isInteger",
                "[Asserts]\njsonpath \"$.clé\" isInteger",
            ),
            (
                "GET https://host/été/{{us",
                "}}/items",
                "user",
                "GET https://host/été/{{user}}/items",
            ),
        ] {
            let source = format!("{before}{after}");
            let rope = Rope::from_str(&source);
            let items = suggestions(&rope, before.len(), || vec!["user".into()]);
            let item = items.iter().find(|item| item.label == choice).unwrap();
            let Some(CompletionTextEdit::Edit(edit)) = &item.text_edit else {
                panic!()
            };
            let mut actual = source;
            actual.replace_range(
                rope.position_to_offset(&edit.range.start)
                    ..rope.position_to_offset(&edit.range.end),
                &edit.new_text,
            );
            assert_eq!(actual, expected);
        }
    }
}
