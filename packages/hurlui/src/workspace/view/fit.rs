use super::{Cx, Form, TREE_INDENT, Workspace, editor, longest_line};
use gpui_kit::base::{ResizeHandleState, TestSupportExt};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::resizable::{
    ResizablePanelGroup, ResizableState, h_resizable, resize_handle_appearance, v_resizable,
};
use gpui_kit::prelude::{InteractiveElement, ParentElement, StatefulInteractiveElement, Styled};
use gpui_kit::{App, ClickEvent, Entity, FontWeight, IntoElement, Pixels, Window, div, px};
use std::rc::Rc;

#[derive(Clone, Copy)]
pub(super) enum Fit {
    Sidebar,
    Variables,
    File { preferred: Pixels, width: Pixels },
    Content { min_height: Pixels },
}

impl Fit {
    fn size(self, ui: &Workspace, vertical: bool, current: Pixels, w: &Window, cx: &App) -> Pixels {
        let min_height = match self {
            Self::Sidebar => return tree_width(ui, w, cx).ceil(),
            Self::Variables => {
                let files = ui.variable_files();
                if vertical {
                    return px(92.) + px(35.) * files.len();
                }
                let width =
                    |s: &str| text_width(s, w.rem_size() * 0.875, FontWeight::NORMAL, w, cx);
                let mut name = px(0.);
                let mut path = px(0.);
                for file in files.keys() {
                    name = name.max(width(super::basename(file)) + px(24.));
                    if let Some(parent) = std::path::Path::new(file).parent() {
                        path = path.max(width(&parent.to_string_lossy()));
                    }
                }
                // Name takes 29%; Path shares the rest with Scope, Actions and gaps.
                return px(40.)
                    + (name / 0.29).max((path + super::variables::SCOPE_WIDTH + px(84.)) / 0.71);
            }
            Self::File { width, .. } => return width,
            Self::Content { min_height } => min_height,
        };
        let tab = &ui.tabs[ui.active];
        if let Some(form) = tab.form() {
            return if vertical {
                form_height(form, cx).max(min_height)
            } else {
                form_width(form, tab.assist.is_some(), w, cx)
            };
        }
        let results = &tab.results;
        if !vertical {
            return runner_width(ui, w, cx);
        }
        if results.folder_rows.is_empty() {
            return min_height;
        }
        let list = results.folder_scroll.0.borrow();
        let header = current.max(min_height) - list.base_handle.bounds().size.height;
        header + super::FOLDER_ROW_HEIGHT * results.folder_rows.len()
    }
}

fn save_width(ui: &mut Workspace, state: &Entity<ResizableState>, _: &mut Window, cx: &mut Cx) {
    if ui.sidebar
        && let Some(width) = state.read(cx).sizes().first()
    {
        ui.settings.sidebar_width = Some(f32::from(*width));
        ui.persist();
        cx.notify();
    }
}

pub(super) fn split(
    id: &'static str,
    vertical: bool,
    fit: Fit,
    w: &mut Window,
    cx: &mut Cx,
) -> ResizablePanelGroup {
    let key = match fit {
        Fit::File { preferred, .. } => f32::from(preferred) as usize,
        _ => 0,
    };
    let state = w.use_keyed_state((id, key), cx, |_, _| ResizableState::default());
    let mut group = if vertical {
        v_resizable(id)
    } else {
        h_resizable(id)
    };
    if matches!(fit, Fit::Sidebar) {
        group = group.on_resize(cx.listener(save_width));
    }
    let appearance = resize_handle_appearance();
    let workspace = cx.entity().downgrade();
    group
        .with_state(&state)
        .with_handle_appearance(Rc::new(move |handle, w, cx| {
            // The sidebar draws its own divider with an opening at the selected row.
            let line = if matches!(fit, Fit::Sidebar) && handle.state() == ResizeHandleState::Idle {
                None
            } else {
                appearance(handle, w, cx)
            };
            let workspace = workspace.clone();
            let state = state.clone();
            Some(
                div()
                    .id(format!("fit-{id}"))
                    .test_support()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .children(line)
                    .on_click(move |event: &ClickEvent, w, cx| {
                        if event.click_count() != 2 {
                            return;
                        }
                        let _ = workspace.update(cx, |ui, cx| {
                            let size = fit.size(ui, vertical, state.read(cx).sizes()[0], w, cx);
                            state.update(cx, |s, cx| s.resize_panel(0, size, w, cx));
                            if matches!(fit, Fit::Sidebar) {
                                save_width(ui, &state, w, cx);
                            }
                        });
                    })
                    .into_any_element(),
            )
        }))
}

fn text_width(text: &str, size: Pixels, weight: FontWeight, w: &Window, cx: &App) -> Pixels {
    let mut style = w.text_style();
    style.font_family = cx.theme().font_family.clone();
    style.font_weight = weight;
    w.text_system()
        .shape_line(
            text.to_owned().into(),
            size,
            &[style.to_run(text.len())],
            None,
        )
        .width
}

fn badge_width(label: &str, w: &Window, cx: &App) -> Pixels {
    text_width(label, px(11.), FontWeight::BOLD, w, cx) + px(12.)
}

