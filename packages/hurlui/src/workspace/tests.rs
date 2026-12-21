use super::Workspace;
use crate::model::Settings;
use gpui_kit::base::Root;
use gpui_kit::test::{ClickOptions, TestEventExt, TestWindowExt};
use gpui_kit::{AppContext, Entity, MouseButton, TestAppContext, WindowHandle, px, size};
use std::fs;
use std::path::Path;

#[cfg(target_os = "linux")]
mod visual;

#[cfg(target_os = "linux")]
fn compare_screenshot(name: &str, actual: &image::RgbaImage) -> anyhow::Result<()> {
    let references = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/screenshots");
    let output = references.join("actual");
    fs::create_dir_all(&output)?;
    actual.save(output.join(name))?;
    assert!(
        actual.pixels().filter(|p| **p != actual[(0, 0)]).count() > 10000,
        "blank {name}"
    );
    let baseline = references.join(name);
    if std::env::var_os("HURLUI_UPDATE_SCREENSHOTS").as_deref() == Some("1".as_ref()) {
        actual.save(baseline)?;
        return Ok(());
    }
    let expected = image::open(baseline)?.into_rgba8();
    assert_eq!(expected.dimensions(), actual.dimensions());
    let changed = expected
        .pixels()
        .zip(actual.pixels())
        .filter(|(a, b)| (0..3).any(|c| a[c].abs_diff(b[c]) > 24))
        .count();
    let ratio = changed as f64 / f64::from(actual.width() * actual.height());
    println!("{name}: {changed} changed pixels ({ratio:.4})");
    assert!(ratio < 0.005, "{name}: see {}", output.display());
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires a Linux wgpu adapter and DejaVu fonts"]
fn visual_regression() -> anyhow::Result<()> {
    use gpui_kit::{HeadlessAppContext, assets::AllAssets, component::Theme, platform};
    use std::sync::Arc;

    let mut cx = HeadlessAppContext::with_platform(
        platform::current_platform(true).text_system(),
        Arc::new(AllAssets),
        platform::current_headless_renderer,
    );
    cx.update(crate::init);
    for (theme, width, height) in [("dark", 1280, 800), ("light", 800, 480)] {
        let dir = tempfile::tempdir()?;
        let mut settings = Settings::default();
        settings.prefs.theme = theme.into();
        settings.save(dir.path()).map_err(anyhow::Error::msg)?;
        let handle = cx.open_window(size(px(width as f32), px(height as f32)), |w, cx| {
            let view = cx.new(|cx| Workspace::new(dir.path().to_owned(), w, cx));
            Theme::update(cx, |t| {
                t.motion.duration_normal = std::time::Duration::ZERO;
            });
            visual::screenshot_fonts(cx);
            cx.new(|cx| Root::new(view, w, cx))
        })?;
        cx.simulate_window_scale_factor_change(handle.into(), 1.);
        cx.run_until_parked();
        if theme == "dark" {
            use gpui_kit::component::WindowExt;
            cx.update_window(handle.into(), |_, w, cx| w.press("secondary-shift-p", cx))?;
            cx.run_until_parked();
            cx.update_window(handle.into(), |_, w, cx| w.render_frame(cx))?;
            cx.advance_clock(std::time::Duration::from_millis(350));
            cx.run_until_parked();
            assert!(cx.update_window(handle.into(), |_, w, cx| w.has_active_dialog(cx))?);
        }
        cx.update_window(handle.into(), |_, w, cx| w.render_frame(cx))?;
        let actual = cx.capture_screenshot(handle.into())?;
        let name = format!("{theme}-{width}x{height}.png");
        assert_eq!(actual.dimensions(), (width, height));
        compare_screenshot(&name, &actual)?;
        if theme == "light" {
            let (left, right) = cx.update_window(handle.into(), |_, w, cx| {
                w.click("sidebar", cx);
                w.click("preferences", cx);
                w.press("secondary-shift-f", cx);
                w.click("manage-variables", cx);
                w.render_frame(cx);
                let source = w.find(("tab", 2usize)).bounds().center();
                let left = w.find(("tab", 1usize)).bounds();
                let right = w.find(("tab", 0usize)).bounds();
                w.pointer_move(source, None, cx);
                w.pointer_down(source, MouseButton::Left, cx);
                w.pointer_move(left.center(), Some(MouseButton::Left), cx);
                w.render_frame(cx);
                (left, right)
            })?;
            // Approaching one insertion slot from either tab must paint the same pixels.
            let y = left.center().y;
            let frame_pink = actual[(width / 2, 5)];
            let mut markers = Vec::new();
            for x in [left.right() - px(3.), right.left() + px(3.)] {
                cx.update_window(handle.into(), |_, w, cx| {
                    w.pointer_move(gpui_kit::point(x, y), Some(MouseButton::Left), cx);
                    w.render_frame(cx);
                })?;
                let image = cx.capture_screenshot(handle.into())?;
                let columns = (f32::from(left.right()) as u32..f32::from(right.left()) as u32)
                    .filter(|&x| image[(x, f32::from(y) as u32)] == frame_pink)
                    .collect::<Vec<_>>();
                assert_eq!(columns.len(), 2);
                markers.push(columns);
            }
            assert_eq!(markers[0], markers[1]);
            cx.update_window(handle.into(), |_, w, cx| {
                w.pointer_up(right.center(), MouseButton::Left, cx);
            })?;
        }
    }
    Ok(())
}

fn mount(dir: &Path, cx: &mut TestAppContext) -> (WindowHandle<Root>, Entity<Workspace>) {
    cx.update(crate::init);
    let mut workspace = None;
    let handle = cx.open_window(size(px(1280.), px(800.)), |w, cx| {
        let view = cx.new(|cx| Workspace::new(dir.to_owned(), w, cx));
        workspace = Some(view.clone());
        Root::new(view, w, cx)
    });
    cx.run_until_parked();
    (handle, workspace.unwrap())
}

fn advance(cx: &mut TestAppContext, millis: u64) {
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(millis));
    cx.run_until_parked();
}

#[gpui_kit::test]
fn hover_cursor_distinguishes_actions_from_disabled_buttons_and_text(cx: &mut TestAppContext) {
    use CursorStyle::{Arrow, IBeam, PointingHand, ResizeColumn};
    use gpui_kit::{CursorStyle, ElementId};

    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("test.hurl"), "GET https://example.org\n").unwrap();
    fs::write(dir.path().join("local.env"), "mode=test\n").unwrap();
    let mut settings = Settings::default();
    settings
        .collections
        .push(dir.path().to_str().unwrap().into());
    settings.save(dir.path()).unwrap();
    let (handle, _) = mount(dir.path(), cx);
    let hover = |id: ElementId, expected: CursorStyle, cx: &mut TestAppContext| {
        cx.update_window(handle.into(), |_, w, cx| {
            w.hover(id.clone(), cx);
            w.render_frame(cx);
        })
        .unwrap();
        cx.read(|app| {
            assert_eq!(
                app.debug_state()["windows"][0]["cursor_style"],
                serde_json::json!(expected),
                "{id:?}"
            );
        });
    };
    for id in [
        "about",
        "sidebar",
        "open",
        "new-root",
        "search-hurl-folders",
        "filter-missing",
        "filter-regex",
        "refresh",
        "layout",
        "theme",
        "preferences",
        "select-variables",
    ] {
        hover(id.into(), PointingHand, cx);
    }
    hover("filter".into(), IBeam, cx);
    hover("fit-workspace".into(), ResizeColumn, cx);
    hover("tree-view".into(), PointingHand, cx);
    cx.update_window(handle.into(), |_, w, cx| w.click("tree-view", cx))
        .unwrap();
    advance(cx, 350);
    hover(0usize.into(), PointingHand, cx);
    cx.update_window(handle.into(), |_, w, cx| w.press("escape", cx))
        .unwrap();
    advance(cx, 350);
    hover(("file", 1usize).into(), PointingHand, cx);
    for action in ["runner", "Duplicate", "Rename", "Import cURL", "Delete"] {
        hover((action, 1usize).into(), PointingHand, cx);
    }
    cx.update_window(handle.into(), |_, w, cx| w.click(("file", 1usize), cx))
        .unwrap();
    cx.run_until_parked();
    hover(("tab", 0usize).into(), PointingHand, cx);
    hover("close-tab".into(), PointingHand, cx);
    hover("run".into(), PointingHand, cx);
    hover("clear-results".into(), Arrow, cx);
    hover("undo".into(), Arrow, cx);
    hover("redo".into(), Arrow, cx);
    hover("manage-variables".into(), PointingHand, cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.click("manage-variables", cx);
        w.click("new-variables", cx);
    })
    .unwrap();
    advance(cx, 350);
    hover("variable-name".into(), IBeam, cx);
    hover("browse-variable-location".into(), PointingHand, cx);
    hover("global-variables".into(), PointingHand, cx);
    hover("cancel".into(), PointingHand, cx);
    hover("ok".into(), PointingHand, cx);
    cx.update_window(handle.into(), |_, w, cx| w.click("cancel", cx))
        .unwrap();
    advance(cx, 350);
    hover("new-variables".into(), PointingHand, cx);
    hover("open-variables".into(), PointingHand, cx);
    for action in [
        "rename-variable",
        "edit-variable",
        "move-variable",
        "scope-private",
        "scope-global",
        "copy-variable",
        "remove-variable",
    ] {
        hover((action, 0usize).into(), PointingHand, cx);
    }
    cx.update_window(handle.into(), |_, w, cx| w.click(("file", 0usize), cx))
        .unwrap();
    cx.run_until_parked();
    for action in ["runner-sequential", "runner-parallel"] {
        hover(action.into(), PointingHand, cx);
    }
    cx.update_window(handle.into(), |_, w, cx| w.press("secondary-shift-p", cx))
        .unwrap();
    advance(cx, 350);
    hover(gpui_kit::base::IndexPath::new(0).into(), PointingHand, cx);
}

#[gpui_kit::test]
fn formatting_a_file_is_undoable_and_protects_external_edits(cx: &mut TestAppContext) {
    if hurlui_core::runner::locate_hurlfmt("").is_none() {
        eprintln!("hurlfmt not found: skipping file formatting");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("input.hurl");
    let original = "GET    https://example.org\r\nHTTP     200\r\n";
    let formatted = "GET https://example.org\r\nHTTP 200\r\n";
    fs::write(&path, original).unwrap();
    let mut settings = Settings::default();
    settings.collections.push(dir.path().display().to_string());
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| w.click(("file", 1usize), cx))
        .unwrap();
    cx.run_until_parked();
    let click = |button: &'static str, cx: &mut TestAppContext| {
        cx.update_window(handle.into(), |_, w, cx| w.click(button, cx))
            .unwrap();
        cx.run_until_parked();
    };
    click("format-file", cx);
    assert_eq!(fs::read_to_string(&path).unwrap(), formatted);
    cx.read(|cx| {
        let tab = &ui.read(cx).tabs[0];
        let super::Document::File(code) = &tab.document else {
            panic!()
        };
        assert_eq!(
            code.read(cx).value().as_ref().replace("\r\n", "\n"),
            formatted.replace("\r\n", "\n")
        );
    });
    click("undo", cx);
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
    click("redo", cx);
    assert_eq!(fs::read_to_string(&path).unwrap(), formatted);
    click("undo", cx);
    fs::write(&path, "# external edit\n").unwrap();
    click("format-file", cx);
    assert_eq!(fs::read_to_string(&path).unwrap(), "# external edit\n");
    cx.read(|cx| {
        assert!(
            ui.read(cx)
                .error
                .as_ref()
                .unwrap()
                .contains("changed on disk")
        );
    });
}

#[gpui_kit::test]
fn undo_each_keystroke_across_lines_before_and_after_autosave(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("typing.hurl");
    let original = "GET https://example.org\n";
    fs::write(&path, original).unwrap();
    let mut settings = Settings::default();
    settings
        .collections
        .push(dir.path().to_str().unwrap().into());
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| w.click(("file", 1usize), cx))
        .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        let super::Document::File(code) = &ui.read(cx).tabs[0].document else {
            panic!()
        };
        code.clone().update(cx, |state, cx| {
            state.focus(w, cx);
            state.set_selected_range(original.len()..original.len(), cx);
        });
        w.input("vvvvvv", cx);
        for line in ["vvvv", "vvvv", "vvvvvvv", "cccc"] {
            w.press("enter", cx);
            w.input(line, cx);
        }
    })
    .unwrap();
    advance(cx, 100);
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
    let mut expected = format!("{original}vvvvvv\nvvvv\nvvvv\nvvvvvvv\ncccc");
    let press = |key, cx: &mut TestAppContext| {
        cx.update_window(handle.into(), |_, w, cx| w.press(key, cx))
            .unwrap();
        cx.run_until_parked();
    };
    press("secondary-z", cx);
    expected.pop();
    assert_eq!(fs::read_to_string(&path).unwrap(), expected);
    advance(cx, 350);
    assert_eq!(fs::read_to_string(&path).unwrap(), expected);
    press("secondary-y", cx);
    expected.push('c');
    assert_eq!(fs::read_to_string(&path).unwrap(), expected);
    cx.update_window(handle.into(), |_, w, cx| w.input("éà", cx))
        .unwrap();
    advance(cx, 300);
    expected.push_str("éà");
    assert_eq!(fs::read_to_string(&path).unwrap(), expected);
    while expected.len() > original.len() {
        press("secondary-z", cx);
        expected.pop();
        assert_eq!(fs::read_to_string(&path).unwrap(), expected);
    }
    cx.read(|cx| assert!(!ui.read(cx).can_step(&ui.read(cx).tabs[0], false)));
}

#[gpui_kit::test]
fn autosave_and_undo_follow_the_file_across_views_and_reopened_tabs(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shared.hurl");
    let first = "GET https://example.org/a\r\n# keep\r\nX-Tag: café\r\n";
    let second = first.replace("/a", "/abc");
    let third = second.replace("café", "thé");
    fs::write(&path, first).unwrap();
    let mut settings = Settings::default();
    settings
        .collections
        .push(dir.path().to_str().unwrap().into());
    settings.show_requests = true;
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    let open = |i: usize, cx: &mut TestAppContext| {
        cx.update_window(handle.into(), |_, w, cx| {
            w.hover(("file", i), cx);
            w.click(("hover-name", i), cx);
        })
        .unwrap();
        cx.run_until_parked();
    };
    open(1, cx);
    open(2, cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.click("url", cx);
        w.press("end", cx);
        w.input("b", cx);
    })
    .unwrap();
    advance(cx, 250);
    cx.update_window(handle.into(), |_, w, cx| w.input("c", cx))
        .unwrap();
    advance(cx, 299);
    assert_eq!(fs::read_to_string(&path).unwrap(), first);
    advance(cx, 1);
    assert_eq!(fs::read_to_string(&path).unwrap(), second);
    cx.update_window(handle.into(), |_, w, cx| {
        w.click(("tab", 0usize), cx);
        let super::Document::File(code) = &ui.read(cx).tabs[0].document else {
            panic!()
        };
        code.clone().update(cx, |state, cx| {
            let text = state.value();
            assert!(text.contains("/abc"));
            let start = text.find("café").unwrap();
            state.set_selected_range(start..start + "café".len(), cx);
            state.replace("thé", w, cx);
            state.focus(w, cx);
        });
    })
    .unwrap();
    advance(cx, 300);
    assert_eq!(fs::read_to_string(&path).unwrap(), third);
    cx.update_window(handle.into(), |_, w, cx| w.press("secondary-z", cx))
        .unwrap();
    advance(cx, 350);
    assert_eq!(fs::read_to_string(&path).unwrap(), second);
    cx.update_window(handle.into(), |_, w, cx| {
        w.click(("tab", 1usize), cx);
        w.click("undo", cx);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            first.replace("/a", "/ab")
        );
        w.click("undo", cx);
        assert_eq!(fs::read_to_string(&path).unwrap(), first);
        w.click("close-tab", cx);
        w.click("close-tab", cx);
        assert!(ui.read(cx).tabs.is_empty());
    })
    .unwrap();
    open(2, cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.click("redo", cx);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            first.replace("/a", "/ab")
        );
        w.click("redo", cx);
        assert_eq!(fs::read_to_string(&path).unwrap(), second);
        w.click("url", cx);
        w.press("secondary-shift-z", cx);
        assert_eq!(fs::read_to_string(&path).unwrap(), third);
        w.click("url", cx);
        w.press("secondary-z", cx);
        assert_eq!(fs::read_to_string(&path).unwrap(), second);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.click("url", cx);
        w.press("end", cx);
        w.input("d", cx);
    })
    .unwrap();
    cx.update_window(handle.into(), |_, w, cx| w.click("preferences", cx))
        .unwrap();
    cx.run_until_parked();
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        second.replace("/abc", "/abcd")
    );
    cx.read(|cx| assert!(!ui.read(cx).can_step(&ui.read(cx).tabs[0], true)));
    let (_, fresh) = mount(dir.path(), cx);
    cx.read(|cx| assert!(fresh.read(cx).edits.is_empty()));
}

#[gpui_kit::test]
fn assisted_file_follows_keyboard_navigation_and_unlinks_unmapped_lines(cx: &mut TestAppContext) {
    use gpui_kit::Focusable;
    let dir = tempfile::tempdir().unwrap();
    let source = "???\n\nGET https://example.org/a\nX-Tag: first\n\nGET https://example.org/b\n";
    fs::write(dir.path().join("navigate.hurl"), source).unwrap();
    let mut settings = Settings::default();
    settings
        .collections
        .push(dir.path().to_str().unwrap().into());
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| w.click(("file", 1usize), cx))
        .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        let super::Document::File(code) = &ui.read(cx).tabs[0].document else {
            panic!()
        };
        let code = code.clone();
        let click = |line, w: &mut gpui_kit::Window, cx: &mut gpui_kit::App| {
            let row = code.read(cx).row_bounds(line).unwrap();
            w.click_at(
                "raw-editor",
                row.center() - w.find("raw-editor").bounds().origin,
                cx,
            );
            w.render_frame(cx);
        };
        click(1, w, cx);
        w.press("up", cx);
        assert!(ui.read(cx).tabs[0].assist.is_none());
        w.press("down", cx);
        w.press("down", cx);
        let assist = ui.read(cx).tabs[0].assist.as_ref().unwrap();
        assert!(assist.linked);
        assert_eq!(assist.line, 2);
        assert_eq!(assist.form.marked, Some(assist.form.method.entity_id()));
        assert!(code.read(cx).focus_handle(cx).is_focused(w));
        w.press("end", cx);
        let form = ui.read(cx).tabs[0].form().unwrap();
        assert_eq!(form.marked, Some(form.url.entity_id()));
        w.press("down", cx);
        w.press("home", cx);
        let form = ui.read(cx).tabs[0].form().unwrap();
        assert_eq!(form.marked, Some(form.pairs[1][0].name.entity_id()));
        let field = form.pairs[1][0].name.entity_id();
        w.press("down", cx);
        let assist = ui.read(cx).tabs[0].assist.as_ref().unwrap();
        assert!(!assist.linked);
        assert!(assist.form.marked.is_none());
        assert_eq!(assist.form.pairs[1][0].name.entity_id(), field);
        w.press("down", cx);
        let assist = ui.read(cx).tabs[0].assist.as_ref().unwrap();
        assert!(assist.linked);
        assert_eq!(assist.form.entry.index, 2);
        assert!(code.read(cx).focus_handle(cx).is_focused(w));
        for line in [0, 1] {
            click(line, w, cx);
            let assist = ui.read(cx).tabs[0].assist.as_ref().unwrap();
            assert_eq!(assist.form.entry.index, 2);
            assert!(!assist.linked);
            assert!(assist.form.marked.is_none());
            assert!(code.read(cx).focus_handle(cx).is_focused(w));
            click(5, w, cx);
            assert!(ui.read(cx).tabs[0].assist.as_ref().unwrap().linked);
        }
        assert_eq!(code.read(cx).value().as_ref(), source);
        assert!(!ui.read(cx).tabs[0].dirty.get());
    })
    .unwrap();
}

#[gpui_kit::test]
fn assisted_file_edits_the_clicked_header_and_autosaves(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("accounts.hurl");
    let source = "GET https://example.org/a\nHTTP 200\n\n# Details\nGET https://example.org/b\nX-Tag: first\n# keep\nX-Tag: second   # note\nHTTP 200\nX-Tag: expected\n";
    fs::write(&path, source).unwrap();
    let mut settings = Settings::default();
    settings
        .collections
        .push(dir.path().to_str().unwrap().into());
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| w.click(("file", 1usize), cx))
        .unwrap();
    cx.run_until_parked();
    let click_line = |line, cx: &mut TestAppContext| {
        cx.update_window(handle.into(), |_, w, cx| {
            w.render_frame(cx);
            let super::Document::File(code) = &ui.read(cx).tabs[0].document else {
                panic!()
            };
            let row = code.read(cx).row_bounds(line).unwrap();
            w.click_at(
                "raw-editor",
                row.center() - w.find("raw-editor").bounds().origin,
                cx,
            );
        })
        .unwrap();
        cx.run_until_parked();
    };
    click_line(7, cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        let workspace = ui.read(cx);
        assert_eq!(workspace.tabs.len(), 1);
        let assist = workspace.tabs[0]
            .assist
            .as_ref()
            .expect("request inspector");
        assert!(w.try_find("assist").is_none());
        assert_eq!((assist.form.entry.index, assist.form.section), (2, 1));
        assert_eq!(w.find(("value", 1usize)).value(), Some("second"));
        assert!(
            w.find("response-panel").bounds().left() >= w.find("assist-panel").bounds().right()
        );
        w.press("secondary-a", cx);
        w.input("third", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| w.input("-edit", cx))
        .unwrap();
    cx.run_until_parked();
    let expected = source.replace("second", "third-edit");
    cx.read(|cx| {
        let tab = &ui.read(cx).tabs[0];
        assert_eq!(tab.document.source(&tab.original, cx).unwrap(), expected);
        assert!(tab.dirty.get());
        assert_eq!(fs::read_to_string(&path).unwrap(), source);
    });
    click_line(9, cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(ui.read(cx).tabs[0].form().unwrap().section, 9);
        assert_eq!(w.find(("value", 0usize)).value(), Some("expected"));
    })
    .unwrap();
    advance(cx, 300);
    assert_eq!(fs::read_to_string(&path).unwrap(), expected);
    cx.update_window(handle.into(), |_, w, cx| {
        assert_eq!(ui.read(cx).tabs[0].message, "Ready");
        w.press("secondary-z", cx);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            source.replace("second", "third-edi")
        );
        w.press("secondary-y", cx);
        assert_eq!(fs::read_to_string(&path).unwrap(), expected);
        w.click("expand-request", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        let workspace = ui.read(cx);
        assert_eq!(workspace.tabs.len(), 2);
        assert_eq!(workspace.active, 1);
        let form = workspace.tabs[1].form().unwrap();
        assert_eq!((form.entry.index, form.section), (2, 9));
        assert_eq!(w.find("url").value(), Some("https://example.org/b"));
        assert!(w.try_find("expand-request").is_none());
        let left = w.find("response-panel").bounds().left();
        w.double_click("fit-side-by-side", cx);
        w.render_frame(cx);
        assert!(w.find("response-panel").bounds().left() < left);
        w.click("layout", cx);
        w.render_frame(cx);
        let top = w.find("response-panel").bounds().top();
        w.double_click("fit-stacked", cx);
        w.render_frame(cx);
        assert!(w.find("response-panel").bounds().top() < top);
        assert!(ui.read(cx).tabs[1].form().unwrap().scroll.max_offset().y <= px(1.));
        w.click(("tab", 0usize), cx);
        w.click("expand-request", cx);
        assert_eq!(ui.read(cx).active, 1);
        assert_eq!(ui.read(cx).tabs.len(), 2);
    })
    .unwrap();
}

