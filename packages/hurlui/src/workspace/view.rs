use super::{
    ChangeTheme, CloseTab, CopyPath, CopyQuery, Document, FindRequest, FindSource, Open, Operation,
    Preferences, Prompt, Row, Save, SendRequest, ShowCommands, StopRun, Target, ToggleLayout,
    ToggleSidebar, Workspace, basename, editor,
};
use crate::editor::{Dirty, Form, Pair, SECTIONS};
use crate::results::{self, PANES, Preview, Results};
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::command::{Command, CommandItem, CommandState};
use gpui_kit::component::input::{Editor, Input, Textarea};
use gpui_kit::component::list::ListItem;
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::resizable::{ResizableState, h_resizable, resizable_panel, v_resizable};
use gpui_kit::component::text::TextView;
use gpui_kit::component::tree::tree;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Selectable, Sizable, WindowExt};
use gpui_kit::prelude::{
    FluentBuilder, InteractiveElement, ParentElement, StatefulInteractiveElement, Styled,
};
use gpui_kit::{
    Action, App, AppContext, ClipboardItem, Context, Div, ElementId, FontWeight, Hsla, IntoElement,
    Pixels, Render, SharedString, StyledImage, Window, div, img, px, relative, rgb, uniform_list,
};
use hurlui_core::{
    collection,
    hurlfile::{self, Entry},
    options,
};

type Cx<'a> = Context<'a, Workspace>;
type Outcome = Result<(), String>;

struct DragLabel(String);

impl Render for DragLabel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .rounded_md()
            .p_2()
            .bg(cx.theme().sidebar)
            .text_color(cx.theme().foreground)
            .child(self.0.clone())
    }
}

fn line() -> Div {
    div().flex().items_center().gap_1().min_w_0()
}
fn column() -> Div {
    div().flex().flex_col().min_h_0().min_w_0().gap_2()
}

