use super::{
    BadgeTone, ButtonState, Cx, Document, IconName, TestSupportExt, Tooltip, Workspace, badge,
    basename, button, caption, clickable, column, confirm_footer, editor, line, missing_hint,
    missing_item, mode_button, tool,
};
use gpui_kit::component::button::{ButtonGroup, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::DialogEntrance;
use gpui_kit::component::input::Input;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{ActiveTheme, Disableable, Sizable, WindowExt};
use gpui_kit::prelude::{
    FluentBuilder, InteractiveElement, ParentElement, StatefulInteractiveElement, Styled,
};
use gpui_kit::{Anchor, AppContext, Div, Entity, PathPromptOptions, Window, div, px, relative};
use hurlui_core::collection;
use std::path::{Path, PathBuf};

const NO_VARIABLE_FILES: &str = "no variable files";
pub(super) const SCOPE_WIDTH: gpui_kit::Pixels = px(124.);

#[derive(Clone, Copy, PartialEq, Eq)]
enum FileAction {
    Create,
    Open,
    Rename,
    Move,
    Copy,
    Remove,
}

impl FileAction {
    fn title(self) -> &'static str {
        match self {
            Self::Create => "New variable file",
            Self::Open => "Open variable file",
            Self::Rename => "Rename variable file",
            Self::Move => "Move variable file",
            Self::Copy => "Duplicate public variables",
            Self::Remove => "Remove variable file",
        }
    }
}

enum Picker {
    File,
    Folder,
    FolderAt(PathBuf),
}

impl Picker {
    fn folder(location: &str) -> Self {
        let folder = Path::new(location.trim());
        folder
            .ancestors()
            .find(|p| p.is_absolute() && p.is_dir())
            .map_or(Self::Folder, |dir| Self::FolderAt(dir.to_owned()))
    }
}

#[test]
fn browse_starts_in_the_nearest_existing_absolute_folder() {
    let dir = tempfile::tempdir().unwrap();
    let nested = dir.path().join("test data");
    std::fs::create_dir(&nested).unwrap();
    let file = nested.join("dev.env");
    std::fs::write(&file, "mode=test\n").unwrap();
    for path in [nested.clone(), nested.join("new/subfolder"), file] {
        let picker = Picker::folder(&format!("  {}  ", path.display()));
        assert!(matches!(picker, Picker::FolderAt(folder) if folder == nested));
    }
    for path in ["", "  ", "relative/path"] {
        assert!(matches!(Picker::folder(path), Picker::Folder));
    }
}

fn path_field(
    workspace: &Entity<Workspace>,
    field: &editor::Field,
    id: &'static str,
    label: &'static str,
    picker: Picker,
) -> Div {
    let workspace = workspace.clone();
    let field = field.clone();
    line()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(Input::new(&field).id(id).aria_label(label)),
        )
        .child(
            clickable(gpui_kit::SharedString::from(format!("browse-{id}")))
                .small()
                .icon(IconName::FolderOpen)
                .tooltip("Browse")
                .on_click(move |_, w, cx| {
                    workspace.update(cx, |_, cx| {
                        let picker = match picker {
                            Picker::File => Picker::File,
                            _ => Picker::folder(&field.read(cx).value()),
                        };
                        browse(field.clone(), &picker, w, cx);
                    });
                }),
        )
}

fn browse(field: editor::Field, picker: &Picker, w: &mut Window, cx: &mut Cx) {
    let task = match picker {
        // GPUI's open dialog cannot specify a starting directory.
        Picker::FolderAt(folder) => {
            let dialog = native_dialog::DialogBuilder::file()
                .set_owner(w)
                .set_title("Choose folder")
                .set_location(folder)
                .open_single_dir();
            cx.background_spawn(async move { dialog.show().map_err(anyhow::Error::from) })
        }
        Picker::File | Picker::Folder => {
            let directory = matches!(picker, Picker::Folder);
            let prompt = if directory {
                "Choose folder"
            } else {
                "Open .env file"
            };
            let picker = cx.prompt_for_paths(PathPromptOptions {
                files: !directory,
                directories: directory,
                multiple: false,
                prompt: Some(prompt.into()),
            });
            cx.background_spawn(async move {
                Ok(picker.await??.and_then(|paths| paths.into_iter().next()))
            })
        }
    };
    cx.spawn_in(w, async move |this, cx| {
        let result = task.await;
        let _ = this.update_in(cx, |ui, w, cx| {
            match result {
                Ok(Some(path)) => field.update(cx, |s, cx| {
                    s.set_value(path.to_string_lossy().into_owned(), w, cx);
                }),
                Ok(None) => {}
                Err(error) if matches!(error.downcast_ref(), Some(native_dialog::Error::MissingDep)) => {
                    ui.error = Some("Using the desktop picker. Install Zenity, KDialog or YAD to start in the file's folder.".into());
                    browse(field, &Picker::Folder, w, cx);
                }
                Err(error) => ui.error = Some(format!("Cannot open picker: {error}")),
            }
            cx.notify();
        });
    })
    .detach();
}