#[gpui_kit::test]
fn assisted_file_keeps_the_linked_field_without_stealing_the_raw_caret(cx: &mut TestAppContext) {
    use gpui_kit::{Focusable, component::input::InputHitArea, point};
    let dir = tempfile::tempdir().unwrap();
    let source = "GET https://example.org\nHTTP 200\n[Asserts]\nstatus == 200\n";
    fs::write(dir.path().join("short.hurl"), source).unwrap();
    let mut settings = Settings::default();
    settings
        .collections
        .push(dir.path().to_str().unwrap().into());
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| w.click(("file", 1usize), cx))
        .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        let super::Document::File(code) = &ui.read(cx).tabs[0].document else { panic!() };
        let code = code.clone();
        let initial = w.find("raw-editor").bounds();
        assert!(w.try_find("response-panel").is_none());
        w.click("layout", cx);
        w.render_frame(cx);
        assert_eq!(w.find("raw-editor").bounds(), initial);
        w.click("layout", cx);
        w.render_frame(cx);
        let editor = code.read(cx);
        let y = editor.row_bounds(3).unwrap().center().y;
        let start = source.find("status").unwrap();
        let at = |column| {
            (0..initial.size.width.as_f32() as usize).map(|x| point(initial.left()+px(x as f32), y))
                .find(|p| matches!(editor.hit_test(*p).map(|h| h.area), Some(InputHitArea::Text {offset, ..}) if offset == start + column))
                .unwrap() - initial.origin
        };
        let clicks = [at(2), at(7), at(12)];
        w.click_at("raw-editor", clicks[0], cx);
        w.render_frame(cx);
        let raw = w.find("raw-editor").bounds();
        let short_width = raw.size.width;
        assert!(short_width < initial.size.width);
        assert!(w.find("response-panel").bounds().left() >= w.find("assist-panel").bounds().right());
        w.click("layout", cx);
        w.render_frame(cx);
        assert_eq!(w.find("raw-editor").bounds(), raw);
        let panel = w.find("assist-panel").bounds();
        assert!(w.find("response-panel").bounds().top() >= panel.bottom());
        assert!(panel.size.width > short_width);
        w.press("secondary-j", cx);
        w.render_frame(cx);
        assert_eq!(w.find("raw-editor").bounds(), raw);
        assert!(w.find("response-panel").bounds().left() >= w.find("assist-panel").bounds().right());
        w.press("secondary-j", cx);
        w.render_frame(cx);
        for (i, click) in clicks.into_iter().enumerate() {
            w.click_at("raw-editor", click, cx);
            w.render_frame(cx);
            let form = ui.read(cx).tabs[0].form().unwrap();
            let row = &form.asserts[0];
            assert_eq!(form.marked, Some([row.query.entity_id(),row.predicate.entity_id(),row.value.entity_id()][i]));
            assert!(code.read(cx).focus_handle(cx).is_focused(w));
            assert!(ui.read(cx).tabs[0].assist.as_ref().unwrap().linked);
        }
        w.click(("section", 2usize), cx);
        w.render_frame(cx);
        assert!(!ui.read(cx).tabs[0].assist.as_ref().unwrap().linked);
        assert!(ui.read(cx).tabs[0].form().unwrap().marked.is_none());
        w.click_at("raw-editor", clicks[0], cx);
        w.render_frame(cx);
        assert!(ui.read(cx).tabs[0].assist.as_ref().unwrap().linked);
        w.click(("assert-query", 1usize), cx);
        w.render_frame(cx);
        assert!(!ui.read(cx).tabs[0].assist.as_ref().unwrap().linked);
        let divider = point(panel.left(), panel.center().y);
        let resized = divider + point(px(55.), px(0.));
        w.pointer_move(divider, None, cx);
        w.pointer_down(divider, MouseButton::Left, cx);
        w.pointer_move(resized, Some(MouseButton::Left), cx);
        w.pointer_up(resized, MouseButton::Left, cx);
        w.render_frame(cx);
        assert!(w.find("raw-editor").bounds().size.width > short_width + px(40.));
        w.double_click("fit-file-split", cx);
        w.render_frame(cx);
        assert_eq!(w.find("raw-editor").bounds().size.width, short_width);
        w.double_click("fit-assist-stacked", cx);
        w.render_frame(cx);
        let fitted = w.find("assist-panel").bounds();
        let form = ui.read(cx).tabs[0].form().unwrap();
        assert!(fitted.size.height > panel.size.height);
        assert!(form.panel.max_offset().y <= px(1.));
        assert!(form.scroll.max_offset().y <= px(1.));
        w.double_click("fit-assist-stacked", cx);
        w.render_frame(cx);
        assert_eq!(w.find("assist-panel").bounds(), fitted);
        w.click("layout", cx);
        w.render_frame(cx);
        let before = w.find("assist-panel").bounds().size.width;
        w.double_click("fit-assist-side-by-side", cx);
        w.render_frame(cx);
        assert!(w.find("assist-panel").bounds().size.width > before);
        assert_eq!(w.find("raw-editor").bounds(), raw);
        w.click("layout", cx);
        code.update(cx, |state, cx| {
            state.replace_all(format!("{source}{}# {}\n", "\n".repeat(80), "a".repeat(46)), w, cx);
        });
    }).unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        let width = w.find("raw-editor").bounds().size.width;
        assert!(width > px(350.), "off-screen line ignored: {width:?}");
        assert!(w.find("response-panel").bounds().size.width >= px(378.));
    })
    .unwrap();
}

#[gpui_kit::test]
fn assisted_file_scrolls_and_protects_incomplete_edits(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("many.hurl");
    let mut source = "GET https://example.org\n".to_string();
    for i in 0..21 {
        source.push_str(&format!("X-Item: {i}\n"));
    }
    fs::write(&path, &source).unwrap();
    let mut settings = Settings::default();
    settings
        .collections
        .push(dir.path().to_str().unwrap().into());
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| w.click(("file", 1usize), cx))
        .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        let super::Document::File(code) = &ui.read(cx).tabs[0].document else {
            panic!()
        };
        let row = code.read(cx).row_bounds(21).unwrap();
        w.click_at(
            "raw-editor",
            row.center() - w.find("raw-editor").bounds().origin,
            cx,
        );
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        let value = w.find(("value", 20usize));
        assert_eq!(value.value(), Some("20"));
        assert!(
            w.find("assist-panel")
                .bounds()
                .contains(&value.bounds().center())
        );
        w.click(("name", 20usize), cx);
        w.press("secondary-a", cx);
        w.press("backspace", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(
            ui.read(cx).tabs[0]
                .assist
                .as_ref()
                .unwrap()
                .error
                .as_deref(),
            Some("Headers: missing name")
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), source);
        assert_eq!(w.find("expand-file").disabled(), Some(true));
        w.input("X-Last", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        let tab = &ui.read(cx).tabs[0];
        assert!(tab.assist.as_ref().unwrap().error.is_none());
        let super::Document::File(code) = &tab.document else {
            panic!()
        };
        assert!(code.read(cx).value().ends_with("X-Last: 20\n"));
        let row = code.read(cx).row_bounds(21).unwrap();
        w.click_at(
            "raw-editor",
            row.center() - w.find("raw-editor").bounds().origin,
            cx,
        );
        w.input("0", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(w.find(("value", 20usize)).value(), Some("200"));
        w.click(("remove", 20usize), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.read(|cx| {
        let tab = &ui.read(cx).tabs[0];
        assert_eq!(
            tab.document.source(&tab.original, cx).unwrap(),
            source.replace("X-Item: 20\n", "")
        );
    });
}

#[gpui_kit::test]
fn restore_order_and_selection_without_edit_history_or_results(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_str().unwrap();
    let path = dir.path().join("a.hurl");
    let missing = dir.path().join("b.hurl");
    fs::write(&path, "GET https://example.org/saved\n").unwrap();
    fs::write(&missing, "GET https://example.org/b\n").unwrap();
    let last = dir.path().join("c.hurl");
    fs::write(&last, "GET https://example.org/c\n").unwrap();
    let mut settings = Settings::default();
    settings.collections.push(root.into());
    settings.show_requests = true;
    for file in [&path, &missing, &last] {
        settings
            .expanded
            .insert(file.to_str().unwrap().into(), false);
    }
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    for index in [1usize, 2, 3, 4] {
        cx.update_window(handle.into(), |_, w, cx| {
            if index == 2 {
                w.click(("expand", 1usize), cx);
            }
            w.click(("file", index), cx);
        })
        .unwrap();
        cx.run_until_parked();
    }
    cx.update_window(handle.into(), |_, w, cx| {
        w.click(("tab", 1usize), cx);
        w.click("url", cx);
        w.press("end", cx);
        w.input("-edited", cx);
        ui.update(cx, |ui, _| {
            ui.tabs[1]
                .results
                .reports
                .insert(0, serde_json::json!({"body": "report-only"}));
        });
    })
    .unwrap();
    advance(cx, 300);
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "GET https://example.org/saved-edited\n"
    );
    assert_eq!(Settings::load(dir.path()).unwrap().open_tabs.len(), 4);
    let saved = fs::read_to_string(dir.path().join("state.json")).unwrap();
    assert!(
        !saved.contains("-edited")
            && !saved.contains("report-only")
            && !saved.contains("example.org")
    );
    fs::remove_file(&missing).unwrap();
    let (next, restored) = mount(dir.path(), cx);
    cx.update_window(next.into(), |_, w, cx| {
        w.render_frame(cx);
        let ui = restored.read(cx);
        assert!(ui.error.is_none(), "{:?}", ui.error);
        assert_eq!(ui.tabs.len(), 4);
        assert_eq!(ui.tabs[3].title, last.to_str().unwrap());
        assert!(matches!(ui.tabs[2].document, super::Document::Missing(..)));
        assert_eq!(ui.active, 1);
        assert!(
            ui.selected
                .as_ref()
                .is_some_and(|r| r.target == super::Target::Entry(1))
        );
        assert_eq!(ui.tabs[0].title, path.to_str().unwrap());
        assert_eq!(
            w.find("url").value(),
            Some("https://example.org/saved-edited")
        );
        assert_eq!(w.find("undo").disabled(), Some(true));
        assert!(
            ui.tabs
                .iter()
                .all(|t| !t.dirty.get() && t.running.is_none() && t.results.reports.is_empty())
        );
        assert!(
            !w.try_find(("forget-tab", 2usize))
                .is_some_and(|b| b.visible())
        );
        w.hover(("tab-title", 2usize), cx);
        w.render_frame(cx);
        let forget = w.find(("forget-tab", 2usize));
        assert!(forget.visible());
        assert!(forget.label().unwrap().contains(missing.to_str().unwrap()));
        w.click(("forget-tab", 2usize), cx);
        assert!(w.find("url").visible());
        w.press("secondary-w", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(Settings::load(dir.path()).unwrap().open_tabs.len(), 2);
}

#[gpui_kit::test]
fn discover_and_import_only_checked_hurl_folders(cx: &mut TestAppContext) {
    use gpui_kit::component::WindowExt;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("projects");
    for folder in ["a", "b/nested", "target", ".git"] {
        let path = root.join(folder);
        fs::create_dir_all(&path).unwrap();
        fs::write(path.join("list.hurl"), "GET https://example.org\n").unwrap();
    }
    fs::write(root.join("a/second.HURL"), "").unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert!(w.try_find("commands").is_none());
        assert_eq!(w.find("open").label(), Some("Open folder"));
        assert_eq!(
            w.find("search-hurl-folders").label(),
            Some("Search Hurls folders")
        );
        assert_eq!(w.find("new-root").label(), Some("Create folder"));
        assert!(
            w.find("filter-regex").bounds().right() <= w.find("filter-missing").bounds().left()
        );
        w.click("search-hurl-folders", cx);
        assert!(w.has_active_dialog(cx));
        assert!(ui.read(cx).tabs.is_empty());
    })
    .unwrap();
    advance(cx, 300);
    cx.update_window(handle.into(), |_, w, cx| w.click("choose-search-root", cx))
        .unwrap();
    cx.simulate_path_prompt_response(|options| {
        assert!(options.directories && !options.files && !options.multiple);
        Some(vec![root.clone()])
    });
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(
            w.find(("found-folder", 0usize)).label(),
            root.join("a").to_str()
        );
        assert_eq!(
            w.find(("found-folder", 1usize)).label(),
            root.join("b/nested").to_str()
        );
        assert!(w.try_find(("found-folder", 2usize)).is_none());
        w.click("ok", cx);
        assert!(w.has_active_dialog(cx));
        w.click(("found-folder", 0usize), cx);
        w.click("ok", cx);
    })
    .unwrap();
    advance(cx, 350);
    cx.read(|cx| {
        let ui = ui.read(cx);
        assert_eq!(
            ui.settings.collections,
            [root.join("a").display().to_string()]
        );
        assert_eq!(ui.rows.len(), 3);
        assert_eq!(ui.rows[2].text, "second.HURL");
        assert!(ui.tabs.is_empty());
    });
    fs::create_dir(root.join("a/users")).unwrap();
    fs::write(root.join("a/users/get.hurl"), "").unwrap();
    cx.update_window(handle.into(), |_, w, cx| {
        w.click("preferences", cx);
        w.press("secondary-shift-p", cx);
    })
    .unwrap();
    advance(cx, 300);
    cx.update_window(handle.into(), |_, w, cx| {
        w.input("search hurls folders", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| w.press("enter", cx))
        .unwrap();
    advance(cx, 300);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert!(w.has_active_dialog(cx));
        assert_eq!(ui.read(cx).tabs.len(), 1);
        w.click("choose-search-root", cx);
    })
    .unwrap();
    cx.simulate_path_prompt_response(|_| Some(vec![root.clone()]));
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(w.find(("found-folder", 0usize)).disabled(), Some(true));
        assert_eq!(w.find(("found-folder", 1usize)).disabled(), Some(true));
        w.click(("found-folder", 2usize), cx);
        w.click("cancel", cx);
    })
    .unwrap();
    advance(cx, 350);
    cx.read(|cx| {
        let ui = ui.read(cx);
        assert_eq!(ui.tabs.len(), 1);
        assert!(matches!(
            ui.tabs[ui.active].document,
            super::Document::Preferences { .. }
        ));
    });
    assert_eq!(
        Settings::load(dir.path()).unwrap().collections,
        [root.join("a").display().to_string()]
    );
}

#[gpui_kit::test]
fn external_deletions_survive_scans_until_forgotten_or_recreated(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("api");
    fs::create_dir_all(root.join("users")).unwrap();
    let root = root.display().to_string();
    let file = format!("{root}/list.hurl");
    let subfolder = format!("{root}/users");
    let vars = format!("{root}/local.env");
    let external = dir.path().join("external.env").display().to_string();
    fs::write(&file, "GET https://example.org\n").unwrap();
    fs::write(&vars, "local=one\n").unwrap();
    fs::write(&external, "external=two\n").unwrap();
    let mut settings = Settings {
        collections: vec![root.clone()],
        added_folders: [subfolder.clone()].into(),
        selected_variables: vec![external.clone()],
        show_requests: true,
        ..Settings::default()
    };
    settings.variable_files.insert(external.clone(), None);
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    for i in [1usize, 2] {
        cx.update_window(handle.into(), |_, w, cx| w.click(("file", i), cx))
            .unwrap();
        cx.run_until_parked();
    }
    fs::remove_file(&file).unwrap();
    fs::remove_dir(&subfolder).unwrap();
    fs::remove_file(&vars).unwrap();
    fs::remove_file(&external).unwrap();
    for _ in 0..2 {
        cx.update_window(handle.into(), |_, w, cx| {
            ui.update(cx, |ui, cx| {
                ui.scan(root.clone(), w, cx);
                ui.load_variable_files();
            });
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(handle.into(), |_, w, cx| {
            w.render_frame(cx);
            let ui = ui.read(cx);
            assert!(ui.error.is_none(), "{:?}", ui.error);
            assert_eq!(ui.rows.len(), 3);
            assert_eq!(ui.rows[1].path, file);
            assert_eq!(ui.rows[2].path, subfolder);
            assert!(ui.rows[1..].iter().all(|r| r.missing));
            assert!(ui.settings.missing_variables.contains(&external));
            assert!(ui.settings.missing_variables.contains(&vars));
            assert_eq!(ui.tabs.len(), 1);
            assert!(w.try_find("run").is_none());
            assert!(w.try_find(("runner", 1usize)).is_none());
        })
        .unwrap();
    }
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(ui.read(cx).rows.len(), 3);
        w.hover(("file", 2usize), cx);
        w.click(("forget-item", 2usize), cx);
        assert_eq!(ui.read(cx).rows.len(), 2);
    })
    .unwrap();
    fs::write(&file, "GET https://example.org/back\n").unwrap();
    fs::write(&external, "external=three\n").unwrap();
    let (_, ui) = mount(dir.path(), cx);
    cx.read(|cx| {
        let ui = ui.read(cx);
        assert!(!ui.rows[1].missing);
        assert_eq!(ui.rows.len(), 3);
        assert!(!ui.settings.missing_variables.contains(&external));
        assert!(ui.settings.missing_variables.contains(&vars));
    });
}

#[gpui_kit::test]
fn missing_unopened_file_keeps_its_existing_parent(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let api = dir.path().join("api");
    fs::create_dir(&api).unwrap();
    fs::write(api.join("readme.txt"), "notes").unwrap();
    let file = api.join("old.hurl");
    fs::write(&file, "GET https://example.org\n").unwrap();
    let mut settings = Settings::default();
    settings.collections.push(dir.path().display().to_string());
    settings.expanded.insert(api.display().to_string(), true);
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    fs::remove_file(&file).unwrap();
    for missing in [true, false] {
        cx.update_window(handle.into(), |_, w, cx| w.click("refresh", cx))
            .unwrap();
        cx.run_until_parked();
        cx.read(|cx| {
            let ui = ui.read(cx);
            assert_eq!(ui.rows.len(), 3);
            assert!(!ui.rows[1].missing);
            assert_eq!(ui.rows[2].missing, missing);
            assert!(ui.tabs.is_empty());
        });
        if missing {
            fs::write(&file, "GET https://example.org/back\n").unwrap();
        }
    }
    fs::remove_file(file).unwrap();
    fs::remove_file(api.join("readme.txt")).unwrap();
    fs::remove_dir(api).unwrap();
    cx.update_window(handle.into(), |_, w, cx| w.click("refresh", cx))
        .unwrap();
    cx.run_until_parked();
    cx.read(|cx| {
        let ui = ui.read(cx);
        assert_eq!(ui.rows.len(), 3);
        assert!(ui.rows[1..].iter().all(|row| row.missing));
    });
}

#[gpui_kit::test]
fn restore_missing_paths_but_skip_deleted_requests(cx: &mut TestAppContext) {
    use crate::model::{SavedTab, TabKind};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("api");
    fs::create_dir(&root).unwrap();
    let root = root.display().to_string();
    let gone = dir.path().join("unmounted").display().to_string();
    let file = format!("{root}/list.hurl");
    let absent = format!("{root}/gone.hurl");
    let vars = format!("{root}/local.env");
    fs::write(&file, "GET https://example.org/remaining\n").unwrap();
    let mut settings = Settings {
        collections: vec![root.clone(), gone.clone()],
        selected_variables: vec![vars.clone()],
        show_requests: true,
        ..Settings::default()
    };
    for (folder, path, kind, entry) in [
        ("", vars.as_str(), TabKind::VariableFile, None),
        (&root, &absent, TabKind::Hurl, Some(1)),
        (&root, &absent, TabKind::Hurl, None),
        (&root, &file, TabKind::Hurl, Some(2)),
        (&root, &file, TabKind::Hurl, Some(1)),
        (&gone, &gone, TabKind::Runner, None),
    ] {
        settings.open_tabs.push(SavedTab {
            root: folder.into(),
            path: path.into(),
            active: kind == TabKind::VariableFile,
            kind,
            entry,
        });
    }
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        let state = ui.read(cx);
        assert!(state.error.is_none(), "{:?}", state.error);
        assert_eq!(state.tabs.len(), 4);
        assert_eq!(state.rows.len(), 5);
        assert_eq!(state.rows[1].path, absent);
        assert!(state.rows[3].target == super::Target::Entry(1));
        assert_eq!(state.rows[4].path, gone);
        assert_eq!(
            w.find("select-variables").label(),
            Some("no variable files")
        );
        assert!(!state.settings.variable_available(&root, &file, &vars));
        assert!(w.try_find(("edit-variable", 0usize)).is_none());
        assert!(w.try_find(("runner", 1usize)).is_none());
        assert!(w.try_find(("runner", 4usize)).is_none());
    })
    .unwrap();
    let saved = Settings::load(dir.path()).unwrap();
    assert_eq!(saved.open_tabs.len(), 4);
    assert!(saved.variable_files.contains_key(&vars));
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        w.hover(("missing-name", 0usize), cx);
        w.render_frame(cx);
        assert!(w.find(("forget-variable", 0usize)).visible());
        w.click(("forget-variable", 0usize), cx);
        for i in [4usize, 1] {
            w.hover(("file", i), cx);
            w.render_frame(cx);
            assert!(w.find(("forget-item", i)).visible());
            w.click(("forget-item", i), cx);
        }
        let state = ui.read(cx);
        assert!(state.error.is_none(), "{:?}", state.error);
        assert_eq!(state.tabs.len(), 2);
        assert_eq!(state.rows.len(), 3);
    })
    .unwrap();
    cx.run_until_parked();
    let saved = Settings::load(dir.path()).unwrap();
    assert_eq!(saved.collections, [root]);
    assert!(saved.variable_files.is_empty() && saved.selected_variables.is_empty());
    assert_eq!(saved.open_tabs.len(), 2);
    assert!(Path::new(&file).is_file());
}

#[gpui_kit::test]
fn missing_files_keep_their_place_and_filter_with_their_parents(cx: &mut TestAppContext) {
    use crate::model::{SavedTab, TabKind};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("api");
    let users = root.join("users");
    fs::create_dir_all(&users).unwrap();
    for name in ["a.hurl", "c.hurl"] {
        fs::write(users.join(name), "GET https://example.org\n").unwrap();
    }
    let root = root.display().to_string();
    let users = users.display().to_string();
    let missing = format!("{users}/B.hurl");
    let mut settings = Settings {
        collections: vec![root.clone(), format!("{root}/offline")],
        ..Settings::default()
    };
    settings.expanded.insert(users.clone(), true);
    settings.open_tabs.push(SavedTab {
        root: root.clone(),
        path: missing.clone(),
        kind: TabKind::Hurl,
        entry: None,
        active: true,
    });
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        let names = |cx: &gpui_kit::App| {
            ui.read(cx)
                .rows
                .iter()
                .map(|row| row.text.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            names(cx),
            ["api", "users", "a.hurl", "B.hurl", "c.hurl", "offline"]
        );
        assert_eq!(ui.read(cx).rows[3].depth, 2);
        assert_eq!(
            w.find(("missing-name", 3usize)).bounds().left(),
            w.find(("tree-name", 2usize)).bounds().left()
        );
        w.click(("expand", 1usize), cx);
        assert_eq!(names(cx), ["api", "users", "offline"]);
        w.click("filter-missing", cx);
        assert_eq!(names(cx), ["api", "users", "B.hurl", "offline"]);
        assert!(
            !ui.read(cx)
                .file_filter
                .includes(&root, &format!("{users}/a.hurl"))
        );
        w.click("filter-regex", cx);
        w.input("^b\\.", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(ui.read(cx).rows.len(), 3);
        assert_eq!(ui.read(cx).rows[2].path, missing);
        assert!(!ui.read(cx).file_filter.includes(&root, &missing));
        w.press("enter", cx);
        assert!(ui.read(cx).error.is_none());
    })
    .unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(w.find("filter-missing").selected(), Some(true));
        assert_eq!(ui.read(cx).rows[2].path, missing);
        w.hover(("file", 2usize), cx);
        w.click(("forget-item", 2usize), cx);
        assert!(ui.read(cx).rows.is_empty());
        w.click("filter-missing", cx);
        w.press("secondary-a", cx);
        w.press("backspace", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.read(|cx| {
        assert_eq!(ui.read(cx).rows.len(), 3);
        assert!(!ui.read(cx).settings.expanded[&users]);
    });
}

#[gpui_kit::test]
fn restored_runner_keeps_missing_files_filterable_until_cleared(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("collection");
    let api = root.join("api");
    fs::create_dir_all(&api).unwrap();
    for file in ["a.hurl", "b.hurl", "c.hurl"] {
        fs::write(api.join(file), "GET https://example.org\n").unwrap();
    }
    let root = root.display().to_string();
    let settings = Settings {
        collections: vec![root.clone()],
        filter: "^api$".into(),
        regex_mode: true,
        ..Settings::default()
    };
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.click(("file", 0usize), cx);
        ui.update(cx, |ui, cx| {
            let tab = &mut ui.tabs[0];
            for i in 0..3 {
                let report = serde_json::json!({
                    "success": i != 0, "cancelled": false, "durationMs": 10,
                    "entries": [{"failed": i == 0, "calls": [{
                        "request": {"method": "GET", "url": "https://example.org"},
                        "response": {"status": 200, "body": {"text": format!("response-{i}")}}
                    }]}]
                });
                tab.results.insert(i, report, w, cx);
            }
            tab.results.duration_ms = 30;
            tab.save_run(dir.path()).unwrap();
            cx.notify();
        });
    })
    .unwrap();
    cx.run_until_parked();
    for file in ["a.hurl", "b.hurl"] {
        fs::remove_file(api.join(file)).unwrap();
    }
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(w.find(("folder-file", 0usize)).selected(), Some(true));
        assert_eq!(w.find("result-banner").label(), Some("Failed"));
        assert!(w.find(("clear-folder-file", 2usize)).visible());
        w.click("filter", cx);
        w.press("secondary-a", cx);
        w.press("backspace", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| w.input("^api$", cx))
        .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        let state = ui.read(cx);
        assert_eq!(state.rows.len(), 5);
        assert!(state.rows[2..4].iter().all(|r| r.missing));
        assert!(!state.file_filter.includes(&root, &state.rows[2].path));
        assert!(state.file_filter.includes(&root, &state.rows[4].path));
        w.click(("folder-method", 3usize), cx);
        w.click(("clear-folder-file", 0usize), cx);
        w.render_frame(cx);
        let results = &ui.read(cx).tabs[0].results;
        assert_eq!((results.passed, results.failed), (2, 0));
        assert_eq!(results.duration_ms, 30);
        assert_eq!(results.folder_rows.len(), 4);
        assert_eq!(w.find(("folder-method", 1usize)).selected(), Some(true));
        assert_eq!(
            w.find(("tab-status", 0usize)).label(),
            Some("2 tests passed")
        );
        assert_eq!(
            results.output.as_ref().unwrap().read(cx).value().as_ref(),
            "response-1"
        );
        w.click(("clear-folder-file", 0usize), cx);
        w.render_frame(cx);
        assert!(w.try_find("result-banner").is_none());
        let results = &ui.read(cx).tabs[0].results;
        assert!(results.output.is_none());
        assert_eq!(results.files.len(), 1);
        assert_eq!(results.reports.len(), 1);
        assert_eq!(ui.read(cx).rows.len(), 5);
    })
    .unwrap();
    cx.run_until_parked();
    fs::remove_file(api.join("c.hurl")).unwrap();
    fs::remove_dir(&api).unwrap();
    fs::remove_dir(&root).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(ui.read(cx).rows.len(), 5);
        assert!(ui.read(cx).rows.iter().all(|row| row.missing));
        assert!(w.try_find("run").is_none());
        assert!(w.try_find("result-banner").is_none());
        w.hover(("file", 4usize), cx);
        w.click(("forget-item", 4usize), cx);
        assert_eq!(ui.read(cx).rows.len(), 4);
    })
    .unwrap();
    cx.run_until_parked();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(ui.read(cx).rows.len(), 4);
        assert_eq!(ui.read(cx).tabs[0].results.files.len(), 1);
        w.click(("folder-file", 0usize), cx);
        let results = &ui.read(cx).tabs[0].results;
        assert_eq!(
            results.output.as_ref().unwrap().read(cx).value().as_ref(),
            "response-2"
        );
        w.click(("clear-folder-file", 0usize), cx);
        assert!(ui.read(cx).tabs[0].results.reports.is_empty());
    })
    .unwrap();
    cx.run_until_parked();
    let (_, restored) = mount(dir.path(), cx);
    cx.read(|cx| {
        let state = restored.read(cx);
        assert!(state.error.is_none(), "{:?}", state.error);
        assert!(state.tabs[0].results.files.is_empty());
        assert!(state.tabs[0].saved_run.is_none());
    });
}

