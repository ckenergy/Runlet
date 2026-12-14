pub mod console;
pub mod icons;
pub mod overlays;
pub mod toolbar;

use crate::app::{ActiveOverlay, App, LogcatWindow, Message, ProjectWindow, WindowState};
use crate::model::{DevicePlatform, ProjectKind, SessionStatus};
use crate::theme;
use iced::widget::{Space, button, column, container, horizontal_rule, row, scrollable, stack, text};
use iced::{Alignment, Color, Element, Length, Padding, window};

pub fn view_window<'a>(app: &'a App, win_id: window::Id) -> Element<'a, Message> {
    match app.windows.get(&win_id) {
        Some(WindowState::Launcher) => view_launcher(app),
        Some(WindowState::Project(pw)) => view_project_window(app, win_id, pw),
        Some(WindowState::StandaloneLogcat(lw)) => view_standalone_logcat_window(app, win_id, lw),
        None => container(text("窗口已关闭").color(theme::TEXT_SECONDARY))
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .into(),
    }
}

fn view_launcher<'a>(app: &'a App) -> Element<'a, Message> {
    let header = row![
        column![
            text("Runlet").size(24).color(theme::TEXT_WHITE),
            text("极致轻量 · 纯 Rust + Iced 的 Flutter & Android 运行器与日志台")
                .size(13)
                .color(theme::TEXT_SECONDARY),
        ]
        .spacing(4),
        Space::with_width(Length::Fill),
        button(text("打开项目目录...").size(13))
            .padding([8, 16])
            .style(theme::primary_blue_button)
            .on_press(Message::PickProjectFolder),
        button(text("独立 Logcat").size(13))
            .padding([8, 14])
            .style(theme::selector_pill_button)
            .on_press(Message::OpenStandaloneLogcatWindow),
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    let recent_section: Element<'a, Message> = if app.store.recent_projects.is_empty() {
        container(
            column![
                text("还没有打开过项目").size(15).color(theme::TEXT_PRIMARY),
                text("点击右上角「打开项目目录...」选择任意 Flutter 或 Android 项目，会自动读取 .idea 运行配置、FVM 和 JDK 版本。")
                    .size(12)
                    .color(theme::TEXT_SECONDARY),
            ]
            .spacing(8)
            .align_x(Alignment::Center),
        )
        .padding(40)
        .width(Length::Fill)
        .center_x(Length::Fill)
        .style(theme::surface_container)
        .into()
    } else {
        let mut list = column![].spacing(6);
        for item in &app.store.recent_projects {
            let badge_color = project_kind_color(item.kind);
            let open_path = item.path.clone();
            let remove_path = item.path.clone();
            let item_row = row![
                button(
                    row![
                        kind_pill(item.kind.label(), badge_color),
                        column![
                            text(&item.name).size(14).color(theme::TEXT_WHITE),
                            text(item.path.to_string_lossy().to_string())
                                .size(11)
                                .color(theme::TEXT_SECONDARY),
                        ]
                        .spacing(2)
                        .width(Length::Fill),
                    ]
                    .spacing(12)
                    .align_y(Alignment::Center),
                )
                .padding([10, 12])
                .width(Length::Fill)
                .style(theme::ghost_button)
                .on_press(Message::OpenProjectPath(open_path)),
                button(icons::close(12.0, theme::TEXT_MUTED))
                    .padding([6, 10])
                    .style(theme::ghost_button)
                    .on_press(Message::RemoveRecentProject(remove_path)),
            ]
            .spacing(4)
            .align_y(Alignment::Center);

            list = list.push(container(item_row).style(theme::surface_container));
        }

        scrollable(list)
            .height(Length::Fill)
            .style(theme::dark_scrollable)
            .into()
    };

    let footer = row![
        text(format!(
            "已检测: {} 个 Flutter SDK · {} 个 JDK · {} 台设备",
            app.catalog.flutter_sdks.len(),
            app.catalog.jdks.len(),
            app.devices.len()
        ))
        .size(11)
        .color(theme::TEXT_MUTED),
        Space::with_width(Length::Fill),
        text("终端快捷命令: runlet <项目路径>")
            .size(11)
            .color(theme::TEXT_MUTED),
    ]
    .align_y(Alignment::Center);

    container(
        column![
            header,
            horizontal_rule(1),
            text("最近项目").size(13).color(theme::TEXT_SECONDARY),
            recent_section,
            horizontal_rule(1),
            footer,
        ]
        .spacing(14)
        .padding(24)
        .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

fn view_project_window<'a>(
    app: &'a App,
    win_id: window::Id,
    pw: &'a ProjectWindow,
) -> Element<'a, Message> {
    let top_bar = toolbar::view_toolbar(app, win_id, pw);
    let body = console::view_project_console(app, win_id, pw);
    let status = view_status_bar(app, pw);

    let base = column![top_bar, body, status]
        .width(Length::Fill)
        .height(Length::Fill);

    // Always keep `base` at index 0 of a `stack!` so opening/closing any dropdown or modal
    // never changes the widget tree structure or resets `scrollable` state to y=0.
    let mut layers = stack![base].width(Length::Fill).height(Length::Fill);
    if !matches!(pw.overlay, ActiveOverlay::None) {
        layers = layers.push(overlays::view_overlay(app, win_id, pw));
    }
    layers.into()
}