impl Workspace {
    fn variable_target(&self) -> Option<(&str, &str, bool)> {
        if let Some(tab) = self.tabs.get(self.active).filter(|t| !t.root.is_empty()) {
            return Some((
                &tab.root,
                &tab.path,
                matches!(tab.document, Document::Runner),
            ));
        }
        self.selected
            .as_ref()
            .map(|row| (row.root.as_str(), row.path.as_str(), false))
            .or_else(|| {
                self.settings
                    .collections
                    .first()
                    .map(|root| (root.as_str(), root.as_str(), false))
            })
    }

    fn selected_for(&self, root: &str, target: &str, runner: bool) -> Vec<&String> {
        self.settings
            .selected_variables
            .iter()
            .filter(|file| self.variable_applies(root, target, runner, file))
            .collect()
    }

    pub(super) fn tab_variables(&self, index: usize, cx: &Cx) -> Option<Popover> {
        let tab = &self.tabs[index];
        if self.path_missing(tab) {
            return None;
        }
        let runner = match tab.document {
            Document::File(_) | Document::Entry(_) => false,
            Document::Runner => true,
            _ => return None,
        };
        let files = self.selected_for(&tab.root, &tab.path, runner);
        if files.is_empty() {
            return None;
        }
        let workspace = cx.entity();
        let paths: Vec<_> = files.into_iter().cloned().collect();
        Some(
            Popover::new(("tab-variable-popover", index))
                .anchor(Anchor::TopLeft)
                .trigger(
                    clickable(("tab-variables", index))
                        .ghost()
                        .xsmall()
                        .icon(IconName::Braces)
                        .tooltip("Active variable files")
                        .accessibility_label("Active variable files"),
                )
                .content(move |_, _, cx| {
                    column()
                        .gap_1()
                        .id("tab-variable-list")
                        .max_h(px(300.))
                        .w(px(300.))
                        .overflow_y_scroll()
                        .children(paths.iter().enumerate().map(|(i, path)| {
                            let workspace = workspace.clone();
                            let path = path.clone();
                            clickable(("open-tab-variable", i))
                                .small()
                                .ghost()
                                .flex_none()
                                .justify_start()
                                .label(format!("{}. {}", i + 1, basename(&path)))
                                .tooltip(path.clone())
                                .on_click(cx.listener(move |popover, _, w, cx| {
                                    popover.dismiss(w, cx);
                                    workspace.update(cx, |ui, cx| {
                                        ui.perform(w, cx, |ui, w, cx| {
                                            ui.flush_pending(ui.active, w, cx);
                                            ui.edit_variable_file(&path, w, cx)
                                        });
                                    });
                                }))
                        }))
                }),
        )
    }

