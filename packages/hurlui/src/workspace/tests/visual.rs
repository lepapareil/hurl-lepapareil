use super::{Settings, Workspace, compare_screenshot};
use gpui_kit::assets::AllAssets;
use gpui_kit::base::Root;
use gpui_kit::component::Theme;
use gpui_kit::test::{TestEventExt, TestWindowExt};
use gpui_kit::{AppContext, HeadlessAppContext, platform, point, px, size};
use std::fs;
use std::sync::Arc;
use std::time::Duration;

pub(super) fn screenshot_fonts(cx: &mut gpui_kit::App) {
    // Theme::update re-probes Linux's default mono family using a process-wide
    // cache that may have been populated by GPUI's fontless test platform.
    let theme = Theme::global_mut(cx);
    theme.font_family = "DejaVu Sans".into();
    theme.mono_font_family = "DejaVu Sans Mono".into();
    Theme::sync_base(cx);
}

#[test]
#[ignore = "requires a Linux wgpu adapter and DejaVu fonts"]
fn visual_regression_missing_history() -> anyhow::Result<()> {
    use crate::model::{SavedTab, TabKind};
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("Orders");
    fs::create_dir(&root)?;
    fs::write(root.join("customers.hurl"), "GET https://example.org\n")?;
    fs::write(root.join("products.hurl"), "POST https://example.org\n")?;
    let root = root.display().to_string();
    let gone = dir.path().join("Archive").display().to_string();
    let mut settings = Settings {
        collections: vec![root.clone(), gone.clone()],
        ..Settings::default()
    };
    settings.open_tabs = vec![
        SavedTab {
            root: String::new(),
            path: format!("{root}/local.env"),
            kind: TabKind::VariableFile,
            entry: None,
            active: true,
        },
        SavedTab {
            root: root.clone(),
            path: format!("{root}/orders.hurl"),
            kind: TabKind::Hurl,
            entry: None,
            active: false,
        },
        SavedTab {
            root: gone.clone(),
            path: gone,
            kind: TabKind::Runner,
            entry: None,
            active: false,
        },
    ];
    settings.save(dir.path()).map_err(anyhow::Error::msg)?;
    let mut cx = HeadlessAppContext::with_platform(
        platform::current_platform(true).text_system(),
        Arc::new(AllAssets),
        platform::current_headless_renderer,
    );
    cx.update(crate::init);
    let handle = cx.open_window(size(px(1100.), px(520.)), |w, cx| {
        let view = cx.new(|cx| Workspace::new(dir.path().to_owned(), w, cx));
        Theme::update(cx, |t| t.motion.duration_slow = Duration::from_millis(300));
        screenshot_fonts(cx);
        cx.new(|cx| Root::new(view, w, cx))
    })?;
    cx.simulate_window_scale_factor_change(handle.into(), 1.);
    cx.run_until_parked();
    let dots = cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        w.hover(("tab-title", 1usize), cx);
        w.render_frame(cx);
        assert!(w.find(("forget-tab", 1usize)).visible());
        assert!(w.try_find(("missing-dot", 1usize)).is_none());
        [2usize, 4].map(|i| {
            let dot = w.find(("missing-dot", i)).bounds();
            assert!(dot.right() < w.find(("missing-name", i)).bounds().left());
            let center = dot.center();
            (f32::from(center.x) as u32, f32::from(center.y) as u32)
        })
    })?;
    let image = cx.capture_screenshot(handle.into())?;
    cx.advance_clock(Duration::from_millis(750));
    cx.update_window(handle.into(), |_, w, cx| w.render_frame(cx))?;
    let faded = cx.capture_screenshot(handle.into())?;
    cx.advance_clock(Duration::from_millis(750));
    cx.update_window(handle.into(), |_, w, cx| w.render_frame(cx))?;
    let restored = cx.capture_screenshot(handle.into())?;
    for spot in dots {
        let [r, g, b, _] = image[spot].0;
        assert!(r > 200 && g > 150 && b < 100, "{:?}", image[spot]);
        assert!(faded[spot][2] > b + 50);
        assert_eq!(restored[spot], image[spot]);
    }
    compare_screenshot(
        "missing-history-light.png",
        &image::imageops::crop_imm(&image, 0, 45, 1100, 250).to_image(),
    )
}

