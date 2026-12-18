use super::Workspace;
use crate::model::Settings;
use gpui_kit::base::Root;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, TestAppContext, WindowHandle, px, size};
use std::fs;
use std::path::Path;

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires a Linux wgpu adapter and DejaVu fonts"]
fn visual_regression() -> anyhow::Result<()> {
    use gpui_kit::{HeadlessAppContext, assets::AllAssets, component::Theme, platform};
    use std::sync::Arc;

    let references = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/screenshots");
    let output = references.join("actual");
    fs::create_dir_all(&output)?;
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
                t.font_family = "DejaVu Sans".into();
                t.mono_font_family = "DejaVu Sans Mono".into();
            });
            cx.new(|cx| Root::new(view, w, cx))
        })?;
        cx.simulate_window_scale_factor_change(handle.into(), 1.);
        cx.run_until_parked();
        if theme == "dark" {
            use gpui_kit::component::WindowExt;
            cx.update_window(handle.into(), |_, w, cx| w.click("commands", cx))?;
            cx.run_until_parked();
            cx.update_window(handle.into(), |_, w, cx| w.render_frame(cx))?;
            cx.advance_clock(std::time::Duration::from_millis(350));
            cx.run_until_parked();
            assert!(cx.update_window(handle.into(), |_, w, cx| w.has_active_dialog(cx))?);
        }
        cx.update_window(handle.into(), |_, w, cx| w.render_frame(cx))?;
        let actual = cx.capture_screenshot(handle.into())?;
        let name = format!("{theme}-{width}x{height}.png");
        actual.save(output.join(&name))?;
        assert_eq!(actual.dimensions(), (width, height));
        assert!(
            actual.pixels().filter(|p| **p != actual[(0, 0)]).count() > 10000,
            "blank {name}"
        );
        let baseline = references.join(&name);
        if std::env::var_os("HURLUI_UPDATE_SCREENSHOTS").as_deref() == Some("1".as_ref()) {
            actual.save(baseline)?;
            continue;
        }
        let expected = image::open(baseline)?.into_rgba8();
        assert_eq!(expected.dimensions(), actual.dimensions());
        let changed = expected
            .pixels()
            .zip(actual.pixels())
            .filter(|(a, b)| (0..3).any(|c| a[c].abs_diff(b[c]) > 24))
            .count();
        let ratio = changed as f64 / f64::from(width * height);
        println!("{name}: {changed} changed pixels ({ratio:.4})");
        assert!(ratio < 0.005, "{name}: see {}", output.display());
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
    let workspace = workspace.unwrap();
    // GPUI's deterministic scheduler cannot be woken by the OS watcher thread.
    cx.read(|cx| {
        let ui = workspace.read(cx);
        for root in &ui.settings.collections {
            ui.core.unwatch(root);
        }
    });
    (handle, workspace)
}

