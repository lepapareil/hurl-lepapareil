use super::{Dirty, Document, Form, OpenAction, Row, Tab, Target, Workspace, basename, editor};
use crate::results::AssertionTarget;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{InputHitArea, RopeExt};
use gpui_kit::{
    AnyElement, App, Bounds, Context, Focusable, IntoElement, KeystrokeEvent, MouseButton,
    MouseUpEvent, PathBuilder, Pixels, Point, SharedString, Styled, Window, canvas, fill, point,
    px,
};
use hurlui_core::hurlfile::{self, Part, SourceSpan};
use std::path::Path;

const RADIUS: Pixels = px(7.);

fn rounded_outline(corners: &[Point<Pixels>]) -> PathBuilder {
    // Limit the radius to half of each edge, including the short bends by the splitter.
    let toward = |corner: Point<Pixels>, next: Point<Pixels>| {
        let dx = (next.x - corner.x) / 2.;
        let dy = (next.y - corner.y) / 2.;
        corner + point(dx.clamp(-RADIUS, RADIUS), dy.clamp(-RADIUS, RADIUS))
    };
    let mut path = PathBuilder::stroke(px(1.5));
    let n = corners.len();
    for (i, &corner) in corners.iter().enumerate() {
        let start = toward(corner, corners[(i + n - 1) % n]);
        let end = toward(corner, corners[(i + 1) % n]);
        if i == 0 {
            path.move_to(start);
        } else {
            path.line_to(start);
        }
        path.curve_to(end, corner);
    }
    path.close();
    path
}

pub(super) struct Assist {
    pub form: Form,
    pub linked: bool,
    pub source: SharedString,
    spans: Vec<SourceSpan>,
    pub line: usize,
    pub error: Option<String>,
    pub changed: Dirty,
}

pub(super) struct TestTarget {
    entry: usize,
    line: usize,
    source: String,
    first: bool,
}

impl Tab {
    pub(super) fn clear_link(&mut self) {
        self.results.linked_test = None;
        if let Some(assist) = &mut self.assist {
            assist.linked = false;
            assist.form.marked = None;
        }
    }

    fn assist_at(
        &mut self,
        click: Option<Point<Pixels>>,
        w: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        let Document::File(code) = &self.document else {
            return;
        };
        let state = code.read(cx);
        if !state.selected_range().is_empty()
            || self
                .assist
                .as_ref()
                .is_some_and(|a| a.error.is_some() || a.changed.get())
        {
            return;
        }
        let (line, offset) = if let Some(position) = click {
            let Some(hit) = state.hit_test(position) else {
                return;
            };
            let Some(line) = hit.row else { return };
            let InputHitArea::Text { offset, .. } = hit.area else {
                return;
            };
            if hit.spacer
                || !state
                    .row_bounds(line)
                    .is_some_and(|bounds| bounds.contains(&position))
            {
                return;
            }
            (line, offset)
        } else {
            if !state.focus_handle(cx).is_focused(w) {
                return;
            }
            (state.cursor_position().line as usize, state.cursor())
        };
        self.clear_link();
        let text = state.text();
        if text.slice_line(line).chars().all(char::is_whitespace) {
            cx.notify();
            return;
        }
        let column = offset.saturating_sub(text.line_start_offset(line));
        // Only a click on a new line transfers input focus to the form.
        let target = if click.is_some() && self.assist.as_ref().is_none_or(|a| a.line != line) {
            FieldTarget::Focus(column)
        } else {
            FieldTarget::Mark(column)
        };
        // Arrow keys within the same request should not reparse the file or rebuild the form.
        if let Some(assist) = &mut self.assist
            && text == assist.source.as_ref()
            && let Some(span) = assist.spans.iter().find(|s| s.lines.contains(&line))
        {
            assist.line = line;
            assist.linked = true;
            assist.form.marked = assist
                .form
                .target(span, &assist.source, line, target, w, cx);
        } else if let Some(assist) = Assist::from_line(state.value(), line, target, w, cx) {
            self.assist = Some(assist);
        }
        cx.notify();
    }

    pub(super) fn form(&self) -> Option<&Form> {
        match &self.document {
            Document::Entry(form) => Some(form),
            _ => self.assist.as_ref().map(|a| &a.form),
        }
    }

    pub(super) fn edit_form(&mut self) -> &mut Form {
        match &mut self.document {
            Document::Entry(form) => form,
            _ => {
                &mut self
                    .assist
                    .as_mut()
                    .expect("request controls require a form")
                    .form
            }
        }
    }

