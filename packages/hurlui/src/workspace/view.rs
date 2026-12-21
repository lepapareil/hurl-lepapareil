mod fit;
mod folders;
mod variables;

use self::fit::Fit;
use super::{
    ChangeTheme, CloseTab, CopyPath, CopyQuery, Document, FileFilter, FindHurlFolders, FindRequest,
    FindSource, Open, OpenAction, Operation, Preferences, Row, RunMode, Save, SendRequest,
    ShowCommands, StopRun, Target, ToggleLayout, ToggleSidebar, Workspace, basename, editor,
};
use crate::editor::{Dirty, Form, Pair, SECTIONS};
use crate::results::{self, PANES, Pane, Preview, Results};
use gpui_kit::assets::IconName;
use gpui_kit::base::{TestSupportExt, Transition, transition};
use gpui_kit::component::button::{
    Button, ButtonCustomVariant, ButtonGroup, ButtonVariant, ButtonVariants,
};
use gpui_kit::component::command::{Command, CommandItem, CommandState};
use gpui_kit::component::dialog::{Cancel, Confirm, DialogEntrance, DialogFooter};
use gpui_kit::component::input::{
    Editor, Enter, GutterColumn, IndentInline, Input, InputHitArea, Redo, RopeExt, Textarea,
    TextareaState, Undo,
};
use gpui_kit::component::label::Label;
use gpui_kit::component::list::ListItem;
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::resizable::resizable_panel;
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use gpui_kit::component::text::TextView;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::tree::tree;
use gpui_kit::component::{
    ActiveTheme, Disableable, Icon, Selectable, Sizable, TitleBar, WindowExt,
};
use gpui_kit::prelude::{
    FluentBuilder, InteractiveElement, ParentElement, StatefulInteractiveElement, Styled,
};
use gpui_kit::{
    Action, Anchor, Animation, AnimationExt, App, AppContext, BoxShadow, ClickEvent, ClipboardItem,
    ContentMask, Context, Div, ElementId, EntityId, Focusable, FontWeight, Hsla, IntoElement,
    MouseButton, MouseMoveEvent, Pixels, Point, Render, SharedString, StyledImage, TextAlign,
    Window, canvas, div, img, point, px, relative, rgb, uniform_list,
};
use hurlui_core::{
    collection,
    hurlfile::{self, Entry},
    options, runner,
};
use std::rc::Rc;

type Cx<'a> = Context<'a, Workspace>;
type Outcome = Result<(), String>;
const TREE_INDENT: Pixels = px(16.);
const EMPTY_FOLDER_HINT: &str =
    "Add at least one .hurl file to this folder or a subfolder to run it.";
const FOLDER_ROW_HEIGHT: Pixels = px(36.);
const FOLDER_OPEN_SIZE: Pixels = px(20.);
const FILE_STATUS_WIDTH: Pixels = px(76.);
const FRAME_INSET: Pixels = px(5.);
const TAB_NAV_WIDTH: Pixels = px(56.);

struct DragLabel {
    text: String,
    offset_y: Pixels,
}

struct DragTab(Dirty);

fn tab_drop_zone(slot: usize, after: bool, cx: &Cx) -> Div {
    // The two halves of a gap share the same centre, not two adjacent borders.
    let marker = div()
        .absolute()
        // GPUI evaluates group_drag_over only for children with a hitbox.
        .cursor_grabbing()
        .top_0()
        .bottom_0()
        .w(px(2.))
        .when(after, |d| d.right(-px(1.)))
        .when(!after, |d| d.left(-px(1.)))
        .group_drag_over::<DragTab>("tab-drop", |d| d.bg(cx.theme().ring));
    div()
        .group("tab-drop")
        .cursor_grabbing()
        .h_full()
        .flex_1()
        .child(marker)
        .on_drop(cx.listener(move |ui, source: &DragTab, _, cx| {
            ui.move_tab(&source.0, slot);
            cx.notify();
        }))
}

fn tab_navigation(active: usize, count: usize, cx: &Cx) -> Div {
    let arrow = |id, icon, label, target: Option<usize>| {
        tool(id, icon, label, cx, move |ui, _, _| {
            if let Some(index) = target {
                ui.active = index;
                ui.sync_selection();
            }
            Ok(())
        })
        .xsmall()
        .disable_if(target.is_none())
    };
    line()
        .flex_none()
        .w(TAB_NAV_WIDTH)
        .h_full()
        .justify_center()
        .bg(cx.theme().sidebar)
        .border_b_1()
        .border_color(cx.theme().ring.opacity(0.65))
        .shadow(vec![
            BoxShadow::new(-px(3.), px(0.), rgb(0x111827).opacity(0.2).into()).blur_radius(px(6.)),
        ])
        .child(arrow(
            "tab-left",
            IconName::ChevronLeft,
            "Tab to the left",
            (active + 1 < count).then_some(active + 1),
        ))
        .child(arrow(
            "tab-right",
            IconName::ChevronRight,
            "Tab to the right",
            active.checked_sub(1),
        ))
}

impl Render for DragLabel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .relative()
            .top(self.offset_y)
            .rounded_md()
            .p_2()
            .bg(cx.theme().sidebar)
            .text_color(cx.theme().foreground)
            .child(self.text.clone())
    }
}

fn line() -> Div {
    div().flex().items_center().gap_1().min_w_0()
}
fn column() -> Div {
    div().flex().flex_col().min_h_0().min_w_0().gap_2()
}

fn clickable(id: impl Into<ElementId>) -> Button {
    Button::new(id).cursor_pointer()
}

trait ButtonState {
    fn disable_if(self, disabled: bool) -> Self;
}

impl ButtonState for Button {
    fn disable_if(self, disabled: bool) -> Self {
        self.when(disabled, |b| b.disabled(true).cursor_default())
    }
}

fn dialog_footer(
    label: &'static str,
    cancel: bool,
    variant: ButtonVariant,
    cx: &App,
) -> DialogFooter {
    // Dispatch inside this dialog even if a picker or the editor still has focus.
    let anchor = cx.focus_handle();
    DialogFooter::new()
        .child(div().absolute().size_0().track_focus(&anchor))
        .when(cancel, |footer| {
            let anchor = anchor.clone();
            footer.child(
                clickable("cancel")
                    .label("Cancel")
                    .on_click(move |_, w, cx| {
                        anchor.dispatch_action(&Cancel, w, cx);
                    }),
            )
        })
        .child(
            clickable("ok")
                .label(label)
                .with_variant(variant)
                .on_click(move |_, w, cx| {
                    anchor.dispatch_action(&Confirm { secondary: false }, w, cx);
                }),
        )
}

pub(super) fn confirm_footer(label: &'static str, cx: &App) -> DialogFooter {
    dialog_footer(label, true, ButtonVariant::Primary, cx)
}

fn action(
    id: impl Into<ElementId>,
    cx: &Cx,
    f: impl Fn(&mut Workspace, &mut Window, &mut Cx) -> Outcome + 'static,
) -> Button {
    clickable(id)
        .small()
        .on_click(cx.listener(move |ui, _, window, cx| {
            ui.perform(window, cx, &f);
        }))
}

fn button(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    cx: &Cx,
    f: impl Fn(&mut Workspace, &mut Window, &mut Cx) -> Outcome + 'static,
) -> Button {
    action(id, cx, f).label(text)
}

fn tab_button(button: Button, selected: bool, cx: &App) -> Button {
    button
        .compact()
        .aria_selected(selected)
        .selected(selected)
        .when(selected, |button| {
            button.custom(ButtonCustomVariant::new(cx).active(cx.theme().ring.opacity(0.14)))
        })
}

fn tool(
    id: impl Into<ElementId>,
    icon: IconName,
    label: &'static str,
    cx: &Cx,
    f: impl Fn(&mut Workspace, &mut Window, &mut Cx) -> Outcome + 'static,
) -> Button {
    action(id, cx, f)
        .ghost()
        .icon(icon)
        .tooltip(label)
        .accessibility_label(label)
}

fn missing_hint(path: &str, folder: bool) -> String {
    let kind = if folder { "Folder" } else { "File" };
    format!("{kind} no longer exists at the expected location: {path}")
}

fn missing_item(
    id: (&'static str, usize),
    label: String,
    hint: String,
    cx: &App,
    remove: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    let tooltip = format!("{hint}. Remove from history");
    line()
        .group("missing-item")
        .w_full()
        .cursor_default()
        .text_color(cx.theme().muted_foreground)
        .child(
            div()
                .id(("missing-name", id.1))
                .test_support()
                .aria_label(label.clone())
                .flex_1()
                .truncate()
                .line_through()
                .tooltip(move |w, cx| Tooltip::new(hint.clone()).build(w, cx))
                .child(label),
        )
        .child(
            div()
                .flex_none()
                .invisible()
                .group_hover("missing-item", |d| d.visible())
                .child(
                    clickable(id)
                        .ghost()
                        .xsmall()
                        .icon(IconName::X)
                        .accessibility_label(tooltip.clone())
                        .tooltip(tooltip)
                        .on_click(remove),
                ),
        )
}

fn run_button(id: impl Into<ElementId>, label: &'static str, cx: &App) -> Button {
    clickable(id)
        .icon(IconName::Play)
        .tooltip(label)
        .accessibility_label(label)
        .custom(
            ButtonCustomVariant::new(cx)
                .hover(cx.theme().success)
                .hover_foreground(cx.theme().background)
                .active(cx.theme().success.opacity(0.7)),
        )
        .xsmall()
        .size_full()
}

fn status_dot(color: Hsla) -> Div {
    div().size(px(9.)).rounded_full().bg(color)
}

fn tab_dot(color: Hsla, pulse: bool, cx: &App) -> impl IntoElement + use<> {
    let dot = status_dot(color);
    let duration = cx.theme().motion.duration_slow * 5;
    if pulse && !duration.is_zero() {
        dot.with_animation(
            "status-pulse",
            Animation::new(duration)
                .repeat()
                .with_easing(gpui_kit::bounce(gpui_kit::ease_in_out)),
            |dot, progress| dot.opacity(1. - 0.6 * progress),
        )
        .into_any_element()
    } else {
        dot.into_any_element()
    }
}

fn missing_dot(i: usize, hint: String, opacity: f32, cx: &App) -> impl IntoElement + use<> {
    div()
        .id(("missing-dot", i))
        .test_support()
        .size(TREE_INDENT)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .child(status_dot(cx.theme().yellow_light.opacity(opacity)))
        .tooltip(move |w, cx| Tooltip::new(hint.clone()).build(w, cx))
}

#[derive(Default)]
struct StatusState {
    hovered: bool,
    hold: Option<gpui_kit::Task<()>>,
}

fn tab_status(
    i: usize,
    passed: bool,
    hint: String,
    w: &mut Window,
    cx: &mut Cx,
) -> impl IntoElement {
    let tone = if passed {
        BadgeTone::Success
    } else {
        BadgeTone::Failure
    };
    let state = w.use_keyed_state(("status-hover", i), cx, |_, _| StatusState::default());
    let dot = tab_dot(tone.color(cx), state.read(cx).hovered, cx);
    const HOLD_MS: u64 = 500;
    let tooltip = format!("{hint}. Hold for {HOLD_MS} ms to clear results.");
    let hover = state.clone();
    let release = {
        let state = state.clone();
        move |_: &gpui_kit::MouseUpEvent, _: &mut Window, cx: &mut App| {
            state.update(cx, |state, _| state.hold = None);
        }
    };
    div()
        .id(("tab-status", i))
        .test_support()
        .aria_label(hint)
        .cursor_pointer()
        .flex_none()
        .size(px(17.))
        .flex()
        .items_center()
        .justify_center()
        .child(dot)
        .tooltip(move |w, cx| Tooltip::new(tooltip.clone()).build(w, cx))
        .on_hover(move |inside, _, cx| {
            hover.update(cx, |state, cx| {
                state.hovered = *inside;
                if !inside {
                    state.hold = None;
                }
                cx.notify();
            });
        })
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |ui, _, w, cx| {
                cx.stop_propagation();
                let id = ui.tabs[i].dirty.clone();
                let timer = cx
                    .background_executor()
                    .timer(std::time::Duration::from_millis(HOLD_MS));
                let hold = cx.spawn_in(w, async move |this, cx| {
                    timer.await;
                    let _ = this.update_in(cx, |ui, w, cx| {
                        if ui.tabs.get(i).is_some_and(|tab| {
                            tab.dirty.same_document(&id) && tab.results.test_status().is_some()
                        }) {
                            ui.perform(w, cx, |ui, _, _| ui.clear_results(i));
                        }
                    });
                });
                state.update(cx, |state, _| state.hold = Some(hold));
            }),
        )
        .on_mouse_up(MouseButton::Left, release.clone())
        .on_mouse_up_out(MouseButton::Left, release)
}

impl RunMode {
    fn icon(self) -> IconName {
        match self {
            Self::Sequential => IconName::ListOrdered,
            Self::Parallel => IconName::Split,
        }
    }
}

fn runner_mode_switch(selected: RunMode, disabled: bool, cx: &Cx) -> ButtonGroup {
    ButtonGroup::new("runner-mode").children(
        [
            ("runner-sequential", "Sequential mode", RunMode::Sequential),
            ("runner-parallel", "Parallel mode", RunMode::Parallel),
        ]
        .map(|(id, label, mode)| {
            mode_button(id, mode == selected, cx)
                .disable_if(disabled)
                .icon(mode.icon())
                .tooltip(label)
                .accessibility_label(label)
                .on_click(cx.listener(move |ui, _, _, cx| {
                    ui.tabs[ui.active].run_mode = mode;
                    cx.notify();
                }))
        }),
    )
}

fn mode_button(id: impl Into<ElementId>, selected: bool, cx: &Cx) -> Button {
    clickable(id)
        .selected(selected)
        .aria_selected(selected)
        .when(selected, |b| b.bg(cx.theme().ring.opacity(0.14)))
}

#[derive(Clone, Copy)]
enum GutterAction {
    Run,
    Assertion,
}

fn gutter_actions(
    code: &editor::Code,
    lines: Rc<[usize]>,
    action: GutterAction,
    cx: &Cx,
) -> impl IntoElement {
    let code = code.clone();
    let select = Rc::new(cx.listener(move |ui, &index: &usize, w, cx| {
        cx.stop_propagation();
        ui.perform(w, cx, |ui, w, cx| match action {
            GutterAction::Run => ui.open_raw_request(index + 1, OpenAction::Run, w, cx),
            GutterAction::Assertion => ui.go_to_test(index, w, cx),
        });
    }));
    canvas(
        move |bounds, w, cx| {
            let state = code.read(cx);
            let viewport = state.input_bounds().intersect(&bounds);
            let height = state.line_height().unwrap_or_default();
            let range = state.visible_row_range().unwrap_or_default();
            let start = lines.partition_point(|&line| line < range.start);
            let end = lines.partition_point(|&line| line < range.end);
            if start == end {
                return Vec::new();
            }
            // Exclude the gap between the line numbers and the text.
            let width = (0..f32::from(state.line_number_width()).ceil() as usize)
                .rev()
                .find(|&x| {
                    let at = point(viewport.left() + px(x as f32), viewport.center().y);
                    state.hit_test(at).is_some_and(|hit| {
                        matches!(
                            hit.area,
                            InputHitArea::Gutter {
                                column: Some(GutterColumn::LineNumbers),
                                ..
                            }
                        )
                    })
                })
                .map_or(px(0.), |x| px(x as f32 + 1.));
            let visible = (start..end)
                .filter_map(|i| {
                    let line = lines[i];
                    let row = state.row_bounds(line)?;
                    (width > px(0.)
                        && row.top() >= viewport.top()
                        && row.top() + height <= viewport.bottom())
                    .then_some((i, line, row))
                })
                .collect::<Vec<_>>();
            let mut elements = Vec::with_capacity(visible.len());
            let style = &cx.theme().highlight_theme.style;
            let gutter_bg = style
                .editor_gutter_background
                .or(style.editor_background)
                .unwrap_or_else(|| cx.theme().input_background());
            let digit_width = if matches!(action, GutterAction::Assertion) {
                let mut font = w.text_style().font();
                font.family = cx.theme().mono_font_family.clone();
                let system = w.text_system();
                system.layout_width(system.resolve_font(&font), cx.theme().mono_font_size, '0')
            } else {
                px(0.)
            };
            for (index, line, row) in visible {
                let select = select.clone();
                let (id, button) = match action {
                    GutterAction::Run => (
                        "raw-method",
                        run_button(("raw-run", line), "Run request", cx),
                    ),
                    GutterAction::Assertion => (
                        "test-row",
                        clickable(("go-to-assert", line))
                            .custom(
                                ButtonCustomVariant::new(cx)
                                    .hover(cx.theme().ring)
                                    .hover_foreground(cx.theme().background)
                                    .active(cx.theme().ring.opacity(0.7)),
                            )
                            .icon(IconName::ArrowLeft)
                            .xsmall()
                            .size_full()
                            .tooltip("Go to assertion")
                            .accessibility_label("Go to assertion"),
                    ),
                };
                let button = button.on_click(move |_, w, cx| select(&index, w, cx));
                let control = match action {
                    GutterAction::Run => button.into_any_element(),
                    GutterAction::Assertion => {
                        // GPUI right-aligns the number, not the entire gutter column.
                        let digits = (line + 1).ilog10() as usize + 1;
                        let center = width - digit_width * digits / 2.;
                        div()
                            .absolute()
                            .left(center - height / 2.)
                            .size(height)
                            .rounded_md()
                            .bg(cx.theme().ring.opacity(0.24))
                            .child(button)
                            .into_any_element()
                    }
                };
                let mut overlay = div()
                    .id((id, line))
                    .test_support()
                    .group(id)
                    .size_full()
                    .child(
                        div()
                            .invisible()
                            .group_hover(id, |d| d.visible())
                            .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation();
                            })
                            .w(width)
                            .h(height)
                            .relative()
                            .bg(gutter_bg)
                            .child(control),
                    )
                    .into_any_element();
                overlay.prepaint_as_root(row.origin, row.size.into(), w, cx);
                elements.push(overlay);
            }
            elements
        },
        |_, elements, w, cx| {
            for mut element in elements {
                element.paint(w, cx);
            }
        },
    )
    .absolute()
    .inset_0()
}

fn whitespace_marks(code: &editor::Code) -> impl IntoElement + use<> {
    let code = code.clone();
    canvas(
        move |bounds, _, cx| {
            let state = code.read(cx);
            let rows = state.visible_row_range()?;
            let mut viewport = state.input_bounds().intersect(&bounds);
            let gutter = state.text_origin_offset().unwrap_or_default();
            viewport.origin.x += gutter;
            viewport.size.width -= gutter;
            let text = state.text();
            let start = text.line_start_offset(rows.start);
            let end = text.line_start_offset(rows.end);
            let mut marks = Vec::new();
            for (i, byte) in text.slice(start..end).bytes().enumerate() {
                let mark = match byte {
                    b' ' => 0,
                    b'\t' => 1,
                    b'\n' => 2,
                    _ => continue,
                };
                // Use the editor's layout so wraps, tabs and multi-byte characters stay aligned.
                let offset = start + i;
                if let Some(at) = state.range_to_bounds(&(offset..offset))
                    && at.left() >= viewport.left()
                    && at.left() < viewport.right()
                {
                    marks.push((mark, at));
                }
            }
            Some((viewport, marks))
        },
        |_, layout, w, cx| {
            let Some((viewport, marks)) = layout else {
                return;
            };
            let mut style = w.text_style();
            style.font_family = cx.theme().mono_font_family.clone();
            style.color = cx.theme().muted_foreground.opacity(0.48);
            let system = w.text_system();
            let size = cx.theme().mono_font_size;
            let cell = system.layout_width(system.resolve_font(&style.font()), size, ' ');
            let glyphs = ["·", ">", "↵"].map(|mark| {
                system.shape_line(mark.into(), size * 0.85, &[style.to_run(mark.len())], None)
            });
            w.with_content_mask(Some(ContentMask { bounds: viewport }), |w| {
                for (index, at) in marks {
                    let mark = &glyphs[index];
                    let origin = at.origin + point((cell - mark.width) / 2., px(0.));
                    if let Err(error) =
                        mark.paint(origin, at.size.height, TextAlign::Left, None, w, cx)
                    {
                        eprintln!("Cannot draw whitespace: {error}");
                        break;
                    }
                }
            });
        },
    )
    .absolute()
    .inset_0()
}