#[gpui_kit::test]
fn restore_order_and_selection_without_drafts_or_results(cx: &mut TestAppContext) {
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
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    for index in [1usize, 2, 3, 5] {
        cx.update_window(handle.into(), |_, w, cx| {
            w.click(("file", index), cx);
        })
        .unwrap();
        cx.run_until_parked();
    }
    cx.update_window(handle.into(), |_, w, cx| {
        w.click(("tab", 1usize), cx);
        w.click("url", cx);
        w.input("draft-only", cx);
        ui.update(cx, |ui, _| {
            ui.tabs[1]
                .results
                .reports
                .push(serde_json::json!({"body": "report-only"}));
        });
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(Settings::load(dir.path()).unwrap().open_tabs.len(), 4);
    let saved = fs::read_to_string(dir.path().join("state.json")).unwrap();
    assert!(
        !saved.contains("draft-only")
            && !saved.contains("report-only")
            && !saved.contains("example.org")
    );
    fs::remove_file(missing).unwrap();
    let (next, restored) = mount(dir.path(), cx);
    cx.update_window(next.into(), |_, w, cx| {
        w.render_frame(cx);
        let ui = restored.read(cx);
        assert_eq!(ui.tabs.len(), 3);
        assert_eq!(ui.tabs[2].title, last.to_str().unwrap());
        assert_eq!(ui.active, 1);
        assert!(
            ui.selected
                .as_ref()
                .is_some_and(|r| r.target == super::Target::Entry(1))
        );
        assert_eq!(ui.tabs[0].title, path.to_str().unwrap());
        assert_eq!(w.find("url").value(), Some("https://example.org/saved"));
        assert!(
            ui.tabs
                .iter()
                .all(|t| !t.dirty.get() && t.running.is_none() && t.results.reports.is_empty())
        );
        w.press("secondary-w", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(Settings::load(dir.path()).unwrap().open_tabs.len(), 2);
}

#[gpui_kit::test]
fn drag_file_cancel_then_confirm(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("list.hurl");
    let moved = dir.path().join("users/list.hurl");
    fs::create_dir(dir.path().join("users")).unwrap();
    fs::write(&path, "GET https://example.org\n").unwrap();
    let mut settings = Settings::default();
    let root = dir.path().to_str().unwrap();
    settings.collections.push(root.into());
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| w.click(("file", 2usize), cx))
        .unwrap();
    cx.run_until_parked();
    for button in ["dismiss", "confirm"] {
        cx.update_window(handle.into(), |_, w, cx| {
            w.drag_to(("file", 2usize), ("file", 1usize), cx);
            assert!(path.is_file() && !moved.exists());
            w.click(button, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }
    cx.read(|cx| {
        let ui = ui.read(cx);
        ui.core.unwatch(root);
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
    settings.collections.push(root.into());
    settings
        .expanded
        .insert(folder.to_str().unwrap().into(), true);
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| w.click(("file", 3usize), cx))
        .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        ui.read(cx).tabs[0].dirty.set(true);
        w.drag_to(("file", 2usize), ("file", 1usize), cx);
        w.click("confirm", cx);
        assert!(file.exists());
        assert!(ui.read(cx).error.as_deref().unwrap().contains("Save"));
        ui.read(cx).tabs[0].dirty.set(false);
        w.click("confirm", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.read(|cx| {
        let ui = ui.read(cx);
        ui.core.unwatch(root);
        let moved = target.join("users/list.hurl");
        assert!(moved.is_file());
        assert_eq!(ui.tabs[0].path, moved.to_str().unwrap());
        assert_eq!(ui.selected.as_ref().unwrap().path, ui.tabs[0].path);
        assert!(ui.settings.expanded[moved.to_str().unwrap()]);
    });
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
        w.click("args", cx);
        w.input("--verbose", cx);
        assert_eq!(w.find("args").value(), Some("--verbose"));
    })
    .unwrap();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        w.press("secondary-s", cx);
        w.click("close", cx);
        assert!(w.find("welcome-open").visible());
    })
    .unwrap();
    assert_eq!(
        Settings::load(dir.path()).unwrap().prefs.extra_args,
        "--verbose"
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
        assert_ne!(w.find("save").disabled(), Some(true));
        w.click("layout", cx);
        w.click(("section", 1usize), cx);
        w.click("add-row", cx);
        w.input("Accept", cx);
        w.click(("value", 0usize), cx);
        w.input("application/json", cx);
    })
    .unwrap();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        w.click("save", cx);
    })
    .unwrap();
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
    settings
        .expanded
        .insert(path.to_str().unwrap().into(), true);
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.click(("file", 3usize), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        w.click("add-row", cx);
        for id in ["choose-param", "choose-variable"] {
            w.click((id, 0usize), cx);
            w.press("down", cx);
            w.press("enter", cx);
        }
        w.click(("section", 7usize), cx);
        w.click("add-row", cx);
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
        w.click("add-assert", cx);
        for id in ["choose-query", "choose-predicate"] {
            w.click((id, 1usize), cx);
            w.press("down", cx);
            w.press("enter", cx);
        }
        w.click(("assert-value", 1usize), cx);
        w.input("200", cx);
        w.click(("remove-assert", 0usize), cx);
        w.click("add-assert", cx);
        w.input("body", cx);
        w.click("save", cx);
        assert_eq!(
            ui.read(cx).error.as_deref(),
            Some("Asserts, row 2: missing operator")
        );
        w.click(("assert-predicate", 1usize), cx);
        w.input("not isEmpty", cx);
        w.click(("assert-value", 1usize), cx);
        w.input("123", cx);
        w.click("save", cx);
        assert_eq!(
            ui.read(cx).error.as_deref(),
            Some("Asserts, row 2: not isEmpty takes no value")
        );
        w.click(("assert-value", 1usize), cx);
        w.press("secondary-a", cx);
        w.press("backspace", cx);
        w.click("save", cx);
        assert_eq!(ui.read(cx).error, None);
    })
    .unwrap();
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
    settings
        .expanded
        .insert(path.to_str().unwrap().into(), true);
    settings.save(dir.path()).unwrap();
    let (handle, _) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.click(("file", 2usize), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.click(("section", 10usize), cx);
        w.click("add-row", cx);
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
        w.click("save", cx);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "GET https://example.org\n[Options]\nskip: true\n"
        );
    })
    .unwrap();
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
        assert!(
            !w.try_find(("new-folder", 0usize))
                .is_some_and(|b| b.visible())
        );
        w.hover(("file", 0usize), cx);
    })
    .unwrap();
    cx.update_window(handle.into(), |_, w, cx| {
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
        ui.read(cx).core.unwatch(root);
        w.render_frame(cx);
        w.hover(("file", 1usize), cx);
    })
    .unwrap();
    cx.update_window(handle.into(), |_, w, cx| {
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
        ui.read(cx).core.unwatch(root);
        w.render_frame(cx);
        assert!(!w.has_active_dialog(cx));
        assert_eq!(ui.read(cx).tabs.len(), 1);
        assert_eq!(w.find(("file", 2usize)).selected(), Some(true));
        assert_eq!(w.find("method").value(), Some("POST"));
        w.input("https://example.org/users", cx);
        w.click("save", cx);
        assert_eq!(ui.read(cx).error, None);
    })
    .unwrap();
    assert_eq!(
        fs::read_to_string(folder.join("list.hurl")).unwrap(),
        "POST https://example.org/users\n"
    );
}