    pub(super) fn result_variable_files(
        &self,
        files: &[serde_json::Value],
        scopes: &serde_json::Value,
        cx: &Cx,
    ) -> Div {
        let list = column()
            .flex_none()
            .gap_1()
            .child(caption("Variable files", cx));
        if files.is_empty() {
            return list.child(div().text_xs().child(NO_VARIABLE_FILES));
        }
        let mut links = column()
            .gap_1()
            .id("result-variable-files")
            .max_h(px(112.))
            .overflow_y_scroll();
        for (i, file) in files.iter().enumerate() {
            let Some(path) = file.as_str() else { continue };
            let scope = scopes[i].as_str().unwrap_or_else(|| {
                match self.settings.variable_files.get(path) {
                    Some(None) => "Global",
                    Some(Some(_)) => "Private",
                    None if self.variable_keys.contains_key(path) => "Private",
                    None => "Unknown",
                }
            });
            let color = match scope {
                "Global" => cx.theme().info,
                "Private" => cx.theme().ring,
                _ => cx.theme().muted_foreground,
            };
            let hint = path.to_owned();
            let open = path.to_owned();
            let link = div()
                .id(("result-variable", i))
                .test_support()
                .aria_label(open.clone())
                .flex_1()
                .min_w_0()
                .truncate()
                .text_xs()
                .child(format!("{}. {path}", i + 1))
                .tooltip(move |w, cx| Tooltip::new(hint.clone()).build(w, cx))
                .when(self.variable_keys.contains_key(path), |d| {
                    d.cursor_pointer()
                        .text_color(cx.theme().info)
                        .hover(|d| d.underline())
                        .on_click(cx.listener(move |ui, _, w, cx| {
                            ui.perform(w, cx, |ui, w, cx| {
                                ui.flush_pending(ui.active, w, cx);
                                ui.edit_variable_file(&open, w, cx)
                            });
                        }))
                });
            links = links.child(
                line().flex_none().child(link).child(
                    badge(scope.to_owned(), BadgeTone::Info, cx)
                        .rounded_full()
                        .bg(color.opacity(0.12))
                        .text_color(color)
                        .id(("result-variable-scope", i))
                        .test_support()
                        .aria_label(scope.to_owned()),
                ),
            );
        }
        list.child(links)
    }