fn longest_line(source: &str, tab_size: usize, w: &Window, cx: &App) -> Pixels {
    let mut style = w.text_style();
    style.font_family = cx.theme().mono_font_family.clone();
    let size = cx.theme().mono_font_size;
    let system = w.text_system();
    let cell = system.layout_width(system.resolve_font(&style.font()), size, '0');
    let mut widest = px(0.);
    for line in source.lines() {
        let mut width = px(0.);
        for (i, part) in line.split('\t').enumerate() {
            if i > 0 {
                let tab = cell * tab_size;
                width = tab * ((width / tab).floor() + 1.);
            }
            width += if part.is_ascii() {
                cell * part.len()
            } else {
                system
                    .shape_line(
                        part.to_owned().into(),
                        size,
                        &[style.to_run(part.len())],
                        None,
                    )
                    .width
            };
        }
        widest = widest.max(width);
    }
    widest.ceil()
}

fn caption(label: &'static str, cx: &App) -> Div {
    div()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(cx.theme().muted_foreground)
        .child(label)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BadgeTone {
    Info,
    Muted,
    Success,
    Failure,
}

impl BadgeTone {
    fn is_result(self) -> bool {
        matches!(self, Self::Success | Self::Failure)
    }

    fn color(self, cx: &App) -> Hsla {
        match self {
            Self::Info => cx.theme().info,
            Self::Muted => cx.theme().muted_foreground,
            Self::Success => results::success_green(),
            Self::Failure => results::failure_red(),
        }
    }
}

fn badge(text: impl Into<SharedString>, tone: BadgeTone, cx: &App) -> Div {
    let color = tone.color(cx);
    div()
        .flex_none()
        .px_1p5()
        .py_0p5()
        .rounded_md()
        .text_size(px(11.))
        .font_weight(FontWeight::BOLD)
        .bg(color.opacity(0.12))
        .text_color(color)
        .when(tone.is_result(), |d| d.bg(color).text_color(rgb(0xffffff)))
        .child(text.into())
}

fn tone(dark: u32, light: u32, cx: &App) -> Hsla {
    rgb(if cx.theme().is_dark() { dark } else { light }).into()
}

fn method_color(method: &str, cx: &App) -> Hsla {
    match method.trim().to_ascii_uppercase().as_str() {
        "GET" => cx.theme().info,
        "POST" => tone(0xffbd78, 0x994600, cx),
        "PUT" => tone(0xc3a3ff, 0x6635ac, cx),
        "PATCH" => tone(0x74d8f5, 0x006584, cx),
        "DELETE" => tone(0xf0a0ed, 0x93258e, cx),
        "HEAD" => tone(0xefd577, 0x785b00, cx),
        "OPTIONS" => tone(0xa7afff, 0x4246a7, cx),
        _ => cx.theme().muted_foreground,
    }
}

fn method_badge(method: &str, cx: &App) -> Div {
    let color = method_color(method, cx);
    badge(method.to_owned(), BadgeTone::Info, cx)
        .bg(cx.theme().background.blend(color.opacity(0.12)))
        .text_color(color)
        .line_height(px(18.))
        .max_w(px(80.))
        .truncate()
}

fn file_status(index: usize, status: &'static str, tone: BadgeTone, cx: &App) -> Div {
    line()
        .w(FILE_STATUS_WIDTH)
        .flex_none()
        .gap_2()
        .when(tone.is_result(), |d| {
            d.child(
                div()
                    .id(("file-result-marker", index))
                    .test_support()
                    .flex_none()
                    .w(px(4.))
                    .h(px(24.))
                    .rounded_full()
                    .bg(tone.color(cx)),
            )
        })
        .child(
            badge(status, tone, cx)
                .id(("file-status", index))
                .test_support(),
        )
}

fn object_icon(symbol: IconName, cx: &App) -> Div {
    div().size(TREE_INDENT).flex_none().child(
        Icon::new(symbol)
            .size(TREE_INDENT)
            .text_color(cx.theme().muted_foreground),
    )
}

fn tab_icon(tab: &super::Tab, i: usize, w: &Window, cx: &App) -> Option<Div> {
    let icon = match &tab.document {
        Document::Runner => object_icon(IconName::FolderOpen, cx),
        Document::File(_) => object_icon(IconName::FileText, cx),
        Document::Entry(form) => method_badge(&form.method.read(cx).value(), cx),
        _ => return None,
    };
    let Some(clock) = &tab.run_clock else {
        return Some(icon);
    };
    let now = cx.background_executor().now();
    if clock
        .fade_out
        .is_some_and(|end| now >= end + super::RunClock::FADE)
    {
        return Some(icon);
    }
    let progress = clock.progress(now);
    if progress < 1. || clock.fade_out.is_some() {
        w.request_animation_frame();
    }
    let opacity = gpui_kit::ease_in_out(progress);
    // Cross-fade in place so neither the title nor the neighbouring tabs move.
    Some(
        div()
            .relative()
            .flex_none()
            .child(icon.opacity(1. - opacity))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .id(("tab-clock", i))
                    .test_support()
                    .opacity(opacity)
                    .child(
                        Icon::new(IconName::Clock)
                            .size(TREE_INDENT)
                            .text_color(cx.theme().info),
                    ),
            ),
    )
}

fn menu_item(label: impl Into<SharedString>, check_column: bool) -> PopupMenuItem {
    let label = label.into();
    let text = label.clone();
    PopupMenuItem::element(move |_, _| {
        // Include the menu's padding and optional check mark in the hover area.
        div()
            .flex_1()
            .flex()
            .items_center()
            .self_stretch()
            .mx_neg_2()
            .px_2()
            .when(check_column, |d| d.ml_neg_6().pl_6())
            .cursor_pointer()
            .child(div().truncate().child(text.clone()))
    })
    .accessibility_label(label)
}

fn picker(
    field: editor::Field,
    id: impl Into<ElementId>,
    label: &'static str,
    choices: impl Fn(&App) -> Vec<String> + 'static,
) -> impl IntoElement {
    clickable(id)
        .icon(IconName::ChevronDown)
        .accessibility_label(label)
        .tooltip(label)
        .ghost()
        .xsmall()
        .dropdown_menu(move |mut menu, _, cx| {
            menu = menu.scrollable(true);
            let current = field.read(cx).value();
            let choices = choices(cx);
            let check_column = choices.iter().any(|choice| choice == current.as_ref());
            for choice in choices {
                let field = field.clone();
                let selected = current.as_ref() == choice;
                menu = menu.item(
                    menu_item(choice.clone(), check_column)
                        .checked(selected)
                        .on_click(move |_, w, cx| {
                            if !selected {
                                field.update(cx, |field, cx| {
                                    field.replace_all(choice.clone(), w, cx);
                                });
                            }
                        }),
                );
            }
            menu
        })
}

fn marked<T: Styled>(control: T, id: gpui_kit::EntityId, form: Option<&Form>, cx: &App) -> T {
    if form.is_some_and(|form| form.marked == Some(id)) {
        control.border_1().border_color(cx.theme().ring)
    } else {
        control
    }
}

fn method_field(method: &editor::Field, form: Option<&Form>, cx: &App) -> Div {
    let menu = picker(method.clone(), "choose-method", "Choose method", |_| {
        editor::METHODS.iter().map(|s| s.to_string()).collect()
    });
    div().w(px(124.)).flex_none().child(
        marked(Input::new(method), method.entity_id(), form, cx)
            .id("method")
            .aria_label("Method")
            .prefix(
                div()
                    .id("method-dot")
                    .test_support()
                    .rounded_full()
                    .size(px(7.))
                    .bg(method_color(&method.read(cx).value(), cx)),
            )
            .suffix(menu),
    )
}

fn catalog_item(option: &options::OptionSpec, state: &editor::Code, cx: &Cx) -> Div {
    let values = state.clone();
    let flag = format!("--{}", option.long);
    let add = button(
        SharedString::from(flag.clone()),
        flag.clone(),
        cx,
        move |_, w, cx| {
            values.update(cx, |state, cx| {
                let old = state.value();
                let separator = if old.is_empty() || old.ends_with('\n') {
                    ""
                } else {
                    "\n"
                };
                let end = old.len();
                state.set_selected_range(end..end, cx);
                state.insert(format!("{separator}{flag} "), w, cx);
                state.focus(w, cx);
            });
            Ok(())
        },
    )
    .icon(IconName::Plus)
    .ghost();
    column()
        .flex_none()
        .p_2()
        .gap_1()
        .border_b_1()
        .border_color(cx.theme().border)
        .child(
            line()
                .flex_wrap()
                .child(add)
                .when_some(option.value.clone(), |line, value| {
                    line.child(
                        div()
                            .text_xs()
                            .truncate()
                            .text_color(cx.theme().muted_foreground)
                            .child(value),
                    )
                }),
        )
        .child(
            div()
                .text_xs()
                .child(option.help.clone().unwrap_or_default()),
        )
}

fn title(op: Operation) -> &'static str {
    match op {
        Operation::NewRoot => "Create folder",
        Operation::Rename => "Rename",
        Operation::Move => "Move",
        Operation::Clone => "Duplicate",
        Operation::Delete => "Delete",
        Operation::Import => "Import cURL",
    }
}

fn pairs(ui: &mut Workspace) -> (&mut Vec<Pair>, &Dirty) {
    let tab = &mut ui.tabs[ui.active];
    if let Some(assist) = &mut tab.assist {
        return (&mut assist.form.pairs[assist.form.section], &assist.changed);
    }
    let rows = match &mut tab.document {
        Document::Environment { rows, .. } => rows,
        Document::Entry(form) => &mut form.pairs[form.section],
        _ => unreachable!("key/value controls belong to an entry or variable file"),
    };
    (rows, &tab.dirty)
}

fn query_choices(_: &App) -> Vec<String> {
    editor::QUERIES
        .iter()
        .map(|&query| {
            let argument = match query {
                "jsonpath" => r#" "$.id""#,
                "xpath" => r#" "//item""#,
                "header" => r#" "Content-Type""#,
                "cookie" | "variable" => r#" "name""#,
                "regex" => r#" "(.*)""#,
                "certificate" => r#" "Subject""#,
                _ => "",
            };
            format!("{query}{argument}")
        })
        .collect()
}

fn option_choices(name: &str, ui: &Workspace) -> Vec<String> {
    use options::SectionKind;
    let Some(option) = options::find(name.trim()).filter(|o| o.section) else {
        return variable_choices(ui, vec![]);
    };
    let values = match option.section_kind {
        Some(SectionKind::Boolean) => vec!["true".into(), "false".into()],
        Some(SectionKind::Choice) => return option.choices.clone(),
        Some(SectionKind::Duration) => options::catalog()
            .duration_units
            .iter()
            .map(|unit| format!("1{unit}"))
            .collect(),
        Some(SectionKind::Variable) => return vec!["name=value".into()],
        Some(SectionKind::Integer) => {
            let mut values: Vec<_> = option.default.iter().cloned().collect();
            if let Some(min) = option.section_min
                && !values.contains(&min.to_string())
            {
                values.push(min.to_string());
            }
            values
        }
        _ => option.default.iter().cloned().collect(),
    };
    variable_choices(ui, values)
}

fn variable_choices(ui: &Workspace, mut choices: Vec<String>) -> Vec<String> {
    let mut names = ui.variable_names();
    if let Some(form) = ui.tabs[ui.active].form() {
        names.extend(form.hints.captures.iter().cloned());
    }
    names.sort();
    names.dedup();
    choices.extend(names.into_iter().map(|name| format!("{{{{{name}}}}}")));
    if choices.is_empty() {
        choices.push("{{name}}".into());
    }
    choices
}

const BRACE_HINT: &str =
    "Single braces send literal text. Use double braces for a variable: {{name}}.";

fn brace_warning(id: impl Into<ElementId>) -> impl IntoElement {
    div()
        .id(id)
        .test_support()
        .aria_label(BRACE_HINT)
        .size(px(8.))
        .flex_none()
        .rounded_full()
        .bg(rgb(0xeab308))
        .tooltip(|w, cx| Tooltip::new(BRACE_HINT).build(w, cx))
}

fn pair_fields(pair: &Pair, i: usize, section: Option<usize>, cx: &Cx) -> (Input, Input) {
    let mut name = Input::new(&pair.name).id(("name", i));
    let mut value = Input::new(&pair.value).id(("value", i));
    match section {
        Some(0) => {
            let params = cx.entity();
            let workspace = cx.entity();
            name = name.suffix(picker(
                pair.name.clone(),
                ("choose-param", i),
                "Choose parameter",
                move |cx| {
                    let ui = params.read(cx);
                    let mut names = std::collections::BTreeSet::new();
                    if let Some(form) = ui.tabs[ui.active].form() {
                        names.extend(form.hints.parameters.iter().cloned());
                        names.extend(
                            form.pairs[0]
                                .iter()
                                .map(|row| row.name.read(cx).value().trim().to_string())
                                .filter(|s| !s.is_empty()),
                        );
                    }
                    names.extend(["page", "limit", "sort", "q"].map(str::to_owned));
                    names.into_iter().collect()
                },
            ));
            value = value.suffix(picker(
                pair.value.clone(),
                ("choose-variable", i),
                "Choose variable",
                move |cx| variable_choices(workspace.read(cx), vec![]),
            ));
        }
        Some(1) if editor::single_braces(&pair.value.read(cx).value()) => {
            value = value.suffix(brace_warning(("header-braces", i)));
        }
        Some(7) => {
            value = value.suffix(picker(
                pair.value.clone(),
                ("choose-capture", i),
                "Choose query",
                query_choices,
            ));
        }
        Some(10) => {
            name = name.suffix(picker(
                pair.name.clone(),
                ("choose-option", i),
                "Choose request option",
                |_| {
                    options::catalog()
                        .options
                        .iter()
                        .filter(|o| o.section && !o.deprecated)
                        .map(|o| o.long.clone())
                        .collect()
                },
            ));
            let option = pair.name.clone();
            let workspace = cx.entity();
            value = value.suffix(picker(
                pair.value.clone(),
                ("choose-option-value", i),
                "Choose option value",
                move |cx| option_choices(&option.read(cx).value(), workspace.read(cx)),
            ));
        }
        _ => {}
    }
    (name, value)
}

fn unlinked_field(field: Div, cx: &Cx) -> Div {
    field.capture_any_mouse_down(cx.listener(|ui, event: &gpui_kit::MouseDownEvent, _, cx| {
        if event.button == MouseButton::Left {
            ui.tabs[ui.active].clear_link();
            cx.notify();
        }
    }))
}