    pub(super) fn form_dirty(&self) -> &Dirty {
        self.assist.as_ref().map_or(&self.dirty, |a| &a.changed)
    }

    pub(super) fn focus_assertion(
        &mut self,
        target: TestTarget,
        test: Option<usize>,
        w: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Result<(), String> {
        let stale = "The assertion changed. Run the request again.";
        let TestTarget {
            entry,
            line,
            source,
            first,
        } = target;
        if self.dirty.get()
            || self.original.lines().nth(line).map(str::trim) != Some(source.as_str())
        {
            return Err(stale.into());
        }
        let (entries, spans) = hurlfile::parse_located(&self.original);
        let mut span = spans
            .iter()
            .find(|s| s.entry == entry && s.lines.contains(&line))
            .cloned()
            .ok_or(stale)?;
        let column = match span.part {
            Part::Asserts => 0,
            // Hurl reports the version first and the optional status on the same source line.
            Part::Response if first => 0,
            Part::Response | Part::ResponseHeaders | Part::ResponseBody => source.len(),
            _ => return Err(stale.into()),
        };
        if let Document::File(code) = &self.document {
            if test.is_none() || self.assist.is_some() {
                // Runner tests stay in their own tab. Link the source to its form instead.
                let target = if test.is_none() {
                    FieldTarget::Mark(column)
                } else {
                    FieldTarget::Section(false)
                };
                self.assist =
                    Assist::new(code.read(cx).value(), line, &entries, &spans, target, w, cx);
            }
            code.update(cx, |state, cx| {
                let position = lsp_types::Position::new(line as u32, 0);
                if test.is_none() {
                    // Scrolling is clamped until the newly opened file has painted.
                    let code = code.clone();
                    w.on_next_frame(move |w, _| {
                        w.on_next_frame(move |_, cx| {
                            code.update(cx, |state, cx| {
                                if state.cursor_position() == position
                                    && state.selected_range().is_empty()
                                {
                                    state.set_selected_range(state.selected_range(), cx);
                                }
                            });
                        });
                    });
                }
                state.set_cursor_position(position, w, cx);
            });
            self.results.linked_test = test.map(|test| (test, AssertionTarget::Source(line)));
            return Ok(());
        }
        let Document::Entry(form) = &mut self.document else {
            return Err("Open the request to reveal the assertion".into());
        };
        if form.entry.index != entry {
            return Err(stale.into());
        }
        // Blank editable rows are not serialized and have no source line.
        let row = span.row.unwrap_or(0);
        match span.part {
            Part::Asserts => {
                span.row = Some(
                    form.asserts
                        .iter()
                        .enumerate()
                        .filter(|(_, a)| !a.empty(cx))
                        .nth(row)
                        .ok_or(stale)?
                        .0,
                );
            }
            Part::ResponseHeaders => {
                span.row = Some(
                    form.pairs[9]
                        .iter()
                        .enumerate()
                        .filter(|(_, a)| !a.empty(cx))
                        .nth(row)
                        .ok_or(stale)?
                        .0,
                );
            }
            Part::Response => span.row = Some(usize::from(!first)),
            _ => {}
        };
        form.target(
            &span,
            &self.original,
            line,
            FieldTarget::Focus(column),
            w,
            cx,
        );
        self.results.linked_test = test.map(|test| {
            (
                test,
                AssertionTarget::Field(span.part, span.row.unwrap_or(0)),
            )
        });
        Ok(())
    }

    pub(super) fn test_outline(
        &self,
        vertical: bool,
        cx: &Context<Workspace>,
    ) -> Option<AnyElement> {
        let (line, target) = self.results.linked_test?;
        let output = self.results.output.clone()?;
        let response = self.results.panel.clone();
        let (part, row) = match target {
            AssertionTarget::Field(part, row) => (part, row),
            AssertionTarget::Source(source) => {
                let Document::File(code) = &self.document else {
                    return None;
                };
                let code = code.clone();
                return Some(assertion_outline(
                    output,
                    response,
                    line,
                    if self.assist.is_some() && !vertical {
                        LinkLayout::AcrossForm
                    } else {
                        LinkLayout::SideBySide
                    },
                    cx,
                    move |cx| {
                        let editor = code.read(cx);
                        Some(
                            editor
                                .row_bounds(source)?
                                .intersect(&editor.input_bounds())
                                .inset(px(1.)),
                        )
                    },
                ));
            }
        };
        let form = self.form()?;
        let panel = form.panel.clone();
        let table = form.scroll.clone();
        let status = if row == 0 {
            form.version.clone()
        } else {
            form.status.clone()
        };
        let body = form.expected.clone();
        Some(assertion_outline(
            output,
            response,
            line,
            if vertical {
                LinkLayout::Stacked
            } else {
                LinkLayout::SideBySide
            },
            cx,
            move |cx| {
                let target = match part {
                    Part::Response => status.read(cx).input_bounds(),
                    Part::ResponseBody => body.read(cx).input_bounds(),
                    _ => {
                        let mut item = table.bounds_for_item(row + 1)?;
                        item.origin += table.offset();
                        item.intersect(&table.bounds())
                    }
                };
                Some(target.intersect(&panel.bounds()).dilate(px(1.)))
            },
        ))
    }
}

enum LinkLayout {
    Stacked,
    SideBySide,
    AcrossForm,
}

fn assertion_outline(
    output: editor::Code,
    response: gpui_kit::ScrollHandle,
    line: usize,
    layout: LinkLayout,
    cx: &Context<Workspace>,
    target: impl Fn(&App) -> Option<Bounds<Pixels>> + 'static,
) -> AnyElement {
    let color = cx.theme().ring;
    canvas(
        |_, _, _| (),
        move |_, _, w, cx| {
            let output = output.read(cx);
            let Some(test) = output.row_bounds(line) else {
                return;
            };
            let Some(target) = target(cx) else { return };
            let panel = response.bounds();
            let test = test
                .intersect(&output.input_bounds())
                .intersect(&panel)
                .inset(px(1.));
            if test.size.height < px(3.) || target.size.height < px(3.) {
                return;
            }
            w.paint_quad(fill(test, color.opacity(0.08)).corner_radii(RADIUS));
            w.paint_quad(fill(target, color.opacity(0.08)).corner_radii(RADIUS));
            let corners = if matches!(layout, LinkLayout::Stacked) {
                // Route the link through the left margin, not across the editors.
                let x = panel.left() + px(3.);
                vec![
                    target.origin,
                    target.top_right(),
                    target.bottom_right(),
                    point(x + px(5.), target.bottom()),
                    point(x + px(5.), test.top()),
                    test.top_right(),
                    test.bottom_right(),
                    point(x, test.bottom()),
                    point(x, target.bottom() - px(6.)),
                    point(target.left(), target.bottom() - px(6.)),
                ]
            } else if matches!(layout, LinkLayout::AcrossForm) {
                // The form sits between the source and the tests. Go around its top edge.
                let left = target.right() + px(3.);
                let right = panel.left();
                let top = panel.top() + px(1.);
                vec![
                    target.origin,
                    point(left, target.top()),
                    point(left, top),
                    point(right + px(3.), top),
                    point(right + px(3.), test.top()),
                    test.top_right(),
                    test.bottom_right(),
                    point(right - px(3.), test.bottom()),
                    point(right - px(3.), top + px(6.)),
                    point(left + px(6.), top + px(6.)),
                    point(left + px(6.), target.bottom()),
                    target.bottom_left(),
                ]
            } else {
                let x = panel.left();
                let bend = if target.top() < test.top() {
                    px(3.)
                } else {
                    -px(3.)
                };
                vec![
                    target.origin,
                    point(x + bend, target.top()),
                    point(x + bend, test.top()),
                    test.top_right(),
                    test.bottom_right(),
                    point(x - bend, test.bottom()),
                    point(x - bend, target.bottom()),
                    target.bottom_left(),
                ]
            };
            match rounded_outline(&corners).build() {
                Ok(path) => w.paint_path(path, color),
                Err(error) => eprintln!("Cannot draw assertion outline: {error}"),
            }
        },
    )
    .absolute()
    .inset_0()
    .into_any_element()
}

impl Assist {
    pub fn outline(&self, code: &editor::Code, cx: &Context<Workspace>) -> AnyElement {
        let code = code.clone();
        let panel = self.form.panel.clone();
        let line = self.line;
        let color = cx.theme().ring;
        canvas(
            |_, _, _| (),
            move |bounds, _, w, cx| {
                let right = panel.bounds().inset(px(1.));
                let editor = code.read(cx);
                let row = editor
                    .row_bounds(line)
                    .map(|row| {
                        row.intersect(&editor.input_bounds())
                            .intersect(&bounds)
                            .inset(px(1.))
                    })
                    .filter(|row| row.size.height > px(1.));
                let mut corners =
                    vec![right.top_right(), right.bottom_right(), right.bottom_left()];
                if let Some(row) = row {
                    w.paint_quad(fill(row, color.opacity(0.08)).corner_radii(RADIUS));
                    let x = right.left();
                    let join = row.top().min(right.bottom() - px(6.)).max(right.top());
                    if row.bottom() > right.bottom() {
                        corners.pop();
                        corners.push(point(x - px(4.), right.bottom()));
                        corners.push(point(x - px(4.), row.bottom()));
                    } else {
                        corners.push(point(x, row.bottom()));
                    }
                    corners.extend([row.bottom_left(), row.origin]);
                    if row.top() > join {
                        corners.push(point(x - px(9.), row.top()));
                        corners.push(point(x - px(9.), join));
                    }
                    corners.push(point(x, join));
                }
                corners.push(right.origin);
                corners.dedup();
                match rounded_outline(&corners).build() {
                    Ok(path) => w.paint_path(path, color),
                    Err(error) => eprintln!("Cannot draw request outline: {error}"),
                }
            },
        )
        .absolute()
        .inset_0()
        .into_any_element()
    }