#[gpui_kit::test]
fn restore_filtered_runner_tools_and_independent_tree_selection(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_str().unwrap();
    fs::write(dir.path().join("local.env"), "host=private.example\n").unwrap();
    fs::write(dir.path().join("other.hurl"), "GET https://other.example\n").unwrap();
    for i in 1..=40 {
        fs::write(
            dir.path().join(format!("api-{i:02}.hurl")),
            "GET https://example.org\n",
        )
        .unwrap();
    }
    let mut settings = Settings::default();
    settings.collections.push(root.into());
    settings
        .selected_variables
        .push(dir.path().join("local.env").display().to_string());
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.click("filter", cx);
        w.input(r"^api-\d+\.hurl$", cx);
        w.click("filter-regex", cx);
        w.click(("file", 0usize), cx);
        w.hover(("file", 0usize), cx);
        w.click(("options", 0usize), cx);
        w.click("manage-variables", cx);
        w.hover(("rename-variable", 0usize), cx);
        w.click(("edit-variable", 0usize), cx);
        ui.read(cx)
            .tree_scroll
            .scroll_to_item(40, super::ScrollStrategy::Nearest);
        w.render_frame(cx);
        w.click(("file", 40usize), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.press("secondary-shift-f", cx);
        w.click("preferences", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let saved = fs::read_to_string(dir.path().join("state.json")).unwrap();
    assert!(!saved.contains("private.example"));
    let (next, restored) = mount(dir.path(), cx);
    cx.update_window(next.into(), |_, w, cx| {
        w.render_frame(cx);
        let ui = restored.read(cx);
        assert!(ui.error.is_none(), "{:?}", ui.error);
        assert_eq!(w.find("filter").value(), Some(r"^api-\d+\.hurl$"));
        assert_eq!(w.find("filter-regex").selected(), Some(true));
        assert_eq!(ui.rows.len(), 41);
        let selected = w.find(("file", 40usize));
        assert_eq!(selected.label(), Some("api-40.hurl"));
        assert!(selected.visible());
        assert_eq!(selected.selected(), Some(true));
        assert_eq!(ui.tabs.len(), 6);
        assert_eq!(ui.active, 5);
        assert!(matches!(ui.tabs[0].document, super::Document::Runner));
        assert_eq!(ui.tabs[0].results.files.len(), 40);
        assert!(ui.tabs[0].results.reports.is_empty() && !ui.has_runs());
        assert!(matches!(ui.tabs[1].document, super::Document::Options(_)));
        assert!(matches!(
            &ui.tabs[2].document,
            super::Document::Environment { .. }
        ));
        assert_eq!(ui.tabs[2].title, "Variable files");
        assert!(ui.tabs[2].path.ends_with("local.env"));
        assert!(matches!(ui.tabs[3].document, super::Document::File(_)));
        assert!(matches!(ui.tabs[4].document, super::Document::Search));
        assert!(matches!(
            ui.tabs[5].document,
            super::Document::Preferences { .. }
        ));
    })
    .unwrap();
}

#[gpui_kit::test]
fn roots_have_inset_separators_and_curl_import_is_modal(cx: &mut TestAppContext) {
    use gpui_kit::component::WindowExt;
    let dir = tempfile::tempdir().unwrap();
    let mut settings = Settings {
        show_requests: true,
        ..Settings::default()
    };
    for parent in ["first", "second"] {
        let root = dir.path().join(parent).join("api");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("users.hurl"), "GET https://example.org/list\n").unwrap();
        settings.collections.push(root.to_str().unwrap().into());
    }
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        let root = w.find(("file", 3usize)).bounds();
        let rule = w.find(("root-separator", 3usize)).bounds();
        assert!(rule.left() > root.left() && rule.right() < root.right());
        assert_eq!(rule.size.height, px(1.));
        for i in 0..3usize {
            assert!(w.try_find(("root-separator", i)).is_none());
        }
    })
    .unwrap();
    for i in [2usize, 1] {
        cx.update_window(handle.into(), |_, w, cx| {
            w.hover(("file", i), cx);
            w.click(("Import cURL", i), cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(handle.into(), |_, w, cx| {
            w.render_frame(cx);
            assert!(w.has_active_dialog(cx) && ui.read(cx).prompt.is_none());
            assert!(w.find("curl-command").visible());
            if i == 2 || hurlui_core::runner::locate_hurlfmt("").is_none() {
                w.press("escape", cx);
            } else {
                w.click("ok", cx);
                w.render_frame(cx);
                assert!(w.find("import-error").visible());
                w.click("curl-command", cx);
                w.input(
                    "curl -H 'Accept: application/json' \\\n  https://example.org/imported",
                    cx,
                );
                w.click("ok", cx);
            }
            assert!(!w.has_active_dialog(cx));
        })
        .unwrap();
        advance(cx, 450);
    }
    let file = |parent| fs::read_to_string(dir.path().join(parent).join("api/users.hurl")).unwrap();
    if hurlui_core::runner::locate_hurlfmt("").is_some() {
        assert!(
            file("first").contains("GET https://example.org/imported\nAccept: application/json")
        );
    }
    assert_eq!(file("second"), "GET https://example.org/list\n");
}

#[gpui_kit::test]
fn explorer_toggles_files_and_nested_requests(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("api/users");
    fs::create_dir_all(&folder).unwrap();
    let file = folder.join("list.hurl");
    fs::write(
        &file,
        "GET https://example.org/list\n\nPOST https://example.org/create\n",
    )
    .unwrap();
    let mut settings = Settings::default();
    settings
        .collections
        .push(dir.path().to_str().unwrap().into());
    settings
        .expanded
        .insert(file.to_str().unwrap().into(), true);
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert!(w.try_find("fold-folders").is_none());
        assert!(w.try_find("unfold-folders").is_none());
        w.click(("expand", 1usize), cx);
        w.click(("expand", 2usize), cx);
        w.render_frame(cx);
        assert_eq!(ui.read(cx).rows.len(), 4);
        assert!(w.try_find(("expand", 3usize)).is_none());
        w.click("filter", cx);
        w.input("/create", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(ui.read(cx).rows.len(), 4);
        assert_eq!(w.find(("file", 3usize)).label(), Some("list.hurl"));
        w.press("secondary-a", cx);
        w.press("backspace", cx);
    })
    .unwrap();
    cx.run_until_parked();
    for (item, files, requests, count) in [
        (2, true, true, 6),
        (1, false, true, 3),
        (1, true, true, 6),
        (2, true, false, 4),
    ] {
        cx.update_window(handle.into(), |_, w, cx| {
            w.click("tree-view", cx);
            for _ in 0..item {
                w.press("down", cx);
            }
            w.press("enter", cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(handle.into(), |_, w, cx| {
            w.render_frame(cx);
            assert_eq!(w.try_find(("expand", 3usize)).is_some(), files && requests);
            assert_eq!(ui.read(cx).rows.len(), count);
            assert!(ui.read(cx).tabs.is_empty());
        })
        .unwrap();
        let saved = Settings::load(dir.path()).unwrap();
        assert_eq!(!saved.hide_files, files);
        assert_eq!(saved.show_requests, requests);
    }
}

#[gpui_kit::test]
fn double_click_fits_hidden_viewport_rows_and_shrinks_after_collapse(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("api");
    fs::create_dir(&folder).unwrap();
    for i in 0..30 {
        fs::write(folder.join(format!("{i:02}.hurl")), "").unwrap();
    }
    let name = format!("z-{}.hurl", "W".repeat(32));
    fs::write(folder.join(&name), "GET https://example.org\n").unwrap();
    let mut settings = Settings::default();
    settings
        .collections
        .push(dir.path().to_str().unwrap().into());
    settings
        .expanded
        .insert(folder.to_str().unwrap().into(), true);
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert!(w.try_find(("file", 32usize)).is_none());
        let before = w.find("fit-workspace").bounds().center().x;
        w.double_click("fit-workspace", cx);
        w.render_frame(cx);
        let wide = w.find("fit-workspace").bounds().center().x;
        assert!(wide > before, "{before:?} -> {wide:?}");
        assert_eq!(ui.read(cx).rows.last().unwrap().text, name);
        w.click(("expand", 1usize), cx);
        w.render_frame(cx);
        w.double_click("fit-workspace", cx);
        w.render_frame(cx);
        assert!(w.find("fit-workspace").bounds().center().x < before);
        assert_eq!(
            Settings::load(dir.path()).unwrap().sidebar_width,
            ui.read(cx).settings.sidebar_width
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn explorer_scrollbar_drags_to_the_last_folder(cx: &mut TestAppContext) {
    use gpui_kit::{component::scroll::ScrollbarHandle, point};
    let dir = tempfile::tempdir().unwrap();
    for i in 0..100 {
        let sub = dir.path().join(format!("api-{i:02}"));
        fs::create_dir(&sub).unwrap();
        fs::write(sub.join("list.hurl"), "").unwrap();
    }
    let mut settings = Settings::default();
    settings
        .collections
        .push(dir.path().to_str().unwrap().into());
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        let bounds = ui.read(cx).tree_scroll.viewport_bounds();
        assert_eq!(ui.read(cx).rows.len(), 101);
        let thumb = point(bounds.right() - px(10.), bounds.top() + px(15.));
        let bottom = point(thumb.x, bounds.bottom() - px(2.));
        assert!(w.try_find(("file", 100usize)).is_none());
        w.pointer_move(thumb, None, cx);
        w.pointer_down(thumb, MouseButton::Left, cx);
        w.pointer_move(bottom, Some(MouseButton::Left), cx);
        w.pointer_up(bottom, MouseButton::Left, cx);
        w.render_frame(cx);
        let scroll = &ui.read(cx).tree_scroll;
        assert!(
            w.try_find(("file", 100usize)).is_some_and(|r| r.visible()),
            "viewport: {bounds:?}, thumb: {thumb:?}, content: {:?}, offset: {:?}",
            scroll.content_size(),
            scroll.offset()
        );
        assert!(ui.read(cx).tabs.is_empty());
    })
    .unwrap();
}

#[gpui_kit::test]
fn files_without_requests_have_a_dash_until_the_first_request(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("draft.hurl");
    fs::write(&path, "# only a comment\n").unwrap();
    let mut settings = Settings::default();
    settings.collections.push(dir.path().display().to_string());
    settings.show_requests = true;
    settings.save(dir.path()).unwrap();
    let (handle, _) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert!(w.try_find(("expand", 1usize)).is_none());
        assert!(w.find(("no-requests", 1usize)).visible());
        fs::write(&path, "GET https://example.org\n").unwrap();
        w.click("refresh", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert!(w.try_find(("no-requests", 1usize)).is_none());
        w.click(("expand", 1usize), cx);
        w.render_frame(cx);
        assert!(w.try_find(("file", 2usize)).is_none());
        assert!(w.find(("expand", 1usize)).visible());
    })
    .unwrap();
}

#[gpui_kit::test]
fn only_chevrons_toggle_folders_and_files(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("api");
    fs::create_dir(&folder).unwrap();
    let path = folder.join("list.hurl");
    fs::write(&path, "GET https://example.org\n").unwrap();
    let mut settings = Settings::default();
    settings
        .collections
        .push(dir.path().to_str().unwrap().into());
    settings.show_requests = true;
    settings
        .expanded
        .insert(path.to_str().unwrap().into(), false);
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    for i in [1usize, 2] {
        cx.update_window(handle.into(), |_, w, cx| {
            w.render_frame(cx);
            for expanded in [false, true] {
                w.hover(("file", i), cx);
                w.click(("hover-name", i), cx);
                assert_eq!(w.find(("file", i)).selected(), Some(true));
                assert_eq!(ui.read(cx).rows.len(), i + 1 + usize::from(expanded));
                if !expanded {
                    w.click(("expand", i), cx);
                }
            }
        })
        .unwrap();
        cx.run_until_parked();
    }
    cx.update_window(handle.into(), |_, w, cx| {
        assert_eq!(ui.read(cx).tabs.len(), 2);
        assert_eq!(ui.read(cx).tabs[1].path, path.to_str().unwrap());
        w.click(("file", 1usize), cx);
        w.render_frame(cx);
        assert_eq!(ui.read(cx).active, 0);
        assert!(matches!(
            ui.read(cx).tabs[0].document,
            super::Document::Runner
        ));
        assert_eq!(
            w.find(("folder-file", 0usize)).label(),
            Some("list.hurl: Ready")
        );
        assert!(!ui.read(cx).has_runs());
        w.click(("file", 3usize), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        for (i, symbol) in ["tree-icon", "tree-icon", "method-badge"]
            .into_iter()
            .enumerate()
        {
            let icon = w.find(("tab-icon", i));
            assert!(icon.visible());
            assert_eq!(icon.bounds().size, w.find((symbol, i + 1)).bounds().size);
            assert!(
                w.find(("tab", i))
                    .bounds()
                    .contains(&icon.bounds().center())
            );
        }
        w.click(("expand", 2usize), cx);
        assert_eq!(ui.read(cx).rows.len(), 3);
        w.click(("expand", 1usize), cx);
        assert_eq!(ui.read(cx).rows.len(), 2);
    })
    .unwrap();
}

#[gpui_kit::test]
fn new_tabs_open_on_the_left_and_arrows_reveal_each_neighbour(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    for i in 1..=8 {
        fs::write(
            dir.path().join(format!("collection-request-{i}.hurl")),
            "GET https://example.org\n",
        )
        .unwrap();
    }
    let mut settings = Settings::default();
    settings.collections.push(dir.path().display().to_string());
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    for i in 1..=8usize {
        cx.update_window(handle.into(), |_, w, cx| w.click(("file", i), cx))
            .unwrap();
        cx.run_until_parked();
    }
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        let left = w.find("tab-left").bounds();
        assert_eq!(w.find("tab-left").disabled(), Some(true));
        for i in (0..8usize).rev() {
            if i < 7 {
                w.click("tab-right", cx);
                w.render_frame(cx);
            }
            assert_eq!(w.find("tab-left").bounds(), left);
            assert_eq!(w.find(("tab", i)).selected(), Some(true));
            assert_eq!(w.find(("file", i + 1)).selected(), Some(true));
            let tab = w.find(("tab-strip", i)).bounds();
            assert!(tab.left() >= ui.read(cx).tab_scroll.bounds().left());
            assert!(tab.right() <= left.left());
        }
        assert_eq!(w.find("tab-right").disabled(), Some(true));
        w.click("tab-left", cx);
        assert_eq!(w.find(("tab", 1usize)).selected(), Some(true));
        w.click("preferences", cx);
        w.render_frame(cx);
        let new = w.find(("tab-strip", 8usize)).bounds();
        assert!(new.left() >= ui.read(cx).tab_scroll.bounds().left());
        assert!(new.right() < w.find(("tab-strip", 7usize)).bounds().left());
        assert_eq!(w.find("tab-left").disabled(), Some(true));
        for _ in 0..7 {
            w.click("close-tab", cx);
        }
        w.render_frame(cx);
        assert!(w.try_find("tab-left").is_none() && w.try_find("tab-right").is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn drag_tabs_before_and_after_without_switching_documents(cx: &mut TestAppContext) {
    use gpui_kit::point;
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("list.hurl"), "DELETE https://example.org\n").unwrap();
    let mut settings = Settings::default();
    settings
        .collections
        .push(dir.path().to_str().unwrap().into());
    settings.show_requests = true;
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    for i in 0..3usize {
        cx.update_window(handle.into(), |_, w, cx| w.click(("file", i), cx))
            .unwrap();
        cx.run_until_parked();
    }
    cx.update_window(handle.into(), |_, w, cx| {
        w.click(("tab", 1usize), cx);
        let source = w.find(("tab", 0usize)).bounds();
        let target = w.find(("tab", 2usize)).bounds();
        w.drag(
            source.center(),
            point(target.left() + px(4.), target.center().y),
            cx,
        );
        w.render_frame(cx);
        assert!(matches!(
            ui.read(cx).tabs[2].document,
            super::Document::Runner
        ));
        assert_eq!(ui.read(cx).active, 0);
        assert!(w.find("raw-editor").visible());
        let source = w.find(("tab", 0usize)).bounds();
        let target = w.find(("tab", 2usize)).bounds();
        w.drag(
            source.center(),
            point(target.right() - px(4.), target.center().y),
            cx,
        );
        w.render_frame(cx);
        assert!(matches!(
            ui.read(cx).tabs[0].document,
            super::Document::Entry(_)
        ));
        assert_eq!(ui.read(cx).active, 1);
        let source = w.find(("tab", 2usize)).bounds();
        let target = w.find(("tab", 0usize)).bounds();
        w.drag(
            source.center(),
            point(target.right() - px(4.), target.center().y),
            cx,
        );
        w.render_frame(cx);
        assert_eq!(ui.read(cx).active, 2);
        assert_eq!(w.find(("file", 1usize)).selected(), Some(true));
        for (from, to) in [(0usize, 1usize), (1, 0)] {
            let source = w.find(("tab", from)).bounds();
            let target = w.find(("tab", to)).bounds();
            let near_edge = if from > to {
                target.left() + px(2.)
            } else {
                target.right() - px(2.)
            };
            w.drag(source.center(), point(near_edge, target.center().y), cx);
            w.render_frame(cx);
            assert!(matches!(
                ui.read(cx).tabs[to].document,
                super::Document::Runner
            ));
            assert_eq!(ui.read(cx).active, 2);
        }
    })
    .unwrap();
    cx.run_until_parked();
    let (_, restored) = mount(dir.path(), cx);
    cx.read(|cx| {
        let ui = restored.read(cx);
        assert_eq!(ui.active, 2);
        assert!(matches!(ui.tabs[0].document, super::Document::Runner));
        assert!(matches!(ui.tabs[1].document, super::Document::Entry(_)));
        assert!(matches!(ui.tabs[2].document, super::Document::File(_)));
    });
}

#[gpui_kit::test]
fn middle_click_closes_the_target_tab_and_protects_invalid_edits(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    let middle = ClickOptions::new().with_button(MouseButton::Middle);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        w.click("preferences", cx);
        w.press("secondary-shift-f", cx);
        w.right_click(("tab", 0usize), cx);
        assert_eq!(ui.read(cx).tabs.len(), 2);
        let super::Document::Preferences { options, .. } = &ui.read(cx).tabs[0].document else {
            panic!()
        };
        options
            .clone()
            .update(cx, |s, cx| s.replace_all("--not-an-option", w, cx));
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.click_with_options(("tab", 0usize), middle, cx);
    })
    .unwrap();
    cx.update_window(handle.into(), |_, w, cx| w.click("cancel", cx))
        .unwrap();
    advance(cx, 350);
    cx.update_window(handle.into(), |_, w, cx| {
        assert_eq!(ui.read(cx).tabs.len(), 2);
        assert_eq!(ui.read(cx).active, 1);
        w.click_with_options(("tab", 0usize), middle, cx);
    })
    .unwrap();
    cx.update_window(handle.into(), |_, w, cx| w.click("ok", cx))
        .unwrap();
    advance(cx, 350);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(ui.read(cx).tabs.len(), 1);
        assert_eq!(ui.read(cx).active, 0);
        assert_eq!(ui.read(cx).tabs[0].title, "Search");
        w.click_with_options(("tab", 0usize), middle, cx);
        assert!(ui.read(cx).tabs.is_empty());
    })
    .unwrap();
}

#[gpui_kit::test]
fn tree_swaps_icons_for_run_and_shows_other_actions_on_hover(cx: &mut TestAppContext) {
    use gpui_kit::component::WindowExt;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_str().unwrap();
    let folder = dir.path().join("users");
    let file = folder.join("list.hurl");
    fs::create_dir(&folder).unwrap();
    fs::write(
        &file,
        "GET https://example.org\n\nPOST https://example.org\n",
    )
    .unwrap();
    let mut settings = Settings {
        sidebar_width: Some(260.),
        show_requests: true,
        ..Settings::default()
    };
    settings.collections.push(root.into());
    for path in [&folder, &file] {
        settings
            .expanded
            .insert(path.to_str().unwrap().into(), true);
    }
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        for i in 0usize..=4 {
            w.hover("filter", cx);
            w.render_frame(cx);
            let icon_id = if i > 2 { "method-badge" } else { "tree-icon" };
            let icon = w.find((icon_id, i)).bounds();
            let name = w.find(("tree-name", i)).bounds();
            if i <= 2 {
                assert_eq!(w.find(("expand", i)).bounds().right(), icon.left());
                assert_eq!(icon.right() + px(4.), name.left());
            }
            let first: &[&str] = match i {
                0 | 1 => &["new-file", "new-folder", "Rename"],
                2 => &["new-entry", "Import cURL", "Duplicate", "Rename"],
                _ => &["Import cURL", "clone-entry"],
            };
            let last = if i == 0 { "close-folder" } else { "Delete" };
            let actions = first
                .iter()
                .copied()
                .chain((i < 2).then_some("options"))
                .chain(["reveal", last]);
            for id in actions.clone().chain(["runner"]) {
                assert!(!w.try_find((id, i)).is_some_and(|b| b.visible()));
            }
            w.hover(("file", i), cx);
            w.render_frame(cx);
            let run = w.find(("runner", i));
            if i >= 2 {
                assert!(w.try_find(("options", i)).is_none());
            }
            assert!(run.visible());
            assert_eq!(run.bounds().center(), icon.center());
            assert_eq!(run.bounds().size, gpui_kit::size(px(16.), px(16.)));
            assert!(!w.try_find((icon_id, i)).is_some_and(|b| b.visible()));
            let hovered = w.find(("hover-name", i)).bounds();
            assert_eq!(hovered.origin, name.origin);
            assert!(hovered.size.width > px(32.));
            let mut right = hovered.right();
            for id in actions {
                let action = w.find((id, i));
                assert!(action.visible());
                assert!(action.bounds().left() >= right);
                right = action.bounds().right();
            }
            assert!(right <= w.find(("file", i)).bounds().right());
        }
        w.hover("filter", cx);
        w.render_frame(cx);
        let file_icon = w.find(("tree-icon", 2usize)).bounds();
        assert!(file_icon.left() > w.find(("tree-icon", 1usize)).bounds().left());
        for i in [3usize, 4] {
            assert_eq!(
                w.find(("method-badge", i)).bounds().left(),
                file_icon.left()
            );
        }
        w.hover(("file", 1usize), cx);
        assert!(w.try_find(("close-folder", 1usize)).is_none());
        w.click(("options", 1usize), cx);
        assert_eq!(ui.read(cx).tabs[0].path, folder.to_str().unwrap());
        assert!(w.find(("file", 4usize)).visible());
        w.hover(("file", 0usize), cx);
        w.click(("close-folder", 0usize), cx);
        assert!(w.has_active_dialog(cx));
        w.click("cancel", cx);
    })
    .unwrap();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(450));
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        assert_eq!(ui.read(cx).rows.len(), 5);
        w.hover(("file", 0usize), cx);
        w.click(("close-folder", 0usize), cx);
        assert_eq!(w.find("ok").label(), Some("Close folder"));
        w.click("ok", cx);
        assert!(ui.read(cx).settings.collections.is_empty());
        assert!(file.is_file());
    })
    .unwrap();
}