fn view_standalone_logcat_window<'a>(
    app: &'a App,
    win_id: window::Id,
    lw: &'a LogcatWindow,
) -> Element<'a, Message> {
    let header = container(
        row![
            kind_pill("LOGCAT", theme::ANDROID_GREEN),
            text("独立增强型 Android Logcat").size(14).color(theme::TEXT_WHITE),
            Space::with_width(Length::Fill),
            button(text("打开项目窗口...").size(12))
                .padding([5, 10])
                .style(theme::selector_pill_button)
                .on_press(Message::PickProjectFolder),
            button(
                row![
                    icons::refresh(12.0, theme::TEXT_PRIMARY),
                    text(if app.refreshing_devices { "刷新中..." } else { "刷新设备" }).size(12),
                ]
                .spacing(5)
                .align_y(Alignment::Center),
            )
                .padding([5, 10])
                .style(theme::selector_pill_button)
                .on_press(Message::RefreshDevices),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([8, 12]))
    .width(Length::Fill)
    .style(theme::toolbar_container);

    let body = console::view_single_tab_console(app, win_id, &lw.tab, None);

    let status = container(
        row![
            text(lw.toast.as_deref().unwrap_or("独立 Logcat 就绪 · 支持任意 Android 设备与按包名/PID 实时过滤"))
                .size(11)
                .color(theme::TEXT_SECONDARY),
            Space::with_width(Length::Fill),
            text("Cmd+K 清空日志").size(11).color(theme::TEXT_MUTED),
        ]
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([5, 12]))
    .width(Length::Fill)
    .style(theme::status_bar_container);

    column![header, body, status]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn view_status_bar<'a>(app: &'a App, pw: &'a ProjectWindow) -> Element<'a, Message> {
    let left_text = if let Some(toast) = &pw.toast {
        toast.clone()
    } else {
        format!(
            "{} · 快捷键: Cmd+R 运行/热重载 · Cmd+Shift+R 热重启 · Cmd+K 清空 · Cmd+O 新项目窗口",
            pw.project.root.display()
        )
    };

    let running_count = pw.tabs.iter().filter(|t| t.is_running()).count();
    let right_text = format!(
        "运行中会话: {} · 设备: {}{}",
        running_count,
        app.devices.iter().filter(|d| d.is_runnable_now()).count(),
        if app.refreshing_devices { " (刷新中)" } else { "" }
    );

    container(
        row![
            text(left_text).size(11).color(theme::TEXT_SECONDARY),
            Space::with_width(Length::Fill),
            text(right_text).size(11).color(theme::TEXT_MUTED),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([5, 12]))
    .width(Length::Fill)
    .style(theme::status_bar_container)
    .into()
}

pub fn project_kind_color(kind: ProjectKind) -> Color {
    match kind {
        ProjectKind::Flutter => theme::FLUTTER_CYAN,
        ProjectKind::AndroidNative => theme::ANDROID_GREEN,
        ProjectKind::Unknown => theme::TEXT_SECONDARY,
    }
}

pub fn platform_color(platform: DevicePlatform) -> Color {
    match platform {
        DevicePlatform::Android => theme::ANDROID_GREEN,
        DevicePlatform::Ios => theme::ACCENT_BLUE,
        DevicePlatform::MacOs => theme::FLUTTER_CYAN,
        DevicePlatform::Web => Color::from_rgb(0.32, 0.72, 0.98),
        DevicePlatform::Other => theme::TEXT_SECONDARY,
    }
}

pub fn status_color(status: &SessionStatus) -> Color {
    match status {
        SessionStatus::Running => theme::RUN_GREEN,
        SessionStatus::Starting | SessionStatus::Building | SessionStatus::Installing => {
            theme::WARN_AMBER
        }
        SessionStatus::Stopping => theme::TEXT_SECONDARY,
        SessionStatus::Stopped => theme::TEXT_MUTED,
        SessionStatus::Failed(_) => theme::STOP_RED,
    }
}

pub fn kind_pill<'a>(label: &'a str, accent: Color) -> Element<'a, Message> {
    container(text(label).size(10).color(accent))
        .padding(Padding::from([2, 6]))
        .style(theme::badge_container(Color::from_rgba(
            accent.r, accent.g, accent.b, 0.16,
        )))
        .into()
}