#[gpui_kit::test]
fn reveal_new_file_after_filtered_scan(cx: &mut TestAppContext) {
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
    let (handle, ui) = mount(dir.path(), cx);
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
        ui.read(cx).core.unwatch(root);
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
        w.click("save", cx);
    })
    .unwrap();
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
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        w.click("save", cx);
    })
    .unwrap();
    let saved = Settings::load(dir.path()).unwrap();
    assert_eq!(saved.prefs.options["max-time"], "30s");
    assert_eq!(saved.prefs.options["insecure"], true);
}

#[gpui_kit::test]
fn edit_one_request_and_protect_external_changes(cx: &mut TestAppContext) {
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
    state.expanded.insert(path.to_str().unwrap().into(), true);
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
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        w.click("save", cx);
        let expected = format!(
            "# Keep me\r\nGET http://localhost/one\r\n\r\nGET http://localhost/two/changed\r\n{asserts}"
        );
        assert_eq!(fs::read_to_string(&path).unwrap(),expected);
        w.click("Delete", cx);
        fs::write(&path,"GET http://localhost/external\n").unwrap();
        w.click("confirm",cx);
        assert_eq!(fs::read_to_string(&path).unwrap(),"GET http://localhost/external\n");
        w.click("dismiss",cx);
        w.click("url", cx);
        w.input("x", cx);
    })
    .unwrap();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        w.click("save", cx);
        assert!(
            ui.read(cx)
                .error
                .as_deref()
                .unwrap()
                .contains("changed on disk")
        );
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "GET http://localhost/external\n"
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn search_sources_and_check_unsaved_diagnostics(cx: &mut TestAppContext) {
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
    assert!(
        fs::read_to_string(dir.path().join("two/demo.hurl"))
            .unwrap()
            .contains("Référence")
    );
}