fn pair_table(
    rows: &[Pair],
    filter: Option<&editor::Field>,
    section: Option<usize>,
    form: Option<&Form>,
    cx: &Cx,
) -> impl IntoElement {
    let env = filter.is_some();
    let query = filter
        .map(|field| field.read(cx).value().trim().to_lowercase())
        .unwrap_or_default();
    let (name, value) = match section {
        Some(0) => ("Parameter", "Value"),
        Some(3) => ("User", "Password"),
        Some(7) => ("Variable", "Query"),
        Some(10) => ("Option", "Value"),
        _ => ("Name", "Value"),
    };
    column()
        .flex_1()
        .gap_1()
        .id("values")
        .p(px(4.))
        .when_some(form, |panel, form| panel.track_scroll(&form.scroll))
        .overflow_y_scroll()
        .child(
            line()
                .flex_none()
                .bg(cx.theme().sidebar)
                .py_1()
                .rounded_md()
                .child(caption(name, cx).pl_2().flex_1())
                .child(caption(value, cx).pl_2().flex_1())
                .when(env, |row| row.child(caption("Storage", cx).w(px(70.))))
                .child(div().w(px(24.))),
        )
        .children(
            rows.iter()
                .enumerate()
                .filter(|(_, pair)| {
                    query.is_empty()
                        || pair.empty(cx)
                        || pair.name.read(cx).value().to_lowercase().contains(&query)
                })
                .map(|(i, pair)| {
                    let (key_field, value_field) = pair_fields(pair, i, section, cx);
                    let key_field = marked(key_field, pair.name.entity_id(), form, cx);
                    let value_field = marked(value_field, pair.value.entity_id(), form, cx);
                    line()
                        .flex_none()
                        .when_some(
                            filter.filter(|_| !query.is_empty() && pair.empty(cx)),
                            |row, filter| {
                                let filter = filter.clone();
                                row.on_mouse_down(MouseButton::Left, move |_, w, cx| {
                                    filter.update(cx, |s, cx| s.set_value("", w, cx));
                                })
                            },
                        )
                        .when(!env && pair.empty(cx), |row| unlinked_field(row, cx))
                        .child(div().flex_1().min_w_0().child(key_field.aria_label(name)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(value_field.aria_label(value)),
                        )
                        .when(env, |row| {
                            row.child(
                                button(
                                    ("secret", i),
                                    if pair.secret { "Secret" } else { "Public" },
                                    cx,
                                    move |ui, w, cx| {
                                        let (rows, dirty) = pairs(ui);
                                        let pair = &mut rows[i];
                                        pair.secret = !pair.secret;
                                        pair.value
                                            .update(cx, |s, cx| s.set_masked(pair.secret, w, cx));
                                        dirty.set(true);
                                        Ok(())
                                    },
                                )
                                .w(px(70.))
                                .selected(pair.secret),
                            )
                        })
                        .child(
                            div()
                                .when(pair.empty(cx) && i + 1 == rows.len(), |d| d.invisible())
                                .child(tool(
                                    ("remove", i),
                                    IconName::X,
                                    "Remove row",
                                    cx,
                                    move |ui, _, _| {
                                        let (rows, dirty) = pairs(ui);
                                        rows.remove(i);
                                        dirty.set(true);
                                        Ok(())
                                    },
                                )),
                        )
                }),
        )
}

fn assertion_table(
    form: &Form,
    scroll: Option<&gpui_kit::ScrollHandle>,
    cx: &Cx,
) -> impl IntoElement {
    column()
        .flex_1()
        .gap_1()
        .id("assertions")
        .p(px(4.))
        .when_some(scroll, |panel, scroll| panel.track_scroll(scroll))
        .overflow_y_scroll()
        .child(
            line()
                .flex_none()
                .bg(cx.theme().sidebar)
                .py_1()
                .rounded_md()
                .child(caption("Query", cx).pl_2().w(relative(0.44)))
                .child(caption("Operator", cx).pl_2().flex_1())
                .child(caption("Value", cx).pl_2().flex_1())
                .child(div().w(px(24.))),
        )
        .children(form.asserts.iter().enumerate().map(|(i, row)| {
            line()
                .flex_none()
                .when(row.empty(cx), |line| unlinked_field(line, cx))
                .items_start()
                .flex_wrap()
                .child(
                    div().flex_1().flex_grow(44.).min_w(px(150.)).child(
                        marked(
                            Input::new(&row.query),
                            row.query.entity_id(),
                            Some(form),
                            cx,
                        )
                        .small()
                        .id(("assert-query", i))
                        .aria_label("Query")
                        .suffix(picker(
                            row.query.clone(),
                            ("choose-query", i),
                            "Choose query",
                            query_choices,
                        )),
                    ),
                )
                .child(
                    line()
                        .flex_1()
                        .flex_grow(56.)
                        .min_w(px(180.))
                        .items_start()
                        .child(
                            div().min_w_0().flex_1().child(
                                marked(
                                    Input::new(&row.predicate),
                                    row.predicate.entity_id(),
                                    Some(form),
                                    cx,
                                )
                                .small()
                                .id(("assert-predicate", i))
                                .aria_label("Operator")
                                .suffix(picker(
                                    row.predicate.clone(),
                                    ("choose-predicate", i),
                                    "Choose operator",
                                    |_| {
                                        let ops = hurlfile::PREDICATES;
                                        ops.iter()
                                            .map(|p| p.to_string())
                                            .chain(ops.iter().map(|p| format!("not {p}")))
                                            .collect()
                                    },
                                )),
                            ),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .id(("assert-value", i))
                                .test_support()
                                .child(
                                    marked(
                                        Textarea::new(&row.value),
                                        row.value.entity_id(),
                                        Some(form),
                                        cx,
                                    )
                                    .small()
                                    .aria_label("Assertion value"),
                                ),
                        )
                        .child(
                            div()
                                .when(i + 1 == form.asserts.len() && row.empty(cx), |d| {
                                    d.invisible()
                                })
                                .child(tool(
                                    ("remove-assert", i),
                                    IconName::X,
                                    "Remove assertion",
                                    cx,
                                    move |ui, _, _| {
                                        let tab = &mut ui.tabs[ui.active];
                                        tab.edit_form().asserts.remove(i);
                                        tab.form_dirty().set(true);
                                        Ok(())
                                    },
                                )),
                        ),
                )
        }))
}

fn request_fields(tools: Div, form: &Form, cx: &App) -> Div {
    tools
        .child(method_field(&form.method, Some(form), cx))
        .child(
            div().flex_1().min_w_0().child(
                marked(Input::new(&form.url), form.url.entity_id(), Some(form), cx)
                    .id("url")
                    .aria_label("URL"),
            ),
        )
}

fn form_view(form: &Form, assisted: bool, cx: &Cx) -> Div {
    let scroll = Some(&form.scroll);
    let mut panel = column()
        .size_full()
        .p_3()
        .child(if assisted {
            let index = form.entry.index;
            let section = form.section;
            request_fields(line().flex_none(), form, cx).child(tool(
                "expand-request",
                IconName::Maximize2,
                "Open request in tab",
                cx,
                move |ui, w, cx| ui.open_raw_request(index, OpenAction::Expand(section), w, cx),
            ))
        } else {
            caption("REQUEST", cx)
        })
        .child(
            line()
                .gap_0()
                .flex_wrap()
                .flex_none()
                .border_b_1()
                .pb_2()
                .border_color(cx.theme().border)
                .children(SECTIONS.iter().enumerate().map(|(i, label)| {
                    let count = if i == 8 {
                        form.asserts.iter().filter(|row| !row.empty(cx)).count()
                    } else {
                        form.pairs[i].iter().filter(|row| !row.empty(cx)).count()
                    };
                    tab_button(
                        button(("section", i), *label, cx, move |ui, _, _| {
                            let tab = &mut ui.tabs[ui.active];
                            if tab.edit_form().section != i {
                                tab.clear_link();
                            }
                            let form = tab.edit_form();
                            form.section = i;
                            form.scroll.set_offset(Default::default());
                            Ok(())
                        })
                        .ghost()
                        .when(count > 0, |b| {
                            b.accessibility_label(format!("{label} {count}")).child(
                                div()
                                    .id(("section-count", i))
                                    .test_support()
                                    .aria_label(count.to_string())
                                    .flex_none()
                                    .min_w(px(16.))
                                    .h(px(16.))
                                    .px(px(4.))
                                    .rounded_full()
                                    .bg(cx.theme().ring.opacity(0.22))
                                    .text_color(cx.theme().foreground)
                                    .text_center()
                                    .text_size(px(11.))
                                    .line_height(px(16.))
                                    .font_weight(FontWeight::BOLD)
                                    .child(count.to_string()),
                            )
                        }),
                        form.section == i,
                        cx,
                    )
                })),
        );
    match form.section {
        3 => {
            panel = panel
                .child(pair_table(&form.pairs[3], None, Some(3), Some(form), cx))
                .child(button(
                    "bearer",
                    "Bearer token in Headers",
                    cx,
                    |ui, w, cx| {
                        let tab = &mut ui.tabs[ui.active];
                        tab.clear_link();
                        let dirty = tab.form_dirty().clone();
                        let form = tab.edit_form();
                        let headers = &mut form.pairs[1];
                        if !headers.iter().any(|p| {
                            p.name
                                .read(cx)
                                .value()
                                .eq_ignore_ascii_case("authorization")
                        }) {
                            let index = headers.len()
                                - usize::from(headers.last().is_some_and(|p| p.empty(cx)));
                            headers.insert(
                                index,
                                Pair::new("Authorization", "Bearer ", false, &dirty, w, cx),
                            );
                            dirty.set(true);
                        }
                        form.section = 1;
                        Ok(())
                    },
                ));
        }
        4 => {
            panel = panel
                .child(
                    line()
                        .flex_wrap()
                        .children(
                            ["none", "json", "xml", "text", "graphql", "file", "hurl"]
                                .into_iter()
                                .map(|mode| {
                                    tab_button(
                                        button(mode, mode, cx, move |ui, w, cx| {
                                            let tab = &mut ui.tabs[ui.active];
                                            tab.form_dirty().set(true);
                                            let form = tab.edit_form();
                                            form.entry.body.mode = mode.into();
                                            form.body.update(cx, |state, cx| {
                                                if mode == "none" {
                                                    state.set_value("", w, cx);
                                                }
                                                state.set_highlighter(mode, cx);
                                            });
                                            Ok(())
                                        }),
                                        form.entry.body.mode == mode,
                                        cx,
                                    )
                                }),
                        )
                        .child(button("choose-body", "Browse", cx, Workspace::pick_body))
                        .child(
                            button("fenced", "Fenced", cx, |ui, _, _| {
                                let tab = &mut ui.tabs[ui.active];
                                tab.form_dirty().set(true);
                                let body = &mut tab.edit_form().entry.body;
                                body.fenced = !body.fenced;
                                Ok(())
                            })
                            .selected(form.entry.body.fenced),
                        ),
                )
                .child(
                    column().flex_1().child(
                        marked(
                            Editor::new(&form.body),
                            form.body.entity_id(),
                            Some(form),
                            cx,
                        )
                        .aria_label("Request body")
                        .h(relative(1.)),
                    ),
                );
        }
        8 => {
            panel = panel
                .child(
                    line()
                        .child("Expected")
                        .child(
                            marked(
                                Input::new(&form.version),
                                form.version.entity_id(),
                                Some(form),
                                cx,
                            )
                            .aria_label("HTTP version")
                            .suffix(picker(
                                form.version.clone(),
                                "choose-version",
                                "Choose HTTP version",
                                |_| {
                                    ["HTTP", "HTTP/1.0", "HTTP/1.1", "HTTP/2", "HTTP/3"]
                                        .map(str::to_owned)
                                        .to_vec()
                                },
                            )),
                        )
                        .child(
                            marked(
                                Input::new(&form.status),
                                form.status.entity_id(),
                                Some(form),
                                cx,
                            )
                            .id("expected-status")
                            .aria_label("Expected status"),
                        ),
                )
                .child(assertion_table(form, scroll, cx))
                .child("Expected body")
                .child(
                    column()
                        .flex_1()
                        .when(form.expected.read(cx).text().len() == 0, |field| {
                            unlinked_field(field, cx)
                        })
                        .child(
                            marked(
                                Editor::new(&form.expected),
                                form.expected.entity_id(),
                                Some(form),
                                cx,
                            )
                            .aria_label("Expected body")
                            .h(relative(1.)),
                        ),
                );
        }
        11 => {
            panel = panel.child(
                column().flex_1().child(
                    marked(
                        Editor::new(&form.docs),
                        form.docs.entity_id(),
                        Some(form),
                        cx,
                    )
                    .aria_label("Documentation")
                    .h(relative(1.)),
                ),
            );
        }
        i => panel = panel.child(pair_table(&form.pairs[i], None, Some(i), Some(form), cx)),
    }
    panel
}

fn timing(us: u64) -> String {
    if us > 0 && us < 1000 {
        format!("{us} µs")
    } else {
        format!("{:.2} ms", us as f64 / 1000.)
    }
}

fn waterfall(results: &Results, cx: &Cx) -> Div {
    let timeline = &results.timeline;
    let colors = [
        cx.theme().info,
        tone(0xc6a0ff, 0x7236ac, cx),
        cx.theme().success,
        cx.theme().muted_foreground,
        tone(0xffc36e, 0x924600, cx),
        cx.theme().ring,
    ];
    let mut chart = column().flex_1().text_xs().gap_1();
    if timeline.rows.is_empty() {
        return chart.child("No HTTP exchanges recorded");
    }
    chart = chart.child(
        line()
            .flex_none()
            .child(caption("WATERFALL", cx))
            .child(div().flex_1())
            .child(
                button("timing-details", "Details", cx, |ui, _, _| {
                    let results = &mut ui.tabs[ui.active].results;
                    results.timing_details = !results.timing_details;
                    Ok(())
                })
                .compact()
                .selected(results.timing_details),
            ),
    );
    let label = || div().w(px(82.)).flex_none().truncate();
    let duration = || div().w(px(72.)).flex_none().text_right().truncate();
    let track = || {
        div()
            .relative()
            .flex()
            .items_center()
            .flex_1()
            .min_w_0()
            .h(px(20.))
            .children((0..=4).map(|tick| {
                div()
                    .absolute()
                    .left(relative(tick as f32 / 4.))
                    .h_full()
                    .w(px(1.))
                    .bg(cx.theme().border)
            }))
    };
    let bar = |id: &'static str, name: &'static str, duration: u64, color: Hsla| {
        let label = format!("{name}: {}", timing(duration));
        div()
            .id(id)
            .test_support()
            .aria_label(label.clone())
            .size_full()
            .flex()
            .items_center()
            .child(div().w_full().h(px(12.)).rounded_sm().bg(color))
            .tooltip(move |w, cx| Tooltip::new(label.clone()).build(w, cx))
    };
    let scale = |us: u64| relative(us as f32 / timeline.elapsed.max(1) as f32);
    let min_bar = px(16.);
    chart = chart.child(
        line()
            .flex_none()
            .px_1()
            .text_color(cx.theme().muted_foreground)
            .child(label().child("Phase"))
            .child(
                line()
                    .flex_1()
                    .justify_between()
                    .child("0")
                    .child(div().truncate().child(timing(timeline.elapsed / 2)))
                    .child(timing(timeline.elapsed)),
            )
            .child(duration().child("Duration")),
    );
    chart.child(
        column()
            .flex_1()
            .gap_2()
            .id("waterfall")
            .overflow_y_scroll()
            .children(timeline.rows.iter().enumerate().map(|(i, row)| {
                column()
                    .flex_none()
                    .gap_0()
                    .id(("exchange", i))
                    .test_support()
                    .aria_label(row.label.clone())
                    .p_1()
                    .rounded_md()
                    .cursor_pointer()
                    .when(results.call == i, |row| {
                        row.bg(cx.theme().ring.opacity(0.12))
                    })
                    .hover(|row| row.bg(cx.theme().foreground.opacity(0.08)))
                    .child(
                        line()
                            .h(px(26.))
                            .child(format!("#{}", i + 1))
                            .child(div().flex_1().truncate().child(row.label.clone()))
                            .when_some(row.offset, |header, offset| {
                                header.child(format!("+{}", timing(offset)))
                            }),
                    )
                    .when(row.offset.is_none(), |d| {
                        d.child(caption("Timing unavailable", cx))
                            .when_some(row.total, |d, total| {
                                d.child(format!("Total: {}", timing(total)))
                            })
                    })
                    .when_some(row.offset.zip(row.total), |d, (offset, total)| {
                        let count = row.phases.iter().flatten().filter(|p| p.duration > 0).count();
                        let exchange = |content: Div| {
                            if total == 0 {
                                return track();
                            }
                            track()
                                .child(div().w(scale(offset)).min_w_0().flex_shrink_1())
                                .child(content.flex_none().h_full().w(scale(total)).min_w(min_bar * count.max(1) as f32))
                        };
                        // Lay out the same sequence on each row. A short phase borrows
                        // width from longer ones instead of covering the next phase.
                        let phase_track = |selected| {
                            let mut slots = div().flex();
                            let mut end = 0;
                            let width = |us| relative(us as f32 / total.max(1) as f32);
                            for (index, phase) in row.phases.iter().enumerate() {
                                let Some(p) = phase.filter(|p| p.duration > 0) else { continue };
                                if p.start > end {
                                    slots = slots.child(div().min_w_0().w(width(p.start - end)));
                                }
                                slots = slots.child(
                                    div().h_full().w(width(p.duration)).min_w(min_bar)
                                        .when(index == selected, |slot| {
                                            slot.child(bar("phase-bar", results::PHASES[index].0, p.duration, colors[index]))
                                        }),
                                );
                                end = p.start + p.duration;
                            }
                            exchange(slots)
                        };
                        d.child(
                            line()
                                .child(label().id("total-label").child("Total").tooltip(|w, cx| {
                                    Tooltip::new("Time from the start of this HTTP exchange to its completion.").build(w, cx)
                                }))
                                .child(exchange(div().child(bar("total-bar", "Total", total, cx.theme().foreground.opacity(0.55)))))
                                .child(duration().child(timing(total))),
                        )
                        .children(results::PHASES.iter().enumerate().map(|(j, &(phase, description))| {
                            let span = row.phases[j];
                            let time = span.map_or_else(|| "N/A".into(), |p| timing(p.duration));
                            line()
                                .id(("phase", j))
                                .test_support()
                                .aria_label(format!("{phase}: {time}"))
                                .child(
                                    line()
                                        .id("phase-label")
                                        .w(px(82.))
                                        .flex_none()
                                        .child(div().size(px(7.)).rounded_sm().bg(colors[j]))
                                        .child(phase)
                                        .tooltip(move |w, cx| Tooltip::new(description).build(w, cx)),
                                )
                                .child(if span.is_some_and(|p| p.duration > 0) { phase_track(j) } else { track() })
                                .child(duration().child(time))
                        }))
                    })
                    .on_click(cx.listener(move |ui, _, w, cx| {
                        let results = &mut ui.tabs[ui.active].results;
                        results.call = i;
                        results.refresh(w, cx);
                        cx.notify();
                    }))
            })),
    )
    .min_w(px(170.) + min_bar * results::PHASES.len() as f32)
}

fn outcome_tone(report: &serde_json::Value) -> BadgeTone {
    if report["cancelled"] == true {
        BadgeTone::Muted
    } else if report["success"] == true {
        BadgeTone::Success
    } else {
        BadgeTone::Failure
    }
}

fn output(ui: &Workspace, tab: &super::Tab, cx: &Cx) -> Div {
    let results = &tab.results;
    let running = tab.running.is_some();
    let mut panel = column().size_full().p_3();
    let Some(selected) = results.selected else {
        return panel
            .items_center()
            .justify_center()
            .text_color(if running {
                cx.theme().info
            } else {
                cx.theme().muted_foreground
            })
            .child(
                Icon::new(if running {
                    IconName::Clock
                } else {
                    IconName::Inbox
                })
                .size(px(30.)),
            )
            .child(if running {
                "Waiting for response"
            } else if !results.reports.is_empty() {
                "Select a file to see its results"
            } else if matches!(tab.document, Document::Runner) {
                "Run the folder to see results"
            } else {
                "Send a request to see the response"
            });
    };
    let report = &results.reports[&selected];
    let (outcome, tone) = if results.selected_entry.is_some() && report["cancelled"] != true {
        if results.failed() {
            ("Failed", BadgeTone::Failure)
        } else {
            ("Passed", BadgeTone::Success)
        }
    } else {
        (results::outcome(report), outcome_tone(report))
    };
    let icon_color = if tone.is_result() {
        rgb(0xffffff).into()
    } else {
        cx.theme().muted_foreground
    };
    let call = results.calls().nth(results.call);
    let mut summary = line()
        .flex_none()
        .flex_wrap()
        .gap_2()
        .text_xs()
        .when(tone.is_result(), |row| {
            row.relative().text_color(rgb(0xffffff)).child(
                div()
                    .id("result-banner")
                    .test_support()
                    .aria_label(outcome)
                    .absolute()
                    .inset(-px(4.))
                    .rounded_md()
                    .bg(tone.color(cx)),
            )
        })
        .child(
            line()
                .flex_none()
                .gap_0()
                .rounded_md()
                .bg(cx.theme().sidebar)
                .p_0p5()
                .children(
                    [
                        ("result-request", "Request", true),
                        ("result-response", "Response", false),
                    ]
                    .map(|(id, label, request)| {
                        tab_button(
                            button(id, label, cx, move |ui, w, cx| {
                                let r = &mut ui.tabs[ui.active].results;
                                r.show_request = request;
                                r.refresh(w, cx);
                                Ok(())
                            })
                            .disable_if(request && call.is_none()),
                            results.show_request == request,
                            cx,
                        )
                    }),
                ),
        );
    summary = summary
        .child(badge(outcome, tone, cx))
        .child(div().flex_1())
        .child(Icon::new(IconName::Clock).small().text_color(icon_color))
        .child(if results.selected_entry.is_some() {
            format!("{} ms", results.entries()[0]["time"])
        } else {
            format!("{} ms", report["durationMs"])
        });
    if let Some(bytes) = call.and_then(|c| c["response"]["body"]["size"].as_u64()) {
        summary = summary
            .child(
                Icon::new(IconName::ArrowDownToLine)
                    .small()
                    .text_color(icon_color),
            )
            .child(if bytes < 1024 {
                format!("{bytes} B")
            } else {
                format!("{:.1} KiB", bytes as f64 / 1024.)
            });
    }
    panel = panel.child(summary);
    if !results.files.is_empty() {
        let mut files = line()
            .child(
                div()
                    .flex_1()
                    .truncate()
                    .child(results.files[selected].clone()),
            )
            .child(format!("{}/{}", selected + 1, results.files.len()));
        for (name, forward, icon) in [
            ("Previous", false, IconName::ChevronLeft),
            ("Next", true, IconName::ChevronRight),
        ] {
            files = files.child(
                tool(name, icon, name, cx, move |ui, w, cx| {
                    let r = &mut ui.tabs[ui.active].results;
                    let selected = r.selected.ok_or("Select a result first")?;
                    let next = if forward {
                        r.reports
                            .range(selected + 1..)
                            .next()
                            .or_else(|| r.reports.first_key_value())
                    } else {
                        r.reports
                            .range(..selected)
                            .next_back()
                            .or_else(|| r.reports.last_key_value())
                    };
                    if let Some((&index, _)) = next {
                        r.select_report(index, w, cx);
                    }
                    Ok(())
                })
                .disable_if(results.reports.len() < 2),
            );
        }
        panel = panel.child(files);
    }
    if let Some(call) = call {
        let count = results.calls().count();
        panel = panel.child(
            line()
                .flex_none()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .when(count > 1 && results.files.is_empty(), |row| {
                    row.child(button(
                        "next-call",
                        format!("Call {}/{}", results.call + 1, count),
                        cx,
                        move |ui, w, cx| {
                            let r = &mut ui.tabs[ui.active].results;
                            r.call = (r.call + 1) % count;
                            r.refresh(w, cx);
                            Ok(())
                        },
                    ))
                })
                .when_some(call["response"]["status"].as_u64(), |row, status| {
                    let tone = match status {
                        200..=299 => BadgeTone::Success,
                        300..=399 => BadgeTone::Info,
                        400..=599 => BadgeTone::Failure,
                        _ => BadgeTone::Muted,
                    };
                    let label = format!("HTTP {status}");
                    row.child(
                        badge(label.clone(), tone, cx)
                            .id("call-status")
                            .test_support()
                            .aria_label(label),
                    )
                })
                .child(div().flex_1().truncate().child(format!(
                    "{}  {}",
                    call["request"]["method"].as_str().unwrap_or_default(),
                    call["request"]["url"].as_str().unwrap_or_default()
                )))
                .when(
                    !results.show_request && call["response"]["body"]["truncated"] == true,
                    |row| row.child(badge("Truncated", BadgeTone::Failure, cx)),
                ),
        );
    }
    let tabs = line()
        .gap_0()
        .flex_none()
        .flex_wrap()
        .border_b_1()
        .pb_2()
        .border_color(cx.theme().border);
    panel = panel.child(if results.show_request {
        tabs.children(
            [
                ("request-raw", "Raw", false),
                ("request-variables", "Variables", true),
            ]
            .map(|(id, name, variables)| {
                tab_button(
                    button(id, name, cx, move |ui, w, cx| {
                        let r = &mut ui.tabs[ui.active].results;
                        r.show_variables = variables;
                        r.refresh(w, cx);
                        Ok(())
                    })
                    .ghost(),
                    results.show_variables == variables,
                    cx,
                )
            }),
        )
    } else {
        tabs.children(PANES.iter().enumerate().map(|(i, &(pane, name))| {
            tab_button(
                button(("response", i), name, cx, move |ui, w, cx| {
                    let r = &mut ui.tabs[ui.active].results;
                    r.pane = pane;
                    r.refresh(w, cx);
                    Ok(())
                })
                .ghost()
                .disable_if(call.is_none() && !matches!(pane, Pane::Tests | Pane::Console)),
                results.pane == pane,
                cx,
            )
        }))
    });
    if results.show_request
        && results.show_variables
        && let Some(files) = report["variableFiles"].as_array()
    {
        panel = panel
            .child(ui.result_variable_files(files, &report["variableScopes"], cx))
            .child(caption("Variables", cx));
    }
    if let Some(notice) = &results.notice {
        panel = panel.child(
            div()
                .text_xs()
                .text_color(cx.theme().danger)
                .child(notice.clone()),
        );
    }
    if !results.show_request && results.pane == Pane::Timeline && !results.timeline.rows.is_empty()
    {
        panel = panel.child(
            column()
                .flex_1()
                .id("timeline-scroll")
                .overflow_x_scroll()
                .child(waterfall(results, cx)),
        );
        if !results.timing_details {
            return panel;
        }
    }
    match &results.preview {
        Some(Preview::Image(image)) => {
            return panel.child(
                img(image.clone())
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .with_fallback(|| div().child("Cannot display image").into_any_element()),
            );
        }
        Some(Preview::Html(state)) => {
            return panel
                .child(caption(
                    "HTML preview · scripts and external resources disabled",
                    cx,
                ))
                .child(
                    column().flex_1().child(
                        TextView::new(state)
                            .selectable(true)
                            .scrollable(true)
                            .link(|_, _| None)
                            .image_source(|_| IconName::ImageOff.path().into()),
                    ),
                );
        }
        Some(Preview::Json(state)) => {
            panel = panel.child(line().flex_none().child(caption("JSON", cx)).children(
                [("Tree", false), ("Formatted", true)].map(|(label, formatted)| {
                    tab_button(
                        button(label, label, cx, move |ui, _, _| {
                            ui.tabs[ui.active].results.formatted = formatted;
                            Ok(())
                        }),
                        results.formatted == formatted,
                        cx,
                    )
                }),
            ));
            if !results.formatted {
                return panel.child(
                    column().flex_1().child(
                        tree(state, |i, entry, _, _, cx| {
                            let item = entry.item();
                            ListItem::new(("json-node", i))
                                .cursor_pointer()
                                .h(px(26.))
                                .accessibility_label(item.label.clone())
                                .child(
                                    line()
                                        .pl(px(14. * entry.depth() as f32))
                                        .w_full()
                                        .child(div().w(px(16.)).flex_none().when(
                                            entry.is_folder(),
                                            |d| {
                                                d.child(
                                                    Icon::new(if entry.is_expanded() {
                                                        IconName::ChevronDown
                                                    } else {
                                                        IconName::ChevronRight
                                                    })
                                                    .small(),
                                                )
                                            },
                                        ))
                                        .child(
                                            div()
                                                .flex_1()
                                                .truncate()
                                                .when(entry.is_folder(), |d| {
                                                    d.text_color(cx.theme().info)
                                                })
                                                .child(item.label.clone()),
                                        ),
                                )
                        })
                        .context_menu(|_, entry, mut menu, _, _| {
                            let path = &entry.item().id;
                            for (label, text) in [
                                ("Copy JSONPath", path.to_string()),
                                (
                                    "Copy as Hurl Query",
                                    format!("jsonpath {:?}", path.as_ref()),
                                ),
                            ] {
                                menu =
                                    menu.item(menu_item(label, false).on_click(move |_, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            text.clone(),
                                        ));
                                    }));
                            }
                            menu
                        }),
                    ),
                );
            }
        }
        None => {}
    }
    if let Some(state) = &results.output {
        let mut editor = Editor::new(state)
            .aria_label("Run output")
            .readonly(true)
            .h(relative(1.));
        if matches!(results.language, "json" | "xml") {
            let label = if results.language == "json" {
                "Copy JSONPath"
            } else {
                "Copy XPath"
            };
            editor = editor.context_menu(move |menu, _, _| {
                menu.separator()
                    .menu(label, Box::new(CopyPath))
                    .menu("Copy as Hurl Query", Box::new(CopyQuery))
            });
        }
        panel = panel.child(
            column()
                .relative()
                .flex_1()
                .min_h(px(80.))
                .child(editor)
                .when(
                    !results.test_lines.is_empty()
                        && (results.files.is_empty() || !ui.runner_file_missing(tab, selected)),
                    |d| {
                        d.child(gutter_actions(
                            state,
                            results.test_lines.clone(),
                            GutterAction::Assertion,
                            cx,
                        ))
                    },
                ),
        );
    }
    panel
}