fn action(
    id: impl Into<ElementId>,
    cx: &Cx,
    f: impl Fn(&mut Workspace, &mut Window, &mut Cx) -> Outcome + 'static,
) -> Button {
    Button::new(id)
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

fn caption(label: &'static str, cx: &App) -> Div {
    div()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(cx.theme().muted_foreground)
        .child(label)
}

fn badge(text: impl Into<SharedString>, color: Hsla) -> Div {
    div()
        .flex_none()
        .px_1p5()
        .py_0p5()
        .rounded_md()
        .text_size(px(11.))
        .font_weight(FontWeight::BOLD)
        .bg(color.opacity(0.12))
        .text_color(color)
        .child(text.into())
}

fn tone(dark: u32, light: u32, cx: &App) -> Hsla {
    rgb(if cx.theme().is_dark() { dark } else { light }).into()
}

fn method_color(method: &str, cx: &App) -> Hsla {
    match method {
        "GET" => cx.theme().success,
        "POST" => tone(0xffc36e, 0x924600, cx),
        "PUT" => cx.theme().info,
        "PATCH" => tone(0xc6a0ff, 0x7236ac, cx),
        "DELETE" => cx.theme().danger,
        _ => cx.theme().muted_foreground,
    }
}

fn picker(
    field: editor::Field,
    id: impl Into<ElementId>,
    label: &'static str,
    choices: impl Fn(&App) -> Vec<String> + 'static,
) -> impl IntoElement {
    Button::new(id)
        .icon(IconName::ChevronDown)
        .accessibility_label(label)
        .tooltip(label)
        .ghost()
        .xsmall()
        .dropdown_menu(move |mut menu, _, cx| {
            menu = menu.scrollable(true);
            let current = field.read(cx).value();
            for choice in choices(cx) {
                let field = field.clone();
                let selected = current.as_ref() == choice;
                menu = menu.item(
                    PopupMenuItem::new(choice.clone())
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

fn method_field(method: &editor::Field, cx: &App) -> Div {
    let menu = picker(method.clone(), "choose-method", "Choose method", |_| {
        editor::METHODS.iter().map(|s| s.to_string()).collect()
    });
    div().w(px(124.)).flex_none().child(
        Input::new(method)
            .id("method")
            .aria_label("Method")
            .prefix(
                div()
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
        Operation::NewCollection => "New collection",
        Operation::Rename => "Rename",
        Operation::Move => "Move",
        Operation::Clone => "Duplicate",
        Operation::Delete => "Delete",
        Operation::NewEnv => "New environment",
        Operation::CloneEnv => "Duplicate public variables",
        Operation::RenameEnv => "Rename environment",
        Operation::DeleteEnv => "Delete environment",
        Operation::Import => "Import cURL",
    }
}

fn edit(tab: &mut super::Tab) -> &mut Form {
    let Document::Entry(form) = &mut tab.document else {
        unreachable!("entry controls belong to an entry")
    };
    form
}

fn pairs(ui: &mut Workspace) -> (&mut Vec<Pair>, &Dirty) {
    let tab = &mut ui.tabs[ui.active];
    let rows = match &mut tab.document {
        Document::Environment { rows, .. } => rows,
        Document::Entry(form) => &mut form.pairs[form.section],
        _ => unreachable!("key/value controls belong to an entry or environment"),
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
    if let Document::Entry(form) = &ui.tabs[ui.active].document {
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
                    if let Document::Entry(form) = &ui.tabs[ui.active].document {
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

fn pair_table(
    rows: &[Pair],
    filter: Option<&editor::Field>,
    section: Option<usize>,
    cx: &Cx,
) -> impl IntoElement {
    let auth = section == Some(3);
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
                    query.is_empty() || pair.name.read(cx).value().to_lowercase().contains(&query)
                })
                .map(|(i, pair)| {
                    let (key_field, value_field) = pair_fields(pair, i, section, cx);
                    line()
                        .flex_none()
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
                        ))
                }),
        )
        .when(!auth || rows.is_empty(), |panel| {
            panel.child(
                line().child(
                    button(
                        "add-row",
                        match section {
                            Some(0) => "Add parameter",
                            Some(3) => "Basic auth",
                            Some(7) => "Add capture",
                            Some(10) => "Add option",
                            _ => "Add row",
                        },
                        cx,
                        move |ui, w, cx| {
                            if let Document::Environment { filter, .. } =
                                &ui.tabs[ui.active].document
                            {
                                filter.update(cx, |field, cx| field.set_value("", w, cx));
                            }
                            let (rows, dirty) = pairs(ui);
                            let pair = match section {
                                Some(section) => Pair::for_section(section, "", "", dirty, w, cx),
                                None => Pair::new("", "", false, dirty, w, cx),
                            };
                            pair.name.update(cx, |field, cx| field.focus(w, cx));
                            rows.push(pair);
                            Ok(())
                        },
                    )
                    .icon(IconName::Plus)
                    .ghost(),
                ),
            )
        })
}

fn assertion_table(form: &Form, cx: &Cx) -> impl IntoElement {
    column()
        .flex_1()
        .gap_1()
        .id("assertions")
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
                .items_start()
                .flex_wrap()
                .child(
                    div().flex_1().flex_grow(44.).min_w(px(150.)).child(
                        Input::new(&row.query)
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
                                Input::new(&row.predicate)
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
                                    Textarea::new(&row.value)
                                        .small()
                                        .aria_label("Assertion value"),
                                ),
                        )
                        .child(tool(
                            ("remove-assert", i),
                            IconName::X,
                            "Remove assertion",
                            cx,
                            move |ui, _, _| {
                                let tab = &mut ui.tabs[ui.active];
                                edit(tab).asserts.remove(i);
                                tab.dirty.set(true);
                                Ok(())
                            },
                        )),
                )
        }))
        .child(
            line().child(
                button("add-assert", "Add assertion", cx, |ui, w, cx| {
                    let tab = &mut ui.tabs[ui.active];
                    let row =
                        editor::Assertion::new(&hurlfile::Assert::default(), &tab.dirty, w, cx);
                    row.query.update(cx, |state, cx| state.focus(w, cx));
                    edit(tab).asserts.push(row);
                    Ok(())
                })
                .icon(IconName::Plus)
                .ghost(),
            ),
        )
}

fn form_view(form: &Form, cx: &Cx) -> Div {
    let mut panel = column()
        .size_full()
        .p_3()
        .child(caption("REQUEST", cx))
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
                        form.asserts.len()
                    } else {
                        form.pairs[i].len()
                    };
                    let title = if count == 0 {
                        (*label).to_owned()
                    } else {
                        format!("{label} {count}")
                    };
                    button(("section", i), title, cx, move |ui, _, _| {
                        edit(&mut ui.tabs[ui.active]).section = i;
                        Ok(())
                    })
                    .ghost()
                    .compact()
                    .aria_selected(form.section == i)
                    .selected(form.section == i)
                })),
        );
    match form.section {
        3 => {
            panel = panel
                .child(pair_table(&form.pairs[3], None, Some(3), cx))
                .child(button(
                    "bearer",
                    "Bearer token in Headers",
                    cx,
                    |ui, w, cx| {
                        let tab = &mut ui.tabs[ui.active];
                        let dirty = tab.dirty.clone();
                        let form = edit(tab);
                        let headers = &mut form.pairs[1];
                        if !headers.iter().any(|p| {
                            p.name
                                .read(cx)
                                .value()
                                .eq_ignore_ascii_case("authorization")
                        }) {
                            headers.push(Pair::new(
                                "Authorization",
                                "Bearer ",
                                false,
                                &dirty,
                                w,
                                cx,
                            ));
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
                                    button(mode, mode, cx, move |ui, w, cx| {
                                        let tab = &mut ui.tabs[ui.active];
                                        tab.dirty.set(true);
                                        let form = edit(tab);
                                        form.entry.body.mode = mode.into();
                                        form.body.update(cx, |state, cx| {
                                            if mode == "none" {
                                                state.set_value("", w, cx);
                                            }
                                            state.set_highlighter(mode, cx);
                                        });
                                        Ok(())
                                    })
                                    .selected(form.entry.body.mode == mode)
                                }),
                        )
                        .child(button("choose-body", "Browse", cx, Workspace::pick_body))
                        .child(
                            button("fenced", "Fenced", cx, |ui, _, _| {
                                let tab = &mut ui.tabs[ui.active];
                                tab.dirty.set(true);
                                let body = &mut edit(tab).entry.body;
                                body.fenced = !body.fenced;
                                Ok(())
                            })
                            .selected(form.entry.body.fenced),
                        ),
                )
                .child(
                    column().flex_1().child(
                        Editor::new(&form.body)
                            .aria_label("Request body")
                            .h(relative(1.)),
                    ),
                );
        }
        8 => {
            panel =
                panel
                    .child(
                        line()
                            .child("Expected")
                            .child(Input::new(&form.version).aria_label("HTTP version").suffix(
                                picker(
                                    form.version.clone(),
                                    "choose-version",
                                    "Choose HTTP version",
                                    |_| {
                                        ["HTTP", "HTTP/1.0", "HTTP/1.1", "HTTP/2", "HTTP/3"]
                                            .map(str::to_owned)
                                            .to_vec()
                                    },
                                ),
                            ))
                            .child(Input::new(&form.status).aria_label("Expected status")),
                    )
                    .child(assertion_table(form, cx))
                    .child("Expected body")
                    .child(
                        column().flex_1().child(
                            Editor::new(&form.expected)
                                .aria_label("Expected body")
                                .h(relative(1.)),
                        ),
                    );
        }
        11 => {
            panel = panel.child(
                column().flex_1().child(
                    Editor::new(&form.docs)
                        .aria_label("Documentation")
                        .h(relative(1.)),
                ),
            );
        }
        i => panel = panel.child(pair_table(&form.pairs[i], None, Some(i), cx)),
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
    let scale = |us: u64| relative(us as f32 / timeline.elapsed.max(1) as f32);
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
                        d.child(
                            line()
                                .child(label().child("Total"))
                                .child(
                                    track().child(
                                        div()
                                            .absolute()
                                            .top(px(7.))
                                            .left(scale(offset))
                                            .w(scale(total))
                                            .h(px(6.))
                                            .rounded_sm()
                                            .bg(cx.theme().foreground.opacity(0.55)),
                                    ),
                                )
                                .child(duration().child(timing(total))),
                        )
                        .children(results::PHASES.iter().enumerate().map(|(j, phase)| {
                            let span = row.phases[j];
                            let time = span.map_or_else(|| "N/A".into(), |p| timing(p.duration));
                            line()
                                .id(("phase", j))
                                .test_support()
                                .aria_label(format!("{phase}: {time}"))
                                .child(
                                    line()
                                        .w(px(82.))
                                        .flex_none()
                                        .child(div().size(px(7.)).rounded_sm().bg(colors[j]))
                                        .child(*phase),
                                )
                                .child(track().when_some(
                                    span.filter(|p| p.duration > 0),
                                    |track, p| {
                                        track.child(
                                            div()
                                                .absolute()
                                                .top(px(4.))
                                                .left(scale(offset.saturating_add(p.start)))
                                                .w(scale(p.duration))
                                                .min_w(px(1.))
                                                .h(px(12.))
                                                .rounded_sm()
                                                .bg(colors[j]),
                                        )
                                    },
                                ))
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
}

fn outcome_color(report: &serde_json::Value, cx: &App) -> Hsla {
    if report["cancelled"] == true {
        cx.theme().muted_foreground
    } else if report["success"] == true {
        cx.theme().success
    } else {
        cx.theme().danger
    }
}

fn output(results: &Results, running: bool, cx: &Cx) -> Div {
    let mut panel = column().size_full().p_3();
    if results.reports.is_empty() {
        return panel
            .items_center()
            .justify_center()
            .text_color(cx.theme().muted_foreground)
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
            } else {
                "Send a request to see the response"
            });
    }
    let report = &results.reports[results.selected];
    let passed = cx.theme().success;
    let failed = cx.theme().danger;
    let call = results.calls().nth(results.call);
    let mut summary = line()
        .flex_none()
        .flex_wrap()
        .gap_2()
        .text_xs()
        .child(caption("RESPONSE", cx));
    if let Some(status) = call.and_then(|c| c["response"]["status"].as_u64()) {
        let color = match status {
            200..=299 => passed,
            300..=399 => cx.theme().info,
            400..=599 => failed,
            _ => cx.theme().muted_foreground,
        };
        summary = summary.child(badge(format!("HTTP {status}"), color));
    }
    summary = summary
        .child(badge(results::outcome(report), outcome_color(report, cx)))
        .child(div().flex_1())
        .child(
            Icon::new(IconName::Clock)
                .small()
                .text_color(cx.theme().muted_foreground),
        )
        .child(format!("{} ms", report["durationMs"]));
    if let Some(bytes) = call.and_then(|c| c["response"]["body"]["size"].as_u64()) {
        summary = summary
            .child(
                Icon::new(IconName::ArrowDownToLine)
                    .small()
                    .text_color(cx.theme().muted_foreground),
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
                    .child(results.files[results.selected].clone()),
            )
            .child(format!("{}/{}", results.selected + 1, results.files.len()));
        for (name, forward, icon) in [
            ("Previous", false, IconName::ChevronLeft),
            ("Next", true, IconName::ChevronRight),
        ] {
            files = files.child(
                tool(name, icon, name, cx, move |ui, w, cx| {
                    let r = &mut ui.tabs[ui.active].results;
                    let index = if forward {
                        (r.selected + 1) % r.reports.len()
                    } else {
                        (r.selected + r.reports.len() - 1) % r.reports.len()
                    };
                    r.select_report(index, w, cx);
                    Ok(())
                })
                .disabled(results.reports.len() < 2),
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
                .when(count > 1, |row| {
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
                .child(div().flex_1().truncate().child(format!(
                    "{}  {}",
                    call["request"]["method"].as_str().unwrap_or_default(),
                    call["request"]["url"].as_str().unwrap_or_default()
                )))
                .when(call["response"]["body"]["truncated"] == true, |row| {
                    row.child(badge("Truncated", cx.theme().danger))
                }),
        );
    }
    panel = panel.child(
        line()
            .gap_0()
            .flex_none()
            .flex_wrap()
            .border_b_1()
            .pb_2()
            .border_color(cx.theme().border)
            .children(PANES.iter().enumerate().map(|(i, name)| {
                button(("response", i), *name, cx, move |ui, w, cx| {
                    let r = &mut ui.tabs[ui.active].results;
                    r.pane = i;
                    r.refresh(w, cx);
                    Ok(())
                })
                .ghost()
                .compact()
                .aria_selected(results.pane == i)
                .selected(results.pane == i)
            })),
    );
    if let Some(notice) = &results.notice {
        panel = panel.child(
            div()
                .text_xs()
                .text_color(cx.theme().danger)
                .child(notice.clone()),
        );
    }
    if results.pane == 3 && !results.timeline.rows.is_empty() {
        panel = panel.child(waterfall(results, cx));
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
                    button(label, label, cx, move |ui, _, _| {
                        ui.tabs[ui.active].results.formatted = formatted;
                        Ok(())
                    })
                    .compact()
                    .selected(results.formatted == formatted)
                }),
            ));
            if !results.formatted {
                return panel.child(
                    column().flex_1().child(
                        tree(state, |i, entry, _, _, cx| {
                            let item = entry.item();
                            ListItem::new(("json-node", i))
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
                                menu = menu.item(PopupMenuItem::new(label).on_click(
                                    move |_, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            text.clone(),
                                        ));
                                    },
                                ));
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
        panel = panel.child(column().flex_1().min_h(px(80.)).child(editor));
    }
    panel
}

impl Workspace {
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
            ("New folder", "Folder name", "users")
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
                            .child(method_field(method, cx)),
                    )
                });
            let workspace = workspace.clone();
            let parent = parent.clone();
            let name = name.clone();
            let method = method.clone();
            let error = error.clone();
            dialog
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
                .show_cancel(true)
                .ok_text("Create")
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

    fn tree_icon(row: &Row, i: usize, icon: Icon, cx: &Cx) -> Div {
        let slot = line().w(px(60.)).flex_none().justify_center();
        let actions = line().flex_none().gap_0();
        let actions = if row.target == Target::File {
            let file = row.clone();
            actions.child(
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
        } else {
            let folder = row.clone();
            actions
                .child(
                    tool(
                        ("runner", i),
                        IconName::Play,
                        "Run folder",
                        cx,
                        move |ui, w, cx| {
                            cx.stop_propagation();
                            ui.prompt = None;
                            ui.selected = Some(folder.clone());
                            let title = format!("{} runner", folder.path);
                            if !ui.activate(&title) {
                                ui.push(
                                    &folder,
                                    title,
                                    Document::Runner,
                                    String::new(),
                                    Dirty::default(),
                                );
                            } else if ui.tabs[ui.active].running.is_some() {
                                return Ok(());
                            }
                            ui.run(w, cx)
                        },
                    )
                    .xsmall(),
                )
                .children(
                    [
                        ("new-file", IconName::FilePlus, "New file", true),
                        ("new-folder", IconName::FolderPlus, "New folder", false),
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
        slot.relative()
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .group_hover("tree-row", |d| d.invisible())
                    .child(icon),
            )
            .child(actions.invisible().group_hover("tree-row", |d| d.visible()))
    }

    fn operation(&self, op: Operation, cx: &Cx) -> Button {
        let label =
            if op == Operation::Delete && self.selected.as_ref().is_some_and(|r| r.depth == 0) {
                "Close folder"
            } else {
                title(op)
            };
        let icon = match op {
            Operation::NewCollection => IconName::FolderPlus,
            Operation::NewEnv => IconName::Plus,
            Operation::Rename | Operation::RenameEnv => IconName::TextCursorInput,
            Operation::Clone | Operation::CloneEnv => IconName::Copy,
            Operation::Move => IconName::FolderInput,
            Operation::Import => IconName::Import,
            Operation::Delete if label == "Close folder" => IconName::X,
            Operation::Delete | Operation::DeleteEnv => IconName::Trash,
        };
        let control = tool(label, icon, label, cx, move |ui, w, cx| {
            let row = ui.selected.clone().ok_or("Select an item")?;
            let value = match op {
                Operation::Rename => basename(&row.path),
                Operation::RenameEnv => ui
                    .settings
                    .active_env
                    .get(&row.root)
                    .map(String::as_str)
                    .unwrap_or_default(),
                _ => "",
            };
            let input = editor::field(
                value,
                if op == Operation::Import {
                    "Paste cURL"
                } else {
                    "Name"
                },
                w,
                cx,
            );
            let snapshot = if op == Operation::Delete
                && let Target::Entry(index) = row.target
            {
                let tab=ui.tabs.iter().find(|tab| tab.path==row.path &&
                    matches!(&tab.document,Document::Entry(form) if form.entry.index == index))
                    .ok_or("Reopen the request before deleting it")?;
                if collection::read_text(&row.path)? != tab.original {
                    return Err(
                        "File changed on disk. Reopen the request before deleting it.".into(),
                    );
                }
                Some(tab.original.clone())
            } else if matches!(
                op,
                Operation::RenameEnv | Operation::DeleteEnv | Operation::CloneEnv
            ) {
                ui.settings.active_env.get(&row.root).cloned()
            } else {
                None
            };
            if !matches!(op, Operation::Delete | Operation::DeleteEnv) {
                input.update(cx, |field, cx| {
                    field.focus(w, cx);
                    field.select_all(w, cx);
                });
            }
            ui.prompt = Some(Prompt {
                op,
                row,
                input,
                snapshot,
            });
            Ok(())
        });
        if op == Operation::Import {
            control.label(label)
        } else {
            control
        }
    }

    fn sidebar(&self, cx: &mut Cx) -> Div {
        let filtering = !self.search.read(cx).value().trim().is_empty();
        let mut panel = column()
            .size_full()
            .p_2()
            .border_r_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().sidebar)
            .child(
                line()
                    .pl_1()
                    .child(caption("COLLECTIONS", cx))
                    .child(div().flex_1())
                    .child(tool(
                        "refresh",
                        IconName::RefreshCw,
                        "Refresh",
                        cx,
                        |ui, w, cx| {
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
                    .aria_label("Filter files and requests"),
            )
            .when(
                filtering && self.rows.iter().all(|row| row.depth == 0),
                |panel| panel.child(caption("No matching files or requests", cx).px_2()),
            )
            .child(
                uniform_list(
                    "files",
                    self.rows.len(),
                    cx.processor(move |ui, range: std::ops::Range<usize>, _, cx| {
                        range
                            .map(|i| {
                                let row = &ui.rows[i];
                                let active = ui.selected.as_ref().is_some_and(|s| {
                                    s.root == row.root
                                        && s.path == row.path
                                        && s.target == row.target
                                });
                                let open = filtering
                                    || *ui
                                        .settings
                                        .expanded
                                        .get(&row.path)
                                        .unwrap_or(&(row.depth == 0));
                                let label = if let Some(method) = &row.method {
                                    format!("{method} {}", row.text)
                                } else {
                                    row.text.clone()
                                };
                                div()
                                    .id(("file", i))
                                    .test_support()
                                    .aria_label(label)
                                    .aria_selected(active)
                                    .w_full()
                                    .h(px(30.))
                                    .px_1()
                                    .pl(px(2. + 13. * row.depth as f32))
                                    .rounded_md()
                                    .cursor_pointer()
                                    .flex()
                                    .gap_1p5()
                                    .items_center()
                                    .when(row.depth == 0, |d| d.font_weight(FontWeight::SEMIBOLD))
                                    .when(active, |d| d.bg(cx.theme().ring.opacity(0.14)))
                                    .when(!active, |d| {
                                        d.hover(|d| d.bg(cx.theme().foreground.opacity(0.06)))
                                    })
                                    .when_some(row.method.clone(), |d, method| {
                                        let color = method_color(&method, cx);
                                        d.child(badge(method, color).max_w(px(80.)).truncate())
                                    })
                                    .when(row.method.is_none(), |d| {
                                        let symbol = if row.target == Target::File {
                                            IconName::FileText
                                        } else if open {
                                            IconName::FolderOpen
                                        } else {
                                            IconName::Folder
                                        };
                                        let chevron = if open {
                                            IconName::ChevronDown
                                        } else {
                                            IconName::ChevronRight
                                        };
                                        let d = d.child(
                                            Button::new(("expand", i))
                                                .ghost()
                                                .xsmall()
                                                .icon(chevron)
                                                .disabled(filtering)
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
                                        );
                                        let icon = Icon::new(symbol)
                                            .small()
                                            .text_color(cx.theme().muted_foreground);
                                        d.group("tree-row").child(Self::tree_icon(row, i, icon, cx))
                                    })
                                    .child(div().flex_1().truncate().child(row.text.clone()))
                                    .when(
                                        row.depth > 0 && !matches!(row.target, Target::Entry(_)),
                                        |d| {
                                            d.on_drag(row.clone(), |source, _, _, cx| {
                                                cx.new(|_| DragLabel(source.text.clone()))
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
                                                ui.perform(w, cx, |ui, w, cx| {
                                                    ui.prepare_move(source, &target, w, cx)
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
                .flex_1()
                .min_h_0(),
            );
        if let Some(row) = &self.selected {
            let mut tools = line().flex_wrap().flex_none();
            if row.target != Target::Folder {
                tools = tools.child(self.operation(Operation::Import, cx));
                if row.target == Target::File {
                    tools = tools.child(self.operation(Operation::Clone, cx));
                }
                if let Target::Entry(index) = row.target {
                    tools = tools.child(tool(
                        "clone-entry",
                        IconName::Copy,
                        "Duplicate request",
                        cx,
                        move |ui, w, cx| {
                            let row = ui.selected.clone().ok_or("Select a request")?;
                            let raw = collection::read_text(&row.path)?;
                            let entry = hurlui_core::hurlfile::parse(&raw)
                                .into_iter()
                                .find(|e| e.index == index)
                                .ok_or("Request not found")?;
                            ui.edit_entry(&row, entry, w, cx)
                        },
                    ));
                }
            }
            if row.depth > 0 && !matches!(row.target, Target::Entry(_)) {
                tools = tools.child(self.operation(Operation::Rename, cx));
            }
            panel = panel
                .child(
                    line()
                        .pt_2()
                        .border_t_1()
                        .border_color(cx.theme().border)
                        .child(
                            div()
                                .flex_1()
                                .truncate()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(row.text.clone()),
                        )
                        .child(
                            tool(
                                "options",
                                IconName::Settings2,
                                "Options",
                                cx,
                                |ui, w, cx| {
                                    ui.options(&ui.selected.clone().ok_or("Select a path")?, w, cx)
                                },
                            )
                            .ghost(),
                        )
                        .child(
                            tool(
                                "reveal",
                                IconName::ExternalLink,
                                "Reveal in file manager",
                                cx,
                                |ui, _, _| {
                                    collection::reveal(
                                        &ui.selected.as_ref().ok_or("Select a path")?.path,
                                    )
                                },
                            )
                            .ghost(),
                        )
                        .child(self.operation(Operation::Delete, cx)),
                )
                .when(row.target != Target::Folder || row.depth > 0, |d| {
                    d.child(tools)
                });
        }
        panel
    }

    fn environments(&self, row: &Row, cx: &Cx) -> Div {
        let root = row.root.clone();
        let selected = self.settings.active_env.get(&root);
        let mut panel = line()
            .gap_0()
            .child(
                Icon::new(IconName::Globe)
                    .small()
                    .text_color(cx.theme().muted_foreground),
            )
            .child(
                button("no-env", "No environment", cx, move |ui, _, _| {
                    ui.settings.active_env.remove(&root);
                    ui.persist();
                    Ok(())
                })
                .ghost()
                .selected(selected.is_none()),
            );
        if let Some(folder) = self.folders.get(&row.root) {
            for (i, env) in folder.environments.iter().enumerate() {
                let name = env.name.clone();
                let root = row.root.clone();
                panel = panel.child(
                    button(("env", i), name.clone(), cx, move |ui, _, _| {
                        ui.settings.active_env.insert(root.clone(), name.clone());
                        ui.persist();
                        Ok(())
                    })
                    .ghost()
                    .selected(selected == Some(&env.name)),
                );
            }
        }
        if selected.is_some() {
            panel = panel
                .child(tool(
                    "edit-env",
                    IconName::PenLine,
                    "Edit environment",
                    cx,
                    |ui, w, cx| {
                        let row = ui.selected.clone().ok_or("Select a folder")?;
                        let name = ui
                            .settings
                            .active_env
                            .get(&row.root)
                            .ok_or("Select an environment")?
                            .clone();
                        ui.environment(&row, &name, w, cx)
                    },
                ))
                .child(self.operation(Operation::RenameEnv, cx))
                .child(self.operation(Operation::CloneEnv, cx))
                .child(self.operation(Operation::DeleteEnv, cx));
        }
        panel.child(self.operation(Operation::NewEnv, cx))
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
                    .child(badge(format!("{done}/{total} files"), cx.theme().info))
                    .child(badge(
                        format!("{} passed", results.passed),
                        cx.theme().success,
                    ))
                    .child(badge(
                        format!("{} failed", results.failed),
                        cx.theme().danger,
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
                            (results.passed, cx.theme().success),
                            (results.failed, cx.theme().danger),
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
                    total,
                    cx.processor(|ui, range: std::ops::Range<usize>, _, cx| {
                        let tab = &ui.tabs[ui.active];
                        let results = &tab.results;
                        range
                            .map(|i| {
                                let path = &results.files[i];
                                let report = results.reports.get(i);
                                let muted = cx.theme().muted_foreground;
                                let (status, color) = if let Some(report) = report {
                                    (results::outcome(report), outcome_color(report, cx))
                                } else if let Some(run) = &tab.running
                                    && i == results.reports.len()
                                {
                                    (
                                        if run.stopping { "Stopping" } else { "Running" },
                                        cx.theme().info,
                                    )
                                } else if tab.running.as_ref().is_some_and(|run| !run.stopping) {
                                    ("Queued", muted)
                                } else {
                                    ("Skipped", muted)
                                };
                                let selected = report.is_some() && results.selected == i;
                                line()
                                    .h(px(36.))
                                    .w_full()
                                    .px_1()
                                    .gap_2()
                                    .rounded_md()
                                    .id(("folder-file", i))
                                    .test_support()
                                    .aria_label(format!("{path}: {status}"))
                                    .aria_selected(selected)
                                    .when(selected, |d| d.bg(cx.theme().ring.opacity(0.14)))
                                    .child(
                                        line().w(px(64.)).flex_none().child(badge(status, color)),
                                    )
                                    .child(div().flex_1().truncate().child(path.clone()))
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
                            })
                            .collect::<Vec<_>>()
                    }),
                )
                .flex_1()
                .min_h_0(),
            )
    }

    fn source_view(&self, cx: &mut Cx) -> Div {
        let search = &self.source_search;
        column()
            .flex_1()
            .p_3()
            .child(caption("SEARCH COLLECTIONS", cx))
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

    fn content(&self, cx: &mut Cx) -> Div {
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
                        "Select a request or search your collections."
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
        let runnable = matches!(
            tab.document,
            Document::Entry(_) | Document::File(_) | Document::Runner
        );
        let running = tab.running.is_some();
        let mut tools = line()
            .flex_none()
            .gap_2()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(cx.theme().border);
        if let Document::Entry(form) = &tab.document {
            tools = tools.child(method_field(&form.method, cx)).child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Input::new(&form.url).id("url").aria_label("URL")),
            );
        } else {
            tools = tools.child(
                div()
                    .flex_1()
                    .truncate()
                    .child(basename(&tab.title).to_owned()),
            );
        }
        if let Document::File(editor) = &tab.document {
            let input = editor.clone();
            tools = tools.child(tool(
                "complete",
                IconName::Braces,
                "Suggestions (Ctrl+Space)",
                cx,
                move |_, w, cx| {
                    input.update(cx, |state, cx| {
                        state.focus(w, cx);
                        state.show_completions(w, cx);
                    });
                    Ok(())
                },
            ));
            for (id, icon, label, fold) in [
                ("fold", IconName::FoldVertical, "Fold sections", true),
                ("unfold", IconName::UnfoldVertical, "Unfold sections", false),
            ] {
                let input = editor.clone();
                tools = tools.child(tool(id, icon, label, cx, move |_, _, cx| {
                    input.update(cx, |state, cx| {
                        if fold {
                            state.fold_all(cx);
                        } else {
                            state.unfold_all(cx);
                        }
                    });
                    Ok(())
                }));
            }
        }
        if !matches!(tab.document, Document::Runner) {
            tools = tools.child(
                tool("save", IconName::Save, "Save", cx, |ui, _, cx| ui.save(cx))
                    .disabled(!tab.dirty.get()),
            );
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
            if self.selected.as_ref().is_none_or(|r| r.root != tab.root) {
                let env = self
                    .settings
                    .active_env
                    .get(&tab.root)
                    .map_or("None", String::as_str);
                tools = tools.child(format!("Environment: {env}"));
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
                .disabled(running || self.quitting),
            );
            if let Some(run) = &tab.running {
                tools = tools.child(
                    button("stop", "Stop", cx, |ui, _, _| {
                        ui.cancel(ui.active);
                        Ok(())
                    })
                    .icon(IconName::Square)
                    .with_size(gpui_kit::component::Size::Medium)
                    .danger()
                    .disabled(run.stopping),
                );
            }
        }
        let mut view = column().flex_1().gap_0().child(tools);
        if let Some(warning) = &tab.warning {
            view = view.child(div().text_color(cx.theme().danger).child(warning.clone()));
        }
        if let Some(message) = &tab.syntax_message {
            view = view.child(
                line()
                    .flex_none()
                    .px_3()
                    .py_1()
                    .bg(cx.theme().danger.opacity(0.08))
                    .text_color(cx.theme().danger)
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
        let vertical = self.settings.prefs.layout == "vertical";
        let mut body = column().flex_1().p_3();
        match &tab.document {
            Document::Search => return self.source_view(cx),
            Document::File(state) => {
                body = body.child(Editor::new(state).aria_label("Hurl file").h(relative(1.)));
            }
            Document::Entry(form) => body = form_view(form, cx),
            Document::Runner => body = self.folder_results(cx),
            Document::Environment { rows, filter, .. } => {
                body = body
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
                                cx.theme().info,
                            )),
                    )
                    .child(pair_table(rows, Some(filter), None, cx));
            }
            Document::Options(_) | Document::Preferences { .. } => {
                body = body.gap_3().when(!vertical, |d| d.flex_row());
                let mut config = column().flex_1().id("config").overflow_y_scroll();
                let state = match &tab.document {
                    Document::Preferences {
                        path,
                        args,
                        options,
                    } => {
                        config = config
                            .child("Hurl binary")
                            .child(Input::new(path).id("binary").aria_label("Hurl binary"))
                            .child("Extra arguments")
                            .child(Input::new(args).id("args").aria_label("Extra arguments"))
                            .child(line().flex_wrap().child("Verbosity").children(
                                ["none", "verbose", "very-verbose"].into_iter().map(|v| {
                                    button(v, v, cx, move |ui, _, _| {
                                        ui.settings.prefs.verbosity = v.into();
                                        ui.persist();
                                        Ok(())
                                    })
                                    .selected(self.settings.prefs.verbosity == v)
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
        if runnable {
            let split = if vertical {
                v_resizable("stacked")
            } else {
                h_resizable("side-by-side")
            };
            let min = if vertical { px(110.) } else { px(210.) };
            let min_height = match &tab.document {
                Document::Entry(form) if form.section == 8 => px(500.),
                _ => px(260.),
            };
            let request = column()
                .size_full()
                .id("request-panel")
                .overflow_y_scroll()
                .child(body.min_h(min_height));
            let response = column()
                .size_full()
                .id("response-panel")
                .overflow_y_scroll()
                .when(vertical, |panel| panel.border_t_1())
                .when(!vertical, |panel| panel.border_l_1())
                .border_color(cx.theme().border)
                .child(output(&tab.results, running, cx).min_h(px(225.)));
            return view.child(
                column().flex_1().child(
                    split
                        .child(
                            resizable_panel()
                                .size_range(min..Pixels::MAX)
                                .child(request),
                        )
                        .child(
                            resizable_panel()
                                .size_range(min..Pixels::MAX)
                                .child(response),
                        ),
                ),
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
                "Search collections",
                IconName::FolderSearch,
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
            if tab.dirty.get() {
                commands.push(("Save", IconName::Save, Box::new(Save)));
            }
            if tab.running.is_some() {
                commands.push(("Stop run", IconName::Square, Box::new(StopRun)));
            } else {
                if matches!(
                    tab.document,
                    Document::File(_) | Document::Entry(_) | Document::Runner
                ) {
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
        w.open_dialog(cx, move |dialog, _, _| {
            let focus = focus.clone();
            let items = commands
                .iter()
                .map(|(label, icon, _)| CommandItem::new().label(*label).icon(*icon));
            let commands = commands.clone();
            dialog.width(px(490.)).close_button(false).child(
                Command::new(&state)
                    .placeholder("Type a command...")
                    .aria_label("Command palette")
                    .items(items)
                    .max_h(px(294.))
                    .highlight_matches(true)
                    .on_confirm(move |index, w, cx| {
                        w.close_dialog(cx);
                        focus.dispatch_action(commands[index.row].2.as_ref(), w, cx);
                    }),
            )
        });
    }

    fn change_theme(&mut self, w: &mut Window, cx: &mut Cx) -> Outcome {
        self.settings.prefs.theme = match self.settings.prefs.theme.as_str() {
            "system" => "dark",
            "dark" => "light",
            _ => "system",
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
        let vertical = self.settings.prefs.layout == "vertical";
        let compact = window.viewport_size().width < px(960.);
        let theme = match self.settings.prefs.theme.as_str() {
            "dark" => IconName::Moon,
            "light" => IconName::Sun,
            _ => IconName::Monitor,
        };
        let bar = line()
            .flex_none()
            .h(px(46.))
            .px_3()
            .bg(cx.theme().sidebar)
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                Icon::new(IconName::ArrowRightLeft)
                    .size(px(22.))
                    .text_color(cx.theme().ring),
            )
            .child(div().mr_3().font_weight(FontWeight::BOLD).child("Hurl UI"))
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
            .child(
                tool(
                    "open",
                    IconName::FolderOpen,
                    "Open folder",
                    cx,
                    |ui, w, cx| {
                        ui.open(w, cx);
                        Ok(())
                    },
                )
                .when(!compact, |b| b.label("Open folder")),
            )
            .child(
                tool(
                    "new-collection",
                    IconName::Plus,
                    "New collection",
                    cx,
                    |ui, w, cx| {
                        ui.pick_folder(true, w, cx);
                        Ok(())
                    },
                )
                .when(!compact, |b| b.label("New collection")),
            )
            .child(tool(
                "find-source",
                IconName::FolderSearch,
                "Search collections",
                cx,
                |ui, w, cx| {
                    ui.find_source(w, cx);
                    Ok(())
                },
            ))
            .child(tool(
                "commands",
                IconName::Command,
                "Command palette",
                cx,
                |ui, w, cx| {
                    ui.commands(w, cx);
                    Ok(())
                },
            ))
            .child(div().flex_1().min_w_0())
            .when_some(self.selected.as_ref(), |bar, row| {
                bar.child(
                    line()
                        .id("environments")
                        .overflow_x_scroll()
                        .child(self.environments(row, cx).flex_none()),
                )
            })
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
        let mut body = column().size_full().gap_0();
        if let Some(prompt) = &self.prompt {
            let deleting = matches!(prompt.op, Operation::Delete | Operation::DeleteEnv);
            let moving = prompt.op == Operation::Move;
            let label = if prompt.op == Operation::Delete && prompt.row.depth == 0 {
                "Close folder"
            } else {
                title(prompt.op)
            };
            let target = if matches!(
                prompt.op,
                Operation::RenameEnv | Operation::DeleteEnv | Operation::CloneEnv
            ) {
                prompt.snapshot.as_deref().unwrap_or_default()
            } else {
                &prompt.row.text
            };
            body = body.child(
                line()
                    .p_2()
                    .flex_none()
                    .bg(cx.theme().ring.opacity(0.08))
                    .when(!moving, |r| {
                        r.child(
                            div()
                                .max_w(relative(0.45))
                                .truncate()
                                .child(format!("{label}: {target}")),
                        )
                    })
                    .when(moving, |r| {
                        let contents = if prompt.row.target == Target::Folder {
                            "and all contents"
                        } else {
                            "and its options"
                        };
                        r.child(div().flex_1().text_xs().child(format!(
                            "Move {} {contents} to {}?",
                            prompt.row.path,
                            prompt.snapshot.as_deref().unwrap_or_default()
                        )))
                    })
                    .when(!deleting && !moving, |r| {
                        r.child(
                            div()
                                .flex_1()
                                .child(Input::new(&prompt.input).id("prompt").aria_label(label)),
                        )
                    })
                    .child(
                        button(
                            "confirm",
                            if deleting {
                                "Confirm"
                            } else if moving {
                                "Move"
                            } else {
                                "Apply"
                            },
                            cx,
                            Workspace::apply,
                        )
                        .when(deleting, |b| b.danger())
                        .when(!deleting, |b| b.primary()),
                    )
                    .child(button("dismiss", "Cancel", cx, |ui, _, _| {
                        ui.prompt = None;
                        Ok(())
                    })),
            );
        }
        if !self.tabs.is_empty() {
            body = body.child(
                line()
                    .flex_none()
                    .h(px(38.))
                    .bg(cx.theme().sidebar)
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        line()
                            .gap_0()
                            .h_full()
                            .flex_1()
                            .id("tabs")
                            .overflow_x_scroll()
                            .track_scroll(&self.tab_scroll)
                            .children(self.tabs.iter().enumerate().map(|(i, tab)| {
                                let active = i == self.active;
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
                                let tab_button = action(("tab", i), cx, move |ui, _, _| {
                                    ui.active = i;
                                    ui.sync_selection();
                                    Ok(())
                                })
                                .ghost()
                                .aria_selected(active)
                                .when(tab.running.is_some(), |b| b.icon(IconName::Clock))
                                .tooltip(tab.title.clone())
                                .accessibility_label(label.clone())
                                .when(tab.dirty.get(), |b| {
                                    b.child(div().size(px(7.)).rounded_full().bg(cx.theme().ring))
                                })
                                .child(div().max_w(px(180.)).truncate().child(label));
                                line()
                                    .flex_none()
                                    .h_full()
                                    .px_1()
                                    .gap_0()
                                    .border_t_2()
                                    .border_color(if active {
                                        cx.theme().ring
                                    } else {
                                        cx.theme().transparent
                                    })
                                    .when(active, |d| d.bg(cx.theme().background))
                                    .when(!active, |d| d.text_color(cx.theme().muted_foreground))
                                    .child(tab_button)
                                    .when(active, |d| {
                                        d.child(
                                            tool(
                                                "close",
                                                IconName::X,
                                                "Close tab",
                                                cx,
                                                |ui, w, cx| {
                                                    ui.close(w, cx);
                                                    Ok(())
                                                },
                                            )
                                            .xsmall(),
                                        )
                                    })
                            })),
                    ),
            );
        }
        body = body.child(self.content(cx));
        let max_width = (window.viewport_size().width - px(470.)).clamp(px(210.), px(480.));
        let width = px(self.settings.sidebar_width.unwrap_or(280.)).clamp(px(210.), max_width);
        let main = column().flex_1().child(
            h_resizable("workspace")
                .child(
                    resizable_panel()
                        .size(width)
                        .fixed()
                        .size_range(px(210.)..max_width)
                        .visible(self.sidebar)
                        .child(self.sidebar(cx)),
                )
                .child(resizable_panel().child(body))
                .on_resize(
                    cx.listener(|ui, state: &gpui_kit::Entity<ResizableState>, _, cx| {
                        if ui.sidebar
                            && let Some(width) = state.read(cx).sizes().first()
                        {
                            ui.settings.sidebar_width = Some(f32::from(*width));
                            ui.persist();
                            cx.notify();
                        }
                    }),
                ),
        );
        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .text_sm()
            .track_focus(&self.focus)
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
            .on_action(cx.listener(|ui, _: &FindSource, w, cx| ui.find_source(w, cx)))
            .on_action(
                cx.listener(|ui, _: &Preferences, w, cx| ui.perform(w, cx, Self::preferences)),
            )
            .on_action(
                cx.listener(|ui, _: &Save, w, cx| ui.perform(w, cx, |ui, _, cx| ui.save(cx))),
            )
            .on_action(cx.listener(|ui, _: &CloseTab, w, cx| ui.close(w, cx)))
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
                    .text_xs()
                    .gap_2()
                    .bg(cx.theme().sidebar)
                    .text_color(cx.theme().muted_foreground)
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .px_3()
                    .py_1()
                    .when(self.error.is_some(), |d| {
                        d.bg(cx.theme().danger.opacity(0.12))
                            .text_color(cx.theme().danger)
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
                                self.tabs
                                    .get(self.active)
                                    .map_or_else(|| "Ready".into(), |tab| tab.message.clone())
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
    }
}
