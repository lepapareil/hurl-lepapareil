use super::{Dirty, Document, Form, Tab, Workspace, editor};
use gpui_kit::component::input::{InputHitArea, RopeExt};
use gpui_kit::{
    Context, Hsla, IntoElement, MouseButton, MouseUpEvent, PathBuilder, Pixels, Point,
    ScrollHandle, SharedString, Styled, Window, canvas, fill, point, px,
};
use hurlui_core::hurlfile::{self, Part, SourceSpan};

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
    pub source: SharedString,
    pub line: usize,
    pub scroll: ScrollHandle,
    pub panel: ScrollHandle,
    pub error: Option<String>,
    pub changed: Dirty,
}

impl Tab {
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
}

impl Assist {
    pub fn outline(&self, code: &editor::Code, color: Hsla) -> impl IntoElement {
        let code = code.clone();
        let panel = self.panel.clone();
        let line = self.line;
        canvas(
            |_, _, _| (),
            move |bounds, _, w, cx| {
                let right = panel.bounds().inset(px(1.));
                let mut corners =
                    vec![right.top_right(), right.bottom_right(), right.bottom_left()];
                let editor = code.read(cx);
                if let Some(row) = editor
                    .row_bounds(line)
                    .map(|row| {
                        row.intersect(&editor.input_bounds())
                            .intersect(&bounds)
                            .inset(px(1.))
                    })
                    .filter(|row| row.size.height > px(1.))
                {
                    w.paint_quad(fill(row, color.opacity(0.08)).corner_radii(RADIUS));
                    let x = right.left();
                    if row.bottom() > right.bottom() {
                        corners.pop();
                        corners.push(point(x - px(4.), right.bottom()));
                        corners.push(point(x - px(4.), row.bottom()));
                    } else {
                        corners.push(point(x, row.bottom()));
                    }
                    corners.extend([row.bottom_left(), row.origin]);
                    let join = row.top().min(right.bottom() - px(6.)).max(right.top());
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
    }

    pub(super) fn from_line(
        source: SharedString,
        line: usize,
        column: Option<usize>,
        w: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Option<Box<Self>> {
        let (entries, spans) = hurlfile::parse_located(&source);
        let span = spans.iter().find(|s| s.lines.contains(&line))?;
        let hints = editor::FormHints::from_entries(&entries, span.entry);
        let changed = Dirty::default();
        let form = Form::new(entries[span.entry - 1].clone(), hints, &changed, w, cx);
        let mut assist = Self {
            form,
            source,
            line,
            changed,
            scroll: ScrollHandle::new(),
            panel: ScrollHandle::new(),
            error: None,
        };
        assist.target(span, column, w, cx);
        Some(Box::new(assist))
    }

    fn target(
        &mut self,
        span: &SourceSpan,
        column: Option<usize>,
        w: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        let form = &mut self.form;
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
        self.scroll.scroll_to_item(row + 1);
        if span.part == Part::ResponseBody {
            self.panel.scroll_to_bottom();
        }
        let Some(column) = column else { return };
        let raw = self
            .source
            .split('\n')
            .nth(self.line)
            .expect("located source line");
        let column = column
            .saturating_sub(raw.len() - raw.trim_start_matches([' ', '\t', '\u{feff}']).len());
        let input = match span.part {
            Part::Request if column < form.entry.method.len() => Some(&form.method),
            Part::Request => Some(&form.url),
            Part::Response if column < form.entry.version.len() => Some(&form.version),
            Part::Response => Some(&form.status),
            Part::Asserts => form.asserts.get(row).and_then(|a| {
                let assertion = &form.entry.asserts[row];
                let end = assertion.query.len() + 1 + assertion.predicate.len();
                if span.row.is_none()
                    || (self.line == span.lines.start && column <= assertion.query.len())
                {
                    Some(&a.query)
                } else if self.line == span.lines.start && column <= end {
                    Some(&a.predicate)
                } else {
                    a.value.update(cx, |state, cx| state.focus(w, cx));
                    None
                }
            }),
            Part::Body | Part::ResponseBody | Part::Docs => {
                let code = match span.part {
                    Part::Body => &form.body,
                    Part::Docs => &form.docs,
                    _ => &form.expected,
                };
                let mut line = if span.part == Part::Docs {
                    row
                } else {
                    self.line - span.lines.start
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
                    state.focus(w, cx);
                });
                None
            }
            _ => form.pairs[form.section].get(row).map(|p| {
                if span.row.is_some()
                    && self.line == span.lines.start
                    && column < p.name.read(cx).value().len()
                {
                    &p.name
                } else {
                    &p.value
                }
            }),
        };
        if let Some(input) = input {
            input.update(cx, |field, cx| field.focus(w, cx));
        }
    }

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
        // Keep the editor's undo stack, folds and scroll position intact.
        let (range, replacement) = super::edits::text_change(&self.source, &next);
        code.update(cx, |state, cx| {
            state.set_selected_range(range, cx);
            state.replace(replacement.to_owned(), w, cx);
        });
        self.source = next.into();
        self.line = line;
        Ok(())
    }
}

impl Workspace {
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
        let tab = &mut self.tabs[self.active];
        let Document::File(code) = &tab.document else {
            return;
        };
        let state = code.read(cx);
        if !tab.assist_enabled
            || !state.selected_range().is_empty()
            || tab.assist.as_ref().is_some_and(|a| a.error.is_some())
        {
            return;
        }
        let Some(hit) = state.hit_test(event.position) else {
            return;
        };
        let Some(line) = hit.row else { return };
        let InputHitArea::Text { offset, .. } = hit.area else {
            return;
        };
        if hit.spacer
            || !state
                .row_bounds(line)
                .is_some_and(|bounds| bounds.contains(&event.position))
        {
            return;
        }
        // Clicking the linked line again leaves the caret in the raw editor.
        if tab.assist.as_ref().is_some_and(|a| a.line == line) {
            return;
        }
        let column = offset.saturating_sub(state.text().line_start_offset(line));
        tab.assist = Assist::from_line(state.value(), line, Some(column), w, cx);
        cx.notify();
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