#[gpui_kit::test]
fn rename_file_folder_and_root_keeps_tabs_and_environment(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("api");
    let folder = root.join("users");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("list.hurl"), "GET https://example.org\n").unwrap();
    fs::write(root.join("local.env"), "").unwrap();
    fs::write(root.join("api.options"), "--location\n").unwrap();
    let root = root.to_str().unwrap();
    let mut settings = Settings::default();
    settings.collections.push(root.into());
    settings
        .selected_variables
        .push(Path::new(root).join("local.env").display().to_string());
    settings
        .expanded
        .insert(folder.to_str().unwrap().into(), true);
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.hover(("file", 2usize), cx);
        w.click(("hover-name", 2usize), cx);
    })
    .unwrap();
    cx.run_until_parked();
    for (i, old, new) in [
        (2usize, "list.hurl", "all"),
        (1, "users", "people"),
        (0, "api", "service"),
    ] {
        cx.update_window(handle.into(), |_, w, cx| {
            w.render_frame(cx);
            w.hover(("file", i), cx);
            w.click(("Rename", i), cx);
        })
        .unwrap();
        advance(cx, 300);
        cx.update_window(handle.into(), |_, w, cx| {
            w.render_frame(cx);
            assert!(w.try_find("prompt").is_none());
            assert_eq!(w.find("item-name").value(), Some(old));
            w.input(new, cx);
            assert_eq!(w.find("item-name").value(), Some(new));
            if i == 0 {
                ui.read(cx).tabs[0].dirty.set(true);
                w.click("ok", cx);
                w.render_frame(cx);
                assert!(
                    w.find("name-error")
                        .label()
                        .unwrap()
                        .contains("pending edits")
                );
                assert!(Path::new(root).is_dir());
                ui.read(cx).tabs[0].dirty.set(false);
            }
            w.click("ok", cx);
            assert_eq!(ui.read(cx).error, None);
        })
        .unwrap();
        advance(cx, 350);
        cx.read(|cx| {
            let ui = ui.read(cx);
            assert!(ui.settings.missing_items.is_empty());
            assert_eq!(ui.rows.len(), 3);
            assert_eq!(ui.tabs[0].path, ui.rows[2].path);
            assert_eq!(ui.selected.as_ref().unwrap().path, ui.tabs[0].path);
        });
    }
    let renamed = dir.path().join("service");
    let file = renamed.join("people/all.hurl");
    assert!(file.is_file() && !Path::new(root).exists());
    assert!(renamed.join("service.options").is_file());
    let saved = Settings::load(dir.path()).unwrap();
    let renamed = renamed.to_str().unwrap();
    assert_eq!(saved.collections, [renamed]);
    assert_eq!(
        saved.selected_variables,
        [Path::new(renamed).join("local.env").display().to_string()]
    );
    assert_eq!(saved.open_tabs[0].root, renamed);
    assert_eq!(saved.open_tabs[0].path, file.to_str().unwrap());
}

#[gpui_kit::test]
fn saved_run_follows_rename_but_not_a_duplicate(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let source = "GET https://example.org/orders\nHTTP 200\n";
    fs::write(dir.path().join("list.hurl"), source).unwrap();
    let mut settings = Settings::default();
    settings.collections.push(dir.path().display().to_string());
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| w.click(("file", 1usize), cx))
        .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        ui.update(cx, |ui, cx| {
            let tab = &mut ui.tabs[0];
            tab.results.insert(
                0,
                serde_json::json!({
                    "file": tab.path, "success": false, "cancelled": false, "durationMs": 10,
                    "entries": [{"failed":true}, {"failed":false}, {"failed":true}]
                }),
                w,
                cx,
            );
            tab.save_run(dir.path()).unwrap();
            cx.notify();
        });
    })
    .unwrap();
    cx.run_until_parked();
    for (action, name) in [("Rename", "orders"), ("Duplicate", "copy")] {
        cx.update_window(handle.into(), |_, w, cx| {
            w.hover(("file", 1usize), cx);
            w.click((action, 1usize), cx);
        })
        .unwrap();
        advance(cx, 300);
        cx.update_window(handle.into(), |_, w, cx| {
            w.render_frame(cx);
            assert_eq!(w.find("ok").label(), Some(action));
            w.input(name, cx);
            assert_eq!(w.find("item-name").value(), Some(name));
            w.click("ok", cx);
        })
        .unwrap();
        advance(cx, 350);
        assert_eq!(
            fs::read_to_string(dir.path().join(format!("{name}.hurl"))).unwrap(),
            source
        );
    }
    let (handle, restored) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        let ui = restored.read(cx);
        assert_eq!(ui.tabs.len(), 2);
        assert_eq!(
            w.find(("tab-status", 0usize)).label(),
            Some("2 tests failed")
        );
        assert_eq!(
            ui.tabs[0].results.reports[&0]["file"],
            dir.path().join("orders.hurl").to_str().unwrap()
        );
        assert_eq!(Path::new(&ui.tabs[1].path), dir.path().join("copy.hurl"));
        assert!(ui.tabs[1].results.reports.is_empty());
        assert!(w.try_find(("tab-status", 1usize)).is_none());
    })
    .unwrap();
    let path = dir.path().join("orders.hurl");
    fs::remove_file(&path).unwrap();
    let (_, missing) = mount(dir.path(), cx);
    cx.read(|cx| {
        let tab = &missing.read(cx).tabs[0];
        assert!(matches!(tab.document, super::Document::Missing(..)));
        assert!(tab.results.reports.is_empty());
        assert!(tab.saved_run.is_some());
    });
    fs::write(&path, source).unwrap();
    let (_, recovered) = mount(dir.path(), cx);
    cx.read(|cx| {
        let tab = &recovered.read(cx).tabs[0];
        assert!(matches!(tab.document, super::Document::File(_)));
        assert_eq!(
            tab.results.test_status(),
            Some((false, "2 tests failed".into()))
        );
    });
}

#[gpui_kit::test]
fn drag_file_cancel_then_confirm(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("list.hurl");
    let moved = dir.path().join("users/list.hurl");
    fs::create_dir(dir.path().join("users")).unwrap();
    fs::write(&path, "GET https://example.org\n").unwrap();
    let mut settings = Settings::default();
    settings
        .added_folders
        .insert(dir.path().join("users").display().to_string());
    let root = dir.path().to_str().unwrap();
    settings.collections.push(root.into());
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| w.click(("file", 1usize), cx))
        .unwrap();
    cx.run_until_parked();
    for button in ["dismiss", "confirm"] {
        cx.update_window(handle.into(), |_, w, cx| {
            w.drag_to(("file", 1usize), ("file", 2usize), cx);
            assert!(path.is_file() && !moved.exists());
            w.click(button, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }
    cx.read(|cx| {
        let ui = ui.read(cx);
        assert!(ui.settings.missing_items.is_empty());
        assert_eq!(ui.tabs[0].title, moved.to_str().unwrap());
    });
    assert!(moved.is_file() && !path.exists());
    assert_eq!(
        Settings::load(dir.path()).unwrap().open_tabs[0].path,
        moved.to_str().unwrap()
    );
}

#[gpui_kit::test]
fn drag_folder_requires_saved_descendants(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_str().unwrap();
    let folder = dir.path().join("users");
    let target = dir.path().join("archive");
    fs::create_dir(&folder).unwrap();
    fs::create_dir(&target).unwrap();
    let file = folder.join("list.hurl");
    fs::write(&file, "GET https://example.org\n").unwrap();
    let mut settings = Settings::default();
    settings.added_folders.insert(target.display().to_string());
    settings.collections.push(root.into());
    settings.show_requests = true;
    settings
        .expanded
        .insert(file.to_str().unwrap().into(), false);
    settings
        .expanded
        .insert(folder.to_str().unwrap().into(), true);
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.click(("expand", 3usize), cx);
        w.click(("file", 3usize), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        ui.read(cx).tabs[0].dirty.set(true);
        w.drag_to(("file", 2usize), ("file", 1usize), cx);
        w.click("confirm", cx);
        assert!(file.exists());
        assert!(
            ui.read(cx)
                .error
                .as_deref()
                .unwrap()
                .contains("pending edits")
        );
        ui.read(cx).tabs[0].dirty.set(false);
        w.click("confirm", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.read(|cx| {
        let ui = ui.read(cx);
        assert!(ui.settings.missing_items.is_empty());
        let moved = target.join("users/list.hurl");
        assert!(moved.is_file());
        assert_eq!(ui.tabs[0].path, moved.to_str().unwrap());
        assert_eq!(ui.selected.as_ref().unwrap().path, ui.tabs[0].path);
        assert!(ui.settings.expanded[moved.to_str().unwrap()]);
    });
}

#[cfg(target_os = "linux")]
#[gpui_kit::test]
fn integrated_window_controls_protect_unsaved_edits(cx: &mut TestAppContext) {
    use gpui_kit::component::WindowExt;
    use gpui_kit::{Decorations, Tiling};

    let dir = tempfile::tempdir().unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert!(w.try_find("close").is_none());
    })
    .unwrap();
    cx.simulate_window_resize(handle.into(), size(px(800.), px(480.)));
    cx.simulate_window_decorations_change(
        handle.into(),
        Decorations::Client {
            tiling: Tiling::tiled(),
        },
    );
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        let logo = w.find("about").bounds();
        let controls = ["minimize", "maximize", "close"].map(|id| w.find(id).bounds());
        assert!(
            controls
                .iter()
                .all(|b| b.top() <= logo.top() && b.bottom() >= logo.bottom())
        );
        assert!(w.find("preferences").bounds().right() <= controls[0].left());
        w.click("preferences", cx);
        let super::Document::Preferences { options, .. } = &ui.read(cx).tabs[0].document else {
            panic!()
        };
        options
            .clone()
            .update(cx, |s, cx| s.replace_all("--not-an-option", w, cx));
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.click("close", cx);
        assert!(w.has_active_dialog(cx));
        w.click("cancel", cx);
    })
    .unwrap();
    advance(cx, 350);
    cx.update_window(handle.into(), |_, w, cx| {
        assert!(!w.has_active_dialog(cx));
        assert!(ui.read(cx).tabs[0].dirty.get());
    })
    .unwrap();
}

#[gpui_kit::test]
fn logo_shows_complete_versions_and_reports_a_missing_binary(cx: &mut TestAppContext) {
    use gpui_kit::component::WindowExt;
    use hurlui_core::runner;
    let dir = tempfile::tempdir().unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    let missing = dir
        .path()
        .join("missing-hurl")
        .to_string_lossy()
        .into_owned();
    for path in [String::new(), missing] {
        cx.update_window(handle.into(), |_, w, cx| {
            ui.update(cx, |ui, _| ui.settings.prefs.hurl_path = path.clone());
            w.click("about", cx);
        })
        .unwrap();
        advance(cx, 350);
        cx.update_window(handle.into(), |_, w, cx| {
            w.render_frame(cx);
            assert!(w.has_active_dialog(cx));
            for (i, program) in [runner::locate("hurl", &path), runner::locate_hurlfmt(&path)]
                .into_iter()
                .enumerate()
            {
                let output = w.find(("version-output", i));
                let text = output.label().unwrap();
                if let Some(program) = program {
                    let expected = std::process::Command::new(program)
                        .arg("--version")
                        .output()
                        .unwrap();
                    assert_eq!(text, String::from_utf8_lossy(&expected.stdout).trim_end());
                } else {
                    assert!(text.contains("binary not found"));
                }
            }
            w.press("escape", cx);
        })
        .unwrap();
        advance(cx, 350);
    }
}

#[gpui_kit::test]
fn command_palette_filters_dispatches_and_cancels(cx: &mut TestAppContext) {
    use gpui_kit::component::WindowExt;
    let dir = tempfile::tempdir().unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    for key in ["escape", "enter"] {
        cx.update_window(handle.into(), |_, w, cx| {
            w.render_frame(cx);
            w.press("secondary-shift-p", cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(handle.into(), |_, w, cx| {
            w.render_frame(cx);
            assert!(w.has_active_dialog(cx));
            if key == "enter" {
                w.input("preferences", cx);
            }
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(handle.into(), |_, w, cx| w.press(key, cx))
            .unwrap();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(450));
        cx.run_until_parked();
        cx.update_window(handle.into(), |_, w, cx| {
            w.render_frame(cx);
            assert!(!w.has_active_dialog(cx));
            assert_eq!(ui.read(cx).tabs.is_empty(), key == "escape");
            assert_eq!(w.try_find("args").is_some(), key == "enter");
        })
        .unwrap();
    }
}

#[gpui_kit::test]
fn preferences_survive_restart(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        w.press("secondary-,", cx);
    })
    .unwrap();
    cx.update_window(handle.into(), |_, w, cx| {
        if let Some(path) = hurlui_core::runner::locate("hurl", "") {
            let binary = w.find("binary");
            assert_eq!(binary.value(), Some(""));
            assert!(
                binary
                    .placeholder()
                    .unwrap()
                    .contains(path.to_str().unwrap())
            );
        }
        w.click("args", cx);
        w.input("--verbose", cx);
        assert_eq!(w.find("args").value(), Some("--verbose"));
    })
    .unwrap();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        w.click("close-tab", cx);
        assert!(w.find("welcome-open").visible());
    })
    .unwrap();
    assert_eq!(
        Settings::load(dir.path()).unwrap().prefs.extra_args,
        "--verbose"
    );
    assert!(
        Settings::load(dir.path())
            .unwrap()
            .prefs
            .hurl_path
            .is_empty()
    );
}

#[gpui_kit::test]
fn find_request_in_collapsed_file_and_edit_headers(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("users.hurl");
    fs::write(
        &path,
        "GET http://localhost/list\n\nPOST http://localhost/create\n",
    )
    .unwrap();
    let mut settings = Settings::default();
    settings
        .collections
        .push(dir.path().to_str().unwrap().into());
    settings.show_requests = true;
    settings
        .expanded
        .insert(path.to_str().unwrap().into(), false);
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        w.click(("expand", 1usize), cx);
        assert!(ui.read(cx).tabs.is_empty());
        assert!(w.find(("file", 3usize)).visible());
        w.click(("expand", 1usize), cx);
        w.click("sidebar", cx);
        w.press("secondary-p", cx);
        w.input("post", cx);
    })
    .unwrap();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(w.find("filter").value(), Some("post"));
        assert_eq!(ui.read(cx).rows.len(), 3);
        w.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(w.find("url").value(), Some("http://localhost/create"));
        w.click("choose-method", cx);
        w.press("down", cx);
        w.press("enter", cx);
    })
    .unwrap();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(w.find("method").value(), Some("GET"));
        assert_ne!(w.find("undo").disabled(), Some(true));
        w.click("layout", cx);
        w.click(("section", 1usize), cx);
        assert!(w.try_find(("section-count", 1usize)).is_none());
        w.click(("value", 0usize), cx);
        w.input("application/json", cx);
        w.render_frame(cx);
        let count = w.find(("section-count", 1usize));
        assert_eq!(count.label(), Some("1"));
        assert_eq!(count.bounds().size.width, count.bounds().size.height);
        assert_eq!(w.find(("name", 1usize)).value(), Some(""));
        w.click(("name", 0usize), cx);
        w.input("Accept", cx);
        w.render_frame(cx);
        assert!(w.try_find(("name", 2usize)).is_none());
    })
    .unwrap();
    advance(cx, 300);
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .contains("GET http://localhost/create\nAccept: application/json")
    );
    let saved = Settings::load(dir.path()).unwrap();
    assert_eq!(saved.prefs.layout, "vertical");
    assert_eq!(saved.expanded.get(path.to_str().unwrap()), Some(&false));
}

#[gpui_kit::test]
fn guided_request_rows_save_as_hurl(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("guided.hurl");
    let root = dir.path().to_str().unwrap().to_string();
    let first = "GET https://example.org/first\n[Query]\ncursor: 1\nHTTP 200\n[Captures]\nnext: jsonpath \"$.next\"\n\n";
    fs::write(&path, format!("{first}GET https://example.org/list\n[Options]\nlocation: false\ntls-min: 1.2\nHTTP 200\n[Asserts]\nbody not contains \"error\"\n")).unwrap();
    let mut settings = Settings::default();
    settings.collections.push(root);
    settings.show_requests = true;
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.click(("file", 3usize), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert!(w.try_find("add-row").is_none());
        for id in ["choose-param", "choose-variable"] {
            w.click((id, 0usize), cx);
            w.press("down", cx);
            w.press("enter", cx);
        }
        assert_eq!(w.find(("name", 1usize)).value(), Some(""));
        w.click(("section", 7usize), cx);
        w.click(("name", 0usize), cx);
        w.input("code", cx);
        w.click(("choose-capture", 0usize), cx);
        w.press("down", cx);
        w.press("enter", cx);
        w.click(("section", 10usize), cx);
    })
    .unwrap();
    for (i, expected) in [(0usize, "true"), (1, "1.0")] {
        cx.update_window(handle.into(), |_, w, cx| {
            w.click(("choose-option-value", i), cx);
            w.press("down", cx);
            w.press("enter", cx);
            assert_eq!(w.find(("value", i)).value(), Some(expected));
        })
        .unwrap();
        cx.run_until_parked();
    }
    cx.update_window(handle.into(), |_, w, cx| {
        w.click(("section", 8usize), cx);
        assert_eq!(
            w.find(("assert-predicate", 0usize)).value(),
            Some("not contains")
        );
        assert!(w.try_find("add-assert").is_none());
        for id in ["choose-query", "choose-predicate"] {
            w.click((id, 1usize), cx);
            w.press("down", cx);
            w.press("enter", cx);
        }
        w.click(("assert-value", 1usize), cx);
        w.input("200", cx);
        w.render_frame(cx);
        assert_eq!(w.find(("assert-query", 2usize)).value(), Some(""));
        w.click(("remove-assert", 0usize), cx);
        w.click(("assert-query", 1usize), cx);
        w.input("body", cx);
    })
    .unwrap();
    advance(cx, 300);
    cx.update_window(handle.into(), |_, w, cx| {
        assert_eq!(
            ui.read(cx).tabs[0].save_error.as_deref(),
            Some("Asserts, row 2: missing operator")
        );
        w.click(("assert-predicate", 1usize), cx);
        w.input("not isEmpty", cx);
        w.click(("assert-value", 1usize), cx);
        w.input("123", cx);
    })
    .unwrap();
    advance(cx, 300);
    cx.update_window(handle.into(), |_, w, cx| {
        assert_eq!(
            ui.read(cx).tabs[0].save_error.as_deref(),
            Some("Asserts, row 2: not isEmpty takes no value")
        );
        w.click(("assert-value", 1usize), cx);
        w.press("secondary-a", cx);
        w.press("backspace", cx);
    })
    .unwrap();
    advance(cx, 300);
    cx.read(|cx| assert_eq!(ui.read(cx).tabs[0].save_error, None));
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        format!(
            "{first}GET https://example.org/list\n[Query]\ncursor: {{{{next}}}}\n[Options]\nlocation: true\ntls-min: 1.0\nHTTP 200\n[Captures]\ncode: status\n[Asserts]\nstatus == 200\nbody not isEmpty\n"
        )
    );
}

#[gpui_kit::test]
fn choose_request_option(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("options.hurl");
    fs::write(&path, "GET https://example.org\n").unwrap();
    let mut settings = Settings::default();
    settings
        .collections
        .push(dir.path().to_str().unwrap().into());
    settings.show_requests = true;
    settings.save(dir.path()).unwrap();
    let (handle, _) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.click(("file", 2usize), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.click(("section", 10usize), cx);
        w.click(("choose-option", 0usize), cx);
        w.press("up", cx);
        w.press("enter", cx);
        assert_eq!(w.find(("name", 0usize)).value(), Some("skip"));
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(
            w.find(("value", 0usize)).placeholder(),
            Some("true / false")
        );
        w.click(("choose-option-value", 0usize), cx);
        w.press("down", cx);
        w.press("enter", cx);
    })
    .unwrap();
    advance(cx, 300);
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "GET https://example.org\n[Options]\nskip: true\n"
    );
}

#[gpui_kit::test]
fn create_root_folder_from_toolbar(cx: &mut TestAppContext) {
    use gpui_kit::component::WindowExt;
    let dir = tempfile::tempdir().unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| w.click("new-root", cx))
        .unwrap();
    cx.simulate_path_prompt_response(|options| {
        assert!(options.directories && !options.files && !options.multiple);
        Some(vec![dir.path().to_owned()])
    });
    advance(cx, 300);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert!(w.has_active_dialog(cx));
        assert_eq!(w.find("item-name").value(), Some(""));
        w.input("new-api", cx);
        w.click("ok", cx);
    })
    .unwrap();
    advance(cx, 350);
    assert!(dir.path().join("new-api").is_dir());
    cx.read(|cx| assert_eq!(ui.read(cx).rows[0].text, "new-api"));
    let root = dir.path().join("new-api");
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(w.find(("file", 0usize)).selected(), Some(true));
        assert!(ui.read(cx).tree_focus.is_focused(w));
        w.click(("expand", 0usize), cx);
        w.click("new-root", cx);
    })
    .unwrap();
    cx.simulate_path_prompt_response(|_| Some(vec![root.clone()]));
    advance(cx, 300);
    cx.update_window(handle.into(), |_, w, cx| {
        w.input("test", cx);
        w.click("ok", cx);
    })
    .unwrap();
    advance(cx, 350);
    let check = |ui: &super::Workspace| {
        assert_eq!(ui.settings.collections, [root.display().to_string()]);
        assert_eq!(ui.rows.len(), 2);
        assert_eq!(ui.rows[1].text, "test");
        assert_eq!(ui.rows[1].depth, 1);
        assert_eq!(ui.rows[1].root, ui.rows[0].path);
        assert_eq!(ui.selected.as_ref().unwrap().path, ui.rows[1].path);
        assert!(ui.tabs.is_empty());
    };
    cx.read(|cx| check(ui.read(cx)));
    let (_, restored) = mount(dir.path(), cx);
    cx.read(|cx| check(restored.read(cx)));
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert!(ui.read(cx).tree_focus.is_focused(w));
        for i in 0..=1usize {
            w.hover(("tree-icon", i), cx);
            w.render_frame(cx);
            let icon = w.find(("tree-icon", i));
            assert!(icon.visible());
            assert!(icon.label().unwrap().contains("at least one .hurl file"));
            assert!(w.try_find(("runner", i)).is_none());
            assert!(w.find(("new-file", i)).visible());
        }
        w.click(("file", 1usize), cx);
        w.render_frame(cx);
        assert!(w.try_find("run").is_none());
        fs::write(root.join("test/first.hurl"), "GET https://example.org\n").unwrap();
        w.click("refresh", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert!(w.find("run").visible());
        for i in 0..=1usize {
            w.hover(("file", i), cx);
            w.render_frame(cx);
            assert!(w.find(("runner", i)).visible());
        }
    })
    .unwrap();
}

#[gpui_kit::test]
fn open_folder_reveals_only_hurl_branches_and_focuses_new_root(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("projects");
    for name in ["empty", "unrelated/empty", "orders/nested", "orders/unused"] {
        fs::create_dir_all(root.join(name)).unwrap();
    }
    fs::write(root.join("unrelated/notes.txt"), "notes").unwrap();
    fs::write(root.join("orders/nested/list.HURL"), "").unwrap();
    let mut settings = Settings::default();
    for i in 0..35 {
        let other = dir.path().join(format!("other-{i}"));
        fs::create_dir(&other).unwrap();
        fs::write(other.join("test.hurl"), "").unwrap();
        settings.collections.push(other.display().to_string());
    }
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        w.click("preferences", cx);
        w.click("open", cx);
    })
    .unwrap();
    cx.simulate_path_prompt_response(|_| Some(vec![root.clone()]));
    advance(cx, 350);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        let workspace = ui.read(cx);
        assert_eq!(workspace.tabs.len(), 1);
        assert!(workspace.tree_focus.is_focused(w));
        let i = workspace
            .rows
            .iter()
            .position(|r| r.text == "projects")
            .unwrap();
        let row = w.find(("file", i));
        assert_eq!(row.selected(), Some(true));
        assert!(row.visible());
        assert_eq!(workspace.rows.len(), i + 2);
        assert_eq!(workspace.rows[i + 1].text, "orders");
        w.hover(("file", i), cx);
        w.render_frame(cx);
        assert!(w.find(("runner", i)).visible());
        w.click(("expand", i + 1), cx);
        assert_eq!(ui.read(cx).rows.len(), i + 3);
        assert_eq!(ui.read(cx).rows[i + 2].text, "nested");
    })
    .unwrap();
}

#[gpui_kit::test]
fn open_folders_groups_descendants_but_not_similar_names(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("api");
    let child = root.join("v1/users");
    let other = dir.path().join("api-other");
    fs::create_dir_all(&child).unwrap();
    fs::write(child.join("notes.txt"), "notes").unwrap();
    fs::create_dir(&other).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| w.click("open", cx))
        .unwrap();
    cx.simulate_path_prompt_response(|_| Some(vec![child.clone(), root.clone(), other.clone()]));
    cx.run_until_parked();
    cx.read(|cx| {
        let ui = ui.read(cx);
        assert_eq!(
            ui.settings.collections,
            [root.display().to_string(), other.display().to_string()]
        );
        assert_eq!(ui.rows.len(), 4);
        assert_eq!(ui.rows[2].path, child.display().to_string());
        assert_eq!(ui.rows[2].depth, 2);
        assert_eq!(ui.rows[3].depth, 0);
    });
}

