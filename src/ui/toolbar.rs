use crate::app::{App, Message, OverlayToggle, ProjectWindow, TabKind};
use crate::model::{BuildMode, ProjectKind, RunConfigKind};
use crate::theme;
use crate::ui::{icons, kind_pill, platform_color, project_kind_color};
use iced::widget::{Space, button, container, row, text};
use iced::{Alignment, Element, Length, Padding, window};

pub fn view_toolbar<'a>(
    app: &'a App,
    win_id: window::Id,
    pw: &'a ProjectWindow,
) -> Element<'a, Message> {
    // 1. Project badge + open new project window
    let project_badge = row![
        kind_pill(pw.project.kind.label(), project_kind_color(pw.project.kind)),
        text(&pw.project.name).size(13).color(theme::TEXT_WHITE),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    // 2. Run Configuration dropdown trigger (图 2)
    let (cfg_label, cfg_icon) = match pw.selected_config() {
        Some(cfg) => {
            let icon = match cfg.kind {
                RunConfigKind::Flutter => icons::flutter(13.0, theme::FLUTTER_CYAN),
                RunConfigKind::Android => icons::android(13.0, theme::ANDROID_GREEN),
            };
            (cfg.name.clone(), icon)
        }
        None => ("选择配置".to_string(), icons::flutter(13.0, theme::TEXT_SECONDARY)),
    };

    let config_selector = button(
        row![
            cfg_icon,
            text(cfg_label).size(12).color(theme::TEXT_PRIMARY),
            icons::chevron_down(12.0, theme::TEXT_SECONDARY),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([5, 10]))
    .style(theme::selector_pill_button)
    .on_press(Message::ToggleOverlay(win_id, OverlayToggle::Config));

    // 3. Device selector dropdown trigger (图 1 + Multi-device)
    let compatible = app.compatible_devices(pw.project.kind);
    let selected_connected: Vec<_> = pw
        .selected_device_ids
        .iter()
        .filter_map(|id| {
            compatible
                .iter()
                .find(|d| &d.id == id && d.is_runnable_now())
                .copied()
        })
        .collect();

    let (dev_badge_text, dev_badge_color, dev_label) = match selected_connected.len() {
        0 => (
            "DEV",
            theme::TEXT_MUTED,
            if app.refreshing_devices {
                "扫描设备中...".to_string()
            } else {
                "选择设备 / 启动模拟器".to_string()
            },
        ),
        1 => {
            let d = selected_connected[0];
            (
                d.platform.icon_label(),
                platform_color(d.platform),
                truncate_label(&d.name, 24),
            )
        }
        n => (
            "MULTI",
            theme::ACCENT_BLUE,
            format!("并行运行 ({n} 台设备)"),
        ),
    };

    let device_selector = button(
        row![
            kind_pill(dev_badge_text, dev_badge_color),
            text(dev_label).size(12).color(theme::TEXT_PRIMARY),
            icons::chevron_down(12.0, theme::TEXT_SECONDARY),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([5, 10]))
    .style(theme::selector_pill_button)
    .on_press(Message::ToggleOverlay(win_id, OverlayToggle::Device));

    // 4. Build mode quick cycle button (Debug / Profile / Release)
    let next_mode = match pw.build_mode {
        BuildMode::Debug => BuildMode::Profile,
        BuildMode::Profile => BuildMode::Release,
        BuildMode::Release => BuildMode::Debug,
    };
    let mode_btn = button(text(pw.build_mode.label()).size(11))
        .padding(Padding::from([5, 8]))
        .style(theme::selector_pill_button)
        .on_press(Message::SetBuildMode(win_id, next_mode));

    // 5. Run / Stop / Hot Reload / Hot Restart / DevTools buttons
    let active_tab = pw.active_tab();
    let is_active_running = active_tab.is_some_and(|t| t.is_running());
    let run_label = if is_active_running {
        "运行中".to_string()
    } else if selected_connected.len() > 1 {
        format!("并行({})", selected_connected.len())
    } else {
        "运行".to_string()
    };
    let mut run_btn = button(row![
        if is_active_running {
            icons::play(12.0, theme::TEXT_MUTED)
        } else {
            icons::play(12.0, theme::RUN_GREEN)
        },
        text(run_label).size(12),
    ]
    .spacing(5)
    .align_y(Alignment::Center))
    .padding(Padding::from([5, 11]))
    .style(theme::run_action_button);
    if !is_active_running {
        run_btn = run_btn.on_press(Message::RunSelected(win_id));
    }

    let is_active_flutter_running = active_tab.is_some_and(|t| {
        matches!(
            &t.kind,
            TabKind::RunSession {
                config_kind: RunConfigKind::Flutter,
                status,
                runner: Some(_),
                ..
            } if status.is_active()
        )
    });
    let has_devtools = active_tab.is_some_and(|t| {
        matches!(
            &t.kind,
            TabKind::RunSession {
                status,
                devtools_url: Some(_),
                ..
            } if status.is_active()
        )
    });

    let stop_icon_color = if is_active_running {
        theme::STOP_RED
    } else {
        theme::TEXT_MUTED
    };
    let mut stop_btn = button(
        row![icons::stop(11.0, stop_icon_color), text("停止").size(12)]
            .spacing(5)
            .align_y(Alignment::Center),
    )
    .padding(Padding::from([5, 10]))
    .style(theme::stop_action_button);
    if is_active_running {
        stop_btn = stop_btn.on_press(Message::StopActiveTab(win_id));
    }

    let mut action_row = row![run_btn, stop_btn].spacing(6).align_y(Alignment::Center);

    if pw.project.kind == ProjectKind::Flutter || is_active_flutter_running {
        let reload_icon_color = if is_active_flutter_running {
            theme::WARN_AMBER
        } else {
            theme::TEXT_MUTED
        };
        let mut hr_btn = button(
            row![
                icons::lightning(12.0, reload_icon_color),
                text("热重载").size(12),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        )
        .padding(Padding::from([5, 9]))
        .style(theme::reload_action_button);
        let mut hrt_btn = button(
            row![
                icons::refresh(12.0, reload_icon_color),
                text("热重启").size(12),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        )
        .padding(Padding::from([5, 9]))
        .style(theme::reload_action_button);
        if is_active_flutter_running {
            hr_btn = hr_btn.on_press(Message::HotReloadActiveTab(win_id));
            hrt_btn = hrt_btn.on_press(Message::HotRestartActiveTab(win_id));
        }
        action_row = action_row.push(hr_btn).push(hrt_btn);

        if has_devtools {
            action_row = action_row.push(
                button(text("DevTools").size(11))
                    .padding(Padding::from([5, 9]))
                    .style(theme::selector_pill_button)
                    .on_press(Message::OpenDevTools(win_id)),
            );
        }
    }

    // 6. SDK summary pill (Flutter version + JDK version)
    let sdk_summary = build_sdk_pill_text(pw);
    let sdk_btn = button(text(sdk_summary).size(11).color(theme::TEXT_SECONDARY))
        .padding(Padding::from([5, 9]))
        .style(theme::ghost_button)
        .on_press(Message::OpenSdkModal(win_id));

    // 7. Tools menu (`pub get`, `flutter clean`, `gradlew clean`, open project, logcat)
    let tools_btn = button(
        row![
            text("工具").size(12),
            icons::chevron_down(12.0, theme::TEXT_SECONDARY),
        ]
        .spacing(4)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([5, 9]))
    .style(theme::selector_pill_button)
    .on_press(Message::ToggleOverlay(win_id, OverlayToggle::Tools));

    let open_new_btn = button(text("+ 窗口").size(12))
        .padding(Padding::from([5, 9]))
        .style(theme::ghost_button)
        .on_press(Message::PickProjectFolder);

    let bar = row![
        project_badge,
        Space::with_width(8),
        config_selector,
        device_selector,
        mode_btn,
        action_row,
        Space::with_width(Length::Fill),
        sdk_btn,
        tools_btn,
        open_new_btn,
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    container(bar)
        .padding(Padding::from([7, 10]))
        .width(Length::Fill)
        .style(theme::toolbar_container)
        .into()
}

fn build_sdk_pill_text(pw: &ProjectWindow) -> String {
    let mut parts = Vec::new();
    if pw.project.kind == ProjectKind::Flutter {
        if let Some(f) = &pw.project.resolved_sdk.flutter {
            let ver = f.version.as_deref().unwrap_or(&f.name);
            parts.push(format!("Flutter {ver}"));
        } else {
            parts.push("无 Flutter".to_string());
        }
    }
    if let Some(jdk) = &pw.project.resolved_sdk.jdk {
        if let Some(major) = jdk.major_version {
            parts.push(format!("JDK {major}"));
        } else {
            parts.push("JDK".to_string());
        }
    }
    if parts.is_empty() {
        "SDK 环境".to_string()
    } else {
        parts.join(" · ")
    }
}

fn truncate_label(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}