    pub(super) fn from_line(
        source: SharedString,
        line: usize,
        target: FieldTarget,
        w: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Option<Box<Self>> {
        let (entries, spans) = hurlfile::parse_located(&source);
        Self::new(source, line, &entries, &spans, target, w, cx)
    }

    fn new(
        source: SharedString,
        line: usize,
        entries: &[hurlfile::Entry],
        spans: &[SourceSpan],
        target: FieldTarget,
        w: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Option<Box<Self>> {
        let span = spans.iter().find(|s| s.lines.contains(&line))?;
        let entry = span.entry;
        let hints = editor::FormHints::from_entries(entries, entry);
        let changed = Dirty::default();
        let mut form = Form::new(entries[entry - 1].clone(), hints, &changed, w, cx);
        form.marked = form.target(span, &source, line, target, w, cx);
        Some(Box::new(Self {
            form,
            linked: !matches!(target, FieldTarget::Section(false)),
            source,
            spans: spans.iter().filter(|s| s.entry == entry).cloned().collect(),
            line,
            changed,
            error: None,
        }))
    }
}

#[derive(Clone, Copy)]
pub(super) enum FieldTarget {
    Section(bool),
    Focus(usize),
    Mark(usize),
}

impl Form {
    fn target(
        &mut self,
        span: &SourceSpan,
        source: &str,
        line: usize,
        target: FieldTarget,
        w: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Option<gpui_kit::EntityId> {
        let form = self;
        form.section = match span.part {
            Part::Request | Part::Query => 0,
            Part::Headers => 1,
            Part::Cookies => 2,
            Part::Auth => 3,
            Part::Body => 4,
            Part::Form => 5,
            Part::Multipart => 6,
            Part::Captures => 7,
            Part::Response | Part::Asserts | Part::ResponseBody => 8,
            Part::ResponseHeaders => 9,
            Part::Options => 10,
            Part::Docs => 11,
        };
        let row = span.row.unwrap_or(0);
        form.scroll.scroll_to_item(row + 1);
        if span.part == Part::ResponseBody {
            form.panel.scroll_to_bottom();
        } else {
            form.panel.set_offset(Default::default());
        }
        let column = match target {
            FieldTarget::Section(_) => return None,
            FieldTarget::Focus(column) | FieldTarget::Mark(column) => column,
        };
        let focus = matches!(target, FieldTarget::Focus(_));
        let raw = source.split('\n').nth(line).expect("located source line");
        let column = column
            .saturating_sub(raw.len() - raw.trim_start_matches([' ', '\t', '\u{feff}']).len());
        let input = match span.part {
            Part::Request if column < form.entry.method.len() => Some(&form.method),
            Part::Request => Some(&form.url),
            Part::Response if column < form.entry.version.len() => Some(&form.version),
            Part::Response => Some(&form.status),
            Part::Asserts => {
                let a = form.asserts.get(row)?;
                let query = a.query.read(cx).text().len();
                let end = query + 1 + a.predicate.read(cx).text().len();
                if span.row.is_none() || (line == span.lines.start && column <= query) {
                    Some(&a.query)
                } else if line == span.lines.start && column <= end {
                    Some(&a.predicate)
                } else {
                    if focus {
                        a.value.update(cx, |state, cx| state.focus(w, cx));
                    }
                    return Some(a.value.entity_id());
                }
            }
            Part::Body | Part::ResponseBody | Part::Docs => {
                let code = match span.part {
                    Part::Body => &form.body,
                    Part::Docs => &form.docs,
                    _ => &form.expected,
                };
                let mut line = if span.part == Part::Docs {
                    row
                } else {
                    line - span.lines.start
                };
                if span.part == Part::Body
                    && (form.entry.body.fenced
                        || matches!(form.entry.body.mode.as_str(), "text" | "graphql"))
                {
                    line = line.saturating_sub(1);
                }
                code.update(cx, |state, cx| {
                    let text = state.text();
                    let pos = text.line_start_offset(line.min(text.lines_len().saturating_sub(1)));
                    state.set_selected_range(pos..pos, cx);
                    if focus {
                        state.focus(w, cx);
                    }
                });
                return Some(code.entity_id());
            }
            _ => form.pairs[form.section].get(row).map(|p| {
                if span.row.is_some()
                    && line == span.lines.start
                    && column < p.name.read(cx).value().len()
                {
                    &p.name
                } else {
                    &p.value
                }
            }),
        };
        let input = input?;
        if focus {
            input.update(cx, |field, cx| field.focus(w, cx));
        }
        Some(input.entity_id())
    }
}

impl Assist {
    fn sync(
        &mut self,
        code: &editor::Code,
        w: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Result<(), String> {
        if code.read(cx).value() != self.source {
            return Err("The raw text changed. Reopen the request from its line.".into());
        }
        let entry = self.form.read(&editor::Inputs::live(cx))?;
        let (next, line) = hurlfile::edit_draft(&self.source, &entry)?;
        if next == self.source.as_ref() {
            return Ok(());
        }
        // Keep the editor's undo stack and scroll position intact.
        let (range, replacement) = super::edits::text_change(&self.source, &next);
        code.update(cx, |state, cx| {
            state.set_selected_range(range, cx);
            state.replace(replacement.to_owned(), w, cx);
        });
        self.source = next.into();
        self.spans.clear();
        self.line = line;
        self.form.marked = None;
        Ok(())
    }
}

impl Workspace {
    pub(super) fn go_to_test(
        &mut self,
        index: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.save_tab(self.active, w, cx)?;
        let tab = &mut self.tabs[self.active];
        let results = &tab.results;
        let report = &results.reports[&results.selected];
        let (entry, position, check) = results
            .entries()
            .iter()
            .flat_map(|entry| {
                entry["asserts"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .enumerate()
                    .map(move |(i, check)| (entry, i, check))
            })
            .nth(index)
            .ok_or("Test not found")?;
        let entry = entry["index"].as_u64().ok_or("Missing request number")? as usize;
        let line = check["line"]
            .as_u64()
            .and_then(|n| n.checked_sub(1))
            .ok_or("Missing assertion line")? as usize;
        let source = check["source"]
            .as_str()
            .ok_or("Missing assertion source")?
            .to_owned();
        let target = TestTarget {
            entry,
            line,
            source,
            first: position == 0,
        };
        if matches!(&tab.document, Document::File(_))
            || matches!(&tab.document, Document::Entry(form) if form.entry.index == entry)
        {
            return tab.focus_assertion(target, Some(results.test_lines[index]), w, cx);
        }
        let path = report["file"].as_str().ok_or("Missing request file")?;
        let row = Row {
            root: tab.root.clone(),
            missing: false,
            path: path.into(),
            target: if matches!(tab.document, Document::Runner) {
                Target::File
            } else {
                Target::Entry(entry)
            },
            text: basename(path).into(),
            method: None,
            depth: Path::new(path).components().count() - Path::new(&tab.root).components().count()
                + 1,
        };
        self.selected = Some(row.clone());
        self.open_file(row, OpenAction::Assertion(target), w, cx);
        Ok(())
    }

    pub(super) fn assist_click(
        &mut self,
        event: &MouseUpEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.button != MouseButton::Left
            || event.click_count != 1
            || event.modifiers.alt
            || event.modifiers.shift
        {
            return;
        }
        self.tabs[self.active].assist_at(Some(event.position), w, cx);
    }

    // Observe the resolved movement after GPUI has moved the caret, not edits or test jumps.
    pub(super) fn assist_navigation(
        &mut self,
        event: &KeystrokeEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event
            .action
            .as_ref()
            .is_some_and(|action| action.name().starts_with("input::Move"))
            && let Some(tab) = self.tabs.get_mut(self.active)
        {
            tab.assist_at(None, w, cx);
        }
    }

    pub(super) fn sync_assists(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        for tab in &mut self.tabs {
            if let Document::File(code) = &tab.document
                && let Some(assist) = &mut tab.assist
                && assist.changed.get()
            {
                assist.changed.set(false);
                tab.dirty.set(true);
                assist.error = assist.sync(code, w, cx).err();
                cx.notify();
            }
        }
    }
}