#[gpui_kit::test]
fn create_folder_and_first_request_from_hover(cx: &mut TestAppContext) {
    use gpui_kit::component::WindowExt;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_str().unwrap();
    let folder = dir.path().join("nested");
    let mut settings = Settings::default();
    settings.collections.push(root.into());
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        w.hover(("file", 0usize), cx);
        assert_eq!(
            w.find(("new-folder", 0usize)).label(),
            Some("New subfolder")
        );
        w.click(("new-folder", 0usize), cx);
        assert!(w.has_active_dialog(cx));
        assert!(ui.read(cx).selected.is_none());
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(w.find("ok").label(), Some("Create"));
        assert!(w.try_find("method").is_none());
        w.input("nested", cx);
        w.press("enter", cx);
    })
    .unwrap();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(450));
    cx.run_until_parked();
    assert!(folder.is_dir());
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        w.hover(("file", 1usize), cx);
        w.click(("new-file", 1usize), cx);
        assert!(w.has_active_dialog(cx));
        assert!(ui.read(cx).selected.is_none());
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        w.input("list", cx);
        assert_eq!(w.find("method").value(), Some("GET"));
        w.click("choose-method", cx);
        w.press("down", cx);
        w.press("down", cx);
        w.press("enter", cx);
        assert_eq!(w.find("method").value(), Some("POST"));
        w.click("ok", cx);
    })
    .unwrap();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(450));
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert!(!w.has_active_dialog(cx));
        assert_eq!(ui.read(cx).tabs.len(), 1);
        assert_eq!(w.find(("file", 2usize)).selected(), Some(true));
        assert_eq!(w.find("method").value(), Some("POST"));
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
            "https://example.org/users".into(),
        ));
        w.press("secondary-v", cx);
        assert_eq!(ui.read(cx).error, None);
    })
    .unwrap();
    advance(cx, 300);
    assert_eq!(
        fs::read_to_string(folder.join("list.hurl")).unwrap(),
        "POST https://example.org/users\n"
    );
    cx.update_window(handle.into(), |_, w, cx| {
        w.click("undo", cx);
        assert_eq!(fs::read_to_string(folder.join("list.hurl")).unwrap(), "");
        w.render_frame(cx);
        assert_eq!(w.find("method").value(), Some("POST"));
        w.click("redo", cx);
        w.render_frame(cx);
        assert_eq!(w.find("url").value(), Some("https://example.org/users"));
        assert_eq!(ui.read(cx).tabs[0].form().unwrap().entry.index, 1);
    })
    .unwrap();
}

#[gpui_kit::test]
fn filter_is_applied_immediately_and_saved_on_pause_or_close(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("list.hurl"), "").unwrap();
    let mut settings = Settings::default();
    settings.collections.push(dir.path().display().to_string());
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.click("filter", cx);
        w.input("other", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.read(|cx| assert_eq!(ui.read(cx).rows.len(), 1));
    assert!(Settings::load(dir.path()).unwrap().filter.is_empty());
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(350));
    cx.run_until_parked();
    assert_eq!(Settings::load(dir.path()).unwrap().filter, "other");
    cx.update_window(handle.into(), |_, w, cx| w.input(".hurl", cx))
        .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        assert!(Workspace::should_close(ui.clone(), w, cx));
    })
    .unwrap();
    assert_eq!(Settings::load(dir.path()).unwrap().filter, "other.hurl");
}

#[gpui_kit::test]
fn creating_a_file_preserves_the_active_filter(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_str().unwrap();
    let folder = dir.path().join("nested");
    fs::create_dir(&folder).unwrap();
    for i in 0..50 {
        fs::write(folder.join(format!("request-{i}.hurl")), "").unwrap();
    }
    let mut settings = Settings::default();
    settings.collections.push(root.into());
    settings.save(dir.path()).unwrap();
    let (handle, _) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.click("filter", cx);
        w.input("request-1", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        w.hover(("file", 1usize), cx);
        w.click(("new-file", 1usize), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.input("users", cx);
        w.press("enter", cx);
    })
    .unwrap();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(450));
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(Settings::load(dir.path()).unwrap().filter, "request-1");
        assert_eq!(w.find("filter").value(), Some("request-1"));
        assert!(folder.join("users.hurl").is_file());
        assert!(w.try_find(("file", 52usize)).is_none());
        w.click("filter", cx);
        w.press("secondary-a", cx);
        w.press("backspace", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        let file = w.find(("file", 52usize));
        assert_eq!(file.label(), Some("users.hurl"));
        assert!(file.visible());
        assert_eq!(file.selected(), Some(true));
    })
    .unwrap();
}

#[gpui_kit::test]
fn new_request_targets_hovered_file_and_reselects_draft(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("a.hurl");
    let second = dir.path().join("b.hurl");
    let source = "GET https://example.org\n";
    fs::write(&first, source).unwrap();
    fs::write(&second, source).unwrap();
    let mut settings = Settings::default();
    settings
        .collections
        .push(dir.path().to_str().unwrap().into());
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| w.click(("file", 2usize), cx))
        .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.hover(("file", 1usize), cx);
        w.click(("new-entry", 1usize), cx);
        assert_eq!(ui.read(cx).tabs.len(), 2);
        w.click(("tab", 0usize), cx);
        w.click(("tab", 1usize), cx);
        assert_eq!(w.find(("file", 1usize)).selected(), Some(true));
        w.click("url", cx);
        w.input("https://example.org/new", cx);
    })
    .unwrap();
    advance(cx, 300);
    assert_eq!(fs::read_to_string(second).unwrap(), source);
    assert_eq!(
        fs::read_to_string(first).unwrap(),
        format!("{source}\nGET https://example.org/new\n")
    );
}

#[gpui_kit::test]
fn cancel_new_file_after_duplicate_name(cx: &mut TestAppContext) {
    use gpui_kit::component::WindowExt;
    let dir = tempfile::tempdir().unwrap();
    let existing = dir.path().join("list.hurl");
    fs::write(&existing, "GET https://example.org\n").unwrap();
    let mut settings = Settings::default();
    settings
        .collections
        .push(dir.path().to_str().unwrap().into());
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.hover(("file", 0usize), cx);
        w.click(("new-file", 0usize), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.press("enter", cx);
        assert!(w.has_active_dialog(cx));
        assert!(!dir.path().join(".hurl").exists());
        w.input("list", cx);
        w.press("enter", cx);
        assert!(w.has_active_dialog(cx));
        assert_eq!(w.find("create-name").value(), Some("list"));
        w.input("2", cx);
        w.press("escape", cx);
        assert!(!w.has_active_dialog(cx));
        assert!(ui.read(cx).tabs.is_empty());
    })
    .unwrap();
    assert_eq!(
        fs::read_to_string(existing).unwrap(),
        "GET https://example.org\n"
    );
    assert!(!dir.path().join("list2.hurl").exists());
}

#[gpui_kit::test]
fn filter_options_and_insert_at_end(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let mut settings = Settings::default();
    settings
        .prefs
        .options
        .insert("insecure".into(), true.into());
    settings.save(dir.path()).unwrap();
    let (handle, _ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        w.click("preferences", cx);
        w.click("option-search", cx);
        w.input("--max-time", cx);
    })
    .unwrap();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert!(w.try_find("--insecure").is_none());
        w.click("--max-time", cx);
        w.input("30s", cx);
    })
    .unwrap();
    advance(cx, 300);
    let saved = Settings::load(dir.path()).unwrap();
    assert_eq!(saved.prefs.options["max-time"], "30s");
    assert_eq!(saved.prefs.options["insecure"], true);
    cx.update_window(handle.into(), |_, w, cx| {
        w.click("option-search", cx);
        w.input("x", cx);
        w.press("secondary-z", cx);
        assert_eq!(w.find("option-search").value(), Some("--max-time"));
        assert_eq!(
            Settings::load(dir.path()).unwrap().prefs.options["max-time"],
            "30s"
        );
        w.click("undo", cx);
        let saved = Settings::load(dir.path()).unwrap();
        assert_eq!(saved.prefs.options["max-time"], "30");
        assert_eq!(saved.prefs.options["insecure"], true);
        w.click("redo", cx);
        assert_eq!(
            Settings::load(dir.path()).unwrap().prefs.options["max-time"],
            "30s"
        );
        let mut external = saved;
        external.prefs.extra_args = "--verbose".into();
        external.save(dir.path()).unwrap();
        w.click("undo", cx);
        assert_eq!(
            Settings::load(dir.path()).unwrap().prefs.extra_args,
            "--verbose"
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn options_undo_before_timeout_and_external_changes(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("api");
    fs::create_dir(&root).unwrap();
    let path = root.join("api.options");
    let initial = "# preserved\n--insecure\n";
    fs::write(&path, initial).unwrap();
    let mut settings = Settings::default();
    settings.collections.push(root.to_str().unwrap().into());
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.hover(("file", 0usize), cx);
        w.click(("options", 0usize), cx);
        let super::Document::Options(code) = &ui.read(cx).tabs[0].document else {
            panic!()
        };
        code.clone().update(cx, |s, cx| {
            s.focus(w, cx);
            s.replace_all("--location\n", w, cx);
        });
    })
    .unwrap();
    advance(cx, 100);
    cx.update_window(handle.into(), |_, w, cx| w.press("secondary-z", cx))
        .unwrap();
    advance(cx, 300);
    assert_eq!(fs::read_to_string(&path).unwrap(), initial);
    cx.update_window(handle.into(), |_, w, cx| {
        w.press("secondary-y", cx);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "# preserved\n--location\n"
        );
        fs::write(&path, "--verbose\n").unwrap();
        w.click("undo", cx);
        assert_eq!(
            ui.read(cx).error.as_deref(),
            Some("Options changed on disk")
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), "--verbose\n");
    })
    .unwrap();
}

#[gpui_kit::test]
fn deleting_from_hover_confirms_the_unopened_request_file_and_folder(cx: &mut TestAppContext) {
    use gpui_kit::component::WindowExt;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_str().unwrap();
    let folder = dir.path().join("nested");
    fs::create_dir(&folder).unwrap();
    let file = folder.join("requests.hurl");
    let first = "GET https://example.org/first\n";
    let original = format!("{first}\n# Second\nPOST https://example.org/second\n");
    fs::write(&file, &original).unwrap();
    let other = dir.path().join("other.hurl");
    fs::write(&other, first).unwrap();
    fs::write(dir.path().join("third.hurl"), first).unwrap();
    let mut settings = Settings::default();
    settings.collections.push(root.into());
    settings.show_requests = true;
    for path in [&other, &dir.path().join("third.hurl")] {
        settings
            .expanded
            .insert(path.to_str().unwrap().into(), false);
    }
    for path in [&folder, &file] {
        settings
            .expanded
            .insert(path.to_str().unwrap().into(), true);
    }
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    for i in [5usize, 1, 2] {
        cx.update_window(handle.into(), |_, w, cx| {
            w.hover(("file", i), cx);
            w.click(("hover-name", i), cx);
        })
        .unwrap();
        cx.run_until_parked();
    }
    cx.update_window(handle.into(), |_, w, cx| w.click(("tab", 1usize), cx))
        .unwrap();
    for i in [6usize, 4, 3] {
        for confirm in [false, true] {
            cx.update_window(handle.into(), |_, w, cx| {
                w.render_frame(cx);
                w.hover(("file", i), cx);
                w.click(("Delete", i), cx);
                w.render_frame(cx);
                assert!(w.has_active_dialog(cx));
                assert_eq!(w.find("ok").label(), Some("Delete"));
                assert!(ui.read(cx).prompt.is_none());
                let workspace = ui.read(cx);
                assert_eq!(
                    workspace.tabs[workspace.active].path,
                    other.to_str().unwrap()
                );
                assert_eq!(workspace.tabs.len(), if i == 6 { 3 } else { 2 });
                assert!(folder.exists());
                if i != 3 {
                    assert_eq!(
                        fs::read_to_string(&file).unwrap(),
                        if i == 6 { &original } else { first }
                    );
                }
                if confirm {
                    w.click("ok", cx);
                } else {
                    w.press("escape", cx);
                }
            })
            .unwrap();
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(450));
            cx.run_until_parked();
            cx.read(|cx| assert!(ui.read(cx).settings.missing_items.is_empty()));
        }
        match i {
            6 => assert_eq!(fs::read_to_string(&file).unwrap(), first),
            4 => {
                assert!(!file.exists());
                cx.read(|cx| {
                    let ui = ui.read(cx);
                    assert_eq!(ui.rows[3].path, folder.display().to_string());
                    assert!(ui.empty_folder(root, &ui.rows[3].path));
                });
            }
            _ => assert!(!folder.exists()),
        }
    }
}

#[gpui_kit::test]
fn edit_one_request_and_protect_external_changes(cx: &mut TestAppContext) {
    use gpui_kit::component::WindowExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("requests.hurl");
    let asserts = "HTTP 200\r\n[Asserts]\r\nbody == ```\r\nhello\r\n\r\nworld\r\n```\r\nbody futureOperator 1\r\n";
    fs::write(
        &path,
        format!(
            "# Keep me\r\nGET http://localhost/one\r\n\r\nGET http://localhost/two\r\n{asserts}"
        ),
    )
    .unwrap();
    let root = dir.path().to_str().unwrap().to_string();
    let mut state = Settings::default();
    state.collections.push(root);
    state.show_requests = true;
    state.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        w.click(("file", 3usize), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(w.find("url").value(), Some("http://localhost/two"));
        w.click("url", cx);
        w.press("end", cx);
        w.input("/changed", cx);
        assert_eq!(w.find("url").value(), Some("http://localhost/two/changed"));
    })
    .unwrap();
    advance(cx, 300);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        let expected = format!(
            "# Keep me\r\nGET http://localhost/one\r\n\r\nGET http://localhost/two/changed\r\n{asserts}"
        );
        assert_eq!(fs::read_to_string(&path).unwrap(),expected);
        w.click("refresh", cx);
    }).unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        w.hover(("file", 3usize), cx);
        w.click(("Delete", 3usize), cx);
        fs::write(&path, "GET http://localhost/external\n").unwrap();
        w.click("ok", cx);
        assert!(w.has_active_dialog(cx));
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "GET http://localhost/external\n"
        );
        w.click("cancel", cx);
    })
    .unwrap();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(450));
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.click("url", cx);
        w.input("x", cx);
    })
    .unwrap();
    advance(cx, 300);
    cx.read(|cx| {
        assert!(
            ui.read(cx).tabs[0]
                .save_error
                .as_deref()
                .unwrap()
                .contains("changed on disk")
        );
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "GET http://localhost/external\n"
        );
    });
}

#[gpui_kit::test]
fn search_sources_and_check_autosaved_diagnostics(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let mut settings = Settings::default();
    for name in ["one", "two"] {
        let folder = dir.path().join(name);
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("local.env"), "key=Référence").unwrap();
        fs::write(
            folder.join("demo.hurl"),
            "GET http://localhost\n# Référence\nHTTP 200\n",
        )
        .unwrap();
        let path = folder.to_str().unwrap().to_owned();
        settings.collections.push(path.clone());
        settings.expanded.insert(path, false);
    }
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        w.press("secondary-shift-f", cx);
        w.render_frame(cx);
        w.input("RÉFÉRENCE", cx);
    })
    .unwrap();
    cx.update_window(handle.into(), |_, w, cx| w.press("enter", cx))
        .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(ui.read(cx).source_search.hits.len(), 2);
        w.click(("hit", 1usize), cx);
    })
    .unwrap();
    cx.run_until_parked();
    let editor = cx
        .update_window(handle.into(), |_, w, cx| {
            w.render_frame(cx);
            let tab = &ui.read(cx).tabs[1];
            assert_eq!(tab.root, settings.collections[1]);
            let super::Document::File(editor) = &tab.document else {
                panic!()
            };
            let editor = editor.clone();
            assert_eq!(editor.read(cx).selected_text().to_string(), "# Référence");
            editor.update(cx, |state, cx| state.replace("bad", w, cx));
            editor
        })
        .unwrap();
    if hurlui_core::runner::locate_hurlfmt("").is_none() {
        eprintln!("hurlfmt not found: skipping diagnostic checks");
        return;
    }
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(450));
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        let state = editor.read(cx);
        let error = state.diagnostics().unwrap().iter().next().unwrap();
        assert_eq!(&state.value()[error.range.clone()], "b");
        assert!(
            ui.read(cx).tabs[1]
                .syntax_message
                .as_ref()
                .unwrap()
                .starts_with("2:1")
        );
        editor.update(cx, |state, cx| {
            state.select_all(w, cx);
            state.replace("GET http://localhost\nHTTP 200\n", w, cx);
        });
    })
    .unwrap();
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(450));
    cx.run_until_parked();
    cx.read(|cx| {
        assert!(editor.read(cx).diagnostics().unwrap().is_empty());
        assert!(ui.read(cx).tabs[1].syntax_message.is_none());
    });
    assert_eq!(
        fs::read_to_string(dir.path().join("two/demo.hurl")).unwrap(),
        "GET http://localhost\nHTTP 200\n"
    );
}

#[gpui_kit::test]
fn theme_button_alternates_only_light_and_dark(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        for theme in ["dark", "light", "dark"] {
            w.click("theme", cx);
            assert_eq!(Settings::load(dir.path()).unwrap().prefs.theme, theme);
        }
    })
    .unwrap();
}

#[gpui_kit::test]
fn manage_external_variable_file_and_preserve_its_secrets(cx: &mut TestAppContext) {
    use gpui_kit::component::WindowExt;
    use hurlui_core::store;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("api");
    fs::create_dir_all(&root).unwrap();
    let root = root.to_str().unwrap();
    let external = dir.path().to_str().unwrap();
    let file = dir.path().join("test.env");
    let moved = Path::new(root).join("moved.env");
    let mut settings = Settings::default();
    settings.collections.push(root.into());
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        w.click("manage-variables", cx);
        w.click("new-variables", cx);
        assert!(w.has_active_dialog(cx));
        w.click("variable-name", cx);
        w.input("test", cx);
        assert!(w.try_find("private-folder").is_none());
        assert_eq!(w.find("variable-location").value(), Some(root));
        w.click("variable-location", cx);
        w.press("secondary-a", cx);
        w.input(external, cx);
        w.click("ok", cx);
    })
    .unwrap();
    advance(cx, 350);
    assert!(file.is_file());
    cx.update_window(handle.into(), |_, w, cx| {
        assert_eq!(
            ui.read(cx).settings.variable_files[file.to_str().unwrap()].as_deref(),
            Some(external)
        );
        w.click(("secret", 0usize), cx);
        w.click(("value", 0usize), cx);
        w.input("private-example", cx);
        w.render_frame(cx);
        assert!(w.try_find(("name", 1usize)).is_some());
        w.click(("name", 0usize), cx);
        w.input("token", cx);
    })
    .unwrap();
    advance(cx, 350);
    assert_eq!(fs::read_to_string(&file).unwrap(), "");
    assert_eq!(
        store::secrets(dir.path(), external, "test")[0].value,
        "private-example"
    );
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(w.find(("name", 0usize)).value(), Some("token"));
        w.click("manage-variables", cx);
        w.render_frame(cx);
        assert!(
            w.find("manage-variables").bounds().right()
                <= w.find("select-variables").bounds().left()
        );
        let name = w.find(("rename-variable", 0usize));
        let location = w.find(("move-variable", 0usize));
        let scope = w.find(("scope-private", 0usize));
        let global = w.find(("scope-global", 0usize));
        assert_eq!(name.label(), Some("test.env"));
        assert_eq!(location.label(), Some(external));
        assert_eq!(scope.label(), Some("Private"));
        assert_eq!(global.label(), Some("Global"));
        assert_eq!(scope.selected(), Some(true));
        assert_eq!(global.selected(), Some(false));
        assert!(scope.bounds().right() <= global.bounds().left());
        assert!(global.bounds().right() < w.find(("copy-variable", 0usize)).bounds().left());
        assert!(name.bounds().right() < location.bounds().left());
        assert!(location.bounds().right() < scope.bounds().left());
        w.click(("scope-global", 0usize), cx);
        w.render_frame(cx);
        assert!(!w.has_active_dialog(cx));
        assert_eq!(w.find(("scope-global", 0usize)).selected(), Some(true));
        assert_eq!(w.find(("scope-private", 0usize)).selected(), Some(false));
        w.click(("scope-global", 0usize), cx);
    })
    .unwrap();
    advance(cx, 350);
    cx.update_window(handle.into(), |_, w, cx| {
        assert!(ui.read(cx).settings.variable_files[file.to_str().unwrap()].is_none());
        assert_eq!(w.find(("scope-global", 0usize)).selected(), Some(true));
        w.click("select-variables", cx);
        w.click(gpui_kit::SharedString::from(file.display().to_string()), cx);
        assert_eq!(
            ui.read(cx).settings.selected_variables,
            [file.display().to_string()]
        );
        w.press("escape", cx);
        w.click(("rename-variable", 0usize), cx);
        w.click("variable-name", cx);
        assert!(w.try_find("variable-location").is_none());
        w.press("secondary-a", cx);
        w.input("moved.env", cx);
        w.click("ok", cx);
    })
    .unwrap();
    advance(cx, 350);
    assert!(dir.path().join("moved.env").is_file());
    cx.update_window(handle.into(), |_, w, cx| {
        w.click(("move-variable", 0usize), cx);
        w.click("variable-location", cx);
        assert!(w.try_find("variable-name").is_none());
        w.press("secondary-a", cx);
        w.input(root, cx);
        w.click("ok", cx);
    })
    .unwrap();
    advance(cx, 350);
    assert!(!file.exists());
    assert_eq!(fs::read_to_string(&moved).unwrap(), "");
    assert!(store::secrets(dir.path(), external, "test").is_empty());
    assert_eq!(
        store::secrets(dir.path(), root, "moved")[0].value,
        "private-example"
    );
    let saved = Settings::load(dir.path()).unwrap();
    assert_eq!(saved.selected_variables, [moved.display().to_string()]);
    assert_eq!(saved.open_tabs.len(), 1);
    assert_eq!(saved.open_tabs[0].path, moved.to_str().unwrap());
    cx.update_window(handle.into(), |_, w, cx| {
        w.click(("remove-variable", 0usize), cx);
        w.click("ok", cx);
    })
    .unwrap();
    advance(cx, 350);
    assert!(moved.is_file());
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert!(ui.read(cx).variable_files().is_empty());
        assert_eq!(ui.read(cx).tabs.len(), 1);
        w.click("open-variables", cx);
        w.click("variable-location", cx);
        w.input(moved.to_str().unwrap(), cx);
        w.click("ok", cx);
    })
    .unwrap();
    advance(cx, 350);
    cx.update_window(handle.into(), |_, w, cx| {
        assert_eq!(w.find(("name", 0usize)).value(), Some("token"));
        w.click("manage-variables", cx);
        w.click(("remove-variable", 0usize), cx);
        w.click("delete-on-disk", cx);
        w.render_frame(cx);
        assert_eq!(w.find("ok").label(), Some("Delete from disk"));
        assert!(moved.exists());
        w.click("ok", cx);
    })
    .unwrap();
    advance(cx, 350);
    assert!(!moved.exists());
    assert!(store::secrets(dir.path(), root, "moved").is_empty());
}

#[gpui_kit::test]
fn browse_variable_file_can_cancel_then_duplicate_only_public_values(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("local.env");
    fs::write(&file, "mode=demo\n").unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.click("manage-variables", cx);
        w.click("open-variables", cx);
        w.click("variable-location", cx);
        w.input("keep this text", cx);
        w.click("browse-variable-location", cx);
    })
    .unwrap();
    cx.simulate_path_prompt_response(|options| {
        assert!(options.files && !options.directories && !options.multiple);
        None
    });
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(w.find("variable-location").value(), Some("keep this text"));
        w.click("browse-variable-location", cx);
    })
    .unwrap();
    cx.simulate_path_prompt_response(|_| Some(vec![file.clone()]));
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(w.find("variable-location").value(), file.to_str());
        w.click("ok", cx);
    })
    .unwrap();
    advance(cx, 350);
    cx.update_window(handle.into(), |_, w, cx| {
        w.click(("secret", 1usize), cx);
        w.click(("name", 1usize), cx);
        w.input("token", cx);
        w.click(("value", 1usize), cx);
        w.input("private-example", cx);
    })
    .unwrap();
    advance(cx, 350);
    let root = dir.path().to_str().unwrap();
    assert_eq!(
        hurlui_core::store::secrets(dir.path(), root, "local")[0].value,
        "private-example"
    );
    cx.update_window(handle.into(), |_, w, cx| {
        w.click(("copy-variable", 0usize), cx);
        assert_eq!(w.find("variable-location").value(), Some(root));
        w.click("variable-name", cx);
        w.input("copy", cx);
        w.click("ok", cx);
    })
    .unwrap();
    advance(cx, 350);
    let copy = dir.path().join("copy.env");
    assert_eq!(fs::read_to_string(&copy).unwrap(), "mode=demo\n");
    assert!(hurlui_core::store::secrets(dir.path(), root, "copy").is_empty());
    cx.read(|cx| {
        let ui = ui.read(cx);
        assert_eq!(ui.variable_files().len(), 2);
        assert_eq!(Path::new(&ui.tabs[ui.active].path), file);
    });
}