pub(super) struct FileHelp {
    editor: EntityId,
    pointer: Point<Pixels>,
    button: Point<Pixels>,
    scroll: Point<Pixels>,
    content: editor::Help,
    open: bool,
}

impl FileHelp {
    fn keep_visible(&self, position: Point<Pixels>) -> bool {
        // Include the path from the hovered word to the button that occludes the editor.
        self.open
            || gpui_kit::Bounds::from_corners(
                self.pointer.min(&self.button),
                self.pointer.max(&self.button),
            )
            .dilate(px(12.))
            .contains(&position)
    }
}

impl Workspace {
    fn clear_file_help(&mut self, cx: &mut Cx) {
        self.help_delay = None;
        if self.file_help.take().is_some() {
            cx.notify();
        }
    }

    fn hover_file(&mut self, event: &MouseMoveEvent, w: &mut Window, cx: &mut Cx) {
        let position = event.position;
        if self
            .file_help
            .as_ref()
            .is_some_and(|help| help.keep_visible(position))
        {
            return;
        }
        self.clear_file_help(cx);
        if event.pressed_button.is_some() || w.has_active_dialog(cx) {
            return;
        }
        let timer = cx
            .background_executor()
            .timer(std::time::Duration::from_millis(550));
        self.help_delay = Some(cx.spawn_in(w, async move |this, cx| {
            timer.await;
            let _ = this.update_in(cx, |ui, w, cx| {
                if w.mouse_position() != position || w.has_active_dialog(cx) {
                    return;
                }
                let Some(tab) = ui.tabs.get(ui.active) else {
                    return;
                };
                let Document::File(code) = &tab.document else {
                    return;
                };
                let state = code.read(cx);
                let Some(hit) = state.hit_test(position) else {
                    return;
                };
                let (Some(row), InputHitArea::Text { offset, .. }) = (hit.row, hit.area) else {
                    return;
                };
                let Some(caret) = state.range_to_bounds(&(offset..offset)) else {
                    return;
                };
                if hit.spacer || !caret.dilate(px(8.)).contains(&position) {
                    return;
                }
                let Some(content) = tab
                    .file_index
                    .get()
                    .and_then(|index| index.help(state.text(), row, offset))
                else {
                    return;
                };
                let bounds = state.input_bounds();
                let above = caret.top() - px(11.);
                let y = if above - px(10.) >= bounds.top() {
                    above
                } else {
                    caret.bottom() + px(11.)
                };
                ui.file_help = Some(FileHelp {
                    editor: code.entity_id(),
                    pointer: position,
                    button: point(position.x.min(bounds.right() - px(11.)), y),
                    scroll: state.scroll_offset(),
                    content,
                    open: false,
                });
                cx.notify();
            });
        }));
    }