fn tree_width(ui: &Workspace, w: &Window, cx: &App) -> Pixels {
    // Include rows outside the virtual list's viewport, but not collapsed or filtered rows.
    ui.rows
        .iter()
        .map(|row| {
            let weight = if row.depth == 0 {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::NORMAL
            };
            let icon = match &row.method {
                Some(method) => badge_width(method, w, cx).min(px(80.)) + px(6.),
                None => TREE_INDENT * 2. + px(4.),
            };
            // Sidebar padding, scrollbar, border and row padding.
            px(27.)
                + TREE_INDENT * row.depth
                + icon
                + text_width(&row.text, w.rem_size() * 0.875, weight, w, cx)
        })
        .max()
        .unwrap_or_default()
}

fn runner_width(ui: &Workspace, w: &Window, cx: &App) -> Pixels {
    let tab = &ui.tabs[ui.active];
    let results = &tab.results;
    let small = w.rem_size() * 0.75;
    let width = results
        .folder_rows
        .iter()
        .map(|row| {
            let report = results.reports.get(&row.file);
            if let Some(request) = &row.request {
                let mut width = px(40.)
                    + super::FOLDER_OPEN_SIZE
                    + badge_width(&request.method, w, cx).min(px(80.))
                    + text_width(&request.label, small, FontWeight::NORMAL, w, cx);
                if let Some((entry, call)) = request.exchange
                    && let Some(report) = report
                {
                    let status =
                        report["entries"][entry]["calls"][call]["response"]["status"].as_u64();
                    let label = status.map_or_else(|| "No response".to_owned(), |s| s.to_string());
                    width += px(8.) + badge_width(&label, w, cx);
                }
                width
            } else {
                let mut width = px(16.)
                    + super::FILE_STATUS_WIDTH
                    + text_width(
                        &results.files[row.file],
                        w.rem_size() * 0.875,
                        FontWeight::NORMAL,
                        w,
                        cx,
                    );
                if let Some(report) = report {
                    width += px(8.)
                        + text_width(
                            &format!("{} ms", report["durationMs"]),
                            small,
                            FontWeight::NORMAL,
                            w,
                            cx,
                        );
                }
                let missing = ui.runner_file_missing(tab, row.file);
                if !missing {
                    width += px(8.) + super::FOLDER_OPEN_SIZE;
                }
                if report.is_some() || missing {
                    width += px(8.) + super::FOLDER_OPEN_SIZE;
                }
                width
            }
        })
        .max()
        .unwrap_or_default();
    width + px(24.)
}

fn form_width(form: &Form, assisted: bool, w: &Window, cx: &App) -> Pixels {
    let field = |input: &editor::Field| {
        text_width(
            &input.read(cx).value(),
            w.rem_size() * 0.875,
            FontWeight::NORMAL,
            w,
            cx,
        ) + px(20.)
    };
    let code = |input: &editor::Code| {
        let state = input.read(cx);
        longest_line(&state.value(), state.indent_tab_size().tab_size, w, cx)
            + state.text_origin_offset().unwrap_or(px(46.))
            + px(34.)
    };
    let content = match form.section {
        4 => code(&form.body),
        11 => code(&form.docs),
        8 => {
            // The query gets 44% of the row; the other two inputs split the remaining 56%.
            let mut width = code(&form.expected).max(px(362.));
            for row in &form.asserts {
                let query = (field(&row.query) + px(24.)) / 0.44;
                let value = row
                    .value
                    .read(cx)
                    .value()
                    .lines()
                    .map(|line| {
                        text_width(line, w.rem_size() * 0.875, FontWeight::NORMAL, w, cx) + px(20.)
                    })
                    .max()
                    .unwrap_or_default();
                let other = (field(&row.predicate) + px(24.)).max(value) / 0.28;
                width = width.max(query.max(other) + px(44.));
            }
            width
        }
        i => {
            let mut column = px(80.);
            for pair in &form.pairs[i] {
                let name = field(&pair.name) + if matches!(i, 0 | 10) { px(24.) } else { px(0.) };
                let value = field(&pair.value)
                    + if matches!(i, 0 | 7 | 10) {
                        px(24.)
                    } else {
                        px(0.)
                    };
                column = column.max(name).max(value);
            }
            column * 2. + px(40.)
        }
    };
    let header = if assisted {
        field(&form.url) + px(156.)
    } else {
        px(0.)
    };
    content.max(header) + px(24.)
}

fn form_height(form: &Form, cx: &App) -> Pixels {
    let height = form.panel.bounds().size.height + form.panel.max_offset().y;
    let editor_delta = |code: &editor::Code| {
        let state = code.read(cx);
        let lines = state.display_map().display_row_count().max(1);
        state.line_height().unwrap_or(px(20.)) * lines + px(16.) - state.input_bounds().size.height
    };
    let table_delta = |rows| {
        let table = &form.scroll;
        let bottom = table
            .bounds_for_item(rows)
            .map_or(table.bounds().bottom(), |item| item.bottom());
        bottom - table.bounds().bottom()
    };
    match form.section {
        4 => height + editor_delta(&form.body),
        11 => height + editor_delta(&form.docs),
        // Asserts shares its remaining height equally with the expected body.
        8 => height + table_delta(form.asserts.len()).max(editor_delta(&form.expected)) * 2.,
        i => height + table_delta(form.pairs[i].len()),
    }
}