#[gpui_kit::test]
fn filter_variables_and_reject_duplicate_names(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let env = dir.path().join("local.env");
    let source = "host=localhost\nport=1234\n";
    fs::write(&env, source).unwrap();
    fs::write(dir.path().join("other.env"), "name=other\n").unwrap();
    let root = dir.path().to_str().unwrap();
    let mut settings = Settings::default();
    settings.collections.push(root.into());
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        w.click(("file", 0usize), cx);
        w.click("manage-variables", cx);
        w.render_frame(cx);
        assert!(
            w.try_find(("edit-variable", 0usize))
                .is_none_or(|button| !button.visible())
        );
        w.hover(("rename-variable", 0usize), cx);
        w.render_frame(cx);
        assert!(w.find(("edit-variable", 0usize)).visible());
        w.click(("edit-variable", 0usize), cx);
        w.render_frame(cx);
        assert_eq!(ui.read(cx).tabs.len(), 2);
        assert!(
            w.find(("scope-global", 0usize)).bounds().right()
                < w.find("variable-filter").bounds().left()
        );
        w.click("layout", cx);
        w.render_frame(cx);
        assert!(
            w.find(("scope-global", 0usize)).bounds().bottom()
                < w.find("variable-filter").bounds().top()
        );
        w.hover(("rename-variable", 1usize), cx);
        w.click(("edit-variable", 1usize), cx);
        w.render_frame(cx);
        assert_eq!(ui.read(cx).tabs.len(), 2);
        assert_eq!(w.find(("value", 0usize)).value(), Some("other"));
        w.hover(("rename-variable", 0usize), cx);
        w.click(("edit-variable", 0usize), cx);
        w.click("variable-filter", cx);
        w.input("PORT", cx);
    })
    .unwrap();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert!(w.try_find(("name", 0usize)).is_none());
        assert_eq!(w.find(("name", 1usize)).value(), Some("port"));
        assert!(w.try_find("add-row").is_none());
        w.click(("name", 2usize), cx);
        w.render_frame(cx);
        assert_eq!(w.find(("name", 0usize)).value(), Some("host"));
        w.input("host", cx);
        w.render_frame(cx);
        assert_eq!(w.find(("name", 3usize)).value(), Some(""));
    })
    .unwrap();
    advance(cx, 300);
    cx.update_window(handle.into(), |_, w, cx| {
        w.hover(("rename-variable", 1usize), cx);
        w.click(("edit-variable", 1usize), cx);
        w.render_frame(cx);
        assert_eq!(w.find(("name", 2usize)).value(), Some("host"));
        assert_eq!(
            ui.read(cx).tabs[ui.read(cx).active].path,
            env.to_str().unwrap()
        );
    })
    .unwrap();
    cx.read(|cx| {
        let ui = ui.read(cx);
        assert_eq!(
            ui.tabs[ui.active].save_error.as_deref(),
            Some("Duplicate variable: host")
        );
    });
    assert_eq!(fs::read_to_string(env).unwrap(), source);
}

#[gpui_kit::test]
fn switching_a_variable_to_secret_removes_it_from_the_collection(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("api");
    fs::create_dir(&root).unwrap();
    let env = root.join("local.env");
    fs::write(&env, "token=example\n").unwrap();
    let root = root.to_str().unwrap();
    let mut settings = Settings::default();
    settings.collections.push(root.into());
    settings.save(dir.path()).unwrap();
    let (handle, _ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        w.click(("file", 0usize), cx);
        w.click("manage-variables", cx);
        w.hover(("rename-variable", 0usize), cx);
        w.click(("edit-variable", 0usize), cx);
        assert_eq!(w.find(("name", 0usize)).value(), Some("token"));
        w.click(("secret", 0usize), cx);
    })
    .unwrap();
    advance(cx, 300);
    assert_eq!(fs::read_to_string(&env).unwrap(), "");
    let secrets = hurlui_core::store::secrets(dir.path(), root, "local");
    assert_eq!(secrets[0].name, "token");
    assert_eq!(secrets[0].value, "example");
    cx.update_window(handle.into(), |_, w, cx| {
        w.click("undo", cx);
        assert_eq!(fs::read_to_string(&env).unwrap(), "token=example\n");
        assert!(hurlui_core::store::secrets(dir.path(), root, "local").is_empty());
        w.click("redo", cx);
        assert_eq!(fs::read_to_string(&env).unwrap(), "");
        assert_eq!(
            hurlui_core::store::secrets(dir.path(), root, "local")[0].value,
            "example"
        );
        assert!(
            !fs::read_to_string(dir.path().join("state.json"))
                .unwrap()
                .contains("example")
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn hover_assertion_value_opens_contextual_help_without_selecting_a_request(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let source = "GET https://example.org\nHTTP 200\n[Asserts]\nstatus == 201 # created\n";
    let path = dir.path().join("status.hurl");
    fs::write(&path, source).unwrap();
    let mut settings = Settings::default();
    settings
        .collections
        .push(dir.path().to_str().unwrap().into());
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| w.click(("file", 1usize), cx))
        .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        let super::Document::File(code) = &ui.read(cx).tabs[0].document else {
            panic!()
        };
        let start = source.find("201").unwrap();
        let at = code
            .read(cx)
            .range_to_bounds(&(start..start + 3))
            .unwrap()
            .center();
        w.pointer_move(at, None, cx);
        w.render_frame(cx);
        assert!(w.try_find("raw-help").is_none());
    })
    .unwrap();
    advance(cx, 600);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert!(w.find("raw-help").visible());
        w.hover("raw-help", cx);
        w.click("raw-help", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert!(
            w.find("raw-help-content")
                .label()
                .unwrap()
                .contains("201 Created")
        );
        assert!(ui.read(cx).tabs[0].assist.is_none());
        w.press("escape", cx);
        w.render_frame(cx);
        assert!(w.try_find("raw-help-content").is_none());
    })
    .unwrap();
    assert_eq!(fs::read_to_string(path).unwrap(), source);
}

#[gpui_kit::test]
fn complete_a_section_in_the_file_editor(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("draft.hurl");
    let source = "GET http://localhost\n[Query]\npage: 1\nHTTP 200\n";
    fs::write(&file, source).unwrap();
    let mut settings = Settings::default();
    settings
        .collections
        .push(dir.path().to_str().unwrap().into());
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        w.click(("file", 1usize), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        let super::Document::File(editor) = &ui.read(cx).tabs[0].document else {
            panic!()
        };
        let editor = editor.clone();
        for id in ["fold", "unfold", "complete"] {
            assert!(w.try_find(id).is_none());
        }
        editor.update(cx, |editor, cx| {
            editor.focus(w, cx);
            let end = editor.value().len();
            editor.set_selected_range(end..end, cx);
        });
        w.input("[Ass]", cx);
        w.press("left", cx);
        w.press("ctrl-space", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        w.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        let super::Document::File(editor) = &ui.read(cx).tabs[0].document else {
            panic!()
        };
        assert_eq!(
            editor.read(cx).value().as_ref(),
            format!("{source}[Asserts]")
        );
        assert_eq!(editor.read(cx).cursor(), source.len() + "[Asserts]".len());
    })
    .unwrap();
}

#[gpui_kit::test]
fn navigate_automatic_file_completions(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("draft.hurl"), "").unwrap();
    let mut settings = Settings::default();
    settings.collections.push(dir.path().display().to_string());
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| w.click(("file", 1usize), cx))
        .unwrap();
    cx.run_until_parked();
    let editor = cx
        .update_window(handle.into(), |_, w, cx| {
            w.render_frame(cx);
            let super::Document::File(editor) = &ui.read(cx).tabs[0].document else {
                panic!("expected file editor");
            };
            let editor = editor.clone();
            editor.update(cx, |state, cx| state.focus(w, cx));
            w.input("[", cx);
            editor
        })
        .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert!(editor.read(cx).completion_menu_state().open);
        let before = editor.read(cx).value();
        w.press("down", cx);
        w.press("escape", cx);
        assert!(!editor.read(cx).completion_menu_state().open);
        assert_eq!(editor.read(cx).value(), before);
        w.press("backspace", cx);
        w.input("[", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert!(editor.read(cx).completion_menu_state().open);
        w.press("down", cx);
        w.press("down", cx);
        w.press("up", cx);
        w.press("tab", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        assert_eq!(editor.read(cx).value().as_ref(), "[Form]");
        assert!(!editor.read(cx).completion_menu_state().open);
        w.press("tab", cx);
        assert_eq!(editor.read(cx).value().as_ref().trim_end(), "[Form]");
        assert!(editor.read(cx).value().len() > "[Form]".len());
    })
    .unwrap();
}

#[gpui_kit::test]
fn stop_only_one_tab_and_inspect_the_other_after_reindexing(cx: &mut TestAppContext) {
    if hurlui_core::runner::locate("hurl", "").is_none() {
        eprintln!("hurl not found: skipping HTTP test");
        return;
    }
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let dir = tempfile::tempdir().unwrap();
    let base = format!("http://{}", server.server_addr());
    fs::write(
        dir.path().join("a.hurl"),
        format!("GET {base}/cancel\nHTTP 200\n"),
    )
    .unwrap();
    fs::write(
        dir.path().join("b.hurl"),
        format!("GET {base}/one\nHTTP 200\n\nGET {base}/two\nHTTP 200\n"),
    )
    .unwrap();
    let mut settings = Settings::default();
    settings
        .collections
        .push(dir.path().to_str().unwrap().into());
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    for i in [1usize, 2] {
        cx.update_window(handle.into(), |_, w, cx| {
            w.render_frame(cx);
            if i == 1 {
                w.click("preferences", cx);
            }
            w.click(("file", i), cx);
        })
        .unwrap();
        cx.run_until_parked();
    }
    let http = std::thread::spawn(move || {
        for path in ["/one", "/two"] {
            let request = server
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap()
                .expect("no request");
            assert_eq!(request.url(), path);
            request
                .respond(tiny_http::Response::from_string(format!(
                    r#"{{"path":"{path}"}}"#
                )))
                .unwrap();
        }
    });
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        w.click("run", cx);
        w.click(("tab", 1usize), cx);
        w.click("run", cx);
        assert_eq!(
            ui.read(cx)
                .tabs
                .iter()
                .filter(|t| t.running.is_some())
                .count(),
            2
        );
        w.render_frame(cx);
        let run = w.find("run").bounds();
        let stop = w.find("stop").bounds();
        assert!(w.find("clear-results").bounds().left() >= stop.right());
        assert_eq!(w.find("clear-results").disabled(), Some(true));
        assert_eq!(run.top(), stop.top());
        assert!(stop.left() >= run.right() && stop.left() - run.right() < px(16.));
        w.click_with_options(
            ("tab", 2usize),
            ClickOptions::new().with_button(MouseButton::Middle),
            cx,
        );
        assert_eq!(
            ui.read(cx).error.as_deref(),
            Some("Stop the run before closing its tab")
        );
        assert_eq!(ui.read(cx).active, 1);
        w.click("stop", cx);
        w.click(("tab", 0usize), cx);
        w.click("close-tab", cx);
        assert!(!Workspace::should_close(ui.clone(), w, cx));
        w.click("cancel", cx);
        assert!(!ui.read(cx).quitting);
    })
    .unwrap();
    advance(cx, 350);
    http.join().unwrap();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert!(!ui.read(cx).has_runs());
        assert_eq!(ui.read(cx).tabs[0].results.reports[&0]["cancelled"], true);
        assert!(w.try_find(("tab-status", 0usize)).is_none());
        assert_eq!(
            w.find(("tab-status", 1usize)).label(),
            Some("2 tests passed")
        );
        let cancelled = ui.read(cx).tabs[0].results.output.as_ref().unwrap();
        assert!(
            cancelled
                .read(cx)
                .value()
                .starts_with("Execution cancelled.")
        );
        w.click(("tab", 1usize), cx);
        assert_eq!(ui.read(cx).tabs[1].results.reports[&0]["success"], true);
        w.click(("response", 5usize), cx);
        assert_eq!(ui.read(cx).tabs[1].results.timeline.rows.len(), 2);
        let first = w.within(("exchange", 0usize));
        assert!(
            first.find(("phase", 0usize)).bounds().top()
                < first.find(("phase", 5usize)).bounds().top()
        );
        w.click(("exchange", 0usize), cx);
        w.click(("response", 2usize), cx);
        let output = ui.read(cx).tabs[1].results.output.as_ref().unwrap();
        assert_eq!(output.read(cx).value().as_ref(), r#"{"path":"/one"}"#);
        w.click("close-tab", cx);
    })
    .unwrap();
}

#[gpui_kit::test]
fn waterfall_keeps_short_phases_inside_the_track(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.click("preferences", cx);
        ui.update(cx, |ui, cx| {
            let tab = &mut ui.tabs[0];
            tab.document = super::Document::Runner;
            let report = serde_json::json!({"success":true,"entries":[{"calls":[
                {"timings":{
                    "begin_call":"2026-01-01T00:00:00Z", "total":1000000, "name_lookup":1,
                    "connect":2, "app_connect":0, "pre_transfer":3, "start_transfer":999999
                }},
                {"timings":{
                    "begin_call":"2026-01-01T00:00:01Z", "total":216470, "name_lookup":67190,
                    "connect":88320, "app_connect":159600, "pre_transfer":159718, "start_transfer":177940
                }}
            ]}]});
            tab.results.insert(0, report, w, cx);
            cx.notify();
        });
        w.render_frame(cx);
        w.click(("response", 5usize), cx);
        w.render_frame(cx);
        let mut exchange = w.within(("exchange", 0usize));
        let total = exchange.find("total-bar").bounds();
        let mut end = total.left();
        for phase in [0usize, 1, 3, 4, 5] {
            let bar = exchange.within(("phase", phase)).find("phase-bar");
            assert!(bar.bounds().size.width >= px(16.));
            assert_eq!(bar.bounds().left(), end, "phase {phase}");
            end = bar.bounds().right();
            if phase != 4 {
                assert!(bar.label().unwrap().ends_with("1 µs"));
            }
        }
        assert_eq!(end, total.right());
        assert!(
            exchange
                .within(("phase", 2usize))
                .try_find("phase-bar")
                .is_none()
        );
        let mut next = w.within(("exchange", 1usize));
        let setup = next.within(("phase", 3usize)).find("phase-bar");
        let wait = next.within(("phase", 4usize)).find("phase-bar");
        assert_eq!(setup.label(), Some("Setup: 118 µs"));
        assert_eq!(setup.bounds().right(), wait.bounds().left());
        assert!(next.within(("phase", 5usize)).find("phase-bar").bounds().right() <= next.find("total-bar").bounds().right());
    })
    .unwrap();
}