#[gpui_kit::test]
fn filter_variables_and_reject_duplicate_names(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let env = dir.path().join("local.env");
    let source = "host=localhost\nport=1234\n";
    fs::write(&env, source).unwrap();
    let root = dir.path().to_str().unwrap();
    let mut settings = Settings::default();
    settings.collections.push(root.into());
    settings.active_env.insert(root.into(), "local".into());
    settings.save(dir.path()).unwrap();
    let (handle, ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        w.click(("file", 0usize), cx);
        w.click("edit-env", cx);
        w.click("variable-filter", cx);
        w.input("PORT", cx);
    })
    .unwrap();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert!(w.try_find(("name", 0usize)).is_none());
        assert_eq!(w.find(("name", 1usize)).value(), Some("port"));
        w.click("add-row", cx);
        w.render_frame(cx);
        assert_eq!(w.find(("name", 0usize)).value(), Some("host"));
        w.input("host", cx);
    })
    .unwrap();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        w.click("save", cx);
        assert_eq!(
            ui.read(cx).error.as_deref(),
            Some("Duplicate variable: host")
        );
    })
    .unwrap();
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
    settings.active_env.insert(root.into(), "local".into());
    settings.save(dir.path()).unwrap();
    let (handle, _ui) = mount(dir.path(), cx);
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        w.click(("file", 0usize), cx);
        w.click("edit-env", cx);
        assert_eq!(w.find(("name", 0usize)).value(), Some("token"));
        w.click(("secret", 0usize), cx);
        w.click("save", cx);
    })
    .unwrap();
    assert_eq!(fs::read_to_string(env).unwrap(), "");
    let secrets = hurlui_core::store::secrets(dir.path(), root, "local");
    assert_eq!(secrets[0].name, "token");
    assert_eq!(secrets[0].value, "example");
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
        w.click("fold", cx);
        assert!(editor.read(cx).display_map().is_buffer_line_hidden(2));
        assert!(!editor.read(cx).display_map().is_buffer_line_hidden(3));
        w.click("unfold", cx);
        assert!(!editor.read(cx).display_map().is_buffer_line_hidden(2));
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
    for i in [1usize, 3] {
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
        assert_eq!(run.top(), stop.top());
        assert!(stop.left() >= run.right() && stop.left() - run.right() < px(16.));
        w.click("stop", cx);
        w.click(("tab", 0usize), cx);
        w.click("close", cx);
    })
    .unwrap();
    cx.run_until_parked();
    http.join().unwrap();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert!(!ui.read(cx).has_runs());
        assert_eq!(ui.read(cx).tabs[0].results.reports[0]["cancelled"], true);
        let cancelled = ui.read(cx).tabs[0].results.output.as_ref().unwrap();
        assert!(
            cancelled
                .read(cx)
                .value()
                .starts_with("Execution cancelled.")
        );
        w.click(("tab", 1usize), cx);
        assert_eq!(ui.read(cx).tabs[1].results.reports[0]["success"], true);
        w.click(("response", 3usize), cx);
        assert_eq!(ui.read(cx).tabs[1].results.timeline.rows.len(), 2);
        let first = w.within(("exchange", 0usize));
        assert!(
            first.find(("phase", 0usize)).bounds().top()
                < first.find(("phase", 5usize)).bounds().top()
        );
        w.click(("exchange", 0usize), cx);
        w.click(("response", 1usize), cx);
        let output = ui.read(cx).tabs[1].results.output.as_ref().unwrap();
        assert_eq!(output.read(cx).value().as_ref(), r#"{"path":"/one"}"#);
        w.click("close", cx);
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
    for (file, path, status) in [
        ("api/nested/list.hurl", "first", 201),
        ("api/list.hurl", "second", 200),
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
        for path in ["/first", "/second"] {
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
        w.hover(("file", 1usize), cx);
        w.click(("runner", 1usize), cx);
        w.render_frame(cx);
        assert_eq!(
            w.find(("folder-file", 0usize)).label(),
            Some("nested/list.hurl: Running")
        );
        assert_eq!(
            w.find(("folder-file", 1usize)).label(),
            Some("list.hurl: Queued")
        );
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
            Some("nested/list.hurl: Failed")
        );
        assert_eq!(
            w.find(("folder-file", 1usize)).label(),
            Some("list.hurl: Passed")
        );
        assert!(
            tab.results
                .output
                .as_ref()
                .unwrap()
                .read(cx)
                .value()
                .contains("FAIL")
        );
        w.click(("folder-file", 1usize), cx);
        assert!(w.find(("json-node", 1usize)).visible());
        w.click(("response", 3usize), cx);
        assert!(w.find(("exchange", 0usize)).visible());
        for (i, path) in [(0usize, "/first"), (1, "/second")] {
            w.click(("folder-file", i), cx);
            w.click(("response", 1usize), cx);
            let output = ui.read(cx).tabs[0].results.output.as_ref().unwrap();
            assert_eq!(
                output.read(cx).value().as_ref(),
                format!(r#"{{"path":"{path}"}}"#)
            );
        }
        w.click("run", cx);
        w.click("stop", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(ui.read(cx).tabs[0].results.reports.len(), 1);
        assert_eq!(
            w.find(("folder-file", 1usize)).label(),
            Some("list.hurl: Skipped")
        );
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
    let call = |mime: &str, text: &str| {
        json!({"response":{
            "headers":[{"name":"Content-Type","value":mime}],"body":{"text":text}
        }})
    };
    cx.update_window(handle.into(), |_, w, cx| {
        w.click("preferences", cx);
        ui.update(cx, |ui, cx| {
            ui.tabs[0].document = super::Document::Runner;
            ui.tabs[0].results.push(
                json!({"success":true,"entries":[{"calls":[
                    call("application/problem+json", raw),
                    call("text/html; charset=utf-8", html)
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
        let results = &ui.read(cx).tabs[0].results;
        let Some(Preview::Html(state)) = &results.preview else {
            panic!("expected HTML")
        };
        let text = state.read(cx).rendered_text();
        assert!(
            text.as_str().contains("Tom & Ann") && !text.as_str().contains("hidden"),
            "{text:?}"
        );
        w.click(("response", 1usize), cx);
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
        w.click(("response", 0usize), cx);
        let Some(Preview::Json(tree)) = &ui.read(cx).tabs[0].results.preview else {
            panic!("expected JSON")
        };
        let tree = tree.clone();
        w.click(("json-node", 2usize), cx);
        assert_eq!(
            tree.read(cx).entry(3).unwrap().item().id.as_ref(),
            "$['my.items'][0].id"
        );
        w.click(("response", 1usize), cx);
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
            results.push(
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
fn send_with_environment_and_inspect_response(cx: &mut TestAppContext) {
    if hurlui_core::runner::locate("hurl", "").is_none() {
        eprintln!("hurl not found: skipping HTTP test");
        return;
    }
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_str().unwrap().to_owned();
    let file = dir.path().join("test.hurl");
    fs::write(
        dir.path().join("local.env"),
        format!("base=http://{}\n", server.server_addr()),
    )
    .unwrap();
    fs::write(
        &file,
        "GET {{base}}/ping\nHTTP 200\n[Asserts]\njsonpath \"$.ok\" == true\n",
    )
    .unwrap();
    let mut settings = Settings::default();
    settings.collections.push(root.clone());
    settings
        .expanded
        .insert(file.to_str().unwrap().into(), true);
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
        assert_eq!(request.url(), "/ping");
        request
            .respond(tiny_http::Response::from_string(r#"{"ok":true}"#))
            .unwrap();
    });
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        w.click(("env", 0usize), cx);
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
            results.reports[0]["success"], true,
            "{}",
            results.reports[0]["errors"]
        );
        assert!(matches!(
            results.preview,
            Some(crate::results::Preview::Json(_))
        ));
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
        w.click(("response", 3usize), cx);
        let results = &ui.read(cx).tabs[0].results;
        assert!(results.calls().next().unwrap()["timings"]["total"].is_u64());
        w.click(("response", 4usize), cx);
        let results = &ui.read(cx).tabs[0].results;
        let output = results.output.as_ref().unwrap().read(cx).value();
        assert!(
            output.contains("PASS") && output.contains("$.ok"),
            "{output}"
        );
    })
    .unwrap();
}