#[test]
#[ignore = "requires a Linux wgpu adapter and DejaVu fonts"]
fn visual_regression_workspace() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("Orders");
    fs::create_dir(&root)?;
    fs::write(
        root.join("list.hurl"),
        "GET https://example.org/orders\nX-Mode: {{mode}}\nHTTP 200\n[Asserts]\nstatus == 200\n#\tCheck status",
    )?;
    fs::write(
        root.join("update.hurl"),
        "POST https://example.org/orders\nHTTP 201\n",
    )?;
    let vars = root.join("demo.env");
    fs::write(&vars, "mode=demo\n")?;
    let mut settings = Settings::default();
    settings.collections.push(root.display().to_string());
    settings.show_requests = true;
    settings.selected_variables.push(vars.display().to_string());
    settings
        .variable_files
        .insert(vars.display().to_string(), Some(root.display().to_string()));
    settings.save(dir.path()).map_err(anyhow::Error::msg)?;

    let mut cx = HeadlessAppContext::with_platform(
        platform::current_platform(true).text_system(),
        Arc::new(AllAssets),
        platform::current_headless_renderer,
    );
    cx.update(crate::init);
    let mut ui = None;
    let handle = cx.open_window(size(px(1280.), px(800.)), |w, cx| {
        let view = cx.new(|cx| Workspace::new(dir.path().to_owned(), w, cx));
        ui = Some(view.clone());
        Theme::update(cx, |t| {
            t.motion.duration_slow = Duration::from_millis(300);
            t.motion.duration_normal = Duration::from_millis(200);
        });
        screenshot_fonts(cx);
        cx.new(|cx| Root::new(view, w, cx))
    })?;
    let handle = handle.into();
    let ui = ui.unwrap();
    cx.simulate_window_scale_factor_change(handle, 1.);
    cx.run_until_parked();
    let frame = |cx: &mut HeadlessAppContext, millis| -> anyhow::Result<()> {
        cx.run_until_parked();
        cx.advance_clock(Duration::from_millis(millis));
        cx.run_until_parked();
        cx.update_window(handle, |_, w, cx| w.render_frame(cx))
    };
    let capture = |cx: &mut HeadlessAppContext| -> anyhow::Result<_> {
        let image = cx.capture_screenshot(handle)?;
        assert_eq!(image.dimensions(), (1280, 800));
        // The status bar shows the absolute path of the temporary collection.
        Ok(image::imageops::crop_imm(&image, 0, 0, 1280, 767).to_image())
    };
    frame(&mut cx, 0)?;
    let logo = cx.update_window(handle, |_, w, _| w.find("about").bounds())?;
    let arrows = |cx: &mut HeadlessAppContext| -> anyhow::Result<_> {
        Ok(image::imageops::crop_imm(
            &cx.capture_screenshot(handle)?,
            f32::from(logo.left()) as u32,
            f32::from(logo.center().y) as u32 - 11,
            22,
            22,
        )
        .to_image())
    };
    let idle = arrows(&mut cx)?;
    for target in ["about", "filter"] {
        cx.update_window(handle, |_, w, cx| w.hover(target, cx))?;
        frame(&mut cx, 0)?;
        frame(&mut cx, 100)?;
        let partial = arrows(&mut cx)?;
        assert!(
            partial
                .pixels()
                .zip(idle.pixels())
                .filter(|(a, b)| a != b)
                .count()
                > 50
        );
        frame(&mut cx, 230)?;
        let expected = if target == "about" {
            image::imageops::rotate180(&idle)
        } else {
            idle.clone()
        };
        let settled = arrows(&mut cx)?;
        let error = settled
            .pixels()
            .zip(expected.pixels())
            .map(|(a, b)| u32::from(a[1].abs_diff(b[1])))
            .sum::<u32>();
        assert!(error < 1000, "{target}: {error}");
    }

    cx.update_window(handle, |_, w, cx| w.click(("file", 1usize), cx))?;
    frame(&mut cx, 350)?;
    cx.update_window(handle, |_, w, cx| {
        let crate::workspace::Document::File(code) = &ui.read(cx).tabs[0].document else {
            panic!("expected file editor")
        };
        let row = code.read(cx).row_bounds(1).unwrap();
        w.click_at(
            "raw-editor",
            row.center() - w.find("raw-editor").bounds().origin,
            cx,
        );
    })?;
    frame(&mut cx, 350)?;
    cx.update_window(handle, |_, w, _| {
        assert_eq!(w.find(("value", 0usize)).value(), Some("{{mode}}"));
        assert!(w.find(("tab-variables", 0usize)).visible());
        assert!(w.find("run").bounds().right() < w.find("clear-results").bounds().left());
    })?;
    let plain = capture(&mut cx)?;
    cx.update_window(handle, |_, w, cx| {
        let toggle = w.find("show-whitespace").bounds();
        assert!(w.find("format-file").bounds().right() <= toggle.left());
        assert!(toggle.right() <= w.find("undo").bounds().left());
        w.click("show-whitespace", cx);
        w.pointer_move(point(px(10.), px(700.)), None, cx);
    })?;
    frame(&mut cx, 350)?;
    let linked = capture(&mut cx)?;
    cx.update_window(handle, |_, _, cx| {
        let crate::workspace::Document::File(code) = &ui.read(cx).tabs[0].document else {
            panic!("expected file editor")
        };
        let editor = code.read(cx);
        let text = editor.value();
        for ch in [' ', '\t', '\n'] {
            let i = text.find(ch).unwrap();
            let at = editor.range_to_bounds(&(i..i)).unwrap();
            let x = f32::from(at.left()) as u32;
            let y = f32::from(at.top()) as u32;
            assert!(
                (x..x + 9)
                    .any(|x| (y..f32::from(at.bottom()) as u32)
                        .any(|y| plain[(x, y)] != linked[(x, y)])),
                "missing mark for {ch:?}"
            );
        }
        assert_eq!(
            text.as_ref(),
            fs::read_to_string(root.join("list.hurl")).unwrap()
        );
    })?;
    cx.update_window(handle, |_, w, _| {
        let tab = w.find(("tab-strip", 0usize)).bounds();
        let x = f32::from(tab.center().x) as u32;
        let y = f32::from(tab.bottom()) as u32 - 1;
        let pink = linked[(x, f32::from(tab.top()) as u32)];
        assert!(pink[0] > pink[2] && pink[2].saturating_sub(pink[1]) > 30);
        assert!((0..3).all(|c| pink[c].abs_diff(linked[(1200, y)][c]) < 6));
        assert_eq!(linked[(x, y)], linked[(x, y + 1)]);
        let row = w.find(("file", 1usize)).bounds();
        let right = f32::from(row.right()) as u32 - 1;
        let middle = f32::from(row.center().y) as u32;
        assert_eq!(linked[(right, middle)], linked[(right + 1, middle)]);
        assert_ne!(linked[(right, middle)], linked[(right, middle - 22)]);
    })?;
    compare_screenshot("file-linked-light.png", &linked)?;

    cx.update_window(handle, |_, w, cx| {
        w.click("show-whitespace", cx);
        w.click("expand-request", cx);
    })?;
    frame(&mut cx, 350)?;
    cx.update_window(handle, |_, w, cx| {
        assert!(w.try_find("show-whitespace").is_none());
        assert!(w.try_find("format-file").is_none());
        w.click(("section", 1usize), cx);
    })?;
    frame(&mut cx, 350)?;
    compare_screenshot("request-light.png", &capture(&mut cx)?)?;

    cx.update_window(handle, |_, w, cx| {
        w.click("theme", cx);
        screenshot_fonts(cx);
        w.click(("file", 0usize), cx);
        w.pointer_move(point(px(10.), px(700.)), None, cx);
    })?;
    frame(&mut cx, 350)?;
    cx.update_window(handle, |_, w, cx| {
        ui.update(cx, |ui, cx| {
            let tab = &mut ui.tabs[ui.active];
            assert_eq!(tab.results.files, ["list.hurl", "update.hurl"]);
            tab.results.duration_ms = 84;
            for (i, method, status) in [(0, "GET", 200), (1, "POST", 400)] {
                let report = serde_json::json!({
                    "success": i == 0, "cancelled": false, "durationMs": 42,
                    "entries": [{"index": 1, "failed": i != 0, "time": 42, "calls": [{
                        "request": {"method": method, "url": "https://example.org/orders"},
                        "response": {"status": status, "body": {"text": "{\"orders\":[1,2]}", "size": 16}},
                        "timings": {"begin_call":"2026-01-01T00:00:00Z", "total":42000,
                            "name_lookup":3000, "connect":7500, "app_connect":16000,
                            "pre_transfer":16001, "start_transfer":38000}
                    }]}]
                });
                tab.results.insert(i, report, w, cx);
            }
            tab.results.files.push("archive/empty.hurl".into());
            tab.results.insert(2, serde_json::json!({
                "success": true, "cancelled": false, "durationMs": 0, "entries": []
            }), w, cx);
            tab.message = tab.results.folder_summary();
            cx.notify();
        });
    })?;
    frame(&mut cx, 350)?;
    let runner = capture(&mut cx)?;
    let spot = cx.update_window(handle, |_, w, _| {
        assert_eq!(w.find("result-banner").label(), Some("Passed"));
        let empty = w.find(("file-status", 2usize)).bounds();
        assert!(empty.right() < w.find(("runner-path", 2usize)).bounds().left());
        assert_eq!(
            empty.size.height,
            w.find(("file-status", 0usize)).bounds().size.height
        );
        assert_eq!(
            w.find(("tab-status", 2usize)).label(),
            Some("1 test failed")
        );
        for (i, rgb) in [(0usize, [20, 89, 66]), (1, [142, 41, 67])] {
            let marker = w.find(("file-result-marker", i)).bounds();
            let badge = w.find(("file-status", i)).bounds();
            assert_eq!(marker.size, size(px(4.), px(24.)));
            assert!(marker.right() < badge.left());
            for p in [
                marker.center(),
                point(badge.left() + px(3.), badge.center().y),
            ] {
                assert_eq!(
                    runner[(f32::from(p.x) as u32, f32::from(p.y) as u32)].0[..3],
                    rgb
                );
            }
        }
        let dot = w.find(("tab-status", 2usize)).bounds().center();
        (f32::from(dot.x) as u32, f32::from(dot.y) as u32)
    })?;
    assert_eq!(runner[spot].0[..3], [142, 41, 67]);
    compare_screenshot("runner-dark.png", &runner)?;
    cx.update_window(handle, |_, w, cx| w.hover(("tab-status", 2usize), cx))?;
    frame(&mut cx, 0)?;
    frame(&mut cx, 750)?;
    let faded = capture(&mut cx)?[spot];
    assert!(
        faded[0] < runner[spot][0] - 30 && faded[0] > 50,
        "{faded:?}"
    );
    frame(&mut cx, 750)?;
    let tooltip = capture(&mut cx)?;
    assert_eq!(tooltip[spot], runner[spot]);
    let tooltip = image::imageops::crop_imm(&tooltip, 475, 80, 390, 95).to_image();
    compare_screenshot("status-tooltip-dark.png", &tooltip)?;
    frame(&mut cx, 750)?;
    assert_eq!(capture(&mut cx)?[spot], faded);
    cx.update_window(handle, |_, w, cx| {
        w.click(("response", 5usize), cx);
        w.click(("folder-method", 3usize), cx);
    })?;
    frame(&mut cx, 350)?;
    cx.update_window(handle, |_, w, _| {
        assert_eq!(w.find("result-banner").label(), Some("Failed"));
        assert!(w.find(("exchange", 0usize)).visible());
    })?;
    let timeline = capture(&mut cx)?;
    assert_eq!(timeline[spot], runner[spot]);
    compare_screenshot("timeline-dark.png", &timeline)?;

    cx.update_window(handle, |_, w, cx| {
        w.press("secondary-shift-f", cx);
        w.click("source-query", cx);
        w.input("orders", cx);
    })?;
    frame(&mut cx, 0)?;
    cx.update_window(handle, |_, w, cx| {
        assert_eq!(w.find("source-query").value(), Some("orders"));
        w.click("search-files", cx);
    })?;
    frame(&mut cx, 350)?;
    cx.update_window(handle, |_, w, cx| {
        assert_eq!(ui.read(cx).source_search.hits.len(), 2);
        assert!(w.find(("hit", 1usize)).visible());
    })?;
    compare_screenshot("search-dark.png", &capture(&mut cx)?)?;
    cx.update_window(handle, |_, w, cx| {
        w.click("preferences", cx);
        w.click("option-search", cx);
        w.input("retry", cx);
    })?;
    frame(&mut cx, 350)?;
    let mut preferences = capture(&mut cx)?;
    let binary = cx.update_window(handle, |_, w, _| w.find("binary").bounds())?;
    // The automatic Hurl path depends on the machine running the test.
    for y in f32::from(binary.top()) as u32 + 4..f32::from(binary.bottom()) as u32 - 4 {
        for x in f32::from(binary.left()) as u32 + 6..f32::from(binary.right()) as u32 - 6 {
            preferences[(x, y)] = preferences[(f32::from(binary.left()) as u32 + 5, y)];
        }
    }
    compare_screenshot("preferences-dark.png", &preferences)?;
    cx.update_window(handle, |_, w, cx| {
        w.click("manage-variables", cx);
        w.hover(("rename-variable", 0usize), cx);
        w.hover(("edit-variable", 0usize), cx);
    })?;
    frame(&mut cx, 900)?;
    frame(&mut cx, 250)?;
    let mut variables = capture(&mut cx)?;
    let path = cx.update_window(handle, |_, w, _| {
        let path = w.find(("move-variable", 0usize));
        assert_eq!(path.label(), root.to_str());
        path.bounds()
    })?;
    // Keep testing the path cell's geometry, but not its random text.
    for y in f32::from(path.top()) as u32..f32::from(path.bottom()) as u32 {
        for x in f32::from(path.left()) as u32..f32::from(path.right()) as u32 {
            variables[(x, y)] = variables[(f32::from(path.left()) as u32 - 1, y)];
        }
    }
    compare_screenshot("variables-dark.png", &variables)?;
    cx.update_window(handle, |_, w, cx| w.click("open-variables", cx))?;
    frame(&mut cx, 0)?;
    frame(&mut cx, 50)?;
    let start = cx.update_window(handle, |_, w, _| w.find("ok").bounds())?;
    let partial = capture(&mut cx)?;
    frame(&mut cx, 300)?;
    let end = cx.update_window(handle, |_, w, _| w.find("ok").bounds())?;
    assert_eq!(start, end, "dialog must fade in without sliding");
    let dialog = capture(&mut cx)?;
    let sample = (
        f32::from(end.left()) as u32 + 5,
        f32::from(end.center().y) as u32,
    );
    assert!(
        partial[sample][0] > variables[sample][0] && partial[sample][0] < dialog[sample][0],
        "before {:?}, during {:?}, after {:?}",
        variables[sample],
        partial[sample],
        dialog[sample]
    );
    compare_screenshot(
        "open-variables-dark.png",
        &image::imageops::crop_imm(&dialog, 365, 240, 550, 320).to_image(),
    )?;
    cx.update_window(handle, |_, w, cx| w.click("cancel", cx))?;
    frame(&mut cx, 350)?;
    cx.update_window(handle, |_, w, cx| {
        w.click(("file", 4usize), cx);
        w.pointer_move(point(px(10.), px(700.)), None, cx);
    })?;
    frame(&mut cx, 350)?;
    let post = capture(&mut cx)?;
    let (index, bounds) = cx.update_window(handle, |_, w, cx| {
        let dot = w.find("method-dot").bounds().center();
        assert_eq!(
            post[(f32::from(dot.x) as u32, f32::from(dot.y) as u32)].0[..3],
            [255, 189, 120]
        );
        let background = |i: usize| {
            let badge = w.find(("method-badge", i)).bounds();
            post[(
                f32::from(badge.left()) as u32 + 3,
                f32::from(badge.center().y) as u32,
            )]
        };
        assert_ne!(background(2), background(4));
        // Fail immediately without sending anything to the network.
        let index = ui.update(cx, |ui, _| {
            ui.settings.prefs.hurl_path = dir.path().join("absent").display().to_string();
            ui.active
        });
        let bounds = w.find(("tab-icon", index)).bounds();
        w.click("run", cx);
        (index, bounds)
    })?;
    let icon = |image: &image::RgbaImage| {
        image::imageops::crop_imm(
            image,
            f32::from(bounds.left()) as u32,
            f32::from(bounds.top()) as u32,
            f32::from(bounds.size.width) as u32,
            f32::from(bounds.size.height) as u32,
        )
        .to_image()
    };
    frame(&mut cx, 90)?;
    let halfway = icon(&capture(&mut cx)?);
    frame(&mut cx, 90)?;
    let clock = icon(&capture(&mut cx)?);
    assert_ne!(halfway, icon(&post));
    assert_ne!(halfway, clock);
    frame(&mut cx, 320)?;
    cx.update_window(handle, |_, w, cx| {
        assert!(ui.read(cx).tabs[index].running.is_none());
        assert!(w.find(("tab-clock", index)).visible());
        assert_eq!(w.find(("tab-icon", index)).bounds(), bounds);
    })?;
    assert_eq!(icon(&capture(&mut cx)?), clock);
    frame(&mut cx, 90)?;
    assert_eq!(icon(&capture(&mut cx)?), halfway);
    frame(&mut cx, 90)?;
    assert_eq!(icon(&capture(&mut cx)?), icon(&post));
    let empty = dir.path().join("Empty");
    fs::create_dir(&empty)?;
    cx.update_window(handle, |_, w, cx| {
        ui.update(cx, |ui, cx| {
            ui.add_folders(vec![empty.display().to_string()], w, cx);
        });
    })?;
    frame(&mut cx, 0)?;
    let bounds = cx.update_window(handle, |_, w, cx| {
        let i = ui.read(cx).rows.len() - 1;
        w.find(("tree-icon", i)).bounds()
    })?;
    let sample = (
        f32::from(bounds.center().x) as u32,
        f32::from(bounds.center().y) as u32,
    );
    let bright = capture(&mut cx)?[sample];
    frame(&mut cx, 900)?;
    let dim = capture(&mut cx)?[sample];
    assert!(
        bright[0] > 170 && bright[1] > 140 && bright[2] < 90,
        "{bright:?}"
    );
    assert!(
        dim[0] + 60 < bright[0] && dim[1] + 50 < bright[1],
        "{dim:?}"
    );
    frame(&mut cx, 900)?;
    assert_eq!(capture(&mut cx)?[sample], bright);
    Ok(())
}
