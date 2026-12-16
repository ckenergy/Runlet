use crate::app::{
    App, ConsoleTab, CopyMode, Message, ProjectWindow, StreamView, TabKind,
    format_log_for_clipboard,
};
use crate::model::{DevicePlatform, LogLevel};
use crate::theme;
use crate::ui::{icons, status_color};
use iced::widget::{Space, button, column, container, horizontal_rule, row, scrollable, text, text_input};
use iced::{Alignment, Color, Element, Font, Length, Padding, window};

const MAX_RENDERED_LINES: usize = 800;

pub fn view_project_console<'a>(
    app: &'a App,
    win_id: window::Id,
    pw: &'a ProjectWindow,
) -> Element<'a, Message> {
    // Tab strip
    let mut tab_strip = row![].spacing(5).align_y(Alignment::Center);
    for tab in &pw.tabs {
        let is_active = pw.active_tab_id.as_deref() == Some(tab.id.as_str());
        let dot_color = match &tab.kind {
            TabKind::RunSession { status, .. }
            | TabKind::Maintenance { status, .. }
            | TabKind::CommandLine { status, .. } => {
                status_color(status)
            }
            TabKind::StandaloneLogcat { logcat, .. } => {
                if logcat.is_some() {
                    theme::ANDROID_GREEN
                } else {
                    theme::TEXT_MUTED
                }
            }
        };

        let select_id = tab.id.clone();
        let close_id = tab.id.clone();

        let tab_pill = row![
            button(
                row![
                    icons::dot(9.0, dot_color),
                    text(&tab.title).size(12),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .padding(Padding::from([4, 8]))
            .style(theme::tab_button(is_active))
            .on_press(Message::SelectTab(win_id, select_id)),
            button(icons::close(11.0, theme::TEXT_MUTED))
                .padding(Padding::from([4, 5]))
                .style(theme::ghost_button)
                .on_press(Message::CloseTab(win_id, close_id)),
        ]
        .spacing(1)
        .align_y(Alignment::Center);

        tab_strip = tab_strip.push(tab_pill);
    }

    tab_strip = tab_strip
        .push(Space::with_width(4))
        .push(
            button(text("+ Logcat").size(11).color(theme::ANDROID_GREEN))
                .padding(Padding::from([4, 9]))
                .style(theme::selector_pill_button)
                .on_press(Message::AddStandaloneLogcatTab(win_id)),
        )
        .push(
            button(text("+ 命令行").size(11).color(theme::FLUTTER_CYAN))
                .padding(Padding::from([4, 9]))
                .style(theme::selector_pill_button)
                .on_press(Message::AddCommandLineTab(win_id)),
        )
        .push(Space::with_width(Length::Fill));

    let tab_bar = container(tab_strip)
        .padding(Padding::from([5, 10]))
        .width(Length::Fill)
        .style(theme::toolbar_container);

    let content: Element<'a, Message> = match pw.active_tab() {
        Some(tab) => view_single_tab_console(app, win_id, tab, Some(pw)),
        None => view_empty_console(app, win_id, pw),
    };

    column![tab_bar, content]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn view_empty_console<'a>(
    app: &'a App,
    win_id: window::Id,
    pw: &'a ProjectWindow,
) -> Element<'a, Message> {
    let cfg_info = pw
        .selected_config()
        .map(|c| format!("当前配置: {} ({})", c.name, c.summary()))
        .unwrap_or_else(|| "尚未选择运行配置".to_string());

    let dev_count = app
        .compatible_devices(pw.project.kind)
        .iter()
        .filter(|d| d.is_runnable_now())
        .count();

    container(
        column![
            text(&pw.project.name).size(20).color(theme::TEXT_WHITE),
            text(cfg_info).size(13).color(theme::TEXT_SECONDARY),
            text(format!(
                "已就绪兼容设备: {} 台 · Flutter: {} · JDK: {}",
                dev_count,
                pw.project
                    .resolved_sdk
                    .flutter
                    .as_ref()
                    .map(|f| f.display_label())
                    .unwrap_or_else(|| "无".to_string()),
                pw.project
                    .resolved_sdk
                    .jdk
                    .as_ref()
                    .map(|j| j.display_label())
                    .unwrap_or_else(|| "默认".to_string()),
            ))
            .size(12)
            .color(theme::TEXT_MUTED),
            Space::with_height(8),
            row![
                button(
                    row![
                        icons::play(13.0, theme::RUN_GREEN),
                        text("立即运行 (Cmd+R)").size(13),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                    .padding([8, 18])
                    .style(theme::run_action_button)
                    .on_press(Message::RunSelected(win_id)),
                button(text("+ 打开 Logcat 标签").size(13))
                    .padding([8, 16])
                    .style(theme::selector_pill_button)
                    .on_press(Message::AddStandaloneLogcatTab(win_id)),
            ]
            .spacing(10),
        ]
        .spacing(8)
        .align_x(Alignment::Center),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .center_x(Length::Fill)
    .center_y(Length::Fill)
    .style(theme::console_container)
    .into()
}

pub fn view_single_tab_console<'a>(
    app: &'a App,
    win_id: window::Id,
    tab: &'a ConsoleTab,
    _pw: Option<&'a ProjectWindow>,
) -> Element<'a, Message> {
    let tab_id = tab.id.clone();

    // Optional sub-header for Stream View switch (RunSession on Android) OR Standalone Logcat device/package selector
    let sub_header: Option<Element<'a, Message>> = match &tab.kind {
        TabKind::RunSession {
            device_name,
            device_platform,
            package_id,
            status,
            app_logcat_pid,
            view,
            ..
        } => {
            let mut r = row![
                text(format!("状态: {}", status.label()))
                    .size(11)
                    .color(status_color(status)),
                text(format!("设备: {device_name}"))
                    .size(11)
                    .color(theme::TEXT_SECONDARY),
            ]
            .spacing(12)
            .align_y(Alignment::Center);

            if *device_platform == DevicePlatform::Android {
                let run_tab_id = tab_id.clone();
                let lc_tab_id = tab_id.clone();
                let lc_label = match (package_id.as_deref(), app_logcat_pid.as_deref()) {
                    (Some(pkg), Some(pid)) => format!("应用 Logcat ({pkg} · PID:{pid})"),
                    (Some(pkg), None) => format!("应用 Logcat ({pkg})"),
                    (None, _) => "设备 Logcat".to_string(),
                };
                r = r
                    .push(Space::with_width(8))
                    .push(
                        button(text("Run 输出").size(11))
                            .padding([3, 9])
                            .style(theme::filter_chip_button(
                                *view == StreamView::RunOutput,
                                theme::FLUTTER_CYAN,
                            ))
                            .on_press(Message::SwitchStreamView(
                                win_id,
                                run_tab_id,
                                StreamView::RunOutput,
                            )),
                    )
                    .push(
                        button(text(lc_label).size(11))
                            .padding([3, 9])
                            .style(theme::filter_chip_button(
                                *view == StreamView::AppLogcat,
                                theme::ANDROID_GREEN,
                            ))
                            .on_press(Message::SwitchStreamView(
                                win_id,
                                lc_tab_id,
                                StreamView::AppLogcat,
                            )),
                    );
            }

            Some(
                container(r)
                    .padding(Padding::from([5, 10]))
                    .width(Length::Fill)
                    .style(theme::surface_container)
                    .into(),
            )
        }
        TabKind::StandaloneLogcat {
            device_id,
            package_filter,
            custom_pkg_input,
            available_packages,
            pid,
            ..
        } => Some(view_standalone_logcat_controls(
            app,
            win_id,
            &tab_id,
            device_id.as_deref(),
            package_filter.as_deref(),
            custom_pkg_input,
            available_packages,
            pid.as_deref(),
        )),
        TabKind::Maintenance { status, .. } => Some(
            container(
                row![text(format!("任务状态: {}", status.label()))
                    .size(11)
                    .color(status_color(status))]
                .align_y(Alignment::Center),
            )
            .padding(Padding::from([4, 10]))
            .width(Length::Fill)
            .style(theme::surface_container)
            .into(),
        ),
        TabKind::CommandLine { status, command_input, command_queue, .. } => {
            let run_id = tab_id.clone();
            let stop_id = tab_id.clone();
            let running = status.is_active();
            let mut controls = row![
                text(if status.is_active() {
                    format!("运行中 · 排队 {} 条", command_queue.len())
                } else {
                    format!("状态: {}", status.label())
                }).size(11).color(status_color(status)),
                text_input("输入命令并回车；运行中提交会排队（↑↓ 查看历史）", command_input)
                    .size(12)
                    .padding(Padding::from([11, 9]))
                    .width(Length::Fill)
                    .style(theme::dark_text_input)
                    .on_input({
                        let input_id = tab_id.clone();
                        move |value| Message::CommandLineInputChanged(win_id, input_id.clone(), value)
                    })
                    .id(iced::widget::text_input::Id::new(tab_id.clone()))
                    .on_submit(Message::RunCommandLine(win_id, run_id.clone())),
            ]
            .spacing(8)
            .align_y(Alignment::Center);
            controls = controls.push(
                button(text(if running { "发送" } else { "运行" }).size(11))
                    .padding([4, 10])
                    .style(theme::run_action_button)
                    .on_press(Message::RunCommandLine(win_id, run_id)),
            );
            if running {
                controls = controls.push(
                    button(text("停止").size(11))
                        .padding([4, 10])
                        .style(theme::stop_action_button)
                        .on_press(Message::StopCommandLine(win_id, stop_id)),
                );
            }
            Some(container(controls)
                .padding(Padding::from([5, 10]))
                .width(Length::Fill)
                .style(theme::surface_container)
                .into())
        }
    };

    // Filter & AI Copy toolbar
    let command_queue_panel: Option<Element<'a, Message>> = match &tab.kind {
        TabKind::CommandLine { command_queue, .. } if !command_queue.is_empty() => {
            let mut queue_rows = column![].spacing(3);
            for (index, command) in command_queue.iter().enumerate() {
                queue_rows = queue_rows.push(
                    row![
                        text(format!("{}", index + 1))
                            .size(11)
                            .color(theme::WARN_AMBER)
                            .width(Length::Fixed(24.0)),
                        text(command)
                            .size(11)
                            .font(Font::MONOSPACE)
                            .color(theme::TEXT_PRIMARY)
                            .width(Length::Fill),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                );
            }
            Some(
                container(
                    column![
                        text(format!("排队命令 · {}", command_queue.len()))
                            .size(11)
                            .color(theme::WARN_AMBER),
                        scrollable(queue_rows)
                            .height(Length::Fixed(62.0))
                            .style(theme::dark_scrollable),
                    ]
                    .spacing(4),
                )
                .padding(Padding::from([6, 10]))
                .width(Length::Fill)
                .style(theme::surface_container)
                .into(),
            )
        }
        _ => None,
    };

    let filter_bar = view_filter_bar(win_id, tab);

    // Filtered log rows
    let logs = tab.active_logs();
    let compiled_re = tab.filter.compile_regex();
    let matching: Vec<_> = logs
        .iter()
        .filter(|l| tab.filter.matches(l, compiled_re.as_ref()))
        .collect();
    let total_matching = matching.len();
    let visible: &[&_] = if let Some(anchor_seq) = tab.paused_anchor_seq {
        // Keep the top anchored so visible rows NEVER shift while paused,
        // while still appending newly arrived lines below so the user can scroll down freely.
        let start_idx = matching
            .iter()
            .position(|l| l.seq >= anchor_seq)
            .unwrap_or_else(|| total_matching.saturating_sub(MAX_RENDERED_LINES));
        let end_idx = (start_idx + 2400).min(total_matching);
        &matching[start_idx..end_idx]
    } else {
        let start_idx = total_matching.saturating_sub(MAX_RENDERED_LINES);
        &matching[start_idx..]
    };

    let mut log_col = column![].spacing(1).padding(Padding::from([6, 10]));

    if total_matching > MAX_RENDERED_LINES {
        log_col = log_col.push(
            container(
                text(format!(
                    "已匹配 {total_matching} 行，为保持极速流畅仅渲染最近 {MAX_RENDERED_LINES} 行（点击「复制过滤」可复制全部 {total_matching} 行）"
                ))
                .size(11)
                .color(theme::WARN_AMBER),
            )
            .padding([4, 8])
            .style(theme::surface_container),
        );
    }

    if visible.is_empty() {
        log_col = log_col.push(
            container(
                text(if logs.is_empty() {
                    "等待日志输出..."
                } else {
                    "当前过滤条件下无匹配日志"
                })
                .size(12)
                .color(theme::TEXT_MUTED),
            )
            .padding(20),
        );
    } else {
        for line in visible {
            let lvl_color = theme::log_level_color(line.level);
            let copy_text = format_log_for_clipboard(line);
            let prefix = match &line.tag {
                Some(tag) => format!("{} [{}] {}: ", line.timestamp, line.level.short(), tag),
                None => format!("{} [{}] ", line.timestamp, line.level.short()),
            };
            let prefix_is_ascii = prefix.is_ascii();

            let mut prefix_text = text(prefix)
                .size(tab.filter.log_font_size)
                .color(Color::from_rgba(lvl_color.r, lvl_color.g, lvl_color.b, 0.72));
            if prefix_is_ascii {
                prefix_text = prefix_text.font(Font::MONOSPACE);
            }
            let mut msg_text = text(&line.text)
                .size(tab.filter.log_font_size)
                .width(Length::Fill)
                .color(lvl_color);
            if line.text.is_ascii() {
                msg_text = msg_text.font(Font::MONOSPACE);
            }
            let line_btn = button(row![prefix_text, msg_text].spacing(2))
            .padding(Padding::from([1, 4]))
            .width(Length::Fill)
            .style(theme::ghost_button)
            .on_press(Message::CopySingleLine(win_id, copy_text));

            log_col = log_col.push(line_btn);
        }
    }

    let scroll_tab_id = tab.id.clone();
    let log_scroll = scrollable(log_col)
        .id(tab.scroll_id.clone())
        .width(Length::Fill)
        .height(Length::Fill)
        .style(theme::dark_scrollable)
        .on_scroll(move |vp| Message::LogScrolled(win_id, scroll_tab_id.clone(), vp));

    let mut root_col = column![].width(Length::Fill).height(Length::Fill);
    if let Some(sub) = sub_header {
        root_col = root_col.push(sub);
    }
    root_col = root_col.push(filter_bar);
    if let Some(queue_panel) = command_queue_panel {
        root_col = root_col.push(queue_panel);
    }
    root_col = root_col
        .push(horizontal_rule(1))
        .push(
            container(log_scroll)
                .width(Length::Fill)
                .height(Length::Fill)
                .style(theme::console_container),
        );

    root_col.into()
}