    fn help_button(&self, code: &editor::Code, cx: &Cx) -> Option<impl IntoElement + use<>> {
        let help = self.file_help.as_ref()?;
        let state = code.read(cx);
        let bounds = state.input_bounds();
        if help.editor != code.entity_id()
            || state.scroll_offset() != help.scroll
            || !bounds.contains(&help.pointer)
        {
            return None;
        }
        let center = help.button;
        let title = help.content.title.clone();
        let description = help.content.description.clone();
        let example = help.content.example.clone();
        let popover = Popover::new("source-help")
            .anchor(if center.y > bounds.center().y {
                Anchor::BottomLeft
            } else {
                Anchor::TopLeft
            })
            .offset(px(25.))
            .open(help.open)
            .on_open_change(cx.listener(|ui, open: &bool, _, cx| {
                if !open {
                    ui.clear_file_help(cx);
                } else if let Some(help) = &mut ui.file_help {
                    help.open = true;
                    cx.notify();
                }
            }))
            .trigger(
                clickable("raw-help")
                    .label("?")
                    .accessibility_label("Hurl help")
                    .xsmall()
                    .custom(
                        ButtonCustomVariant::new(cx)
                            .color(cx.theme().foreground)
                            .hover(cx.theme().foreground.opacity(0.3))
                            .active(cx.theme().foreground.opacity(0.4)),
                    )
                    .size(px(20.))
                    .rounded_full(),
            )
            .content(move |_, _, cx| {
                column()
                    .id("raw-help-content")
                    .test_support()
                    .aria_label(description.clone())
                    .w(px(295.))
                    .text_sm()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(title.clone()))
                    .child(description.clone())
                    .child(
                        div()
                            .rounded_md()
                            .p_2()
                            .bg(cx.theme().sidebar)
                            .font_family(cx.theme().mono_font_family.clone())
                            .child(example.clone()),
                    )
            });
        let mut button = div()
            .size(px(20.))
            .rounded_full()
            .bg(cx.theme().background)
            .occlude()
            .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(popover)
            .into_any_element();
        Some(
            canvas(
                move |_, w, cx| {
                    button.prepaint_as_root(
                        center - point(px(10.), px(10.)),
                        gpui_kit::size(px(20.), px(20.)).into(),
                        w,
                        cx,
                    );
                    button
                },
                |_, mut button, w, cx| button.paint(w, cx),
            )
            .absolute()
            .inset_0(),
        )
    }

    fn history_key(&mut self, redo: bool, w: &mut Window, cx: &mut Cx) {
        let Some(tab) = self.tabs.get(self.active) else {
            return;
        };
        if w.has_active_dialog(cx) {
            return;
        }
        let focused = |field: &editor::Field| field.read(cx).focus_handle(cx).is_focused(w);
        if tab.edit_key().is_none()
            || focused(&self.search)
            || focused(&self.option_search)
            || matches!(&tab.document, Document::Environment { filter, .. } if focused(filter))
        {
            return;
        }
        cx.stop_propagation();
        self.perform(w, cx, |ui, w, cx| ui.step(redo, w, cx));
    }

    fn perform(
        &mut self,
        window: &mut Window,
        cx: &mut Cx,
        f: impl FnOnce(&mut Self, &mut Window, &mut Cx) -> Outcome,
    ) {
        self.error = None;
        if let Err(e) = f(self, window, cx) {
            self.error = Some(e);
        }
        cx.notify();
    }

    fn layout(&mut self) {
        self.settings.prefs.layout = if self.settings.prefs.layout == "vertical" {
            "horizontal"
        } else {
            "vertical"
        }
        .into();
        self.persist();
    }

    fn create_dialog(&mut self, parent: Row, file: bool, w: &mut Window, cx: &mut Cx) {
        self.prompt = None;
        let (title, label, placeholder) = if file {
            ("New file", "File name", "users.hurl")
        } else {
            ("New subfolder", "Folder name", "users")
        };
        let name = editor::field("", placeholder, w, cx);
        let method = file.then(|| editor::field(&Entry::default().method, "Method", w, cx));
        let error = cx.new(|_| None::<String>);
        let workspace = cx.entity();
        w.open_alert_dialog(cx, move |dialog, _, cx| {
            let fields = line()
                .items_start()
                .gap_3()
                .child(
                    column()
                        .flex_1()
                        .child(caption(label, cx))
                        .child(Input::new(&name).id("create-name").aria_label(label)),
                )
                .when_some(method.as_ref(), |fields, method| {
                    fields.child(
                        column()
                            .child(caption("HTTP method", cx))
                            .child(method_field(method, None, cx)),
                    )
                });
            let workspace = workspace.clone();
            let parent = parent.clone();
            let name = name.clone();
            let method = method.clone();
            let error = error.clone();
            dialog
                .entrance(DialogEntrance::Fade)
                .centered()
                .width(px(440.))
                .title(title)
                .description(parent.path.clone())
                .child(
                    column()
                        .child(fields)
                        .when_some(error.read(cx).clone(), |d, message| {
                            d.child(div().text_sm().text_color(cx.theme().danger).child(message))
                        }),
                )
                .footer(confirm_footer("Create", cx))
                .on_ok(move |_, w, cx| {
                    let name = name.read(cx).value();
                    let method = method.as_ref().map(|m| m.read(cx).value());
                    let result = workspace.update(cx, |ui, cx| {
                        ui.create_child(&parent, &name, method.as_deref(), w, cx)
                    });
                    if let Err(message) = result {
                        error.update(cx, |error, _| *error = Some(message));
                        w.refresh();
                        return false;
                    }
                    true
                })
        });
    }

    fn import_dialog(&mut self, row: Row, w: &mut Window, cx: &mut Cx) {
        self.prompt = None;
        let input = cx.new(|cx| {
            TextareaState::new(w, cx)
                .rows(6)
                .placeholder("Paste a cURL command")
        });
        let error = cx.new(|_| None::<String>);
        let workspace = cx.entity();
        w.open_alert_dialog(cx, move |dialog, w, cx| {
            let workspace = workspace.clone();
            let row = row.clone();
            let input = input.clone();
            let error = error.clone();
            dialog
                .entrance(DialogEntrance::Fade)
                .centered()
                .width(px(560.))
                .title(title(Operation::Import))
                .description(format!("Add a request to {}", basename(&row.path)))
                .child(
                    column()
                        .child(
                            div()
                                .id("curl-command")
                                .test_support()
                                .child(Textarea::new(&input).aria_label("cURL command")),
                        )
                        .when_some(error.read(cx).clone(), |d, message| {
                            d.child(
                                div()
                                    .id("import-error")
                                    .test_support()
                                    .text_sm()
                                    .max_h(w.viewport_size().height * 0.2)
                                    .overflow_y_scroll()
                                    .text_color(cx.theme().danger)
                                    .child(message),
                            )
                        }),
                )
                .footer(confirm_footer("Import", cx))
                .on_ok(move |_, w, cx| {
                    let command = input.read(cx).value();
                    let result = workspace.update(cx, |ui, cx| {
                        ui.apply_operation(
                            row.clone(),
                            Operation::Import,
                            command.trim(),
                            None,
                            w,
                            cx,
                        )
                    });
                    if let Err(message) = result {
                        error.update(cx, |error, _| *error = Some(message));
                        w.refresh();
                        return false;
                    }
                    true
                })
        });
    }

    fn delete_dialog(&mut self, row: Row, w: &mut Window, cx: &mut Cx) -> Outcome {
        self.prompt = None;
        let closing = row.depth == 0;
        let mut snapshot = None;
        let (title, description) = match row.target {
            Target::Folder if closing => (
                "Close folder?",
                format!(
                    "Remove {} from Folders without deleting it from disk.",
                    row.path
                ),
            ),
            Target::Folder => (
                "Delete folder?",
                format!("Permanently delete {} and all its contents.", row.path),
            ),
            Target::File => (
                "Delete file?",
                format!("Permanently delete {} and its options.", row.path),
            ),
            Target::Entry(index) => {
                let raw = collection::read_text(&row.path)?;
                let entry = hurlfile::parse(&raw)
                    .into_iter()
                    .find(|e| e.index == index)
                    .ok_or("Request not found")?;
                let name = entry.name();
                let label = if name.is_empty() { &entry.url } else { &name };
                let changed = self.tabs.iter().any(|tab| tab.path == row.path
                    && matches!(&tab.document, Document::Entry(form) if form.entry.index == index)
                    && tab.original != raw);
                if changed || row.method.as_ref() != Some(&entry.method) || &row.text != label {
                    return Err(
                        "File changed on disk. Refresh the folder before deleting the request."
                            .into(),
                    );
                }
                snapshot = Some(SharedString::from(raw));
                let request = if name.is_empty() {
                    format!("{} {}", entry.method, entry.url)
                } else {
                    format!("{name} ({} {})", entry.method, entry.url)
                };
                (
                    "Delete request?",
                    format!("#{index} {request}\nRemove this request from {}?", row.path),
                )
            }
        };
        let workspace = cx.entity();
        let error = cx.new(|_| None::<String>);
        w.open_alert_dialog(cx, move |dialog, _, cx| {
            let workspace = workspace.clone();
            let row = row.clone();
            let snapshot = snapshot.clone();
            let error = error.clone();
            dialog
                .entrance(DialogEntrance::Fade)
                .centered()
                .title(title)
                .description(description.clone())
                .when_some(error.read(cx).clone(), |dialog, message| {
                    dialog.child(div().text_sm().text_color(cx.theme().danger).child(message))
                })
                .footer(if closing {
                    confirm_footer("Close folder", cx)
                } else {
                    dialog_footer("Delete", true, ButtonVariant::Danger, cx)
                })
                .on_ok(move |_, w, cx| {
                    let result = workspace.update(cx, |ui, cx| {
                        ui.apply_operation(
                            row.clone(),
                            Operation::Delete,
                            "",
                            snapshot.as_deref(),
                            w,
                            cx,
                        )
                    });
                    if let Err(message) = result {
                        error.update(cx, |error, _| *error = Some(message));
                        w.refresh();
                        return false;
                    }
                    true
                })
        });
        Ok(())
    }

    fn folder_run_menu(&self, cx: &Cx) -> Option<impl IntoElement + use<>> {
        let (_, position) = self.folder_menu.as_ref()?;
        Some(
            line()
                .id("folder-run-menu")
                .absolute()
                .left((position.x - px(34.)).max(px(4.)))
                .top(position.y - px(50.))
                .occlude()
                .rounded_md()
                .p_1()
                .shadow_md()
                .border_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().background)
                .on_mouse_down_out(cx.listener(|ui, _, _, cx| {
                    ui.folder_menu = None;
                    cx.stop_propagation();
                    cx.notify();
                }))
                .children(
                    [
                        ("run-sequential", "Run sequentially", RunMode::Sequential),
                        ("run-parallel", "Run in parallel", RunMode::Parallel),
                    ]
                    .map(|(id, label, mode)| {
                        run_button(id, label, cx)
                            .icon(mode.icon())
                            .small()
                            .size(px(26.))
                            .on_mouse_up(
                                MouseButton::Left,
                                cx.listener(move |ui, _, w, cx| {
                                    ui.choose_folder_run(mode, w, cx);
                                }),
                            )
                            .on_click(cx.listener(move |ui, _, w, cx| {
                                ui.choose_folder_run(mode, w, cx);
                            }))
                    }),
                ),
        )
    }

    fn choose_folder_run(&mut self, mode: RunMode, w: &mut Window, cx: &mut Cx) {
        cx.stop_propagation();
        if let Some((row, _)) = self.folder_menu.take() {
            self.perform(w, cx, |ui, w, cx| ui.run_from_tree(&row, mode, w, cx));
        }
    }

    fn tree_title(&self, row: &Row, i: usize, open: bool, empty: bool, cx: &Cx) -> Div {
        let path = row.path.clone();
        let target = row.clone();
        let run = run_button(
            ("runner", i),
            match row.target {
                Target::File => "Run file",
                Target::Folder => "Run folder",
                Target::Entry(_) => "Run request",
            },
            cx,
        )
        .when(row.target == Target::Folder, |button| {
            let folder = row.clone();
            let path = row.path.clone();
            button
                .tooltip("Run sequentially · Hold for run modes")
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |ui, event: &gpui_kit::MouseDownEvent, w, cx| {
                        cx.stop_propagation();
                        let row = folder.clone();
                        let position = event.position;
                        let timer = cx
                            .background_executor()
                            .timer(std::time::Duration::from_millis(500));
                        ui.folder_press = Some((
                            row.path.clone(),
                            cx.spawn_in(w, async move |this, cx| {
                                timer.await;
                                let _ = this.update_in(cx, |ui, w, cx| {
                                    ui.folder_press = None;
                                    let delta = w.mouse_position() - position;
                                    if delta.x.abs() <= TREE_INDENT
                                        && delta.y.abs() <= TREE_INDENT
                                        && ui.rows.get(i).is_some_and(|r| {
                                            r.path == row.path && r.target == Target::Folder
                                        })
                                    {
                                        ui.folder_menu = Some((row, position));
                                        cx.notify();
                                    }
                                });
                            }),
                        ));
                    }),
                )
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(move |ui, _, _, _| {
                        if ui
                            .folder_press
                            .as_ref()
                            .is_some_and(|(held, _)| *held == path)
                        {
                            ui.folder_press = None;
                        }
                    }),
                )
        })
        .on_click(cx.listener(move |ui, event, w, cx| {
            cx.stop_propagation();
            if target.target == Target::Folder
                && matches!(event, ClickEvent::Mouse(_))
                && ui.folder_press.take().is_none()
            {
                return;
            }
            ui.perform(w, cx, |ui, w, cx| {
                ui.run_from_tree(&target, RunMode::Sequential, w, cx)
            });
        }));
        let icon = if let Some(method) = &row.method {
            method_badge(method, cx)
                .id(("method-badge", i))
                .test_support()
        } else {
            let symbol = if row.target == Target::File {
                IconName::FileText
            } else if open {
                IconName::FolderOpen
            } else {
                IconName::Folder
            };
            object_icon(symbol, cx).id(("tree-icon", i)).test_support()
        };
        let leading = if empty {
            let progress = self.pulse_progress(cx.theme().motion.duration_slow * 6, cx);
            icon.rounded_sm()
                .bg(rgb(0xfacc15).opacity(0.8 - 0.55 * progress))
                .aria_label(EMPTY_FOLDER_HINT)
                .tooltip(|w, cx| Tooltip::new(EMPTY_FOLDER_HINT).build(w, cx))
                .into_any_element()
        } else {
            div()
                .relative()
                .flex_none()
                .child(icon.group_hover("tree-row", |d| d.invisible()))
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .invisible()
                        .group_hover("tree-row", |d| d.visible())
                        .child(div().size(TREE_INDENT).child(run)),
                )
                .into_any_element()
        };
        let actions = line().flex_none().gap_0();
        let operation = |op| Self::operation(row, op, Some(i), cx);
        let actions = if let Target::Entry(index) = row.target {
            let request = row.clone();
            actions.child(operation(Operation::Import)).child(
                tool(
                    ("clone-entry", i),
                    IconName::Copy,
                    "Duplicate request",
                    cx,
                    move |ui, w, cx| {
                        cx.stop_propagation();
                        ui.prompt = None;
                        let raw = collection::read_text(&request.path)?;
                        let entry = hurlfile::parse(&raw)
                            .into_iter()
                            .find(|e| e.index == index)
                            .ok_or("Request not found")?;
                        ui.edit_entry(&request, entry, w, cx)
                    },
                )
                .xsmall(),
            )
        } else if row.target == Target::File {
            let file = row.clone();
            actions
                .child(
                    tool(
                        ("new-entry", i),
                        IconName::Plus,
                        "New request",
                        cx,
                        move |ui, w, cx| {
                            cx.stop_propagation();
                            ui.prompt = None;
                            ui.edit_entry(&file, Entry::default(), w, cx)
                        },
                    )
                    .xsmall(),
                )
                .child(operation(Operation::Import))
                .child(operation(Operation::Clone))
        } else {
            actions.children(
                [
                    ("new-file", IconName::FilePlus, "New file", true),
                    ("new-folder", IconName::FolderPlus, "New subfolder", false),
                ]
                .map(|(id, icon, label, file)| {
                    let parent = row.clone();
                    tool((id, i), icon, label, cx, move |ui, w, cx| {
                        cx.stop_propagation();
                        ui.create_dialog(parent.clone(), file, w, cx);
                        Ok(())
                    })
                    .xsmall()
                }),
            )
        };
        let title = |id: &'static str| {
            let path = path.clone();
            div()
                .id((id, i))
                .test_support()
                .flex_1()
                .truncate()
                .tooltip(move |w, cx| Tooltip::new(path.clone()).build(w, cx))
                .child(row.text.clone())
        };
        line()
            .flex_1()
            .when(row.method.is_some(), |d| d.gap_1p5())
            .child(leading)
            .child(
                line()
                    .relative()
                    .flex_1()
                    .child(title("tree-name").group_hover("tree-row", |d| d.invisible()))
                    .child(
                        line()
                            .absolute()
                            .inset_0()
                            .invisible()
                            .group_hover("tree-row", |d| d.visible())
                            .child(title("hover-name"))
                            .child(
                                actions
                                    .when(row.method.is_none(), |actions| {
                                        actions.child(operation(Operation::Rename))
                                    })
                                    .child(Self::path_actions(row, i, cx))
                                    .child(operation(Operation::Delete)),
                            ),
                    ),
            )
    }

    fn path_actions(row: &Row, i: usize, cx: &Cx) -> Div {
        let path = row.path.clone();
        line()
            .flex_none()
            .gap_0()
            .when(row.target == Target::Folder, |actions| {
                let target = row.clone();
                actions.child(
                    tool(
                        ("options", i),
                        IconName::Settings2,
                        "Options",
                        cx,
                        move |ui, w, cx| {
                            cx.stop_propagation();
                            ui.options(&target, None, w, cx)?;
                            ui.prompt = None;
                            ui.selected = Some(target.clone());
                            Ok(())
                        },
                    )
                    .xsmall(),
                )
            })
            .child(
                tool(
                    ("reveal", i),
                    IconName::ExternalLink,
                    "Reveal in file manager",
                    cx,
                    move |_, _, cx| {
                        cx.stop_propagation();
                        collection::reveal(&path)
                    },
                )
                .xsmall(),
            )
    }

    fn operation(row: &Row, op: Operation, index: Option<usize>, cx: &Cx) -> Button {
        let closing = op == Operation::Delete && row.depth == 0;
        let label = if closing { "Close folder" } else { title(op) };
        let icon = match op {
            Operation::NewRoot => IconName::FolderPlus,
            Operation::Rename => IconName::PenLine,
            Operation::Clone => IconName::Copy,
            Operation::Move => IconName::FolderInput,
            Operation::Import => IconName::Import,
            Operation::Delete if closing => IconName::X,
            Operation::Delete => IconName::Trash,
        };
        let id = match index {
            Some(i) => ElementId::from((if closing { "close-folder" } else { label }, i)),
            None => ElementId::from(label),
        };
        let row = row.clone();
        let control = tool(id, icon, label, cx, move |ui, w, cx| {
            cx.stop_propagation();
            ui.opening = None;
            if op == Operation::Delete {
                return ui.delete_dialog(row.clone(), w, cx);
            }
            if op == Operation::Import {
                ui.import_dialog(row.clone(), w, cx);
                return Ok(());
            }
            ui.name_dialog(row.clone(), op, w, cx);
            Ok(())
        });
        if index.is_some() {
            control.xsmall()
        } else {
            control
        }
    }

    fn pulse_progress(&self, duration: std::time::Duration, cx: &App) -> f32 {
        if duration.is_zero() {
            return 0.;
        }
        let Some(start) = self.pulse_start else {
            return 0.;
        };
        let elapsed = cx.background_executor().now().duration_since(start);
        gpui_kit::bounce(gpui_kit::ease_in_out)(elapsed.div_duration_f32(duration).fract())
    }

    fn schedule_pulse(&mut self, delay_ms: u64, w: &mut Window, cx: &mut Cx) {
        let delay = cx
            .background_executor()
            .timer(std::time::Duration::from_millis(delay_ms));
        self.pulse_frame = Some(cx.spawn_in(w, async move |this, cx| {
            delay.await;
            let _ = this.update_in(cx, |ui, w, _| {
                ui.pulse_frame = None;
                w.refresh();
            });
        }));
    }

    fn sidebar(&self, width: Pixels, cx: &mut Cx) -> Div {
        let filtering = matches!(self.file_filter, FileFilter::Matching(_));
        let workspace = cx.entity();
        // Keep space for the name and seven actions even in deeply nested folders.
        let max_indent = width - px(244.);
        let indent_step = TREE_INDENT.min(max_indent / 2.);
        column()
            .track_focus(&self.tree_focus)
            .size_full()
            .relative()
            .p_2()
            .pr(px(9.))
            .bg(cx.theme().sidebar)
            .child(
                div()
                    .absolute()
                    .right_0()
                    .top_0()
                    .h_full()
                    .w(px(1.))
                    .bg(cx.theme().border),
            )
            .child(
                line()
                    .pl_1()
                    .child(caption("FOLDERS", cx))
                    .child(div().flex_1())
                    .child(
                        clickable("tree-view")
                            .small()
                            .ghost()
                            .icon(IconName::Eye)
                            .tooltip("View")
                            .accessibility_label("View")
                            .dropdown_menu(move |menu, _, cx| {
                                let settings = &workspace.read(cx).settings;
                                let files = !settings.hide_files;
                                let requests = files && settings.show_requests;
                                let file_view = workspace.clone();
                                let request_view = workspace.clone();
                                let request_item = if files {
                                    menu_item("Show requests", true)
                                } else {
                                    PopupMenuItem::new("Show requests").disabled(true)
                                };
                                menu.item(menu_item("Show files", files).checked(files).on_click(
                                    move |_, w, cx| {
                                        file_view.update(cx, |ui, cx| {
                                            ui.settings.hide_files = !ui.settings.hide_files;
                                            ui.search.update(cx, |s, cx| {
                                                s.set_placeholder(ui.settings.filter_hint(), w, cx);
                                            });
                                            ui.persist();
                                            ui.refresh_rows(cx);
                                        });
                                    },
                                ))
                                .item(
                                    request_item.checked(requests).on_click(move |_, _, cx| {
                                        request_view.update(cx, |ui, cx| {
                                            ui.settings.show_requests = !requests;
                                            ui.persist();
                                            ui.refresh_rows(cx);
                                        });
                                    }),
                                )
                            }),
                    )
                    .child(tool(
                        "refresh",
                        IconName::RefreshCw,
                        "Refresh",
                        cx,
                        |ui, w, cx| {
                            ui.load_variable_files();
                            for path in ui.settings.collections.clone() {
                                ui.scan(path, w, cx);
                            }
                            Ok(())
                        },
                    )),
            )
            .child(
                Input::new(&self.search)
                    .id("filter")
                    .prefix(
                        Icon::new(IconName::Search)
                            .small()
                            .text_color(cx.theme().muted_foreground),
                    )
                    .cleanable(true)
                    .suffix(
                        line()
                            .gap_0()
                            .child(tab_button(
                                button("filter-regex", ".*", cx, |ui, w, cx| {
                                    ui.settings.regex_mode = !ui.settings.regex_mode;
                                    ui.filter_changed(cx);
                                    ui.search.update(cx, |s, cx| s.focus(w, cx));
                                    Ok(())
                                })
                                .ghost()
                                .tooltip("Use regular expression")
                                .accessibility_label("Use regular expression"),
                                self.settings.regex_mode,
                                cx,
                            ))
                            .child(tab_button(
                                action("filter-missing", cx, |ui, w, cx| {
                                    ui.settings.missing_only = !ui.settings.missing_only;
                                    ui.filter_changed(cx);
                                    ui.search.update(cx, |s, cx| {
                                        s.set_placeholder(ui.settings.filter_hint(), w, cx);
                                        s.focus(w, cx);
                                    });
                                    Ok(())
                                })
                                .ghost()
                                .child(div().text_xs().line_through().child("abc"))
                                .tooltip("Show only missing files and folders")
                                .accessibility_label("Show only missing files and folders"),
                                self.settings.missing_only,
                                cx,
                            )),
                    )
                    .aria_label(self.settings.filter_hint()),
            )
            .when_some(
                if let FileFilter::Invalid(error) = &self.file_filter {
                    Some(error.clone())
                } else {
                    None
                },
                |panel, error| {
                    panel.child(
                        div()
                            .id("filter-error")
                            .test_support()
                            .px_2()
                            .text_xs()
                            .text_color(cx.theme().danger)
                            .child("Invalid regular expression")
                            .tooltip(move |w, cx| Tooltip::new(error.clone()).build(w, cx)),
                    )
                },
            )
            .when(
                filtering
                    && (self.settings.missing_only || !self.rows.is_empty())
                    && self.rows.iter().all(|row| row.depth == 0 && !row.missing),
                |panel| {
                    panel.child(
                        caption(
                            if self.settings.missing_only {
                                "No missing items found"
                            } else if self.settings.hide_files {
                                "No matching folders"
                            } else {
                                "No matching files or requests"
                            },
                            cx,
                        )
                        .px_2(),
                    )
                },
            )
            .child(
                uniform_list(
                    "files",
                    self.rows.len(),
                    cx.processor(move |ui, range: std::ops::Range<usize>, w, cx| {
                        range
                            .map(|i| {
                                let row = &ui.rows[i];
                                let empty = !row.missing
                                    && row.target == Target::Folder
                                    && ui.empty_folder(&row.root, &row.path);
                                // Share one low-rate repaint across visible warnings, yielding to typing.
                                if (row.missing || empty)
                                    && !cx.theme().motion.duration_slow.is_zero()
                                {
                                    ui.pulse_start
                                        .get_or_insert_with(|| cx.background_executor().now());
                                    if ui.pulse_frame.is_none() && w.is_window_active() {
                                        ui.schedule_pulse(50, w, cx);
                                    }
                                }
                                let row = &ui.rows[i];
                                if row.missing {
                                    let opacity = 1.
                                        - 0.6
                                            * ui.pulse_progress(
                                                cx.theme().motion.duration_slow * 5,
                                                cx,
                                            );
                                    let row = row.clone();
                                    let label = row.text.clone();
                                    let folder = row.target == Target::Folder;
                                    let hint = missing_hint(&row.path, folder);
                                    let symbol = if folder {
                                        IconName::Folder
                                    } else {
                                        IconName::FileText
                                    };
                                    return div()
                                        .id(("file", i))
                                        .test_support()
                                        .aria_label(label.clone())
                                        .w_full()
                                        .h(px(30.))
                                        .pl(px(6.)
                                            + (indent_step * row.depth as f32).min(max_indent))
                                        .pr(px(17.))
                                        .flex()
                                        .items_center()
                                        .gap_0()
                                        .child(missing_dot(i, hint.clone(), opacity, cx))
                                        .child(object_icon(symbol, cx).mr_1())
                                        .child(
                                            missing_item(
                                                ("forget-item", i),
                                                label,
                                                hint,
                                                cx,
                                                cx.listener(move |ui, _, w, cx| {
                                                    cx.stop_propagation();
                                                    ui.perform(w, cx, |ui, w, cx| {
                                                        ui.forget_missing(&row, w, cx)
                                                    });
                                                }),
                                            )
                                            .flex_1(),
                                        );
                                }
                                let active = ui.selected.as_ref().is_some_and(|s| {
                                    s.root == row.root
                                        && s.path == row.path
                                        && (s.target == row.target
                                            || (!ui.settings.show_requests
                                                && row.target == Target::File
                                                && matches!(s.target, Target::Entry(_))))
                                });
                                let open = filtering || row.expanded(&ui.settings);
                                let expandable = row.target == Target::Folder
                                    || (row.has_requests && ui.settings.show_requests);
                                let label = if let Some(method) = &row.method {
                                    format!("{method} {}", row.text)
                                } else {
                                    row.text.clone()
                                };
                                let indent = if matches!(row.target, Target::Entry(_)) {
                                    (indent_step * (row.depth - 1) as f32).min(max_indent)
                                        + TREE_INDENT
                                } else {
                                    (indent_step * row.depth as f32).min(max_indent)
                                };
                                div()
                                    .id(("file", i))
                                    .test_support()
                                    .aria_label(label)
                                    .aria_selected(active)
                                    .w_full()
                                    .h(px(30.))
                                    .pr(px(17.))
                                    .pl(px(6.) + indent)
                                    .cursor_pointer()
                                    .flex()
                                    .gap_0()
                                    .items_center()
                                    .when(i > 0 && row.depth == 0, |d| {
                                        d.relative().child(
                                            div()
                                                .id(("root-separator", i))
                                                .test_support()
                                                .absolute()
                                                .top_0()
                                                .left_3()
                                                .right_3()
                                                .h(px(1.))
                                                .bg(cx.theme().muted_foreground.opacity(0.35)),
                                        )
                                    })
                                    .when(row.depth == 0, |d| d.font_weight(FontWeight::SEMIBOLD))
                                    .when(active, |d| {
                                        d.relative().child(
                                            div()
                                                .absolute()
                                                .left(px(4.))
                                                .right_0()
                                                .top_0()
                                                .bottom_0()
                                                .rounded_l_md()
                                                .bg(cx.theme().background)
                                                .border_l_1()
                                                .border_t_1()
                                                .border_b_1()
                                                .border_color(
                                                    cx.theme().muted_foreground.opacity(0.42),
                                                )
                                                .shadow(vec![
                                                    BoxShadow::new(
                                                        -px(1.),
                                                        px(1.),
                                                        rgb(0x111827).opacity(0.20).into(),
                                                    )
                                                    .blur_radius(px(4.)),
                                                ]),
                                        )
                                    })
                                    .when(!active, |d| {
                                        d.rounded_md()
                                            .hover(|d| d.bg(cx.theme().foreground.opacity(0.06)))
                                    })
                                    .group("tree-row")
                                    .when(row.target == Target::File && !expandable, |d| {
                                        d.child(div().w(TREE_INDENT).flex_none().when(
                                            ui.settings.show_requests,
                                            |d| {
                                                d.child(
                                                    div()
                                                        .id(("no-requests", i))
                                                        .test_support()
                                                        .aria_label("No requests")
                                                        .flex()
                                                        .justify_center()
                                                        .text_color(cx.theme().muted_foreground)
                                                        .child(Icon::new(IconName::Minus).xsmall()),
                                                )
                                            },
                                        ))
                                    })
                                    .when(expandable, |d| {
                                        let chevron = if open {
                                            IconName::ChevronDown
                                        } else {
                                            IconName::ChevronRight
                                        };
                                        d.child(
                                            clickable(("expand", i))
                                                .ghost()
                                                .xsmall()
                                                .w(TREE_INDENT)
                                                .icon(chevron)
                                                .disable_if(filtering)
                                                .accessibility_label(if open {
                                                    "Collapse"
                                                } else {
                                                    "Expand"
                                                })
                                                .on_click(cx.listener(move |ui, _, _, cx| {
                                                    cx.stop_propagation();
                                                    if let Some(row) = ui.rows.get(i).cloned() {
                                                        ui.toggle_node(&row, cx);
                                                    }
                                                })),
                                        )
                                    })
                                    .child(ui.tree_title(row, i, open, empty, cx))
                                    .when(
                                        row.depth > 0 && !matches!(row.target, Target::Entry(_)),
                                        |d| {
                                            d.on_drag(row.clone(), |source, _, _, cx| {
                                                cx.new(|_| DragLabel {
                                                    text: source.text.clone(),
                                                    offset_y: px(0.),
                                                })
                                            })
                                        },
                                    )
                                    .when(row.target == Target::Folder, |d| {
                                        let target = row.clone();
                                        d.drag_over::<Row>(|style, _, _, cx| {
                                            style.bg(cx.theme().ring.opacity(0.24))
                                        })
                                        .on_drop(
                                            cx.listener(move |ui, source: &Row, w, cx| {
                                                ui.perform(w, cx, |ui, _, _| {
                                                    ui.prepare_move(source, &target)
                                                });
                                            }),
                                        )
                                    })
                                    .on_click(cx.listener(move |ui, _, w, cx| {
                                        if let Some(row) = ui.rows.get(i) {
                                            ui.select(row.clone(), w, cx);
                                        }
                                    }))
                            })
                            .collect()
                    }),
                )
                .track_scroll(&self.tree_scroll)
                // Paint through the scrollbar gutter to the pane, leaving room for the shadow.
                .h_full()
                .flex_1()
                .ml(-px(4.))
                .mr(-px(13.))
                .map(|list| {
                    div()
                        .relative()
                        .flex()
                        .flex_1()
                        .min_h_0()
                        .mr(-px(6.))
                        .pr(px(10.))
                        .child(list)
                        .child(
                            Scrollbar::vertical(&self.tree_scroll)
                                .id("tree-scrollbar")
                                .mode(ScrollbarMode::Always)
                                .viewport_from_layout(),
                        )
                }),
            )
    }

    fn folder_open(file: usize, request: Option<(usize, usize)>, cx: &Cx) -> Div {
        let (group, id, label) = if let Some((row, _)) = request {
            ("folder-method", ("folder-open", row), "Open request in tab")
        } else {
            (
                "folder-file",
                ("folder-open-file", file),
                "Open file in tab",
            )
        };
        div()
            .flex_none()
            .invisible()
            .group_hover(group, |d| d.visible())
            .child(
                tool(id, IconName::Maximize2, label, cx, move |ui, w, cx| {
                    cx.stop_propagation();
                    let tab = &ui.tabs[ui.active];
                    let path = std::path::Path::new(&tab.path).join(&tab.results.files[file]);
                    let path = path.to_string_lossy();
                    let target = match request {
                        Some((_, index)) => Row::request(&tab.root, &path, index),
                        None => Row::file(&tab.root, &path),
                    };
                    ui.select(target, w, cx);
                    Ok(())
                })
                .xsmall()
                .size(FOLDER_OPEN_SIZE),
            )
    }

    fn folder_method(
        &self,
        row: usize,
        file: usize,
        request: &results::FolderRequest,
        cx: &Cx,
    ) -> impl IntoElement {
        let tab = &self.tabs[self.active];
        let results = &tab.results;
        let selected = results.selected == Some(file)
            && request.exchange.is_some_and(|(entry, call)| {
                results.selected_entry == Some(entry) && results.call == call
            });
        let label = request.label.clone();
        line()
            .id(("folder-method", row))
            .group("folder-method")
            .test_support()
            .aria_label(format!("{} {label}", request.method))
            .aria_selected(selected)
            .h(FOLDER_ROW_HEIGHT)
            .w_full()
            .pl_5()
            .pr_1()
            .gap_2()
            .rounded_md()
            .when(selected, |d| d.bg(cx.theme().ring.opacity(0.14)))
            .child(method_badge(&request.method, cx))
            .child(
                line()
                    .flex_1()
                    .gap_2()
                    .child(
                        div()
                            .id(("folder-label", row))
                            .test_support()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .child(label.clone()),
                    )
                    .when(!self.runner_file_missing(tab, file), |d| {
                        d.child(Self::folder_open(file, Some((row, request.index)), cx))
                    }),
            )
            .tooltip(move |w, cx| Tooltip::new(label.clone()).build(w, cx))
            .when_some(request.exchange, |d, exchange| {
                let entry = &results.reports[&file]["entries"][exchange.0];
                let status = entry["calls"][exchange.1]["response"]["status"].as_u64();
                let tone = if entry["failed"] == true || matches!(status, Some(400..=599)) {
                    BadgeTone::Failure
                } else {
                    BadgeTone::Success
                };
                d.child(badge(
                    status.map_or_else(|| "No response".to_owned(), |s| s.to_string()),
                    tone,
                    cx,
                ))
                .cursor_pointer()
                .hover(|d| d.bg(cx.theme().foreground.opacity(0.08)))
                .on_click(cx.listener(move |ui, _, w, cx| {
                    ui.tabs[ui.active]
                        .results
                        .select_exchange(file, Some(exchange), w, cx);
                    cx.notify();
                }))
            })
    }

    fn folder_results(&self, cx: &mut Cx) -> Div {
        let results = &self.tabs[self.active].results;
        let total = results.files.len();
        if total == 0 {
            return column().flex_1().p_3().child("No Hurl files to run");
        }
        let done = results.reports.len();
        column()
            .flex_1()
            .p_3()
            .child(
                line()
                    .flex_none()
                    .flex_wrap()
                    .child(caption("FOLDER RUN", cx))
                    .child(badge(format!("{done}/{total} files"), BadgeTone::Info, cx))
                    .child(badge(
                        format!("{} passed", results.passed),
                        if results.passed == 0 {
                            BadgeTone::Muted
                        } else {
                            BadgeTone::Success
                        },
                        cx,
                    ))
                    .child(badge(
                        format!("{} failed", results.failed),
                        if results.failed == 0 {
                            BadgeTone::Muted
                        } else {
                            BadgeTone::Failure
                        },
                        cx,
                    ))
                    .child(badge(
                        format!("{} no entry", results.no_entry),
                        BadgeTone::Muted,
                        cx,
                    ))
                    .child(div().flex_1())
                    .child(div().text_xs().child(format!("{} ms", results.duration_ms))),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .h(px(4.))
                    .flex_none()
                    .rounded_md()
                    .bg(cx.theme().border)
                    .children(
                        [
                            (results.passed, results::success_green()),
                            (results.failed, results::failure_red()),
                            (results.no_entry, cx.theme().muted_foreground),
                        ]
                        .map(|(count, color)| {
                            div()
                                .h_full()
                                .bg(color)
                                .w(relative(count as f32 / total as f32))
                        }),
                    ),
            )
            .child(
                uniform_list(
                    "folder-files",
                    results.folder_rows.len(),
                    cx.processor(|ui, range: std::ops::Range<usize>, _, cx| {
                        let tab = &ui.tabs[ui.active];
                        let results = &tab.results;
                        range
                            .map(|row_index| {
                                let row = &results.folder_rows[row_index];
                                let i = row.file;
                                if let Some(request) = &row.request {
                                    return ui
                                        .folder_method(row_index, i, request, cx)
                                        .into_any_element();
                                }
                                let path = &results.files[i];
                                let report = results.reports.get(&i);
                                let missing = ui.runner_file_missing(tab, i);
                                let muted = cx.theme().muted_foreground;
                                let (status, tone) = if let Some(report) = report {
                                    if results::no_entry(report) {
                                        ("(no entry)", BadgeTone::Muted)
                                    } else {
                                        (results::outcome(report), outcome_tone(report))
                                    }
                                } else if let Some(run) = &tab.running
                                    && run.active.contains_key(&i)
                                {
                                    (
                                        if run.stopping { "Stopping" } else { "Running" },
                                        BadgeTone::Info,
                                    )
                                } else if tab.running.as_ref().is_some_and(|run| !run.stopping) {
                                    ("Queued", BadgeTone::Muted)
                                } else if tab.running.is_none()
                                    && (results.reports.is_empty()
                                        || results.cleared.contains(path))
                                {
                                    ("Ready", BadgeTone::Muted)
                                } else {
                                    ("Skipped", BadgeTone::Muted)
                                };
                                let selected = report.is_some()
                                    && results.selected == Some(i)
                                    && results.selected_entry.is_none();
                                line()
                                    .h(FOLDER_ROW_HEIGHT)
                                    .w_full()
                                    .px_1()
                                    .gap_2()
                                    .rounded_md()
                                    .id(("folder-file", i))
                                    .group("folder-file")
                                    .test_support()
                                    .aria_label(format!("{path}: {status}"))
                                    .aria_selected(selected)
                                    .when(selected, |d| d.bg(cx.theme().ring.opacity(0.14)))
                                    .child(file_status(i, status, tone, cx))
                                    .child(
                                        line()
                                            .flex_1()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .id(("runner-path", i))
                                                    .test_support()
                                                    .min_w_0()
                                                    .truncate()
                                                    .when(missing, |d| {
                                                        let full_path =
                                                            std::path::Path::new(&tab.path)
                                                                .join(path);
                                                        let hint = missing_hint(
                                                            &full_path.to_string_lossy(),
                                                            false,
                                                        );
                                                        d.line_through().text_color(muted).tooltip(
                                                            move |w, cx| {
                                                                Tooltip::new(hint.clone())
                                                                    .build(w, cx)
                                                            },
                                                        )
                                                    })
                                                    .child(path.clone()),
                                            )
                                            .when(!missing, |d| {
                                                d.child(Self::folder_open(i, None, cx))
                                            }),
                                    )
                                    .when_some(report, |d, report| {
                                        d.child(
                                            div()
                                                .flex_none()
                                                .text_xs()
                                                .text_color(muted)
                                                .child(format!("{} ms", report["durationMs"])),
                                        )
                                        .cursor_pointer()
                                        .hover(|d| d.bg(cx.theme().foreground.opacity(0.08)))
                                        .on_click(
                                            cx.listener(move |ui, _, w, cx| {
                                                ui.tabs[ui.active].results.select_report(i, w, cx);
                                                cx.notify();
                                            }),
                                        )
                                    })
                                    .when(report.is_some() || missing, |d| {
                                        d.child(
                                            tool(
                                                ("clear-folder-file", i),
                                                IconName::Eraser,
                                                "Clear this file's results",
                                                cx,
                                                move |ui, _, cx| {
                                                    cx.stop_propagation();
                                                    ui.clear_runner_file(i)
                                                },
                                            )
                                            .xsmall()
                                            .size(FOLDER_OPEN_SIZE)
                                            .disable_if(ui.quitting || tab.running.is_some()),
                                        )
                                    })
                                    .into_any_element()
                            })
                            .collect::<Vec<_>>()
                    }),
                )
                .track_scroll(&results.folder_scroll)
                .flex_1()
                .min_h_0(),
            )
    }

    fn source_view(&self, cx: &mut Cx) -> Div {
        let search = &self.source_search;
        column()
            .flex_1()
            .p_3()
            .child(caption("SEARCH FOLDERS", cx))
            .child(
                line()
                    .flex_none()
                    .child(
                        div().flex_1().child(
                            Input::new(&search.input)
                                .id("source-query")
                                .aria_label("Search saved Hurl files")
                                .cleanable(true),
                        ),
                    )
                    .child(
                        button("search-files", "Search", cx, |ui, _, cx| {
                            ui.search_sources(cx);
                            Ok(())
                        })
                        .primary(),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(search.status.clone()),
            )
            .child(
                uniform_list(
                    "source-results",
                    search.hits.len(),
                    cx.processor(|ui, range: std::ops::Range<usize>, _, cx| {
                        range
                            .map(|i| {
                                let hit = &ui.source_search.hits[i];
                                let path = std::path::Path::new(&hit.path)
                                    .strip_prefix(&hit.root)
                                    .unwrap_or_else(|_| std::path::Path::new(&hit.path));
                                let label = format!(
                                    "{}/{}:{}",
                                    basename(&hit.root),
                                    path.display(),
                                    hit.line + 1
                                );
                                column()
                                    .gap_0()
                                    .p_2()
                                    .cursor_pointer()
                                    .id(("hit", i))
                                    .test_support()
                                    .aria_label(label.clone())
                                    .hover(|row| row.bg(cx.theme().ring.opacity(0.08)))
                                    .child(
                                        div()
                                            .truncate()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(label),
                                    )
                                    .child(div().truncate().child(hit.preview.clone()))
                                    .on_click(cx.listener(move |ui, _, w, cx| {
                                        ui.perform(w, cx, |ui, w, cx| ui.open_hit(i, w, cx));
                                    }))
                            })
                            .collect::<Vec<_>>()
                    }),
                )
                .flex_1(),
            )
    }

    fn content(&self, available: Pixels, w: &mut Window, cx: &mut Cx) -> Div {
        let Some(tab) = self.tabs.get(self.active) else {
            return column()
                .flex_1()
                .items_center()
                .justify_center()
                .child(
                    Icon::new(IconName::ArrowRightLeft)
                        .size(px(40.))
                        .text_color(cx.theme().ring),
                )
                .child(
                    div()
                        .text_2xl()
                        .font_weight(FontWeight::BOLD)
                        .child("Hurl UI"),
                )
                .child(div().text_color(cx.theme().muted_foreground).child(
                    if self.settings.collections.is_empty() {
                        "Open a folder to edit and run Hurl requests."
                    } else {
                        "Select a request or search your folders."
                    },
                ))
                .child(
                    line()
                        .mt_2()
                        .child(
                            button("welcome-open", "Open folder", cx, |ui, w, cx| {
                                ui.open(w, cx);
                                Ok(())
                            })
                            .icon(IconName::FolderOpen)
                            .primary(),
                        )
                        .when(!self.settings.collections.is_empty(), |line| {
                            line.child(
                                button("welcome-find", "Find request", cx, |ui, w, cx| {
                                    ui.find_request(w, cx);
                                    Ok(())
                                })
                                .icon(IconName::Search),
                            )
                        }),
                );
        };
        let missing = self.missing_target(tab);
        if let Some(target) = missing
            && !(matches!(tab.document, Document::Runner) && !tab.results.reports.is_empty())
        {
            return column()
                .flex_1()
                .p_3()
                .items_center()
                .justify_center()
                .text_color(cx.theme().muted_foreground)
                .child(missing_hint(&tab.path, target == Target::Folder));
        }
        let runnable = matches!(
            tab.document,
            Document::Entry(_) | Document::File(_) | Document::Runner
        );
        let running = tab.running.is_some();
        let file_only = matches!(tab.document, Document::File(_))
            && tab.assist.is_none()
            && (tab.hide_response || (!running && tab.results.reports.is_empty()));
        let mut tools = line()
            .flex_none()
            .gap_2()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(cx.theme().border);
        if let Document::Entry(form) = &tab.document {
            tools = request_fields(tools, form, cx);
        } else {
            tools = tools.child(
                div().flex_1().truncate().child(
                    basename(if matches!(tab.document, Document::Environment { .. }) {
                        &tab.path
                    } else {
                        &tab.title
                    })
                    .to_owned(),
                ),
            );
        }
        if matches!(tab.document, Document::File(_)) && !file_only {
            tools = tools.child(
                tool(
                    "expand-file",
                    IconName::Maximize2,
                    "Show file only",
                    cx,
                    |ui, w, cx| {
                        let tab = &mut ui.tabs[ui.active];
                        tab.clear_link();
                        tab.assist = None;
                        tab.hide_response = true;
                        if let Document::File(code) = &tab.document {
                            w.focus(&code.read(cx).focus_handle(cx), cx);
                        }
                        Ok(())
                    },
                )
                .disable_if(
                    tab.assist
                        .as_ref()
                        .is_some_and(|a| a.error.is_some() || a.changed.get()),
                ),
            );
        }
        if matches!(tab.document, Document::File(_)) {
            tools = tools
                .child(
                    tool(
                        "format-file",
                        IconName::Paintbrush,
                        "Format file (hurlfmt --in-place)",
                        cx,
                        Workspace::format_file,
                    )
                    .disable_if(running || self.quitting || tab.formatting.is_some()),
                )
                .child(
                    tool(
                        "show-whitespace",
                        IconName::Pilcrow,
                        "Show whitespace",
                        cx,
                        |ui, _, _| {
                            let tab = &mut ui.tabs[ui.active];
                            tab.show_whitespace = !tab.show_whitespace;
                            Ok(())
                        },
                    )
                    .toggled(tab.show_whitespace)
                    .selected(tab.show_whitespace),
                );
        }
        if tab.edit_key().is_some() {
            for (id, icon, label, redo) in [
                ("undo", IconName::Undo2, "Undo", false),
                ("redo", IconName::Redo2, "Redo", true),
            ] {
                tools = tools.child(
                    tool(id, icon, label, cx, move |ui, w, cx| ui.step(redo, w, cx))
                        .disable_if(!self.can_step(tab, redo)),
                );
            }
        }
        if matches!(tab.document, Document::Entry(_)) {
            tools = tools.child(
                tool(
                    "chain",
                    IconName::Link,
                    "Chain: run previous requests first",
                    cx,
                    |ui, _, _| {
                        ui.settings.prefs.chain_entries = !ui.settings.prefs.chain_entries;
                        ui.persist();
                        Ok(())
                    },
                )
                .toggled(self.settings.prefs.chain_entries)
                .selected(self.settings.prefs.chain_entries),
            );
        }
        if runnable {
            let empty = missing.is_some()
                || (matches!(tab.document, Document::Runner)
                    && self.empty_folder(&tab.root, &tab.path));
            if empty && !running {
                tools = tools.child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(EMPTY_FOLDER_HINT),
                );
            } else {
                if matches!(tab.document, Document::Runner) {
                    tools = tools.child(runner_mode_switch(
                        tab.run_mode,
                        running || self.quitting,
                        cx,
                    ));
                }
                tools = tools.child(
                    button(
                        "run",
                        if matches!(tab.document, Document::Entry(_)) {
                            "Send"
                        } else {
                            "Run"
                        },
                        cx,
                        Workspace::run,
                    )
                    .icon(IconName::SendHorizontal)
                    .with_size(gpui_kit::component::Size::Medium)
                    .loading(running)
                    .primary()
                    .when(running, |b| b.info().cursor_default())
                    .disable_if(self.quitting),
                );
            }
            if let Some(run) = &tab.running {
                tools = tools.child(
                    button("stop", "Stop", cx, |ui, _, _| {
                        ui.cancel(ui.active);
                        Ok(())
                    })
                    .icon(IconName::Square)
                    .with_size(gpui_kit::component::Size::Medium)
                    .danger()
                    .disable_if(run.stopping),
                );
            }
            tools = tools.child(
                tool(
                    "clear-results",
                    IconName::Eraser,
                    "Clear results",
                    cx,
                    |ui, _, _| ui.clear_results(ui.active),
                )
                .disable_if(running || self.quitting || tab.results.reports.is_empty()),
            );
        }
        let mut view = column().flex_1().gap_0().child(tools);
        if let Some(warning) = &tab.warning {
            view = view.child(div().text_color(cx.theme().danger).child(warning.clone()));
        }
        if let Some(error) = &tab.save_error
            && !tab.assist.as_ref().is_some_and(|a| a.error.is_some())
        {
            view = view.child(
                div()
                    .px_3()
                    .py_1()
                    .text_xs()
                    .text_color(cx.theme().danger)
                    .child(format!("Not saved: {error}")),
            );
        }
        if let Some(error) = tab.assist.as_ref().and_then(|a| a.error.clone()) {
            view = view.child(
                line()
                    .px_3()
                    .flex_none()
                    .text_xs()
                    .text_color(cx.theme().danger)
                    .child(div().flex_1().child(format!("Form not applied: {error}")))
                    .child(button("discard-edit", "Discard edit", cx, |ui, _, cx| {
                        let tab = &mut ui.tabs[ui.active];
                        tab.dirty
                            .set(tab.document.source(&tab.original, cx)? != tab.original);
                        if !tab.dirty.get() {
                            tab.staged.clear();
                        }
                        tab.save_error = None;
                        tab.assist = None;
                        Ok(())
                    })),
            );
        }
        if let Some(message) = &tab.syntax_message {
            view = view.child(
                line()
                    .flex_none()
                    .px_3()
                    .py_1()
                    .bg(results::failure_red())
                    .text_color(rgb(0xffffff))
                    .child(Icon::new(IconName::CircleAlert).small())
                    .child(
                        div()
                            .text_xs()
                            .max_h(px(66.))
                            .id("syntax-message")
                            .overflow_y_scroll()
                            .child(message.clone()),
                    ),
            );
        }
        let stacked = self.settings.prefs.layout == "vertical";
        // Files keep their own left pane; only the request/response pair rotates.
        let vertical = stacked && !matches!(tab.document, Document::File(_));
        let response_below = vertical || (stacked && tab.assist.is_some());
        let mut body = column().flex_1().p_3();
        match &tab.document {
            Document::Missing(..) => unreachable!("handled before building the toolbar"),
            Document::Search => return self.source_view(cx),
            Document::VariableFiles => return self.variable_files_view(cx),
            Document::File(state) => {
                let invalid = tab.assist.as_ref().is_some_and(|a| a.error.is_some());
                let index = tab
                    .file_index
                    .get_or_init(|| editor::FileIndex::new(&state.read(cx).value()));
                body = body.child(
                    div()
                        .size_full()
                        .relative()
                        .id("raw-editor")
                        .test_support()
                        .capture_action({
                            let state = state.clone();
                            move |_: &IndentInline, w, cx| {
                                if state.read(cx).completion_menu_state().open {
                                    let enter = Enter {
                                        secondary: false,
                                        shift: false,
                                    };
                                    if state.update(cx, |s, cx| {
                                        s.route_overlay_action(Box::new(enter), w, cx)
                                    }) {
                                        cx.stop_propagation();
                                    }
                                }
                            }
                        })
                        .on_mouse_move(cx.listener(Workspace::hover_file))
                        .capture_any_mouse_down(cx.listener(
                            |ui, event: &gpui_kit::MouseDownEvent, _, cx| {
                                if !ui.file_help.as_ref().is_some_and(|help| {
                                    help.open || (event.position - help.button).magnitude() <= 15.
                                }) {
                                    ui.clear_file_help(cx);
                                }
                            },
                        ))
                        .on_hover(cx.listener(|ui, inside: &bool, w, cx| {
                            if !inside
                                && !ui
                                    .file_help
                                    .as_ref()
                                    .is_some_and(|h| h.keep_visible(w.mouse_position()))
                            {
                                ui.clear_file_help(cx);
                            }
                        }))
                        .on_mouse_up(
                            gpui_kit::MouseButton::Left,
                            cx.listener(Workspace::assist_click),
                        )
                        .child(
                            Editor::new(state)
                                .readonly(invalid)
                                .aria_label("Hurl file")
                                .h(relative(1.)),
                        )
                        .when(tab.show_whitespace, |d| d.child(whitespace_marks(state)))
                        .child(gutter_actions(
                            state,
                            index.methods.clone(),
                            GutterAction::Run,
                            cx,
                        ))
                        .children(self.help_button(state, cx)),
                );
            }
            Document::Entry(form) => body = form_view(form, false, cx),
            Document::Runner => body = self.folder_results(cx),
            Document::Environment { rows, filter, .. } => {
                body = body
                    .child(div().text_xs().truncate().child(tab.path.clone()))
                    .child(
                        line()
                            .child(
                                div().flex_1().child(
                                    Input::new(filter)
                                        .id("variable-filter")
                                        .aria_label("Filter variable names")
                                        .cleanable(true),
                                ),
                            )
                            .child(badge(
                                format!("{} secrets", rows.iter().filter(|r| r.secret).count()),
                                BadgeTone::Info,
                                cx,
                            )),
                    )
                    .child(pair_table(rows, Some(filter), None, None, cx));
                let (id, list_min, editor_min) = if vertical {
                    ("variables-stacked", px(125.), px(180.))
                } else {
                    ("variables-side-by-side", px(360.), px(320.))
                };
                let editor = view
                    .size_full()
                    .when(vertical, |d| d.border_t_1())
                    .when(!vertical, |d| d.border_l_1())
                    .border_color(cx.theme().border)
                    .child(body);
                let split = fit::split(id, vertical, Fit::Variables, w, cx)
                    .child(
                        resizable_panel()
                            .size_range(list_min..Pixels::MAX)
                            .child(self.variable_files_view(cx).size_full()),
                    )
                    .child(
                        resizable_panel()
                            .size_range(editor_min..Pixels::MAX)
                            .child(editor),
                    );
                return column().flex_1().child(
                    div()
                        .id("variables-layout")
                        .size_full()
                        .overflow_scroll()
                        .child(
                            div()
                                .size_full()
                                .when(vertical, |d| d.min_h(list_min + editor_min))
                                .when(!vertical, |d| d.min_w(list_min + editor_min))
                                .child(split),
                        ),
                );
            }
            Document::Options(_) | Document::Preferences { .. } => {
                body = body.gap_3().when(!vertical, |d| d.flex_row());
                let mut config = column().flex_1().id("config").p(px(4.)).overflow_y_scroll();
                let state = match &tab.document {
                    Document::Preferences {
                        path,
                        args,
                        options,
                        verbosity,
                    } => {
                        config = config
                            .child("Hurl binary")
                            .child(
                                div()
                                    .id("binary-path")
                                    .when(path.read(cx).value().is_empty(), |d| {
                                        d.tooltip(|w, cx| {
                                            Tooltip::new(editor::automatic_hurl_path()).build(w, cx)
                                        })
                                    })
                                    .child(Input::new(path).id("binary").aria_label("Hurl binary")),
                            )
                            .child("Extra arguments")
                            .child(Input::new(args).id("args").aria_label("Extra arguments"))
                            .child(line().flex_wrap().child("Verbosity").children(
                                ["none", "verbose", "very-verbose"].into_iter().map(|v| {
                                    button(v, v, cx, move |ui, _, _| {
                                        let tab = &mut ui.tabs[ui.active];
                                        if let Document::Preferences { verbosity, .. } =
                                            &mut tab.document
                                        {
                                            *verbosity = v.into();
                                            tab.dirty.set(true);
                                        }
                                        Ok(())
                                    })
                                    .selected(verbosity == v)
                                }),
                            ));
                        options
                    }
                    Document::Options(options) => options,
                    _ => unreachable!(),
                };
                let search = self.option_search.read(cx).value().trim().to_lowercase();
                let matches = options::catalog()
                    .options
                    .iter()
                    .filter(|o| {
                        o.settable()
                            && (search.is_empty()
                                || format!("--{}", o.long).contains(&search)
                                || o.help
                                    .as_ref()
                                    .is_some_and(|s| s.to_lowercase().contains(&search)))
                    })
                    .collect::<Vec<_>>();
                body = body
                    .child(
                        config.child("Options (one --option value per line)").child(
                            column().flex_1().min_h(px(110.)).child(
                                Editor::new(state)
                                    .aria_label("Hurl options")
                                    .h(relative(1.)),
                            ),
                        ),
                    )
                    .child(
                        column()
                            .flex_1()
                            .child(
                                Input::new(&self.option_search)
                                    .id("option-search")
                                    .aria_label("Filter options")
                                    .prefix(Icon::new(IconName::Search).small())
                                    .cleanable(true),
                            )
                            .when(matches.is_empty(), |panel| {
                                panel.child(caption("No matching options", cx))
                            })
                            .child(
                                column()
                                    .flex_1()
                                    .id("catalog")
                                    .overflow_y_scroll()
                                    .children(
                                        matches
                                            .into_iter()
                                            .map(|option| catalog_item(option, state, cx)),
                                    ),
                            ),
                    );
            }
        }
        if file_only {
            return view.child(body);
        }
        if runnable {
            let min_height = match &tab.document {
                Document::Entry(form) if form.section == 8 => px(500.),
                Document::Runner => px(110.),
                _ => px(260.),
            };
            let (split, left) = if vertical {
                (
                    fit::split("stacked", true, Fit::Content { min_height }, w, cx),
                    resizable_panel().size_range(px(110.)..Pixels::MAX),
                )
            } else if let Document::File(code) = &tab.document {
                let editor = code.read(cx);
                let text_width = *tab.line_width.get_or_init(|| {
                    longest_line(&editor.value(), editor.indent_tab_size().tab_size, w, cx)
                });
                // Both layers of padding, the editor's wrap margin and room for the caret.
                let gutter = editor.text_origin_offset().unwrap_or(px(46.));
                let min = px(150.);
                let width = (text_width + gutter + px(58.)).max(min);
                let reserve = px(420.).min(available * 0.6);
                let preferred = width.min((available - reserve).max(min));
                let fit_width = if tab.assist.is_some() && !stacked {
                    preferred
                } else {
                    width.min((available - px(210.)).max(min))
                };
                (
                    fit::split(
                        "file-split",
                        false,
                        Fit::File {
                            preferred,
                            width: fit_width,
                        },
                        w,
                        cx,
                    ),
                    resizable_panel()
                        .size(preferred)
                        .fixed()
                        .size_range(min..(available - px(210.)).max(min)),
                )
            } else {
                (
                    fit::split("side-by-side", false, Fit::Content { min_height }, w, cx),
                    resizable_panel().size_range(px(210.)..Pixels::MAX),
                )
            };
            let min = if vertical { px(110.) } else { px(210.) };
            let request = column()
                .size_full()
                .id("request-panel")
                .when_some(tab.form().filter(|_| tab.assist.is_none()), |d, form| {
                    d.track_scroll(&form.panel)
                })
                .overflow_y_scroll()
                .child(body.min_h(min_height));
            let response = column()
                .size_full()
                .id("response-panel")
                .test_support()
                .track_scroll(&tab.results.panel)
                .overflow_y_scroll()
                .when(response_below, |panel| panel.border_t_1())
                .when(!response_below, |panel| panel.border_l_1())
                .border_color(cx.theme().border)
                .child(output(self, tab, cx).min_h(px(225.)));
            if let (Document::File(code), Some(assist)) = (&tab.document, &tab.assist) {
                let form = &assist.form;
                let min_height = px(if form.section == 8 { 480. } else { 310. });
                let panel = column()
                    .size_full()
                    .id("assist-panel")
                    .test_support()
                    .track_scroll(&form.panel)
                    .overflow_x_scroll()
                    .overflow_y_scroll()
                    .child(form_view(form, true, cx).min_w(px(210.)).min_h(min_height));
                let (right, form_min, response_min) = if stacked {
                    (
                        fit::split("assist-stacked", true, Fit::Content { min_height }, w, cx),
                        px(135.),
                        px(100.),
                    )
                } else {
                    (
                        fit::split(
                            "assist-side-by-side",
                            false,
                            Fit::Content { min_height },
                            w,
                            cx,
                        ),
                        px(210.),
                        px(210.),
                    )
                };
                let right = right
                    .child(
                        resizable_panel()
                            .size_range(form_min..Pixels::MAX)
                            .child(panel),
                    )
                    .child(
                        resizable_panel()
                            .size_range(response_min..Pixels::MAX)
                            .child(response),
                    );
                let right = div()
                    .id("assist-layout")
                    .size_full()
                    .overflow_x_scroll()
                    .child(
                        div()
                            .size_full()
                            .when(!stacked, |d| d.min_w(form_min + response_min))
                            .child(right),
                    );
                return view.child(
                    column()
                        .relative()
                        .flex_1()
                        .child(
                            split
                                .child(left.child(request))
                                .child(resizable_panel().size_range(min..Pixels::MAX).child(right)),
                        )
                        .children(
                            tab.test_outline(stacked, cx)
                                .or_else(|| assist.linked.then(|| assist.outline(code, cx))),
                        ),
                );
            }
            return view.child(
                column()
                    .relative()
                    .flex_1()
                    .child(
                        split.child(left.child(request)).child(
                            resizable_panel()
                                .size_range(min..Pixels::MAX)
                                .child(response),
                        ),
                    )
                    .children(tab.test_outline(vertical, cx)),
            );
        }
        view.child(body)
    }

    fn commands(&self, w: &mut Window, cx: &mut Cx) {
        let state = cx.new(|cx| CommandState::new(w, cx));
        let focus = self.focus.clone();
        let mut commands: Vec<(&str, IconName, Box<dyn Action>)> = vec![
            ("Find request", IconName::Search, Box::new(FindRequest)),
            (
                folders::SEARCH_TITLE,
                IconName::FolderSearch,
                Box::new(FindHurlFolders),
            ),
            (
                "Search file contents",
                IconName::Search,
                Box::new(FindSource),
            ),
            ("Open folder", IconName::FolderOpen, Box::new(Open)),
            (
                "Toggle sidebar",
                IconName::PanelLeft,
                Box::new(ToggleSidebar),
            ),
            ("Toggle layout", IconName::Columns2, Box::new(ToggleLayout)),
            ("Change theme", IconName::Sun, Box::new(ChangeTheme)),
            ("Preferences", IconName::Settings, Box::new(Preferences)),
        ];
        if let Some(tab) = self.tabs.get(self.active) {
            if self.can_step(tab, false) {
                commands.push(("Undo", IconName::Undo2, Box::new(Undo)));
            }
            if self.can_step(tab, true) {
                commands.push(("Redo", IconName::Redo2, Box::new(Redo)));
            }
            if tab.running.is_some() {
                commands.push(("Stop run", IconName::Square, Box::new(StopRun)));
            } else {
                if matches!(tab.document, Document::File(_) | Document::Entry(_))
                    || matches!(tab.document, Document::Runner)
                        && !self.empty_folder(&tab.root, &tab.path)
                {
                    commands.push((
                        "Send request or run",
                        IconName::SendHorizontal,
                        Box::new(SendRequest),
                    ));
                }
                commands.push(("Close tab", IconName::X, Box::new(CloseTab)));
            }
        }
        let commands = std::rc::Rc::new(commands);
        w.open_dialog(cx, move |dialog, _, cx| {
            let focus = focus.clone();
            let query = state.read(cx).query(cx);
            let selected = state.read(cx).selected_index().map_or(0, |ix| ix.row);
            let items = commands.iter().enumerate().map(|(i, &(label, icon, _))| {
                let query = query.clone();
                CommandItem::new().label(label).child(move |w, cx| {
                    let color = if i == selected {
                        cx.theme().accent_foreground
                    } else {
                        cx.theme().muted_foreground
                    };
                    line()
                        .flex_1()
                        .gap_2()
                        .mx_neg_2()
                        .my_neg_1p5()
                        .px_2()
                        .py_1p5()
                        .cursor_pointer()
                        .child(Icon::new(icon).size_4().text_color(color))
                        .child(
                            Label::new(label)
                                .line_height(w.text_style().line_height)
                                .highlights(query.trim()),
                        )
                })
            });
            let commands = commands.clone();
            dialog
                .entrance(DialogEntrance::Fade)
                .width(px(490.))
                .close_button(false)
                .child(
                    Command::new(&state)
                        .placeholder("Type a command...")
                        .aria_label("Command palette")
                        .items(items)
                        .max_h(px(294.))
                        .on_query(|_, w, _| w.refresh())
                        .on_select(|_, w, _| w.refresh())
                        .on_confirm(move |index, w, cx| {
                            w.close_dialog(cx);
                            focus.dispatch_action(commands[index.row].2.as_ref(), w, cx);
                        }),
                )
        });
    }

    fn about(&self, w: &mut Window, cx: &mut Cx) {
        let versions = cx.new(|_| [None, None]);
        for (i, name) in ["hurl", "hurlfmt"].into_iter().enumerate() {
            let path = self.settings.prefs.hurl_path.clone();
            let task = cx.background_spawn(async move {
                let program = if name == "hurl" {
                    runner::locate(name, &path)
                } else {
                    runner::locate_hurlfmt(&path)
                };
                let program = program.ok_or_else(|| format!("{name} binary not found"))?;
                runner::version_output(&program)
            });
            let versions = versions.clone();
            cx.spawn_in(w, async move |this, cx| {
                let output = task.await;
                let _ = this.update_in(cx, |_, w, cx| {
                    versions.update(cx, |versions, _| versions[i] = Some(output));
                    w.refresh();
                });
            })
            .detach();
        }
        w.open_alert_dialog(cx, move |dialog, w, cx| {
            let outputs = versions.read(cx);
            dialog
                .entrance(DialogEntrance::Fade)
                .centered()
                .width(px(620.))
                .title(concat!("Hurl UI ", env!("CARGO_PKG_VERSION")))
                .child(
                    column()
                        .id("tool-versions")
                        .max_h(w.viewport_size().height * 0.55)
                        .overflow_y_scroll()
                        .children(
                            ["hurl --version", "hurlfmt --version"]
                                .into_iter()
                                .enumerate()
                                .map(|(i, command)| {
                                    let (text, color) = match &outputs[i] {
                                        Some(Ok(text)) => (text.as_str(), cx.theme().foreground),
                                        Some(Err(error)) => (error.as_str(), cx.theme().danger),
                                        None => ("Loading...", cx.theme().muted_foreground),
                                    };
                                    column()
                                        .flex_none()
                                        .gap_1()
                                        .child(caption(command, cx))
                                        .child(
                                            div()
                                                .id(("version-output", i))
                                                .test_support()
                                                .aria_label(text.to_owned())
                                                .rounded_md()
                                                .p_2()
                                                .bg(cx.theme().sidebar)
                                                .font_family(cx.theme().mono_font_family.clone())
                                                .text_sm()
                                                .text_color(color)
                                                .child(text.to_owned()),
                                        )
                                }),
                        ),
                )
                .footer(dialog_footer("Close", false, ButtonVariant::Primary, cx))
        });
    }

    fn change_theme(&mut self, w: &mut Window, cx: &mut Cx) -> Outcome {
        self.settings.prefs.theme = match self.settings.prefs.theme.as_str() {
            "dark" => "light",
            _ => "dark",
        }
        .into();
        self.theme(w, cx);
        self.persist();
        Ok(())
    }

    fn find_request(&mut self, w: &mut Window, cx: &mut Cx) {
        self.sidebar = true;
        self.search.update(cx, |field, cx| {
            field.focus(w, cx);
            field.select_all(w, cx);
        });
        cx.notify();
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Cx) -> impl IntoElement {
        if let Some(tab) = self.tabs.get_mut(self.active) {
            if let Document::Environment { rows, .. } = &mut tab.document {
                if editor::needs_row(rows, |row| row.empty(cx)) {
                    rows.push(Pair::new("", "", false, &tab.dirty, window, cx));
                }
            } else if tab.form().is_some() {
                let dirty = tab.form_dirty().clone();
                tab.edit_form().ensure_empty_row(&dirty, window, cx);
            }
        }
        let vertical = self.settings.prefs.layout == "vertical";
        let padding = gpui_kit::component::window_paddings(window);
        let inner_width =
            window.viewport_size().width - FRAME_INSET * 2. - padding.left - padding.right;
        let theme = match self.settings.prefs.theme.as_str() {
            "dark" => IconName::Moon,
            _ => IconName::Sun,
        };
        let rotation = transition(
            "logo-rotation",
            if self.logo_hovered {
                std::f32::consts::PI
            } else {
                0.
            },
            Transition::new(cx.theme().motion.duration_slow),
            window,
            cx,
        );
        let folder_tools = line()
            .flex_none()
            .occlude()
            .child(
                line()
                    .id("about")
                    .test_support()
                    .aria_label("About Hurl UI")
                    .flex_none()
                    .mr_3()
                    .cursor_pointer()
                    .hover(|d| d.text_color(cx.theme().ring))
                    .tooltip(|w, cx| Tooltip::new("About Hurl UI").build(w, cx))
                    .on_hover(cx.listener(|ui, hovered: &bool, _, cx| {
                        ui.logo_hovered = *hovered;
                        cx.notify();
                    }))
                    .on_click(cx.listener(|ui, _, w, cx| ui.about(w, cx)))
                    .child(
                        Icon::new(IconName::ArrowRightLeft)
                            .rotate(gpui_kit::radians(rotation))
                            .size(px(22.))
                            .text_color(cx.theme().ring),
                    )
                    .child(
                        div()
                            .text_size(px(23.))
                            .line_height(px(22.))
                            .font_weight(FontWeight::BOLD)
                            .child("Hurl UI"),
                    ),
            )
            .child(
                tool(
                    "sidebar",
                    if self.sidebar {
                        IconName::PanelLeftClose
                    } else {
                        IconName::PanelLeftOpen
                    },
                    "Toggle sidebar",
                    cx,
                    |ui, _, _| {
                        ui.sidebar = !ui.sidebar;
                        Ok(())
                    },
                )
                .ghost(),
            )
            .child(tool(
                "open",
                IconName::FolderOpen,
                "Open folder",
                cx,
                |ui, w, cx| {
                    ui.open(w, cx);
                    Ok(())
                },
            ))
            .child(tool(
                "new-root",
                IconName::FolderPlus,
                "Create folder",
                cx,
                |ui, w, cx| {
                    ui.pick_folder(true, w, cx);
                    Ok(())
                },
            ))
            .child(tool(
                "search-hurl-folders",
                IconName::FolderSearch,
                folders::SEARCH_TITLE,
                cx,
                |ui, w, cx| {
                    ui.search_folders_dialog(w, cx);
                    Ok(())
                },
            ));
        let settings_tools = line()
            .occlude()
            .pr_3()
            .child(self.variable_selector(cx))
            .child(
                tool(
                    "layout",
                    if vertical {
                        IconName::Columns2
                    } else {
                        IconName::Rows2
                    },
                    if vertical {
                        "Show side by side"
                    } else {
                        "Stack panels"
                    },
                    cx,
                    |ui, _, _| {
                        ui.layout();
                        Ok(())
                    },
                )
                .ghost(),
            )
            .child(
                tool("theme", theme, "Change theme", cx, Workspace::change_theme)
                    .tooltip(format!("Theme: {}", self.settings.prefs.theme)),
            )
            .child(tool(
                "preferences",
                IconName::Settings,
                "Preferences",
                cx,
                Workspace::preferences,
            ));
        // Some Linux desktops only put Close in their preferred button layout.
        let client_controls = cfg!(target_os = "linux")
            && matches!(
                window.window_decorations(),
                gpui_kit::Decorations::Client { .. }
            );
        let settings_tools = settings_tools.when(client_controls, |tools| {
            let workspace = cx.entity();
            let (zoom, icon) = if window.is_maximized() {
                ("Restore", IconName::WindowRestore)
            } else {
                ("Maximize", IconName::WindowMaximize)
            };
            let control = |id, icon, label: &'static str| {
                clickable(id)
                    .ghost()
                    .icon(icon)
                    .accessibility_label(label)
                    .tooltip(label)
            };
            tools
                .child(div().mx_1().w(px(1.)).h(px(18.)).bg(cx.theme().border))
                .child(
                    control("minimize", IconName::WindowMinimize, "Minimize")
                        .on_click(|_, w, _| w.minimize_window()),
                )
                .child(control("maximize", icon, zoom).on_click(|_, w, _| w.zoom_window()))
                .child(control("close", IconName::WindowClose, "Close").on_click(
                    move |_, window, cx| {
                        if Self::should_close(workspace.clone(), window, cx) {
                            window.remove_window();
                        }
                    },
                ))
        });
        let bar = TitleBar::new()
            .h(px(46.))
            .rounded_t_md()
            .bg(cx.theme().sidebar)
            .border_color(cx.theme().border)
            .window_controls(!client_controls)
            .child(folder_tools)
            .child(settings_tools);
        if !cx.has_active_drag() {
            self.dragged_tab = None;
        }
        let dragged = self.dragged_tab.as_ref().and_then(|source| {
            self.tabs
                .iter()
                .position(|tab| tab.dirty.same_document(source))
        });
        // Both slots bordering the source would reinsert it in its current position.
        let accepts = |slot: usize| dragged.is_some_and(|from| slot != from && slot != from + 1);
        let mut body = column().size_full().gap_0();
        if let Some(prompt) = &self.prompt {
            let contents = if prompt.row.target == Target::Folder {
                "and all contents"
            } else {
                "and its options"
            };
            body = body.child(
                line()
                    .p_2()
                    .flex_none()
                    .bg(cx.theme().ring.opacity(0.08))
                    .child(div().flex_1().text_xs().child(format!(
                        "Move {} {contents} to {}?",
                        prompt.row.path, prompt.destination
                    )))
                    .child(button("confirm", "Move", cx, Workspace::apply).primary())
                    .child(button("dismiss", "Cancel", cx, |ui, _, _| {
                        ui.prompt = None;
                        Ok(())
                    })),
            );
        }
        if !self.tabs.is_empty() {
            let outline = cx.theme().ring.opacity(0.65);
            let overflow = self.tab_overflow.get();
            let measured = self.tab_overflow.clone();
            let scroll = self.tab_scroll.clone();
            let active_item = self.tabs.len() - 1 - self.active;
            body = body.child(
                line()
                    .relative()
                    .flex_none()
                    .gap_0()
                    .h(px(38.))
                    .overflow_hidden()
                    .bg(cx.theme().sidebar)
                    .on_children_prepainted(move |_, w, _| {
                        // Discount the space taken by the arrows themselves when the bar grows.
                        let reserved = if overflow { TAB_NAV_WIDTH } else { px(0.) };
                        let needed = scroll.max_offset().x > reserved;
                        if measured.replace(needed) != needed {
                            scroll.scroll_to_item(active_item);
                            w.request_animation_frame();
                        }
                    })
                    .child(div().absolute().bottom_0().w_full().h(px(1.)).bg(outline))
                    .child(
                        line()
                            .items_end()
                            .gap(px(4.))
                            .px_1()
                            .h_full()
                            .flex_1()
                            .id("tabs")
                            .overflow_x_scroll()
                            .track_scroll(&self.tab_scroll)
                            .on_drag_move::<DragTab>({
                                let scroll = self.tab_scroll.clone();
                                move |event, w, _| {
                                    let p = event.event.position;
                                    if !event.bounds.contains(&p) {
                                        return;
                                    }
                                    let mut offset = scroll.offset();
                                    let edge = px(24.);
                                    let delta = (event.bounds.left() + edge - p.x).max(px(0.))
                                        - (p.x - event.bounds.right() + edge).max(px(0.));
                                    offset.x =
                                        (offset.x + delta).clamp(-scroll.max_offset().x, px(0.));
                                    if offset != scroll.offset() {
                                        scroll.set_offset(offset);
                                        w.refresh();
                                    }
                                }
                            })
                            .children(self.tabs.iter().enumerate().rev().map(|(i, tab)| {
                                let active = i == self.active;
                                let icon = tab_icon(tab, i, window, cx);
                                let label = basename(&tab.title).to_owned();
                                let request_name = match &tab.document {
                                    Document::Entry(form) => form.entry.name(),
                                    _ => String::new(),
                                };
                                let label = if request_name.is_empty() {
                                    label
                                } else {
                                    request_name
                                };
                                let target = self.missing_target(tab);
                                let missing = target.is_some();
                                let title = if let Some(target) = target {
                                    missing_hint(&tab.path, target == Target::Folder)
                                } else {
                                    tab.title.clone()
                                };
                                let close_hint =
                                    missing.then(|| format!("{title}. Remove from history"));
                                let status = if missing {
                                    None
                                } else {
                                    tab.results.test_status()
                                };
                                let tab_button = action(("tab", i), cx, move |ui, _, _| {
                                    ui.active = i;
                                    ui.sync_selection();
                                    Ok(())
                                })
                                .ghost()
                                .when(status.is_some(), |b| b.pr_0())
                                .aria_selected(active)
                                .accessibility_label(label.clone())
                                .when(tab.save_error.is_some(), |b| {
                                    b.child(div().size(px(7.)).rounded_full().bg(cx.theme().danger))
                                })
                                .when_some(icon, |b, icon| {
                                    b.child(icon.id(("tab-icon", i)).test_support())
                                })
                                .child(
                                    div()
                                        .id(("tab-title", i))
                                        .test_support()
                                        .when(missing, |d| {
                                            d.line_through().text_color(cx.theme().muted_foreground)
                                        })
                                        .max_w(px(180.))
                                        .truncate()
                                        .tooltip(move |w, cx| {
                                            Tooltip::new(title.clone()).build(w, cx)
                                        })
                                        .child(label.clone()),
                                );
                                let workspace = cx.weak_entity();
                                line()
                                    .id(("tab-strip", i))
                                    .test_support()
                                    .when(missing, |d| d.group("missing-tab"))
                                    .relative()
                                    .cursor_pointer()
                                    .on_drag(
                                        DragTab(tab.dirty.clone()),
                                        move |source, offset, _, cx| {
                                            let _ = workspace.update(cx, |ui, cx| {
                                                ui.dragged_tab = Some(source.0.clone());
                                                cx.notify();
                                            });
                                            cx.new(|_| DragLabel {
                                                text: label.clone(),
                                                offset_y: offset.y + px(12.),
                                            })
                                        },
                                    )
                                    .on_aux_click(cx.listener(
                                        move |ui, event: &ClickEvent, w, cx| {
                                            if event.is_middle_click() {
                                                cx.stop_propagation();
                                                ui.close(i, w, cx);
                                            }
                                        },
                                    ))
                                    .flex_none()
                                    .h(px(34.))
                                    .rounded_t_md()
                                    .px_1()
                                    .gap_0()
                                    .border_t_1()
                                    .border_l_1()
                                    .border_r_1()
                                    .border_color(if active {
                                        outline
                                    } else {
                                        cx.theme().transparent
                                    })
                                    .when(active, |d| d.bg(cx.theme().background))
                                    .when(!active, |d| d.text_color(cx.theme().muted_foreground))
                                    .child(tab_button)
                                    .when_some(status, |d, (passed, hint)| {
                                        d.child(
                                            div().flex_none().w(px(6.)).h_full().cursor_default(),
                                        )
                                        .child(tab_status(i, passed, hint, window, cx))
                                    })
                                    .when_some(self.tab_variables(i, cx), |d, variables| {
                                        d.child(variables)
                                    })
                                    .when_some(close_hint, |d, close_hint| {
                                        d.pr(px(20.)).child(
                                            div()
                                                .absolute()
                                                .top(px(1.))
                                                .right(px(1.))
                                                .invisible()
                                                .group_hover("missing-tab", |d| d.visible())
                                                .child(
                                                    action(
                                                        ("forget-tab", i),
                                                        cx,
                                                        move |ui, w, cx| {
                                                            cx.stop_propagation();
                                                            ui.close(i, w, cx);
                                                            Ok(())
                                                        },
                                                    )
                                                    .ghost()
                                                    .xsmall()
                                                    .icon(IconName::X)
                                                    .size(px(16.))
                                                    .accessibility_label(close_hint.clone())
                                                    .tooltip(close_hint),
                                                ),
                                        )
                                    })
                                    .when(active && !missing, |d| {
                                        d.pr(px(20.)).child(
                                            div().absolute().top(px(1.)).right(px(1.)).child(
                                                tool(
                                                    "close-tab",
                                                    IconName::X,
                                                    "Close tab",
                                                    cx,
                                                    move |ui, w, cx| {
                                                        ui.close(i, w, cx);
                                                        Ok(())
                                                    },
                                                )
                                                .xsmall()
                                                .size(px(16.)),
                                            ),
                                        )
                                    })
                                    .when(accepts(i) || accepts(i + 1), |d| {
                                        d.child(
                                            line()
                                                .absolute()
                                                .top_0()
                                                .bottom_0()
                                                .left(-px(3.))
                                                .right(-px(3.))
                                                .gap_0()
                                                .when(accepts(i + 1), |d| {
                                                    d.child(tab_drop_zone(i + 1, false, cx))
                                                })
                                                .when(accepts(i), |d| {
                                                    d.child(tab_drop_zone(i, true, cx))
                                                }),
                                        )
                                    })
                            }))
                            .when(accepts(0), |bar| {
                                bar.child(tab_drop_zone(0, false, cx).ml(-px(2.)).h(px(34.)))
                            }),
                    )
                    .when(overflow, |bar| {
                        bar.child(tab_navigation(self.active, self.tabs.len(), cx))
                    }),
            );
        }
        let min_width = px(260.);
        let max_width = (inner_width - px(470.)).max(min_width);
        let width = px(self.settings.sidebar_width.unwrap_or(344.)).clamp(min_width, max_width);
        let available = inner_width - if self.sidebar { width } else { px(0.) };
        body = body.child(self.content(available, window, cx));
        let main = column().flex_1().child(
            fit::split("workspace", false, Fit::Sidebar, window, cx)
                .child(
                    resizable_panel()
                        .size(width)
                        .fixed()
                        .size_range(min_width..max_width)
                        .visible(self.sidebar)
                        .child(self.sidebar(width, cx)),
                )
                .child(resizable_panel().child(body)),
        );
        let surface = div()
            .relative()
            .rounded_md()
            .shadow_md()
            .flex()
            .flex_col()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .text_sm()
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(|ui, event: &gpui_kit::KeyDownEvent, w, cx| {
                if ui.pulse_frame.is_some() {
                    ui.schedule_pulse(200, w, cx);
                }
                ui.clear_file_help(cx);
                if event.keystroke.key == "escape"
                    && (ui.folder_menu.is_some() || ui.folder_press.is_some())
                {
                    ui.folder_menu = None;
                    ui.folder_press = None;
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .capture_action(cx.listener(|ui, _: &Undo, w, cx| ui.history_key(false, w, cx)))
            .capture_action(cx.listener(|ui, _: &Redo, w, cx| ui.history_key(true, w, cx)))
            .on_action(cx.listener(|ui, _: &Open, w, cx| ui.open(w, cx)))
            .on_action(cx.listener(|ui, _: &ShowCommands, w, cx| ui.commands(w, cx)))
            .on_action(
                cx.listener(|ui, _: &ChangeTheme, w, cx| ui.perform(w, cx, Self::change_theme)),
            )
            .on_action(cx.listener(|ui, _: &StopRun, _, cx| {
                ui.cancel(ui.active);
                cx.notify();
            }))
            .on_action(cx.listener(|ui, _: &FindRequest, w, cx| ui.find_request(w, cx)))
            .on_action(
                cx.listener(|ui, _: &FindHurlFolders, w, cx| ui.search_folders_dialog(w, cx)),
            )
            .on_action(cx.listener(|ui, _: &FindSource, w, cx| ui.find_source(w, cx)))
            .on_action(
                cx.listener(|ui, _: &Preferences, w, cx| ui.perform(w, cx, Self::preferences)),
            )
            .on_action(cx.listener(|ui, _: &Save, w, cx| {
                ui.perform(w, cx, |ui, w, cx| ui.save_tab(ui.active, w, cx));
            }))
            .on_action(cx.listener(|ui, _: &CloseTab, w, cx| ui.close(ui.active, w, cx)))
            .on_action(cx.listener(|ui, _: &SendRequest, w, cx| ui.perform(w, cx, Self::run)))
            .on_action(cx.listener(|ui, _: &ToggleLayout, _, cx| {
                ui.layout();
                cx.notify();
            }))
            .on_action(cx.listener(|ui, _: &ToggleSidebar, _, cx| {
                ui.sidebar = !ui.sidebar;
                cx.notify();
            }))
            .on_action(cx.listener(|ui, _: &CopyPath, w, cx| {
                ui.perform(w, cx, |ui, _, cx| ui.copy_path(false, cx));
            }))
            .on_action(cx.listener(|ui, _: &CopyQuery, w, cx| {
                ui.perform(w, cx, |ui, _, cx| ui.copy_path(true, cx));
            }))
            .child(bar)
            .child(main)
            .child(
                line()
                    .flex_none()
                    .rounded_b_md()
                    .text_xs()
                    .gap_2()
                    .bg(cx.theme().sidebar)
                    .text_color(cx.theme().muted_foreground)
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .px_3()
                    .py_1()
                    .when(self.error.is_some(), |d| {
                        d.bg(results::failure_red()).text_color(rgb(0xffffff))
                    })
                    .child(
                        Icon::new(if self.error.is_some() {
                            IconName::CircleAlert
                        } else {
                            IconName::SquareTerminal
                        })
                        .small(),
                    )
                    .child(
                        div()
                            .flex_1()
                            .max_h(px(64.))
                            .id("status")
                            .overflow_y_scroll()
                            .child(self.error.clone().unwrap_or_else(|| {
                                self.tabs.get(self.active).map_or_else(
                                    || "Ready".into(),
                                    |tab| {
                                        if tab.save_error.is_some() {
                                            "Not saved".into()
                                        } else if tab.dirty.get() {
                                            "Saving...".into()
                                        } else {
                                            tab.message.clone()
                                        }
                                    },
                                )
                            })),
                    )
                    .when_some(self.tabs.get(self.active), |line, tab| {
                        line.child(
                            div()
                                .max_w(relative(0.45))
                                .truncate()
                                .child(tab.title.clone()),
                        )
                    }),
            )
            .children(self.folder_run_menu(cx))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded_md()
                    .border_1()
                    .border_color(cx.theme().ring),
            );
        div()
            .size_full()
            .rounded_lg()
            .bg(cx.theme().border)
            .p(FRAME_INSET)
            .child(surface)
    }
}
