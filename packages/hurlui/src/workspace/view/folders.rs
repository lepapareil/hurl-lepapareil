use super::{
    ButtonState, Cx, IconName, Operation, Target, Workspace, basename, caption, clickable, column,
    confirm_footer, editor, line, title,
};
use crate::model::Row;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::DialogEntrance;
use gpui_kit::component::input::Input;
use gpui_kit::component::{ActiveTheme, Disableable, Sizable, WindowExt};
use gpui_kit::prelude::{
    FluentBuilder, InteractiveElement, ParentElement, StatefulInteractiveElement, Styled,
};
use gpui_kit::{AppContext, Entity, PathPromptOptions, Window, div, px};
use hurlui_core::collection;
use std::collections::HashSet;

pub(super) const SEARCH_TITLE: &str = "Search Hurls folders";

#[derive(Default)]
struct Discovery {
    root: String,
    folders: Vec<(String, Vec<String>)>,
    selected: HashSet<usize>,
    pending: bool,
    error: Option<String>,
    selection_required: bool,
}

fn choose_root(state: Entity<Discovery>, w: &mut Window, cx: &mut Cx) {
    let picker = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some("Choose root folder".into()),
    });
    cx.spawn_in(w, async move |_, cx| {
        let path = match picker
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r.map_err(|e| e.to_string()))
        {
            Ok(Some(paths)) => paths.into_iter().next(),
            Ok(None) => return,
            Err(error) => {
                let _ = state.update_in(cx, |s, w, _| {
                    s.error = Some(error);
                    w.refresh();
                });
                return;
            }
        };
        let Some(path) = path else { return };
        let _ = state.update_in(cx, |s, w, _| {
            *s = Discovery {
                root: path.display().to_string(),
                pending: true,
                ..Default::default()
            };
            w.refresh();
        });
        let (folders, errors) = cx
            .background_spawn(async move { collection::find_hurl_folders(&path) })
            .await;
        let _ = state.update_in(cx, |s, w, _| {
            s.pending = false;
            s.folders = folders;
            s.error = errors.first().map(|e| format!("Could not read: {e}"));
            w.refresh();
        });
    })
    .detach();
}

impl Workspace {
    pub(in crate::workspace) fn name_dialog(
        &mut self,
        row: Row,
        op: Operation,
        w: &mut Window,
        cx: &mut Cx,
    ) {
        self.prompt = None;
        let label = if row.target == Target::Folder {
            "Folder name"
        } else {
            "File name"
        };
        let value = if op == Operation::Rename {
            basename(&row.path)
        } else {
            ""
        };
        let name = editor::field(value, label, w, cx);
        name.update(cx, |s, cx| s.select_all(w, cx));
        let error = cx.new(|_| None::<String>);
        let workspace = cx.entity();
        w.open_alert_dialog(cx, move |dialog, _, cx| {
            let name = name.clone();
            let workspace = workspace.clone();
            let row = row.clone();
            let error = error.clone();
            dialog
                .entrance(DialogEntrance::Fade)
                .centered()
                .width(px(460.))
                .title(title(op))
                .description(row.path.clone())
                .child(
                    column()
                        .p_1()
                        .child(caption(label, cx))
                        .child(Input::new(&name).id("item-name").aria_label(label))
                        .when_some(error.read(cx).clone(), |d, message| {
                            d.child(
                                div()
                                    .id("name-error")
                                    .test_support()
                                    .aria_label(message.clone())
                                    .text_sm()
                                    .text_color(cx.theme().danger)
                                    .child(message),
                            )
                        }),
                )
                .footer(confirm_footer(
                    if op == Operation::NewRoot {
                        "Create"
                    } else {
                        title(op)
                    },
                    cx,
                ))
                .on_ok(move |_, w, cx| {
                    let value = name.read(cx).value();
                    let result = workspace.update(cx, |ui, cx| {
                        ui.apply_operation(row.clone(), op, value.trim(), None, w, cx)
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

    pub(super) fn search_folders_dialog(&mut self, w: &mut Window, cx: &mut Cx) {
        let workspace = cx.entity();
        let state = cx.new(|_| Discovery::default());
        w.open_alert_dialog(cx, move |dialog, w, cx| {
            let discovery = state.read(cx);
            let browse = state.clone();
            let owner = workspace.clone();
            let mut fields = column().p_1().child(
                line()
                    .child(
                        clickable("choose-search-root")
                            .small()
                            .icon(IconName::FolderOpen)
                            .label("Choose root folder")
                            .disable_if(discovery.pending)
                            .on_click(move |_, w, cx| {
                                owner.update(cx, |_, cx| choose_root(browse.clone(), w, cx));
                            }),
                    )
                    .child(div().flex_1().truncate().child(discovery.root.clone())),
            );
            if discovery.pending {
                fields = fields.child("Searching...");
            } else if !discovery.root.is_empty() && discovery.folders.is_empty() {
                fields = fields.child("No Hurl files found");
            } else if !discovery.folders.is_empty() {
                let settings = &workspace.read(cx).settings;
                let mut list = column()
                    .id("found-folders")
                    .max_h(w.viewport_size().height * 0.4)
                    .overflow_y_scroll();
                for (i, (path, files)) in discovery.folders.iter().enumerate() {
                    let already_open = settings.collection_root(path).is_some();
                    let selected = state.clone();
                    list = list.child(
                        column()
                            .gap_1()
                            .flex_none()
                            .child(
                                Checkbox::new(("found-folder", i))
                                    .label(path.clone())
                                    .disabled(already_open)
                                    .when(!already_open, |item| item.cursor_pointer())
                                    .checked(already_open || discovery.selected.contains(&i))
                                    .on_click(move |checked, w, cx| {
                                        selected.update(cx, |s, _| {
                                            s.selection_required = false;
                                            if *checked {
                                                s.selected.insert(i);
                                            } else {
                                                s.selected.remove(&i);
                                            }
                                        });
                                        w.refresh();
                                    }),
                            )
                            .child(
                                div()
                                    .pl_6()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(files.join(", ")),
                            ),
                    );
                }
                fields = fields.child(list);
            }
            let state = state.clone();
            let workspace = workspace.clone();
            dialog
                .entrance(DialogEntrance::Fade)
                .centered()
                .width(px(640.))
                .title(SEARCH_TITLE)
                .description("Choose folders to open in the sidebar, including their subfolders.")
                .child(fields)
                .when(discovery.selection_required, |d| {
                    d.child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().danger)
                            .child("Select a folder to import"),
                    )
                })
                .when_some(discovery.error.clone(), |d, error| {
                    d.child(div().text_sm().text_color(cx.theme().danger).child(error))
                })
                .footer(confirm_footer("Import", cx))
                .on_ok(move |_, w, cx| {
                    let discovery = state.read(cx);
                    if discovery.pending {
                        return false;
                    }
                    if discovery.selected.is_empty() {
                        state.update(cx, |s, _| s.selection_required = true);
                        w.refresh();
                        return false;
                    }
                    let paths: Vec<_> = discovery
                        .folders
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| discovery.selected.contains(i))
                        .map(|(_, (path, _))| path.clone())
                        .collect();
                    workspace.update(cx, |ui, cx| {
                        ui.add_folders(paths, w, cx);
                    });
                    true
                })
        });
    }
}