#[gpui_kit::test]
fn raw_run_replaces_only_the_method_line_number_after_scrolling(cx: &mut TestAppContext) {
    use gpui_kit::component::input::{GutterColumn, InputHitArea};
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("gutter.hurl");
    let source = "# First\nGET https://example.org/a\n[Query]\nx: 1\ny: 2\nHTTP 200\n\n# Second\nPOST https://example.org/b\n```\nGET https://example.org/not-a-request\n```\n";
    fs::write(&file, source).unwrap();
    let mut settings = Settings::default();
    settings
        .collections
        .push(dir.path().to_str().unwrap().into());
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| w.click(("file", 1usize), cx))
        .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        for line in [0usize, 2, 3, 5, 7, 10] {
            assert!(w.try_find(("raw-method", line)).is_none());
        }
        let super::Document::File(code) = &ui.read(cx).tabs[0].document else {
            panic!()
        };
        let code = code.clone();
        w.hover(("raw-method", 8usize), cx);
        w.render_frame(cx);
        let row = code.read(cx).row_bounds(8).unwrap();
        let run = w.find(("raw-run", 8usize));
        assert!(run.visible());
        assert!(row.contains(&run.bounds().center()));
        let hit = code.read(cx).hit_test(run.bounds().center()).unwrap();
        assert_eq!(hit.row, Some(8));
        assert!(matches!(
            hit.area,
            InputHitArea::Gutter {
                column: Some(GutterColumn::LineNumbers),
                ..
            }
        ));
        assert!(!w.try_find(("raw-run", 1usize)).is_some_and(|b| b.visible()));
        w.hover("filter", cx);
        w.render_frame(cx);
        assert!(!w.try_find(("raw-run", 8usize)).is_some_and(|b| b.visible()));
        code.update(cx, |state, cx| {
            state.replace_all(format!("{}{}", "# note\n".repeat(60), source), w, cx);
            state.focus(w, cx);
        });
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.press("secondary-end", cx);
        w.render_frame(cx);
        assert!(w.try_find(("raw-method", 8usize)).is_none());
        w.hover(("raw-method", 68usize), cx);
        w.render_frame(cx);
        let super::Document::File(code) = &ui.read(cx).tabs[0].document else {
            panic!()
        };
        let button = w.find(("raw-run", 68usize));
        assert!(button.visible());
        assert_eq!(
            code.read(cx)
                .hit_test(button.bounds().center())
                .unwrap()
                .row,
            Some(68)
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn run_hovered_file_opens_once_and_executes_the_whole_file(cx: &mut TestAppContext) {
    if hurlui_core::runner::locate("hurl", "").is_none() {
        eprintln!("hurl not found: skipping HTTP test");
        return;
    }
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.hurl");
    let base = format!("http://{}", server.server_addr());
    fs::write(
        &path,
        format!("GET {base}/one\nHTTP 200\n\nGET {base}/two\nHTTP 200\n"),
    )
    .unwrap();
    fs::write(dir.path().join("b.hurl"), format!("GET {base}/other\n")).unwrap();
    let mut settings = Settings::default();
    settings
        .collections
        .push(dir.path().to_str().unwrap().into());
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| w.click(("file", 2usize), cx))
        .unwrap();
    cx.run_until_parked();
    let http = std::thread::spawn(move || {
        for path in [
            "/one",
            "/two",
            "/one",
            "/two",
            "/two",
            "/two",
            "/two-edited",
        ] {
            let request = server
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap()
                .expect("no request");
            assert_eq!(request.url(), path);
            request
                .respond(tiny_http::Response::from_string("ok"))
                .unwrap();
        }
    });
    for _ in 0..2 {
        cx.update_window(handle.into(), |_, w, cx| {
            w.render_frame(cx);
            w.click(("tab", 0usize), cx);
            w.hover(("file", 1usize), cx);
            w.click(("runner", 1usize), cx);
            w.click(("runner", 1usize), cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(handle.into(), |_, w, cx| {
            w.render_frame(cx);
            w.click(("response", 5usize), cx);
            let ui = ui.read(cx);
            assert_eq!(ui.tabs.len(), 2);
            assert_eq!(ui.active, 1);
            assert!(ui.tabs[0].results.reports.is_empty());
            assert_eq!(ui.tabs[1].path, path.to_str().unwrap());
            assert_eq!(ui.tabs[1].results.timeline.rows.len(), 2);
            assert_eq!(ui.tabs[1].results.reports[&0]["success"], true);
            assert!(!ui.settings.expanded.contains_key(path.to_str().unwrap()));
        })
        .unwrap();
    }
    cx.update_window(handle.into(), |_, w, cx| {
        w.hover(("raw-method", 3usize), cx);
        w.click(("raw-run", 3usize), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        let workspace = ui.read(cx);
        assert_eq!(workspace.active, 2);
        assert_eq!(workspace.tabs[2].form().unwrap().entry.index, 2);
        assert_eq!(workspace.tabs[2].results.reports[&0]["success"], true);
        assert!(workspace.tabs[1].assist.is_none());
        w.click(("tab", 1usize), cx);
        w.click("clear-results", cx);
        assert!(w.find("raw-editor").visible());
        assert!(w.try_find(("tab-status", 1usize)).is_none());
        assert!(w.try_find("result-banner").is_none());
        w.click("tree-view", cx);
        w.press("down", cx);
        w.press("down", cx);
        w.press("enter", cx);
        w.render_frame(cx);
        w.hover(("file", 3usize), cx);
        w.click(("runner", 3usize), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(w.find("url").value(), Some(format!("{base}/two").as_str()));
        w.click(("response", 5usize), cx);
        let ui = ui.read(cx);
        assert_eq!(ui.tabs.len(), 3);
        assert_eq!(ui.tabs[ui.active].results.timeline.rows.len(), 1);
        assert_eq!(ui.tabs[ui.active].results.reports[&0]["success"], true);
        w.click("url", cx);
        w.press("end", cx);
        w.input("-edited", cx);
        w.click("clear-results", cx);
        assert_eq!(
            w.find("url").value(),
            Some(format!("{base}/two-edited").as_str())
        );
        assert!(w.try_find("result-banner").is_none());
        assert!(w.try_find(("tab-status", 2usize)).is_none());
        assert_eq!(w.find("clear-results").disabled(), Some(true));
    })
    .unwrap();
    cx.update_window(handle.into(), |_, w, cx| {
        assert!(!fs::read_to_string(&path).unwrap().contains("-edited"));
        w.click("run", cx);
        assert!(fs::read_to_string(&path).unwrap().contains("/two-edited"));
    })
    .unwrap();
    cx.run_until_parked();
    http.join().unwrap();
}

#[gpui_kit::test]
fn folder_run_uses_filtered_files_regardless_of_view_and_keeps_chained_requests(
    cx: &mut TestAppContext,
) {
    if hurlui_core::runner::locate("hurl", "").is_none() {
        eprintln!("hurl not found: skipping HTTP test");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let address = server.server_addr();
    for name in ["users", "users-old"] {
        let folder = dir.path().join(name);
        fs::create_dir(&folder).unwrap();
        fs::write(
            folder.join("list.hurl"),
            format!("GET http://{address}/{name}/first\n\nGET http://{address}/{name}/last\n"),
        )
        .unwrap();
    }
    let mut settings = Settings::default();
    settings
        .collections
        .push(dir.path().to_str().unwrap().into());
    settings.hide_files = true;
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.click(("file", 0usize), cx);
        assert_eq!(w.find("runner-sequential").selected(), Some(true));
        w.click("runner-parallel", cx);
        assert!(!ui.read(cx).has_runs());
        w.click("filter", cx);
        w.input("^USERS$", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(w.find("filter").value(), Some("^USERS$"));
        assert!(ui.read(cx).tabs[0].results.files.is_empty());
        w.click("filter-regex", cx);
        w.render_frame(cx);
        assert_eq!(ui.read(cx).rows.len(), 2);
        assert_eq!(ui.read(cx).tabs[0].results.files, ["users/list.hurl"]);
        w.press("secondary-a", cx);
        w.input("[", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert!(w.find("filter-error").visible());
        ui.update(cx, |ui, cx| {
            assert!(ui.run(w, cx).unwrap_err().contains("Invalid filter"));
            assert!(!ui.has_runs());
        });
        w.press("secondary-a", cx);
        w.input("/users/last$", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert!(w.try_find("filter-error").is_none());
        assert_eq!(ui.read(cx).tabs[0].results.files, ["users/list.hurl"]);
    })
    .unwrap();
    let http = std::thread::spawn(move || {
        for path in ["/users/first", "/users/last"] {
            let request = server
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap()
                .unwrap();
            assert_eq!(request.url(), path);
            request.respond(tiny_http::Response::empty(200)).unwrap();
        }
    });
    cx.update_window(handle.into(), |_, w, cx| {
        w.hover(("file", 0usize), cx);
        w.click(("runner", 0usize), cx);
        assert_eq!(w.find("runner-sequential").selected(), Some(true));
        assert_eq!(ui.read(cx).tabs[0].results.files, ["users/list.hurl"]);
        w.click("filter", cx);
        w.press("secondary-a", cx);
        w.press("backspace", cx);
    })
    .unwrap();
    cx.run_until_parked();
    http.join().unwrap();
    cx.read(|cx| {
        let results = &ui.read(cx).tabs[0].results;
        assert_eq!(results.files, ["users/list.hurl"]);
        assert_eq!(results.passed, 1);
        assert_eq!(results.test_status(), Some((true, "2 tests passed".into())));
    });
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        w.click("runner-parallel", cx);
        w.click("clear-results", cx);
        assert_eq!(w.find("runner-parallel").selected(), Some(true));
        assert!(w.try_find("result-banner").is_none());
        assert!(w.try_find(("tab-status", 0usize)).is_none());
        assert_eq!(ui.read(cx).tabs[0].results.files.len(), 2);
        for i in 0..2usize {
            assert!(
                w.find(("folder-file", i))
                    .label()
                    .unwrap()
                    .ends_with(": Ready")
            );
            assert!(w.try_find(("file-result-marker", i)).is_none());
        }
    })
    .unwrap();
}

#[gpui_kit::test]
fn hold_folder_run_chooses_mode_without_starting_the_default(cx: &mut TestAppContext) {
    if hurlui_core::runner::locate("hurl", "").is_none() {
        eprintln!("hurl not found: skipping HTTP test");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("api");
    fs::create_dir_all(folder.join("nested")).unwrap();
    fs::write(folder.join("api.options"), "--jobs 2\n").unwrap();
    for path in ["a.hurl", "b.hurl", "nested/c.hurl"] {
        fs::write(folder.join(path), "GET http://127.0.0.1:0/never\n").unwrap();
    }
    fs::write(
        folder.join("excluded.hurl"),
        "GET http://127.0.0.1:0/other\n",
    )
    .unwrap();
    let mut settings = Settings::default();
    settings
        .collections
        .push(dir.path().to_str().unwrap().into());
    settings.prefs.options.insert("jobs".into(), 1.into());
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.click("filter", cx);
        w.input("never", cx);
    })
    .unwrap();
    cx.run_until_parked();
    for action in ["dismiss", "run-parallel", "run-sequential"] {
        let position = cx
            .update_window(handle.into(), |_, w, cx| {
                w.hover(("file", 1usize), cx);
                w.hover(("runner", 1usize), cx);
                let position = w.find(("runner", 1usize)).bounds().center();
                w.pointer_down(position, MouseButton::Left, cx);
                position
            })
            .unwrap();
        advance(cx, 499);
        cx.update_window(handle.into(), |_, w, cx| {
            w.render_frame(cx);
            assert!(w.try_find("run-parallel").is_none());
        })
        .unwrap();
        advance(cx, 1);
        cx.update_window(handle.into(), |_, w, cx| {
            w.render_frame(cx);
            let sequential = w.find("run-sequential").bounds();
            let parallel = w.find("run-parallel").bounds();
            assert!(sequential.right() <= parallel.left() && parallel.bottom() < position.y);
            w.pointer_up(position, MouseButton::Left, cx);
            assert!(!ui.read(cx).has_runs());
            if action == "dismiss" {
                w.press("escape", cx);
                assert!(ui.read(cx).tabs.is_empty());
            } else {
                w.click(action, cx);
                let tab = &ui.read(cx).tabs[0];
                assert_eq!(tab.results.files.len(), 3);
                let count = if action == "run-parallel" { 2 } else { 1 };
                assert_eq!(w.find("runner-parallel").selected(), Some(count == 2));
                assert_eq!(w.find("runner-sequential").selected(), Some(count == 1));
                assert_eq!(tab.running.as_ref().unwrap().active.len(), count);
                for i in 0..3usize {
                    let status = if i < count { "Running" } else { "Queued" };
                    assert!(
                        w.find(("folder-file", i))
                            .label()
                            .unwrap()
                            .ends_with(status)
                    );
                }
                w.click("stop", cx);
            }
            w.render_frame(cx);
            assert!(w.try_find("run-parallel").is_none());
        })
        .unwrap();
        cx.run_until_parked();
        if action != "dismiss" {
            cx.read(|cx| {
                let ui = ui.read(cx);
                assert!(!ui.has_runs());
                let reports = &ui.tabs[0].results.reports;
                assert_eq!(reports.len(), if action == "run-parallel" { 2 } else { 1 });
                assert!(reports.values().all(|report| report["cancelled"] == true));
            });
        }
    }
    for (action, count) in [("runner-parallel", 2), ("runner-sequential", 1)] {
        cx.update_window(handle.into(), |_, w, cx| {
            let reports = ui.read(cx).tabs[0].results.reports.len();
            w.click(action, cx);
            assert_eq!(w.find(action).selected(), Some(true));
            assert!(!ui.read(cx).has_runs());
            assert_eq!(ui.read(cx).tabs[0].results.reports.len(), reports);
            w.click("run", cx);
            let tab = &ui.read(cx).tabs[0];
            assert_eq!(tab.running.as_ref().unwrap().active.len(), count);
            assert_eq!(tab.results.files.len(), 3);
            assert_eq!(w.find("runner-parallel").disabled(), Some(true));
            assert_eq!(w.find("runner-sequential").disabled(), Some(true));
            w.click("stop", cx);
        })
        .unwrap();
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn runner_separates_empty_files_and_clears_only_one_result(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("list.hurl"), "GET https://example.org\n").unwrap();
    fs::create_dir(root.join("api")).unwrap();
    fs::write(root.join("api/empty.hurl"), "# no requests\n").unwrap();
    fs::write(root.join("api/error.hurl"), "invalid\n").unwrap();
    let mut settings = Settings::default();
    settings.collections.push(root.display().to_string());
    settings.save(root).unwrap();
    let (handle, ui) = mount(root, cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.click(("file", 0usize), cx);
        ui.update(cx, |ui, cx| {
            let tab = &mut ui.tabs[0];
            assert_eq!(tab.results.files, ["list.hurl", "api/empty.hurl", "api/error.hurl"]);
            for (i, entries) in [
                serde_json::json!([{"index":1,"calls":[{"request":{"method":"GET","url":"https://example.org"},"response":{"status":200}}]}]),
                serde_json::json!([]),
                serde_json::json!([]),
            ].into_iter().enumerate() {
                tab.results.insert(i, serde_json::json!({
                    "success": i != 2, "cancelled": false, "durationMs": 3, "entries": entries
                }), w, cx);
            }
            tab.save_run(root).unwrap();
            cx.notify();
        });
        w.render_frame(cx);
        let results = &ui.read(cx).tabs[0].results;
        assert_eq!((results.passed, results.failed, results.no_entry), (1, 1, 1));
        assert!(!results.folder_summary().contains("Stopped"));
        assert_eq!(w.find(("folder-file", 1usize)).label(), Some("api/empty.hurl: (no entry)"));
        assert_eq!(w.find(("folder-file", 2usize)).label(), Some("api/error.hurl: Failed"));
        assert!(w.try_find(("file-result-marker", 1usize)).is_none());
        w.click(("runner-path", 1usize), cx);
        assert_eq!(w.find("result-banner").label(), Some("Passed"));
        w.hover(("folder-file", 0usize), cx);
        w.render_frame(cx);
        assert_eq!(w.find(("folder-open-file", 0usize)).label(), Some("Open file in tab"));
        w.click(("folder-open-file", 0usize), cx);
    }).unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        let state = ui.read(cx);
        assert!(matches!(
            state.tabs[state.active].document,
            super::Document::File(_)
        ));
        assert_eq!(state.tabs[0].results.selected, Some(1));
        w.click(("tab", 0usize), cx);
        w.click(("clear-folder-file", 0usize), cx);
        w.render_frame(cx);
        assert_eq!(
            w.find(("folder-file", 0usize)).label(),
            Some("list.hurl: Ready")
        );
        assert!(w.try_find(("clear-folder-file", 0usize)).is_none());
        assert_eq!(w.find("result-banner").label(), Some("Passed"));
        assert!(
            ui.read(cx).tabs[0].results.folder_rows[1]
                .request
                .as_ref()
                .unwrap()
                .exchange
                .is_none()
        );
    })
    .unwrap();
    cx.run_until_parked();
    fs::remove_file(root.join("api/empty.hurl")).unwrap();
    let (handle, ui) = mount(root, cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        let results = &ui.read(cx).tabs[0].results;
        assert_eq!(
            (results.passed, results.failed, results.no_entry),
            (0, 1, 1)
        );
        assert_eq!(results.selected, Some(1));
        assert_eq!(results.reports.len(), 2);
        assert_eq!(
            w.find(("folder-file", 0usize)).label(),
            Some("list.hurl: Ready")
        );
        w.click(("clear-folder-file", 1usize), cx);
        w.render_frame(cx);
        assert!(w.try_find("result-banner").is_none());
        assert_eq!(ui.read(cx).tabs[0].results.files.len(), 2);
        assert_eq!(
            w.find(("folder-file", 1usize)).label(),
            Some("api/error.hurl: Failed")
        );
    })
    .unwrap();
    cx.run_until_parked();
    let (handle, ui) = mount(root, cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(
            w.find(("folder-file", 0usize)).label(),
            Some("list.hurl: Ready")
        );
        w.click(("runner-path", 1usize), cx);
        assert_eq!(w.find("result-banner").label(), Some("Failed"));
        w.click(("clear-folder-file", 1usize), cx);
        w.render_frame(cx);
        assert!(w.try_find("result-banner").is_none());
        assert_eq!(
            w.find(("folder-file", 1usize)).label(),
            Some("api/error.hurl: Ready")
        );
        assert!(ui.read(cx).tabs[0].saved_run.is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn folder_results_follow_file_order_when_jobs_finish_out_of_order(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.click("preferences", cx);
        let complete = |i, w: &mut gpui_kit::Window, cx: &mut gpui_kit::App| {
            ui.update(cx, |ui, cx| {
                let tab = &mut ui.tabs[0];
                if tab.results.files.is_empty() {
                    tab.document = super::Document::Runner;
                    tab.results.files = vec!["a.hurl".into(), "b.hurl".into(), "c.hurl".into()];
                }
                let report = serde_json::json!({"success":true, "entries":[{"calls":[{
                    "response":{"body":{"text":format!("file {i}")}}
                }]}]});
                tab.results.insert(i, report, w, cx);
                cx.notify();
            });
            w.render_frame(cx);
        };
        complete(2, w, cx);
        complete(0, w, cx);
        assert!(w.try_find(("tab-status", 0usize)).is_none());
        let left = w.find("response-panel").bounds().left();
        w.double_click("fit-side-by-side", cx);
        w.render_frame(cx);
        assert!(w.find("response-panel").bounds().left() < left);
        w.click("layout", cx);
        w.render_frame(cx);
        w.double_click("fit-stacked", cx);
        w.render_frame(cx);
        let last = w.find(("folder-method", 3usize)).bounds();
        let bottom = w.find("response-panel").bounds().top();
        assert!(
            (bottom - last.bottom() - px(12.)).abs() <= px(1.),
            "{last:?}, {bottom:?}"
        );
        w.click("layout", cx);
        w.render_frame(cx);
        assert_eq!(w.find(("folder-file", 2usize)).selected(), Some(true));
        w.click("Previous", cx);
        assert_eq!(w.find(("folder-file", 0usize)).selected(), Some(true));
        w.click("Next", cx);
        assert_eq!(w.find(("folder-file", 2usize)).selected(), Some(true));
        complete(1, w, cx);
        assert_eq!(
            w.find(("tab-status", 0usize)).label(),
            Some("3 tests passed")
        );
        w.click("Previous", cx);
        let results = &ui.read(cx).tabs[0].results;
        assert_eq!(
            results.output.as_ref().unwrap().read(cx).value().as_ref(),
            "file 1"
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn run_hovered_folder_and_inspect_all_files(cx: &mut TestAppContext) {
    if hurlui_core::runner::locate("hurl", "").is_none() {
        eprintln!("hurl not found: skipping HTTP test");
        return;
    }
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("api");
    fs::create_dir_all(folder.join("nested")).unwrap();
    let address = server.server_addr();
    let source = format!(
        "POST http://{address}/create\nHTTP 200\n\nGET http://{address}/first\nHTTP 200\n[Asserts]\n{}status == 201\n",
        "# comment\n".repeat(60)
    );
    let assertion = source.lines().count() - 1;
    fs::write(folder.join("list.hurl"), source).unwrap();
    for (file, path, status) in [
        ("api/nested/list.hurl", "second", 200),
        ("outside.hurl", "outside", 200),
    ] {
        fs::write(
            dir.path().join(file),
            format!(
                "GET http://{}/{path}\nHTTP {status}\n",
                server.server_addr()
            ),
        )
        .unwrap();
    }
    let mut settings = Settings::default();
    settings
        .collections
        .push(dir.path().to_str().unwrap().into());
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    let http = std::thread::spawn(move || {
        for path in ["/create", "/first", "/second"] {
            let request = server
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap()
                .expect("no request");
            assert_eq!(request.url(), path);
            request
                .respond(
                    tiny_http::Response::from_string(format!(r#"{{"path":"{path}"}}"#))
                        .with_header(tiny_http::Header::from_bytes("X-Path", path).unwrap()),
                )
                .unwrap();
        }
    });
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(w.find(("file", 1usize)).label(), Some("outside.hurl"));
        w.hover(("file", 2usize), cx);
        w.click(("hover-name", 2usize), cx);
        w.render_frame(cx);
        assert_eq!(
            w.find(("folder-file", 0usize)).label(),
            Some("list.hurl: Ready")
        );
        assert_eq!(
            w.find(("folder-file", 1usize)).label(),
            Some("nested/list.hurl: Ready")
        );
        assert_eq!(
            w.find(("folder-method", 1usize)).label().unwrap(),
            format!("POST http://{address}/create")
        );
        assert_eq!(
            w.find(("folder-method", 2usize)).label().unwrap(),
            format!("GET http://{address}/first")
        );
        w.click(("folder-method", 1usize), cx);
        assert!(!ui.read(cx).has_runs());
        let label = w.find(("folder-label", 2usize)).bounds();
        assert!(
            !w.try_find(("folder-open", 2usize))
                .is_some_and(|b| b.visible())
        );
        w.hover(("folder-method", 2usize), cx);
        w.render_frame(cx);
        let open = w.find(("folder-open", 2usize));
        assert!(open.visible());
        assert_eq!(open.label(), Some("Open request in tab"));
        assert_eq!(w.find(("folder-label", 2usize)).bounds(), label);
        assert!(open.bounds().left() >= label.right());
        assert!(
            !w.try_find(("folder-open", 1usize))
                .is_some_and(|b| b.visible())
        );
        w.click(("folder-open", 2usize), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(
            w.find("url").value().unwrap(),
            format!("http://{address}/first")
        );
        assert!(!ui.read(cx).has_runs());
        w.click("close-tab", cx);
        w.hover(("file", 2usize), cx);
        w.click(("runner", 2usize), cx);
        w.render_frame(cx);
        assert_eq!(ui.read(cx).tabs.len(), 1);
        assert_eq!(
            w.find(("folder-file", 0usize)).label(),
            Some("list.hurl: Running")
        );
        assert_eq!(
            w.find(("folder-file", 1usize)).label(),
            Some("nested/list.hurl: Queued")
        );
        assert!(w.try_find(("file-result-marker", 0usize)).is_none());
        assert!(w.try_find(("file-result-marker", 1usize)).is_none());
    })
    .unwrap();
    cx.run_until_parked();
    http.join().unwrap();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        let tab = &ui.read(cx).tabs[0];
        assert_eq!(tab.results.reports.len(), 2);
        assert_eq!((tab.results.passed, tab.results.failed), (1, 1));
        assert_eq!(
            w.find(("folder-file", 0usize)).label(),
            Some("list.hurl: Failed")
        );
        assert_eq!(
            w.find(("folder-file", 1usize)).label(),
            Some("nested/list.hurl: Passed")
        );
        for i in 0..2usize {
            let marker = w.find(("file-result-marker", i));
            assert!(marker.visible());
            assert!(marker.bounds().right() < w.find(("file-status", i)).bounds().left());
        }
        assert_eq!(w.find("result-banner").label(), Some("Failed"));
        assert_eq!(w.find(("response", 1usize)).selected(), Some(true));
        w.click(("response", 6usize), cx);
        let trace = ui.read(cx).tabs[0]
            .results
            .output
            .as_ref()
            .unwrap()
            .read(cx)
            .value();
        assert!(trace.contains("error:") && !trace.contains('\x1b'));
        w.click(("response", 1usize), cx);
        assert!(w.find(("json-node", 1usize)).visible());
        w.click(("response", 4usize), cx);
        assert!(
            ui.read(cx).tabs[0]
                .results
                .output
                .as_ref()
                .unwrap()
                .read(cx)
                .value()
                .contains("FAIL")
        );
        assert!(w.try_find("next-call").is_none());
        w.hover(("folder-method", 1usize), cx);
        w.click(("folder-open", 1usize), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(
            w.find("url").value().unwrap(),
            format!("http://{address}/create")
        );
        w.click(("tab", 0usize), cx);
        assert_eq!(w.find(("folder-file", 0usize)).selected(), Some(true));
        assert_eq!(w.find(("response", 4usize)).selected(), Some(true));
        w.hover(("folder-method", 1usize), cx);
        w.click(("folder-open", 1usize), cx);
        assert_eq!(ui.read(cx).active, 1);
        assert_eq!(ui.read(cx).tabs.len(), 2);
        w.click("close-tab", cx);
        w.click(("folder-method", 1usize), cx);
        assert_eq!(w.find("result-banner").label(), Some("Passed"));
        assert_eq!(w.find(("response", 4usize)).selected(), Some(true));
        for (pane, expected) in [
            (2usize, "/create"),
            (3, "X-Path: /create"),
            (4, "Request #1"),
        ] {
            w.click(("response", pane), cx);
            let text = ui.read(cx).tabs[0]
                .results
                .output
                .as_ref()
                .unwrap()
                .read(cx)
                .value();
            assert!(text.contains(expected) && !text.contains("FAIL"), "{text}");
        }
        w.click(("folder-method", 2usize), cx);
        assert_eq!(w.find("result-banner").label(), Some("Failed"));
        assert_eq!(w.find(("response", 4usize)).selected(), Some(true));
        let text = ui.read(cx).tabs[0]
            .results
            .output
            .as_ref()
            .unwrap()
            .read(cx)
            .value();
        assert!(
            text.contains("Request #2") && text.contains("FAIL") && !text.contains("Request #1")
        );
        let line = *ui.read(cx).tabs[0].results.test_lines.last().unwrap();
        w.hover(("test-row", line), cx);
        w.click(("go-to-assert", line), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.simulate_next_frame(cx);
        w.render_frame(cx);
        w.simulate_next_frame(cx);
        w.render_frame(cx);
        let workspace = ui.read(cx);
        assert_eq!(workspace.active, 1);
        let tab = &workspace.tabs[1];
        let super::Document::File(code) = &tab.document else {
            panic!("expected a raw file")
        };
        let editor = code.read(cx);
        assert_eq!(editor.cursor_position().line as usize, assertion);
        assert!(
            editor
                .input_bounds()
                .contains(&editor.row_bounds(assertion).unwrap().center())
        );
        let form = tab.form().unwrap();
        assert_eq!((form.entry.index, form.section), (2, 8));
        assert_eq!(form.marked, Some(form.asserts[0].query.entity_id()));
        assert!(tab.assist.as_ref().unwrap().linked);
        w.click(("tab", 0usize), cx);
        assert_eq!(w.find(("folder-method", 2usize)).selected(), Some(true));
        assert_eq!(w.find(("response", 4usize)).selected(), Some(true));
        w.click(("runner-path", 1usize), cx);
        assert_eq!(w.find(("response", 4usize)).selected(), Some(true));
        w.click(("response", 5usize), cx);
        for (row, path) in [(1usize, "/create"), (2, "/first"), (4, "/second")] {
            w.click(("folder-method", row), cx);
            assert_eq!(w.find(("response", 5usize)).selected(), Some(true));
            assert!(
                w.find(("exchange", 0usize))
                    .label()
                    .unwrap()
                    .ends_with(path)
            );
        }
        w.click(("file", 0usize), cx);
        w.click(("file", 2usize), cx);
        w.render_frame(cx);
        assert_eq!(ui.read(cx).active, 0);
        assert_eq!(ui.read(cx).tabs[0].results.selected, Some(1));
        assert!(w.find(("exchange", 0usize)).visible());
        for (i, path) in [(0usize, "/first"), (1, "/second")] {
            w.click(("runner-path", i), cx);
            w.click(("response", 2usize), cx);
            let output = ui.read(cx).tabs[0].results.output.as_ref().unwrap();
            assert_eq!(
                output.read(cx).value().as_ref(),
                format!(r#"{{"path":"{path}"}}"#)
            );
        }
        w.click("run", cx);
        assert!(ui.read(cx).tabs[0].results.pane == crate::results::Pane::PrettyBody);
        w.click("stop", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(ui.read(cx).tabs[0].results.reports.len(), 1);
        assert_eq!(
            w.find(("folder-file", 1usize)).label(),
            Some("nested/list.hurl: Skipped")
        );
        assert!(w.try_find("result-banner").is_none());
        assert!(w.try_find(("file-result-marker", 0usize)).is_none());
        assert!(w.try_find(("file-result-marker", 1usize)).is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn preview_response_and_recover_raw_text(cx: &mut TestAppContext) {
    use crate::results::Preview;
    use serde_json::json;
    let dir = tempfile::tempdir().unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    let html =
        "<title>hidden title</title><h1>Users</h1><p>Tom &amp; Ann<script>hidden()</script></p>";
    let raw = r#"{ "my.items" : [ {"id":42} ] }"#;
    let call = |status: u16, mime: &str, text: &str| {
        json!({"response":{
            "status":status,
            "headers":[{"name":"Content-Type","value":mime}],"body":{"text":text}
        }})
    };
    cx.update_window(handle.into(), |_, w, cx| {
        w.click("preferences", cx);
        ui.update(cx, |ui, cx| {
            ui.tabs[0].document = super::Document::Runner;
            ui.tabs[0].results.insert(
                0,
                json!({"success":true,"entries":[{"calls":[
                    call(200, "application/problem+json", raw),
                    call(301, "text/html; charset=utf-8", html)
                ]}]}),
                w,
                cx,
            );
            cx.notify();
        });
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        let status = w.find("call-status");
        assert_eq!(status.label(), Some("HTTP 301"));
        assert_eq!(
            status.bounds().center().y,
            w.find("next-call").bounds().center().y
        );
        let results = &ui.read(cx).tabs[0].results;
        let Some(Preview::Html(state)) = &results.preview else {
            panic!("expected HTML")
        };
        let text = state.read(cx).rendered_text();
        assert!(
            text.as_str().contains("Tom & Ann") && !text.as_str().contains("hidden"),
            "{text:?}"
        );
        w.click(("response", 2usize), cx);
        assert_eq!(
            ui.read(cx).tabs[0]
                .results
                .output
                .as_ref()
                .unwrap()
                .read(cx)
                .value()
                .as_ref(),
            html
        );
        w.click("next-call", cx);
        assert_eq!(w.find("call-status").label(), Some("HTTP 200"));
        w.click(("response", 1usize), cx);
        let Some(Preview::Json(tree)) = &ui.read(cx).tabs[0].results.preview else {
            panic!("expected JSON")
        };
        let tree = tree.clone();
        w.click(("json-node", 2usize), cx);
        assert_eq!(
            tree.read(cx).entry(3).unwrap().item().id.as_ref(),
            "$['my.items'][0].id"
        );
        w.click(("response", 2usize), cx);
        assert_eq!(
            ui.read(cx).tabs[0]
                .results
                .output
                .as_ref()
                .unwrap()
                .read(cx)
                .value()
                .as_ref(),
            raw
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn incomplete_or_invalid_bodies_keep_their_source(cx: &mut TestAppContext) {
    use serde_json::json;
    let dir = tempfile::tempdir().unwrap();
    let (handle, _) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        let nested = "<div>".repeat(100);
        let mut results = crate::results::Results::default();
        for (mime, text, truncated, warning) in [
            ("application/json", r#"{ "ok": true }"#, true, None),
            ("application/json", "{", false, Some("Invalid JSON")),
            ("text/html", "<b>partial", true, None),
            (
                "text/html",
                &nested,
                false,
                Some("HTML preview unavailable"),
            ),
        ] {
            results.insert(
                0,
                json!({"success":true,"entries":[{"calls":[{"response":{
                    "headers":[{"name":"Content-Type","value":mime}],
                    "body":{"text":text,"truncated":truncated}
                }}]}]}),
                w,
                cx,
            );
            assert!(results.preview.is_none());
            assert_eq!(
                results.output.as_ref().unwrap().read(cx).value().as_ref(),
                text
            );
            assert_eq!(
                results
                    .notice
                    .as_deref()
                    .map(|msg| msg.split(':').next().unwrap()),
                warning
            );
        }
    })
    .unwrap();
}

#[gpui_kit::test]
fn assisted_file_links_failed_test_to_source_without_opening_a_tab(cx: &mut TestAppContext) {
    use gpui_kit::Focusable;
    if hurlui_core::runner::locate("hurl", "").is_none() {
        eprintln!("hurl not found: skipping HTTP test");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("failure.hurl");
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let source = format!(
        "GET http://{}/\n[Query]\nx: 1\nHTTP 200\n[Asserts]\n{}body contains \"missing\"\n",
        server.server_addr(),
        "# comment\n".repeat(60)
    );
    let assertion = source.lines().count() - 1;
    fs::write(&file, &source).unwrap();
    let mut settings = Settings::default();
    settings
        .collections
        .push(dir.path().to_str().unwrap().into());
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| w.click(("file", 1usize), cx))
        .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        let super::Document::File(code) = &ui.read(cx).tabs[0].document else {
            panic!()
        };
        let code = code.clone();
        let row = code.read(cx).row_bounds(0).unwrap();
        w.click_at(
            "raw-editor",
            row.center() - w.find("raw-editor").bounds().origin,
            cx,
        );
        w.render_frame(cx);
        assert!(w.find("assist-panel").visible());
        w.click("run", cx);
    })
    .unwrap();
    let http = std::thread::spawn(move || {
        server
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap()
            .unwrap()
            .respond(tiny_http::Response::from_string("ok"))
            .unwrap();
    });
    cx.run_until_parked();
    http.join().unwrap();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        w.click(("response", 4usize), cx);
        w.render_frame(cx);
        let line = *ui.read(cx).tabs[0].results.test_lines.last().unwrap();
        w.hover(("test-row", line), cx);
        w.render_frame(cx);
        w.click(("go-to-assert", line), cx);
        w.simulate_next_frame(cx);
        w.render_frame(cx);
        w.simulate_next_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        let workspace = ui.read(cx);
        assert_eq!(workspace.tabs.len(), 1);
        let tab = &workspace.tabs[workspace.active];
        let super::Document::File(code) = &tab.document else {
            panic!()
        };
        let editor = code.read(cx);
        assert!(editor.focus_handle(cx).is_focused(w));
        assert_eq!(editor.cursor_position().line as usize, assertion);
        let row = editor.row_bounds(assertion);
        assert!(
            row.is_some_and(|r| editor.input_bounds().contains(&r.center())),
            "assertion bounds: {row:?}, visible: {:?}",
            editor.visible_row_range()
        );
        let assist = tab.assist.as_ref().unwrap();
        assert_eq!((assist.line, assist.form.section), (assertion, 8));
        assert_eq!(
            tab.results.linked_test,
            Some((
                *tab.results.test_lines.last().unwrap(),
                crate::results::AssertionTarget::Source(assertion)
            ))
        );
        assert!(w.find("assist-panel").visible());
        assert_eq!(w.find(("response", 4usize)).selected(), Some(true));
        let code = code.clone();
        let width = w.find("raw-editor").bounds().size.width;
        w.click("expand-file", cx);
        w.render_frame(cx);
        assert!(w.try_find("assist-panel").is_none());
        assert!(w.try_find("response-panel").is_none());
        assert!(w.find("raw-editor").bounds().size.width > width);
        assert!(code.read(cx).focus_handle(cx).is_focused(w));
        assert_eq!(ui.read(cx).tabs.len(), 1);
        assert!(ui.read(cx).tabs[0].results.linked_test.is_none());
        w.press("end", cx);
        w.render_frame(cx);
        assert!(w.find("assist-panel").visible());
        assert!(w.find("response-panel").visible());
        assert_eq!(w.find(("response", 4usize)).selected(), Some(true));
    })
    .unwrap();
    assert_eq!(fs::read_to_string(file).unwrap(), source);
}

#[gpui_kit::test]
fn failed_request_shows_console_tail_and_links_tests_to_assertions(cx: &mut TestAppContext) {
    use gpui_kit::Focusable;
    if hurlui_core::runner::locate("hurl", "").is_none() {
        eprintln!("hurl not found: skipping HTTP test");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("failure.hurl");
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let source = format!(
        "GET http://{}/\nHTTP 200\n[Asserts]\n# comment\n{}body contains \"missing\"\n",
        server.server_addr(),
        "status == 200\n".repeat(12)
    );
    fs::write(&file, &source).unwrap();
    let mut settings = Settings::default();
    settings
        .collections
        .push(dir.path().to_str().unwrap().into());
    settings.show_requests = true;
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| w.click(("file", 2usize), cx))
        .unwrap();
    cx.run_until_parked();
    let http = std::thread::spawn(move || {
        let request = server
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap()
            .unwrap();
        let mut response = tiny_http::Response::from_string("ok");
        for i in 0..55 {
            response
                .add_header(tiny_http::Header::from_bytes(format!("X-Test-{i}"), "ok").unwrap());
        }
        request.respond(response).unwrap();
    });
    cx.update_window(handle.into(), |_, w, cx| w.click("run", cx))
        .unwrap();
    cx.run_until_parked();
    http.join().unwrap();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        let results = &ui.read(cx).tabs[0].results;
        assert_eq!(w.find(("response", 6usize)).selected(), Some(true));
        assert!(
            results.reports[&0]["stderr"]
                .as_str()
                .unwrap()
                .contains("\x1b[1;31m")
        );
        let console = results.output.as_ref().unwrap().read(cx);
        assert!(console.focus_handle(cx).is_focused(w));
        let text = console.value();
        assert!(text.contains("error:") && !text.contains('\x1b'));
        let visible = console.visible_row_range().unwrap();
        assert!(
            visible.start > 0 && visible.contains(&(text.lines().count() - 1)),
            "{visible:?} of {}",
            text.lines().count()
        );
        w.click(("response", 4usize), cx);
        w.render_frame(cx);
        let results = &ui.read(cx).tabs[0].results;
        let line = *results.test_lines.last().unwrap();
        w.hover(("test-row", line), cx);
        w.render_frame(cx);
        let arrow = w.find(("go-to-assert", line));
        assert!(arrow.visible());
        let two_digit_center = arrow.bounds().center().x;
        w.click(("go-to-assert", line), cx);
        w.render_frame(cx);
        let tab = &ui.read(cx).tabs[0];
        assert_eq!(
            tab.results.linked_test,
            Some((
                line,
                crate::results::AssertionTarget::Field(hurlui_core::hurlfile::Part::Asserts, 12)
            ))
        );
        assert_eq!(w.find(("section", 8usize)).selected(), Some(true));
        let form = tab.form().unwrap();
        assert!(
            form.scroll
                .bounds()
                .contains(&w.find(("assert-query", 12usize)).bounds().center())
        );
        assert!(
            form.asserts[12]
                .query
                .read(cx)
                .focus_handle(cx)
                .is_focused(w)
        );
        w.hover(("test-row", 1usize), cx);
        w.render_frame(cx);
        // A single digit sits farther right than the center of a two-digit number.
        assert!(w.find(("go-to-assert", 1usize)).bounds().center().x > two_digit_center);
        w.click(("go-to-assert", 1usize), cx);
        assert!(
            ui.read(cx).tabs[0]
                .form()
                .unwrap()
                .version
                .read(cx)
                .focus_handle(cx)
                .is_focused(w)
        );
        ui.update(cx, |ui, cx| {
            ui.settings.prefs.layout = "vertical".into();
            cx.notify();
        });
        w.render_frame(cx);
        w.hover(("test-row", 2usize), cx);
        w.click(("go-to-assert", 2usize), cx);
        assert!(
            ui.read(cx).tabs[0]
                .form()
                .unwrap()
                .status
                .read(cx)
                .focus_handle(cx)
                .is_focused(w)
        );
        assert!(ui.read(cx).tabs[0].results.linked_test.is_some());
        assert_eq!(w.find(("response", 4usize)).selected(), Some(true));
    })
    .unwrap();
    assert_eq!(fs::read_to_string(file).unwrap(), source);
}

#[gpui_kit::test]
fn variable_badges_follow_scope_and_open_the_matching_editor(cx: &mut TestAppContext) {
    use gpui_kit::component::WindowExt;

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_str().unwrap();
    let api = dir.path().join("api");
    fs::create_dir(&api).unwrap();
    let file = api.join("a.hurl");
    fs::write(&file, "GET https://example.org\nX-Mode: {mode}\n").unwrap();
    fs::write(dir.path().join("b.hurl"), "GET https://other.example\n").unwrap();
    let private = api.join("private.env").display().to_string();
    fs::write(&private, "mode=local\n").unwrap();
    let mut settings = Settings::default();
    settings.collections.push(root.into());
    settings.show_requests = true;
    settings.expanded.insert(api.display().to_string(), true);
    settings.expanded.insert(file.display().to_string(), true);
    settings
        .variable_files
        .insert(private.clone(), Some(api.display().to_string()));
    settings.selected_variables.push(private.clone());
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    for row in [0usize, 4, 5, 1] {
        cx.update_window(handle.into(), |_, w, cx| w.click(("file", row), cx))
            .unwrap();
        cx.run_until_parked();
    }
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(ui.read(cx).tabs.len(), 4);
        for i in 0usize..3 {
            assert!(w.find(("tab-variables", i)).visible());
            assert!(w.try_find(("tab-braces", i)).is_none());
        }
        assert!(w.try_find(("tab-variables", 3usize)).is_none());
        assert_eq!(
            w.find("select-variables").label(),
            Some("no variable files")
        );
        w.click(("tab-variables", 0usize), cx);
        assert_eq!(
            w.find(("open-tab-variable", 0usize)).label(),
            Some("1. private.env")
        );
        w.click(("open-tab-variable", 0usize), cx);
        w.render_frame(cx);
        assert_eq!(ui.read(cx).tabs[ui.read(cx).active].path, private);
        assert!(w.try_find(("open-tab-variable", 0usize)).is_none());
        assert!(w.try_find(("tab-variables", 4usize)).is_none());
        w.click(("scope-global", 0usize), cx);
        w.render_frame(cx);
        assert!(w.find(("tab-variables", 3usize)).visible());
        w.click(("scope-private", 0usize), cx);
        w.render_frame(cx);
        assert!(!w.has_active_dialog(cx));
        assert!(w.try_find(("tab-variables", 3usize)).is_none());
        assert_eq!(
            Settings::load(dir.path()).unwrap().variable_files[&private],
            Some(api.display().to_string())
        );
        w.click(("tab", 0usize), cx);
        assert_eq!(w.find("select-variables").label(), Some("private.env"));
        w.click("filter", cx);
        w.input("b.hurl", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert!(w.try_find(("tab-variables", 0usize)).is_none());
        assert!(w.find(("tab-variables", 1usize)).visible());
        w.click(("tab", 2usize), cx);
        w.click(("section", 1usize), cx);
        assert_eq!(w.find(("value", 0usize)).value(), Some("{mode}"));
        assert!(w.find(("header-braces", 0usize)).visible());
        assert!(
            w.find(("header-braces", 0usize))
                .label()
                .unwrap()
                .contains("{{name}}")
        );
        w.click(("value", 0usize), cx);
        w.press("secondary-a", cx);
        w.input("{{mode}}", cx);
        w.render_frame(cx);
        assert!(w.try_find(("header-braces", 0usize)).is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn send_with_variable_files_and_inspect_response(cx: &mut TestAppContext) {
    if hurlui_core::runner::locate("hurl", "").is_none() {
        eprintln!("hurl not found: skipping HTTP test");
        return;
    }
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_str().unwrap().to_owned();
    let file = dir.path().join("test.hurl");
    fs::write(
        dir.path().join("base.env"),
        "base=http://127.0.0.1:1\nmode=fast\nclient=test-ui\nunused=unused-value\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("local.env"),
        format!("base=http://{}\n", server.server_addr()),
    )
    .unwrap();
    fs::write(
        &file,
        "POST {{base}}/ping?mode={{mode}}\nX-Client: {{client}}\nX-Literal: {unused}\n[Cookies]\nlang: fr\n{\"id\":42}\nHTTP 200\n[Asserts]\njsonpath \"$.ok\" == true\n",
    )
    .unwrap();
    let mut settings = Settings::default();
    settings.collections.push(root.clone());
    settings
        .variable_files
        .insert(dir.path().join("local.env").display().to_string(), None);
    settings.show_requests = true;
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        w.click(("file", 2usize), cx);
    })
    .unwrap();
    cx.run_until_parked();
    let http = std::thread::spawn(move || {
        let request = server
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap()
            .expect("no request");
        assert_eq!(request.url(), "/ping?mode=fast");
        request
            .respond(
                tiny_http::Response::from_string(r#"{"ok":true}"#)
                    .with_header(
                        "Set-Cookie: first=one; HttpOnly"
                            .parse::<tiny_http::Header>()
                            .unwrap(),
                    )
                    .with_header(
                        "Set-Cookie: second=two; Secure"
                            .parse::<tiny_http::Header>()
                            .unwrap(),
                    ),
            )
            .unwrap();
    });
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(
            w.find("select-variables").label(),
            Some("no variable files")
        );
        w.click("select-variables", cx);
        for name in ["base.env", "local.env"] {
            w.click(
                gpui_kit::SharedString::from(dir.path().join(name).display().to_string()),
                cx,
            );
        }
        w.press("escape", cx);
        w.click("run", cx);
        assert!(
            ui.read(cx).tabs[0].running.is_some(),
            "{:?}",
            ui.read(cx).error
        );
    })
    .unwrap();
    cx.run_until_parked();
    http.join().unwrap();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        let results = &ui.read(cx).tabs[0].results;
        assert_eq!(
            results.reports[&0]["success"], true,
            "{}",
            results.reports[&0]["errors"]
        );
        assert!(matches!(
            results.preview,
            Some(crate::results::Preview::Json(_))
        ));
        assert_eq!(w.find("result-response").selected(), Some(true));
        assert_eq!(w.find(("response", 1usize)).selected(), Some(true));
        w.click("select-variables", cx);
        w.click("clear-variables", cx);
        w.render_frame(cx);
        assert_eq!(
            w.find("select-variables").label(),
            Some("no variable files")
        );
        assert!(
            Settings::load(dir.path())
                .unwrap()
                .selected_variables
                .is_empty()
        );
        assert!(w.try_find(("tab-variables", 0usize)).is_none());
        fs::write(dir.path().join("base.env"), "mode=changed\n").unwrap();
        let output = |cx: &gpui_kit::App| {
            ui.read(cx).tabs[0]
                .results
                .output
                .as_ref()
                .unwrap()
                .read(cx)
                .value()
                .to_string()
        };
        w.click("result-request", cx);
        assert!(w.try_find(("response", 0usize)).is_none());
        let sent = output(cx);
        assert!(sent.starts_with("POST http://127.0.0.1:"));
        assert!(sent.contains("/ping?mode=fast") && sent.contains("Host: "));
        assert!(sent.contains("X-Client: test-ui") && sent.contains("lang=fr"));
        assert!(sent.contains("X-Literal: {unused}"));
        assert!(sent.contains(r#"{"id":42}"#) && !sent.contains("Set-Cookie:"));
        assert_eq!(w.find("request-raw").selected(), Some(true));
        w.click("request-variables", cx);
        let variables = output(cx);
        assert!(
            w.find(("result-variable", 0usize))
                .label()
                .unwrap()
                .ends_with("base.env")
        );
        assert!(
            w.find(("result-variable", 1usize))
                .label()
                .unwrap()
                .ends_with("local.env")
        );
        assert_eq!(
            w.find(("result-variable-scope", 0usize)).label(),
            Some("Private")
        );
        assert!(variables.contains("base = http://127.0.0.1:"));
        assert!(variables.contains("mode = fast"));
        assert!(variables.contains("client = test-ui"));
        assert_eq!(
            w.find(("result-variable-scope", 1usize)).label(),
            Some("Global")
        );
        assert!(!variables.contains("unused") && !variables.contains("changed"));
        w.click("request-raw", cx);
        assert_eq!(output(cx), sent);
        w.click("result-response", cx);
        w.click(("response", 0usize), cx);
        let raw = output(cx);
        assert!(raw.starts_with("HTTP/1.1 200\n"));
        assert!(raw.ends_with("\n\n{\"ok\":true}"));
        assert!(raw.contains("Set-Cookie: first=one; HttpOnly\n"));
        assert!(raw.contains("Set-Cookie: second=two; Secure\n"));
        w.click(("response", 3usize), cx);
        let received = output(cx);
        assert!(!received.contains("X-Client") && !received.contains("{\"ok\""));
        assert_eq!(received.matches("Set-Cookie:").count(), 2);
        w.click(("response", 1usize), cx);
        w.click("Formatted", cx);
        assert_eq!(
            ui.read(cx).tabs[0]
                .results
                .output
                .as_ref()
                .unwrap()
                .read(cx)
                .value()
                .as_ref(),
            "{\n  \"ok\": true\n}"
        );
        w.click(("response", 5usize), cx);
        let results = &ui.read(cx).tabs[0].results;
        assert!(results.calls().next().unwrap()["timings"]["total"].is_u64());
        w.click(("response", 4usize), cx);
        let results = &ui.read(cx).tabs[0].results;
        let output = results.output.as_ref().unwrap().read(cx).value();
        assert!(
            output.contains("PASS") && output.contains("$.ok"),
            "{output}"
        );
        w.click("result-request", cx);
        w.click("request-variables", cx);
        w.click(("result-variable", 1usize), cx);
        w.render_frame(cx);
        assert!(
            ui.read(cx).tabs[ui.read(cx).active]
                .path
                .ends_with("local.env")
        );
        assert_eq!(w.find(("name", 0usize)).value(), Some("base"));
    })
    .unwrap();
}

#[gpui_kit::test]
fn tab_status_has_a_neutral_gap_and_cancels_a_short_or_interrupted_hold(cx: &mut TestAppContext) {
    use gpui_kit::{CursorStyle, point};

    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("list.hurl"), "GET https://example.org\n").unwrap();
    let mut settings = Settings::default();
    settings.collections.push(dir.path().display().to_string());
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| w.click(("file", 1usize), cx))
        .unwrap();
    cx.run_until_parked();
    let (title, gap, spot) = cx
        .update_window(handle.into(), |_, w, cx| {
            ui.update(cx, |ui, cx| {
                ui.tabs[0].results.insert(
                    0,
                    serde_json::json!({
                        "success":true, "entries":[{"failed":false}]
                    }),
                    w,
                    cx,
                );
                cx.notify();
            });
            w.render_frame(cx);
            let title = w.find(("tab-title", 0usize)).bounds();
            let button = w.find(("tab", 0usize)).bounds();
            let dot = w.find(("tab-status", 0usize)).bounds();
            assert!(dot.left() - button.right() >= px(5.));
            (
                title.center(),
                point((button.right() + dot.left()) / 2., dot.center().y),
                dot.center(),
            )
        })
        .unwrap();
    for (pos, style) in [
        (title, CursorStyle::PointingHand),
        (gap, CursorStyle::Arrow),
        (spot, CursorStyle::PointingHand),
    ] {
        cx.update_window(handle.into(), |_, w, cx| {
            w.pointer_move(pos, None, cx);
            w.render_frame(cx);
        })
        .unwrap();
        cx.read(|app| {
            assert_eq!(
                app.debug_state()["windows"][0]["cursor_style"],
                serde_json::json!(style)
            );
        });
    }
    for leave in [false, true] {
        cx.update_window(handle.into(), |_, w, cx| {
            w.pointer_down(spot, MouseButton::Left, cx);
        })
        .unwrap();
        advance(cx, 499);
        cx.update_window(handle.into(), |_, w, cx| {
            if leave {
                w.pointer_move(gap, Some(MouseButton::Left), cx);
                w.pointer_move(spot, Some(MouseButton::Left), cx);
            } else {
                w.pointer_up(spot, MouseButton::Left, cx);
            }
        })
        .unwrap();
        advance(cx, 100);
        cx.update_window(handle.into(), |_, w, cx| {
            if leave {
                w.pointer_up(spot, MouseButton::Left, cx);
            }
            w.render_frame(cx);
            assert!(w.find(("tab-status", 0usize)).visible());
        })
        .unwrap();
    }
}

#[gpui_kit::test]
fn restore_last_run_per_tab_without_replay(cx: &mut TestAppContext) {
    if hurlui_core::runner::locate("hurl", "").is_none() {
        eprintln!("hurl not found: skipping HTTP test");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("collection");
    fs::create_dir(&root).unwrap();
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let address = server.server_addr();
    fs::write(
        root.join("a.hurl"),
        format!("# source-only comment\nGET http://{address}/a\nHTTP 200\n"),
    )
    .unwrap();
    fs::write(
        root.join("b.hurl"),
        format!("GET http://{address}/b\nHTTP 200\n[Captures]\ntoken: header \"X-Token\" redact\n[Asserts]\nstatus == 201\n"),
    )
    .unwrap();
    let mut settings = Settings::default();
    settings.collections.push(root.to_str().unwrap().into());
    settings.show_requests = true;
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    let http = std::thread::spawn(move || {
        for i in 0..5 {
            let request = server
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap()
                .expect("missing request");
            let response = if request.url() == "/b" {
                tiny_http::Response::from_string("private-token")
                    .with_header(tiny_http::Header::from_bytes("X-Token", "private-token").unwrap())
            } else {
                tiny_http::Response::from_string(format!("response-{i}"))
            };
            request.respond(response).unwrap();
        }
    });
    for row in [1, 2, 0, 1] {
        cx.update_window(handle.into(), |_, w, cx| {
            ui.update(cx, |ui, cx| {
                let row = ui.rows[row].clone();
                ui.run_from_tree(&row, super::RunMode::Parallel, w, cx)
                    .unwrap();
                cx.notify();
            });
        })
        .unwrap();
        cx.run_until_parked();
    }
    http.join().unwrap();
    let expected = cx.read(|cx| {
        let ui = ui.read(cx);
        assert!(ui.error.is_none(), "{:?}", ui.error);
        assert_eq!(ui.tabs.len(), 3);
        ui.tabs
            .iter()
            .map(|tab| tab.results.reports.clone())
            .collect::<Vec<_>>()
    });
    let state = fs::read_to_string(dir.path().join("state.json")).unwrap();
    assert!(!state.contains("response-") && !state.contains("private-token"));
    let runs = dir.path().join("runs");
    assert_eq!(fs::read_dir(&runs).unwrap().count(), 4);
    for entry in fs::read_dir(&runs).unwrap() {
        let entry = entry.unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(entry.metadata().unwrap().permissions().mode() & 0o077, 0);
        }
        let text = fs::read_to_string(entry.path()).unwrap();
        assert!(!text.contains("source-only comment") && !text.contains("private-token"));
    }
    fs::write(root.join("c.hurl"), "GET https://example.org/new\n").unwrap();
    let (next, restored) = mount(dir.path(), cx);
    cx.update_window(next.into(), |_, w, cx| {
        w.render_frame(cx);
        for (i, hint) in ["1 test passed", "1 test passed", "1 test failed"]
            .into_iter()
            .enumerate()
        {
            let status = w.find(("tab-status", i));
            assert_eq!(status.label(), Some(hint));
            let title = w.find(("tab-title", i)).bounds();
            let dot = status.bounds();
            assert!((px(5.)..=px(9.)).contains(&(dot.left() - title.right())));
            assert!((dot.center().y - title.center().y).abs() <= px(1.));
            if i == restored.read(cx).active {
                let tab = w.find(("tab-strip", i)).bounds();
                let close = w.find("close-tab").bounds();
                assert!(close.left() > dot.right());
                for inset in [close.top() - tab.top(), tab.right() - close.right()] {
                    assert!((px(1.)..=px(4.)).contains(&inset), "{tab:?}, {close:?}");
                }
            }
        }
        let ui = restored.read(cx);
        assert!(ui.error.is_none(), "{:?}", ui.error);
        assert!(!ui.has_runs());
        assert_eq!(ui.tabs.len(), 3);
        for (tab, reports) in ui.tabs.iter().zip(expected) {
            assert_eq!(tab.results.reports, reports);
        }
        for (tab, body) in ui.tabs.iter().zip(["response-4", "response-1"]) {
            let output = tab.results.output.as_ref().unwrap().read(cx);
            assert_eq!(output.value().as_ref(), body);
        }
        let runner = &ui.tabs[2].results;
        assert_eq!(runner.files, ["a.hurl", "b.hurl"]);
        assert_eq!((runner.passed, runner.failed), (1, 1));
        assert_eq!(runner.folder_rows.len(), 4);
        assert!(ui.tabs[2].run_mode == super::RunMode::Parallel);
        w.press("secondary-w", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(fs::read_dir(&runs).unwrap().count(), 3);
    let (handle, reopened) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        let ui = reopened.read(cx);
        assert_eq!(ui.tabs.len(), 2);
        assert_eq!(ui.tabs[0].results.reports.len(), 1);
        assert_eq!(ui.tabs[1].results.reports.len(), 2);
        w.click(("tab", 0usize), cx);
        w.click(("tab-status", 1usize), cx);
    })
    .unwrap();
    advance(cx, 600);
    for i in [1usize, 0] {
        let spot = cx
            .update_window(handle.into(), |_, w, cx| {
                w.render_frame(cx);
                let spot = w.find(("tab-status", i)).bounds().center();
                w.pointer_down(spot, MouseButton::Left, cx);
                w.pointer_move(
                    spot + gpui_kit::point(px(1.), px(0.)),
                    Some(MouseButton::Left),
                    cx,
                );
                spot
            })
            .unwrap();
        advance(cx, 499);
        assert!(cx.read(|cx| !reopened.read(cx).tabs[i].results.reports.is_empty()));
        advance(cx, 1);
        cx.update_window(handle.into(), |_, w, cx| {
            w.render_frame(cx);
            assert!(w.try_find(("tab-status", i)).is_none());
            w.pointer_up(spot, MouseButton::Left, cx);
            assert_eq!(reopened.read(cx).active, 0);
            if i == 1 {
                assert_eq!(w.find("result-banner").label(), Some("Passed"));
                assert_eq!(reopened.read(cx).tabs[1].results.files.len(), 3);
            }
        })
        .unwrap();
    }
    cx.update_window(handle.into(), |_, w, cx| {
        assert_eq!(reopened.read(cx).active, 0);
        assert!(w.try_find("result-banner").is_none());
        assert!(w.find("url").visible());
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(fs::read_dir(&runs).unwrap().count(), 0);
    let (_, cleared) = mount(dir.path(), cx);
    cx.read(|cx| {
        let ui = cleared.read(cx);
        assert_eq!(ui.tabs.len(), 2);
        assert!(ui.tabs.iter().all(|tab| tab.results.reports.is_empty()));
    });
}

#[gpui_kit::test]
fn restore_last_run_ignores_partial_cancelled_and_invalid_data(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("a.hurl"), "GET https://example.org\n").unwrap();
    let mut settings = Settings::default();
    settings
        .collections
        .push(dir.path().to_str().unwrap().into());
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        ui.update(cx, |ui, cx| {
            ui.preview_runner(&ui.rows[0].clone());
            let tab = &mut ui.tabs[0];
            let report = serde_json::json!({
                "success": false, "cancelled": false, "durationMs": 1,
                "entries": [], "errors": "completed failure"
            });
            tab.results.insert(0, report, w, cx);
            tab.save_run(dir.path()).unwrap();
            cx.notify();
        });
    })
    .unwrap();
    cx.run_until_parked();
    let file = cx
        .update_window(handle.into(), |_, w, cx| {
            ui.update(cx, |ui, cx| {
                let tab = &mut ui.tabs[0];
                let id = tab.saved_run.unwrap();
                tab.results.files.push("queued.hurl".into());
                tab.results.reports.get_mut(&0).unwrap()["errors"] = "in progress".into();
                tab.save_run(dir.path()).unwrap();
                tab.results.files.pop();
                tab.results.reports.get_mut(&0).unwrap()["cancelled"] = true.into();
                tab.save_run(dir.path()).unwrap();
                tab.results
                    .insert(0, serde_json::json!({"errors": "launch error"}), w, cx);
                tab.save_run(dir.path()).unwrap();
                cx.notify();
                dir.path().join(format!("runs/{id}.json"))
            })
        })
        .unwrap();
    cx.run_until_parked();
    let (_, restored) = mount(dir.path(), cx);
    cx.read(|cx| {
        let ui = restored.read(cx);
        assert_eq!(
            ui.tabs[0].results.reports[&0]["errors"],
            "completed failure"
        );
        assert!(!ui.has_runs());
    });
    let snapshot: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    let index = super::runs::Index::load(dir.path()).unwrap();
    let tab = &Settings::load(dir.path()).unwrap().open_tabs[0];
    assert!(index.read_run(dir.path(), tab).unwrap().is_some());
    for (key, invalid) in [
        ("selected", serde_json::json!(1)),
        ("files", serde_json::json!(["../outside.hurl"])),
        (
            "files",
            serde_json::json!([dir.path().join("outside.hurl")]),
        ),
        ("files", serde_json::json!([])),
    ] {
        let mut bad = snapshot.clone();
        bad[key] = invalid;
        fs::write(&file, bad.to_string()).unwrap();
        assert!(index.read_run(dir.path(), tab).is_err(), "{bad}");
    }
    fs::write(file, "{").unwrap();
    let (_, damaged) = mount(dir.path(), cx);
    cx.read(|cx| {
        let ui = damaged.read(cx);
        assert!(ui.error.as_ref().unwrap().contains("Could not restore run"));
        assert!(ui.tabs[0].results.reports.is_empty() && !ui.has_runs());
    });
}