#[allow(clippy::too_many_arguments)]
fn view_standalone_logcat_controls<'a>(
    app: &'a App,
    win_id: window::Id,
    tab_id: &str,
    selected_dev: Option<&'a str>,
    selected_pkg: Option<&'a str>,
    custom_pkg_input: &'a str,
    available_packages: &'a [String],
    pid: Option<&'a str>,
) -> Element<'a, Message> {
    let android_devs = app.connected_android_devices();

    // Row 1: Device chips
    let mut dev_row = row![text("设备:").size(11).color(theme::TEXT_SECONDARY)]
        .spacing(6)
        .align_y(Alignment::Center);

    if android_devs.is_empty() {
        dev_row = dev_row.push(
            text("未检测到已连接的 Android 设备（请连接真机、无线 ADB 或启动模拟器）")
                .size(11)
                .color(theme::WARN_AMBER),
        );
    } else {
        for d in android_devs {
            let active = selected_dev == Some(d.id.as_str());
            dev_row = dev_row.push(
                button(text(&d.name).size(11))
                    .padding([3, 8])
                    .style(theme::filter_chip_button(active, theme::ANDROID_GREEN))
                    .on_press(Message::StandaloneLogcatPickDevice(
                        win_id,
                        tab_id.to_string(),
                        d.id.clone(),
                    )),
            );
        }
    }

    if let Some(p) = pid {
        dev_row = dev_row
            .push(Space::with_width(Length::Fill))
            .push(text(format!("PID: {p}")).size(11).color(theme::FLUTTER_CYAN));
    }

    // Row 2: Package filter (All + manual input + top installed packages)
    let all_active = selected_pkg.is_none();
    let mut pkg_row = row![
        text("包名:").size(11).color(theme::TEXT_SECONDARY),
        button(text("全部进程").size(11))
            .padding([3, 8])
            .style(theme::filter_chip_button(all_active, theme::ACCENT_BLUE))
            .on_press(Message::StandaloneLogcatPickPackage(
                win_id,
                tab_id.to_string(),
                None,
            )),
        text_input("输入包名过滤 (如 com.example.app) 回车应用", custom_pkg_input)
            .size(11)
            .padding([4, 8])
            .width(Length::Fixed(240.0))
            .style(theme::dark_text_input)
            .on_input({
                let tid = tab_id.to_string();
                move |v| Message::StandaloneLogcatCustomPkgInput(win_id, tid.clone(), v)
            })
            .on_submit(Message::StandaloneLogcatApplyCustomPkg(
                win_id,
                tab_id.to_string(),
            )),
        button(text("应用").size(11))
            .padding([3, 8])
            .style(theme::selector_pill_button)
            .on_press(Message::StandaloneLogcatApplyCustomPkg(
                win_id,
                tab_id.to_string(),
            )),
        button(
            row![
                icons::refresh(11.0, theme::TEXT_SECONDARY),
                text("刷新包列表").size(11),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        )
            .padding([3, 8])
            .style(theme::ghost_button)
            .on_press(Message::StandaloneLogcatRefreshPackages(
                win_id,
                tab_id.to_string(),
            )),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    if let Some(pkg) = selected_pkg {
        pkg_row = pkg_row.push(
            text(format!("当前: {pkg}"))
                .size(11)
                .color(theme::ANDROID_GREEN),
        );
    }

    let mut wrapper = column![dev_row, pkg_row].spacing(6);

    if !available_packages.is_empty() {
        let mut quick_pkgs = row![text("已装应用:").size(10).color(theme::TEXT_MUTED)]
            .spacing(4)
            .align_y(Alignment::Center);
        for pkg in available_packages.iter().take(6) {
            let active = selected_pkg == Some(pkg.as_str());
            let short = pkg.rsplit('.').take(2).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join(".");
            quick_pkgs = quick_pkgs.push(
                button(text(short).size(10))
                    .padding([2, 6])
                    .style(theme::filter_chip_button(active, theme::ANDROID_GREEN))
                    .on_press(Message::StandaloneLogcatPickPackage(
                        win_id,
                        tab_id.to_string(),
                        Some(pkg.clone()),
                    )),
            );
        }
        wrapper = wrapper.push(quick_pkgs);
    }

    container(wrapper)
        .padding(Padding::from([6, 10]))
        .width(Length::Fill)
        .style(theme::surface_container)
        .into()
}

fn view_filter_bar<'a>(win_id: window::Id, tab: &'a ConsoleTab) -> Element<'a, Message> {
    let tid = tab.id.clone();
    let levels = [
        (LogLevel::Verbose, "V"),
        (LogLevel::Debug, "D"),
        (LogLevel::Info, "I"),
        (LogLevel::Warn, "W"),
        (LogLevel::Error, "E"),
    ];

    let mut level_chips = row![].spacing(3).align_y(Alignment::Center);
    for (lvl, label) in levels {
        let active = tab.filter.level_enabled(lvl);
        level_chips = level_chips.push(
            button(text(label).size(11))
                .padding([3, 7])
                .style(theme::filter_chip_button(active, theme::log_level_color(lvl)))
                .on_press(Message::ToggleLogLevel(win_id, tid.clone(), lvl)),
        );
    }

    let search_input = text_input("过滤关键词 / Tag...", &tab.filter.search)
        .size(12)
        .padding([4, 8])
        .width(Length::Fixed(210.0))
        .style(theme::dark_text_input)
        .on_input({
            let tid_s = tid.clone();
            move |v| Message::LogSearchChanged(win_id, tid_s.clone(), v)
        });

    let regex_btn = button(text(".*").size(11))
        .padding([3, 7])
        .style(theme::filter_chip_button(
            tab.filter.use_regex,
            theme::ACCENT_BLUE,
        ))
        .on_press(Message::ToggleRegex(win_id, tid.clone()));

    let pending_n = tab.new_lines_while_paused;
    let auto_scroll_label = if tab.filter.auto_scroll {
        "滚底".to_string()
    } else if pending_n > 0 {
        format!("暂停 (+{pending_n})")
    } else {
        "暂停".to_string()
    };
    let auto_scroll_btn = button(
        row![
            if tab.filter.auto_scroll {
                icons::arrow_down(11.0, theme::FLUTTER_CYAN)
            } else {
                icons::pause(11.0, theme::WARN_AMBER)
            },
            text(auto_scroll_label).size(11),
        ]
        .spacing(4)
        .align_y(Alignment::Center),
    )
        .padding([3, 8])
        .style(theme::filter_chip_button(
            tab.filter.auto_scroll,
            theme::FLUTTER_CYAN,
        ))
        .on_press(Message::ToggleAutoScroll(win_id, tid.clone()));

    let clear_btn = button(text("清空").size(11))
        .padding([3, 8])
        .style(theme::ghost_button)
        .on_press(Message::ClearTabLogs(win_id, tid.clone()));

    // AI Workflow copy helpers
    let copy_errors_btn = button(text("复制报错").size(11))
        .padding([3, 8])
        .style(theme::filter_chip_button(true, theme::STOP_RED))
        .on_press(Message::CopyLogs(win_id, tid.clone(), CopyMode::ErrorsOnly));

    let copy_filtered_btn = button(text("复制过滤").size(11))
        .padding([3, 8])
        .style(theme::selector_pill_button)
        .on_press(Message::CopyLogs(win_id, tid.clone(), CopyMode::FilteredAll));

    let copy_last_btn = button(text("近100行").size(11))
        .padding([3, 8])
        .style(theme::selector_pill_button)
        .on_press(Message::CopyLogs(win_id, tid.clone(), CopyMode::Last100));

    let count_text = text(format!("{} 行", tab.active_logs().len()))
        .size(11)
        .color(theme::TEXT_MUTED);

    let font_down_btn = button(text("A−").size(11))
        .padding([3, 6])
        .style(theme::selector_pill_button)
        .on_press(Message::AdjustLogFontSize(win_id, tid.clone(), -1));
    let font_size_text = text(format!("{} px", tab.filter.log_font_size))
        .size(10)
        .color(theme::TEXT_MUTED);
    let font_up_btn = button(text("A+").size(11))
        .padding([3, 6])
        .style(theme::selector_pill_button)
        .on_press(Message::AdjustLogFontSize(win_id, tid.clone(), 1));

    container(
        row![
            level_chips,
            search_input,
            regex_btn,
            auto_scroll_btn,
            clear_btn,
            Space::with_width(Length::Fill),
            font_down_btn,
            font_size_text,
            font_up_btn,
            count_text,
            copy_errors_btn,
            copy_filtered_btn,
            copy_last_btn,
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding(Padding::from([5, 10]))
    .width(Length::Fill)
    .style(theme::toolbar_container)
    .into()
}
