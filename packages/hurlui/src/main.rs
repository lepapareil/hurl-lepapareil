/*
 * Hurl (https://hurl.dev)
 * Copyright (C) 2026 Orange
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *          http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 *
 */
// No console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod editor;
mod model;
mod results;
mod workspace;

use gpui_kit::component::TitleBar;
use gpui_kit::{
    Action, App, AppContext, Bounds, KeyBinding, QuitMode, WindowBounds, WindowOptions, px, size,
};
use std::fs::File;
use workspace::{
    CloseTab, FindRequest, FindSource, Open, Preferences, Save, SendRequest, ToggleLayout,
    ToggleSidebar, Workspace,
};

fn init(cx: &mut App) {
    gpui_kit::init(cx);
    let key = |binding: &str, action: Box<dyn Action>| {
        KeyBinding::load(binding, action, None, false, None, cx).expect("invalid Hurl UI shortcut")
    };
    cx.bind_keys([
        KeyBinding::new(
            "ctrl-space",
            gpui_kit::component::input::ShowCompletions,
            Some("Input && mode == editor"),
        ),
        key("secondary-o", Box::new(Open)),
        key("secondary-p", Box::new(FindRequest)),
        key("secondary-shift-p", Box::new(workspace::ShowCommands)),
        key("secondary-shift-f", Box::new(FindSource)),
        key("secondary-s", Box::new(Save)),
        key("secondary-z", Box::new(gpui_kit::component::input::Undo)),
        key(
            "secondary-shift-z",
            Box::new(gpui_kit::component::input::Redo),
        ),
        key("secondary-y", Box::new(gpui_kit::component::input::Redo)),
        key("secondary-w", Box::new(CloseTab)),
        key("secondary-enter", Box::new(SendRequest)),
        key("secondary-\\", Box::new(ToggleSidebar)),
        key("secondary-j", Box::new(ToggleLayout)),
        key("secondary-,", Box::new(Preferences)),
    ]);
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::args_os().nth(1).as_deref() == Some("--version".as_ref()) {
        println!("hurlui {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    env_logger::init();
    let config = dirs::config_dir()
        .ok_or("Cannot locate the configuration directory")?
        .join("dev.hurlui.desktop");
    hurlui_core::store::create_config_dir(&config)?;
    let lock = File::options()
        .create(true)
        .append(true)
        .open(config.join("instance.lock"))?;
    lock.try_lock()
        .map_err(|e| format!("Cannot lock Hurl UI settings (already running?): {e}"))?;
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx| {
            init(cx);
            let bounds = Bounds::centered(None, size(px(1280.), px(800.)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(800.), px(480.))),
                app_id: Some("hurlui".into()),
                window_decorations: Some(gpui_kit::WindowDecorations::Client),
                #[cfg(target_os = "macos")]
                titlebar: Some(gpui_kit::TitlebarOptions {
                    traffic_light_position: Some(gpui_kit::point(px(12.), px(16.))),
                    ..TitleBar::title_bar_options()
                }),
                #[cfg(target_os = "linux")]
                window_background: gpui_kit::WindowBackgroundAppearance::Transparent,
                ..TitleBar::window_options()
            };
            let window = gpui_kit::open_window(options, cx, move |window, cx| {
                window.set_window_title("Hurl UI");
                cx.new(|cx| Workspace::new(config, window, cx))
            });
            cx.spawn(async move |cx| {
                if let Err(e) = window.await {
                    eprintln!("Cannot open Hurl UI: {e}");
                    cx.update(|cx| cx.quit());
                }
            })
            .detach();
        });
    Ok(())
}