    pub(super) fn variable_selector(&self, cx: &Cx) -> Div {
        let (root, target, runner) = self.variable_target().unwrap_or_default();
        let active = self.selected_for(root, target, runner);
        let label = match active.as_slice() {
            [] => NO_VARIABLE_FILES.into(),
            [path] => basename(path).to_owned(),
            _ => format!("{} variable files", active.len()),
        };
        let workspace = cx.entity();
        line()
            .gap_0()
            .child(tool(
                "manage-variables",
                IconName::Braces,
                "Manage variable files",
                cx,
                |ui, w, cx| {
                    ui.flush_pending(ui.active, w, cx);
                    ui.manage_variables();
                    Ok(())
                },
            ))
            .child(
                Popover::new("variable-popover")
                    .anchor(Anchor::TopRight)
                    .trigger(
                        clickable("select-variables")
                            .small()
                            .ghost()
                            .max_w(px(180.))
                            .disable_if(root.is_empty())
                            .label(label)
                            .icon(IconName::ChevronDown)
                            .tooltip("Select variable files"),
                    )
                    .content(move |_, _, cx| {
                        let ui = workspace.read(cx);
                        let (root, target, runner) = ui.variable_target().unwrap_or_default();
                        let active = ui.selected_for(root, target, runner);
                        let clear = workspace.clone();
                        let reset = clickable("clear-variables")
                            .small()
                            .w_full()
                            .flex_none()
                            .label(NO_VARIABLE_FILES)
                            .on_click(cx.listener(move |popover, _, w, cx| {
                                popover.dismiss(w, cx);
                                clear.update(cx, |ui, cx| {
                                    ui.settings.selected_variables.clear();
                                    ui.persist();
                                    cx.notify();
                                });
                            }));
                        let mut choices = column()
                            .id("variable-choices")
                            .max_h(px(300.))
                            .w(px(340.))
                            .overflow_y_scroll();
                        let mut any = false;
                        for (i, (path, _)) in ui.variable_files().into_iter().enumerate() {
                            let available = ui.variable_applies(root, target, runner, &path);
                            any = true;
                            let rank = active.iter().position(|p| **p == path);
                            let name = basename(&path).to_owned();
                            let label = path.clone();
                            let workspace = workspace.clone();
                            if ui.settings.missing_variables.contains(&path) {
                                choices = choices.child(missing_item(
                                    ("forget-choice", i),
                                    name,
                                    missing_hint(&path, false),
                                    cx,
                                    cx.listener(move |popover, _, w, cx| {
                                        popover.dismiss(w, cx);
                                        workspace.update(cx, |ui, cx| {
                                            ui.perform(w, cx, |ui, _, _| {
                                                ui.remove_variables(&path, false)
                                            });
                                        });
                                    }),
                                ));
                                continue;
                            }
                            choices = choices.child(
                                column()
                                    .gap_0()
                                    .flex_none()
                                    .child(
                                        Checkbox::new(gpui_kit::SharedString::from(path.clone()))
                                            .when(available, |b| b.cursor_pointer())
                                            .disabled(!available)
                                            .checked(rank.is_some())
                                            .label(rank.map_or(name.clone(), |i| {
                                                format!("{}. {name}", i + 1)
                                            }))
                                            .on_click(move |checked, w, cx| {
                                                workspace.update(cx, |ui, cx| {
                                                    let paths = &mut ui.settings.selected_variables;
                                                    paths.retain(|p| p != &path);
                                                    if *checked {
                                                        paths.push(path.clone());
                                                    }
                                                    ui.persist();
                                                    cx.notify();
                                                    w.refresh();
                                                });
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(label),
                                    ),
                            );
                        }
                        column().child(reset).child(
                            choices.when(!any, |d| d.child("No variable files for this folder")),
                        )
                    }),
            )
    }

    pub(super) fn variable_files_view(&self, cx: &Cx) -> Div {
        let files = self.variable_files();
        let mut toolbar = line()
            .flex_none()
            .flex_wrap()
            .child(caption("VARIABLE FILES", cx))
            .child(div().flex_1());
        for (id, action, icon) in [
            ("new-variables", FileAction::Create, IconName::Plus),
            ("open-variables", FileAction::Open, IconName::FolderOpen),
        ] {
            toolbar = toolbar.child(
                button(id, action.title(), cx, move |ui, w, cx| {
                    ui.variable_dialog(action, String::new(), None, w, cx);
                    Ok(())
                })
                .icon(icon),
            );
        }
        let row = || line().flex_none().px_2().gap_2().py_1();
        let name_cell = || line().w(relative(0.29)).flex_none();
        let scope_cell = || line().w(SCOPE_WIDTH).flex_none();
        let actions_cell = || line().w(px(60.)).flex_none().justify_end();
        let header = row()
            .bg(cx.theme().sidebar)
            .rounded_md()
            .child(name_cell().child(caption("Name", cx)))
            .child(caption("Path", cx).flex_1())
            .child(scope_cell().child(caption("Scope", cx)))
            .child(actions_cell().child(caption("Actions", cx)));
        column().flex_1().p_3().child(toolbar).child(header).child(
            column()
                .flex_1()
                .gap_0()
                .id("variable-files")
                .overflow_y_scroll()
                .when(files.is_empty(), |d| {
                    d.child("Create or open a .env file to get started.")
                })
                .children(files.into_iter().enumerate().map(|(i, (path, scope))| {
                    if self.settings.missing_variables.contains(&path) {
                        return row().child(missing_item(
                            ("forget-variable", i),
                            basename(&path).to_owned(),
                            missing_hint(&path, false),
                            cx,
                            cx.listener(move |ui, _, w, cx| {
                                ui.perform(w, cx, |ui, _, _| ui.remove_variables(&path, false));
                            }),
                        ));
                    }
                    let selected = self.tabs[self.active].path == path;
                    let open_dialog = |action| {
                        let path = path.clone();
                        let scope = scope.clone();
                        cx.listener(move |ui, _, w, cx| {
                            ui.variable_dialog(action, path.clone(), scope.clone(), w, cx);
                        })
                    };
                    let link = |id: &'static str, action: FileAction, text: String| {
                        let hint = format!("{}: {text}", action.title());
                        div()
                            .id((id, i))
                            .test_support()
                            .aria_label(text.clone())
                            .min_w_0()
                            .truncate()
                            .cursor_pointer()
                            .hover(|d| d.underline().text_color(cx.theme().ring))
                            .tooltip(move |w, cx| Tooltip::new(hint.clone()).build(w, cx))
                            .on_click(open_dialog(action))
                            .child(text)
                    };
                    let name = link(
                        "rename-variable",
                        FileAction::Rename,
                        basename(&path).to_owned(),
                    );
                    let directory = Path::new(&path).parent().unwrap_or(Path::new(&path));
                    let location = link(
                        "move-variable",
                        FileAction::Move,
                        directory.display().to_string(),
                    )
                    .flex_1()
                    .text_color(cx.theme().muted_foreground);
                    let edit = path.clone();
                    let pencil = tool(
                        ("edit-variable", i),
                        IconName::PenLine,
                        "Edit",
                        cx,
                        move |ui, w, cx| ui.edit_variable_file(&edit, w, cx),
                    )
                    .xsmall();
                    let scope_switch = ButtonGroup::new(("variable-scope", i))
                        .small()
                        .compact()
                        .children(
                            [
                                (
                                    "scope-private",
                                    "Private",
                                    false,
                                    format!("Only {} and its subfolders", directory.display()),
                                ),
                                ("scope-global", "Global", true, "All folders".to_owned()),
                            ]
                            .map(|(id, label, global, hint)| {
                                let file = path.clone();
                                let selected = global == scope.is_none();
                                mode_button((id, i), selected, cx)
                                    .label(label)
                                    .tooltip(hint)
                                    .on_click(cx.listener(move |ui, _, w, cx| {
                                        if selected {
                                            return;
                                        }
                                        ui.perform(w, cx, |ui, w, cx| {
                                            if ui.tabs[ui.active].path == file {
                                                ui.save_tab(ui.active, w, cx)?;
                                            }
                                            ui.register_variables(file.clone(), global)
                                        });
                                    }))
                            }),
                        );
                    let mut actions = actions_cell();
                    for (id, action, icon) in [
                        ("copy-variable", FileAction::Copy, IconName::Copy),
                        ("remove-variable", FileAction::Remove, IconName::Trash),
                    ] {
                        let path = path.clone();
                        let scope = scope.clone();
                        actions = actions.child(tool(
                            (id, i),
                            icon,
                            action.title(),
                            cx,
                            move |ui, w, cx| {
                                ui.variable_dialog(action, path.clone(), scope.clone(), w, cx);
                                Ok(())
                            },
                        ));
                    }
                    row()
                        .group("variable-file")
                        .when(selected, |d| {
                            d.rounded_md().bg(cx.theme().ring.opacity(0.09))
                        })
                        .border_b_1()
                        .border_color(cx.theme().border)
                        .child(
                            name_cell().child(name).child(
                                div()
                                    .flex_none()
                                    .invisible()
                                    .group_hover("variable-file", |d| d.visible())
                                    .child(pencil),
                            ),
                        )
                        .child(location)
                        .child(scope_cell().child(scope_switch))
                        .child(actions)
                })),
        )
    }

    fn variable_dialog(
        &mut self,
        action: FileAction,
        source: String,
        scope: Option<String>,
        w: &mut Window,
        cx: &mut Cx,
    ) {
        let default = self
            .variable_target()
            .map(|(root, path, _)| {
                let path = Path::new(path);
                if path.is_dir() {
                    path.to_string_lossy().into_owned()
                } else {
                    path.parent()
                        .and_then(Path::to_str)
                        .unwrap_or(root)
                        .to_owned()
                }
            })
            .unwrap_or_default();
        let new = matches!(action, FileAction::Create | FileAction::Open);
        let relocating = matches!(action, FileAction::Rename | FileAction::Move);
        let global = cx.new(|_| {
            if new {
                default.is_empty()
            } else {
                scope.is_none()
            }
        });
        let delete = cx.new(|_| false);
        let location = if action == FileAction::Open {
            ""
        } else {
            Path::new(&source)
                .parent()
                .and_then(Path::to_str)
                .unwrap_or(&default)
        };
        let location = editor::field(location, "Absolute path", w, cx);
        let name = editor::field(
            if relocating { basename(&source) } else { "" },
            "local.env",
            w,
            cx,
        );
        let workspace = cx.entity();
        let error = cx.new(|_| None::<String>);
        w.open_alert_dialog(cx, move |dialog, _, cx| {
            let mut fields = column().p_1();
            if !new {
                fields = fields.child(div().text_xs().child(source.clone()));
            }
            if matches!(
                action,
                FileAction::Create | FileAction::Rename | FileAction::Copy
            ) {
                fields = fields
                    .child(caption("File name", cx))
                    .child(Input::new(&name).id("variable-name"));
            }
            if new || matches!(action, FileAction::Move | FileAction::Copy) {
                let directory = action != FileAction::Open;
                let label = if directory { "Save in" } else { "File (.env)" };
                fields = fields.child(caption(label, cx)).child(path_field(
                    &workspace,
                    &location,
                    "variable-location",
                    label,
                    if directory {
                        Picker::Folder
                    } else {
                        Picker::File
                    },
                ));
            }
            if action == FileAction::Remove {
                let delete_check = delete.clone();
                fields = fields.child("Remove this file from Hurl UI?").child(
                    Checkbox::new("delete-on-disk")
                        .cursor_pointer()
                        .label("Also delete from disk and remove its secrets")
                        .checked(*delete.read(cx))
                        .on_click(move |checked, w, cx| {
                            delete_check.update(cx, |v, _| *v = *checked);
                            w.refresh();
                        }),
                );
            } else if !relocating {
                let global_check = global.clone();
                fields = fields.child(
                    Checkbox::new("global-variables")
                        .cursor_pointer()
                        .label("Global · available to all folders")
                        .checked(*global.read(cx))
                        .on_click(move |checked, w, cx| {
                            global_check.update(cx, |v, _| *v = *checked);
                            w.refresh();
                        }),
                );
                if !*global.read(cx) {
                    fields = fields.child(caption(
                        "Private · only this file's folder and its subfolders",
                        cx,
                    ));
                }
            }
            let workspace = workspace.clone();
            let source = source.clone();
            let error = error.clone();
            let name = name.clone();
            let location = location.clone();
            let global = global.clone();
            let delete = delete.clone();
            dialog
                .entrance(DialogEntrance::Fade)
                .centered()
                .width(px(520.))
                .title(action.title())
                .child(fields)
                .when_some(error.read(cx).clone(), |d, msg| {
                    d.child(div().text_color(cx.theme().danger).child(msg))
                })
                .footer(confirm_footer(
                    match action {
                        FileAction::Create => "Create",
                        FileAction::Open => "Open",
                        FileAction::Copy => "Duplicate",
                        FileAction::Rename => "Rename",
                        FileAction::Move => "Move",
                        FileAction::Remove if *delete.read(cx) => "Delete from disk",
                        FileAction::Remove => "Remove",
                    },
                    cx,
                ))
                .on_ok(move |_, w, cx| {
                    let result = workspace.update(cx, |ui, cx| {
                        cx.notify();
                        if new || action == FileAction::Copy || source == ui.tabs[ui.active].path {
                            ui.save_tab(ui.active, w, cx)?;
                        }
                        if action == FileAction::Remove {
                            return ui.remove_variables(&source, *delete.read(cx));
                        }
                        let folder = location.read(cx).value();
                        let mut path = Path::new(folder.trim()).to_owned();
                        if action != FileAction::Open {
                            let name = name.read(cx).value();
                            let name = name.trim();
                            collection::check_name(name)?;
                            path.push(if name.ends_with(".env") {
                                name.to_owned()
                            } else {
                                format!("{name}.env")
                            });
                        }
                        collection::variable_file_key(&path)?;
                        let path = path.to_str().ok_or("Invalid file path")?.to_owned();
                        if action == FileAction::Open && ui.variable_files().contains_key(&path) {
                            return ui.edit_variable_file(&path, w, cx);
                        }
                        match action {
                            FileAction::Create | FileAction::Copy => {
                                let copy = (action == FileAction::Copy).then(|| Path::new(&source));
                                collection::create_variable_file(
                                    &ui.core.config_dir,
                                    Path::new(&path),
                                    copy,
                                )?;
                            }
                            FileAction::Rename | FileAction::Move if path != source => {
                                ui.move_variables(&source, &path)?;
                            }
                            _ => {}
                        }
                        ui.register_variables(path.clone(), *global.read(cx))?;
                        if new {
                            ui.edit_variable_file(&path, w, cx)?;
                        }
                        Ok(())
                    });
                    if let Err(message) = result {
                        error.update(cx, |v, _| *v = Some(message));
                        w.refresh();
                        return false;
                    }
                    w.refresh();
                    true
                })
        });
    }
}
