use crate::app::{
    ActiveOverlay, App, ConfigEditorForm, ConfigFormField, Message, ProjectWindow, WirelessAdbForm,
};
use crate::model::{BuildMode, DevicePlatform, DeviceState, ProjectKind, RunConfigKind};
use crate::runner::MaintenanceAction;
use crate::theme;
use crate::ui::{icons, kind_pill, platform_color};
use iced::widget::{Space, button, column, container, horizontal_rule, row, scrollable, text, text_input};
use iced::{Alignment, Element, Length, window};

pub fn view_overlay<'a>(
    app: &'a App,
    win_id: window::Id,
    pw: &'a ProjectWindow,
) -> Element<'a, Message> {
    match &pw.overlay {
        ActiveOverlay::None => Space::new(0, 0).into(),
        ActiveOverlay::ConfigDropdown => view_config_dropdown(win_id, pw),
        ActiveOverlay::DeviceDropdown => view_device_dropdown(app, win_id, pw),
        ActiveOverlay::ToolsDropdown => view_tools_dropdown(app, win_id, pw),
        ActiveOverlay::ConfigEditor(form) => view_config_editor_modal(win_id, form),
        ActiveOverlay::WirelessAdb(form) => view_wireless_adb_modal(app, win_id, form),
        ActiveOverlay::SdkSettings => view_sdk_settings_modal(app, win_id, pw),
    }
}

/// 图 2: Recent Configurations dropdown with inline Run / Edit / Delete actions
fn view_config_dropdown<'a>(win_id: window::Id, pw: &'a ProjectWindow) -> Element<'a, Message> {
    let header = row![
        text("最近运行配置 (Recent Configurations)")
            .size(12)
            .color(theme::TEXT_SECONDARY),
        Space::with_width(Length::Fill),
        button(text("+ 新建配置").size(11))
            .padding([3, 8])
            .style(theme::primary_blue_button)
            .on_press(Message::OpenNewConfigEditor(win_id)),
    ]
    .align_y(Alignment::Center);

    let mut list = column![].spacing(4);
    if pw.configs.is_empty() {
        list = list.push(
            text("未检测到运行配置，点击右上角「+ 新建配置」添加")
                .size(12)
                .color(theme::TEXT_MUTED),
        );
    } else {
        for cfg in &pw.configs {
            let is_sel = pw.selected_config_id.as_deref() == Some(cfg.id.as_str());
            let kind_color = match cfg.kind {
                RunConfigKind::Flutter => theme::FLUTTER_CYAN,
                RunConfigKind::Android => theme::ANDROID_GREEN,
            };

            let row_item = row![
                button(
                    row![
                        kind_pill(
                            match cfg.kind {
                                RunConfigKind::Flutter => "FLT",
                                RunConfigKind::Android => "AND",
                            },
                            kind_color
                        ),
                        column![
                            row![
                                text(&cfg.name).size(13),
                                Space::with_width(6),
                                text(format!("[{}]", cfg.source.badge()))
                                    .size(10)
                                    .color(if is_sel {
                                        theme::TEXT_WHITE
                                    } else {
                                        theme::TEXT_MUTED
                                    }),
                            ]
                            .align_y(Alignment::Center),
                            text(cfg.summary())
                                .size(10)
                                .color(if is_sel {
                                    iced::Color::from_rgba(1.0, 1.0, 1.0, 0.8)
                                } else {
                                    theme::TEXT_SECONDARY
                                }),
                        ]
                        .spacing(2)
                        .width(Length::Fill),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                )
                .padding([6, 10])
                .width(Length::Fill)
                .style(theme::menu_row_button(is_sel))
                .on_press(Message::SelectConfig(win_id, cfg.id.clone())),
                button(icons::play(12.0, theme::RUN_GREEN))
                    .padding([6, 8])
                    .style(theme::ghost_button)
                    .on_press(Message::RunConfigDirect(win_id, cfg.id.clone())),
                button(icons::edit(12.0, theme::TEXT_SECONDARY))
                    .padding([6, 8])
                    .style(theme::ghost_button)
                    .on_press(Message::OpenEditConfigEditor(win_id, cfg.id.clone())),
                button(icons::close(11.0, theme::TEXT_MUTED))
                    .padding([6, 7])
                    .style(theme::ghost_button)
                    .on_press(Message::DeleteConfig(win_id, cfg.id.clone())),
            ]
            .spacing(2)
            .align_y(Alignment::Center);

            list = list.push(row_item);
        }
    }

    let card = container(
        column![
            header,
            horizontal_rule(1),
            scrollable(list)
                .height(Length::Shrink)
                .style(theme::dark_scrollable),
        ]
        .spacing(8)
        .padding(10)
        .max_width(440),
    )
    .width(Length::Fixed(440.0))
    .max_height(460.0)
    .style(theme::popup_card);

    dropdown_backdrop(win_id, 130.0, card.into())
}

/// 图 1: Device selector dropdown with connected devices, multi-select checkboxes,
/// bootable iOS/Android emulators, wireless ADB, uninstall/clear data, and Restart Flutter Daemon
fn view_device_dropdown<'a>(
    app: &'a App,
    win_id: window::Id,
    pw: &'a ProjectWindow,
) -> Element<'a, Message> {
    let compatible = app.compatible_devices(pw.project.kind);
    let connected: Vec<_> = compatible
        .iter()
        .filter(|d| d.state == DeviceState::Connected)
        .copied()
        .collect();
    let bootable_ios: Vec<_> = compatible
        .iter()
        .filter(|d| d.state == DeviceState::BootableIosSimulator)
        .copied()
        .collect();
    let bootable_avds: Vec<_> = compatible
        .iter()
        .filter(|d| d.state == DeviceState::BootableAndroidAvd)
        .copied()
        .collect();

    let mut content = column![
        row![
            text("选择运行设备").size(12).color(theme::TEXT_SECONDARY),
            Space::with_width(Length::Fill),
            text("勾选方框可多设备并行运行")
                .size(10)
                .color(theme::TEXT_MUTED),
        ]
        .align_y(Alignment::Center),
        horizontal_rule(1),
    ]
    .spacing(6);

    // Group 1: Connected devices
    if connected.is_empty() {
        content = content.push(
            text("暂无已连接的兼容设备，可下方启动模拟器或连接无线 ADB")
                .size(11)
                .color(theme::TEXT_MUTED),
        );
    } else {
        for dev in &connected {
            let is_selected = pw.selected_device_ids.contains(&dev.id);
            let dev_row = row![
                button(icons::checkbox(
                    is_selected,
                    14.0,
                    if is_selected {
                        theme::ACCENT_BLUE
                    } else {
                        theme::TEXT_MUTED
                    },
                ))
                .padding([5, 6])
                .style(theme::ghost_button)
                .on_press(Message::ToggleMultiDevice(win_id, dev.id.clone())),
                button(
                    row![
                        kind_pill(dev.platform.icon_label(), platform_color(dev.platform)),
                        text(dev.display_label()).size(13),
                        Space::with_width(Length::Fill),
                        text(dev.detail.as_deref().unwrap_or(""))
                            .size(10)
                            .color(if is_selected {
                                iced::Color::from_rgba(1.0, 1.0, 1.0, 0.78)
                            } else {
                                theme::TEXT_MUTED
                            }),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                )
                .padding([6, 8])
                .width(Length::Fill)
                .style(theme::menu_row_button(is_selected))
                .on_press(Message::SelectSingleDevice(win_id, dev.id.clone())),
            ]
            .spacing(2)
            .align_y(Alignment::Center);

            content = content.push(dev_row);
        }
    }

    // Group 2: Bootable iOS Simulator (matching Image 1 middle divider)
    if !bootable_ios.is_empty() {
        content = content.push(horizontal_rule(1));
        for dev in bootable_ios {
            let dev_clone = dev.clone();
            content = content.push(
                button(
                    row![
                        kind_pill("iOS", theme::ACCENT_BLUE),
                        text("Open iOS Simulator").size(13),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                )
                .padding([6, 10])
                .width(Length::Fill)
                .style(theme::menu_row_button(false))
                .on_press(Message::LaunchEmulator(win_id, dev_clone)),
            );
        }
    }

    // Group 3: Bootable Android Emulators (matching Image 1)
    if !bootable_avds.is_empty() {
        content = content.push(horizontal_rule(1));
        for dev in bootable_avds {
            let dev_clone = dev.clone();
            content = content.push(
                button(
                    row![
                        kind_pill("AND", theme::ANDROID_GREEN),
                        text(format!("Open Android Emulator: {}", dev.name)).size(13),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                )
                .padding([6, 10])
                .width(Length::Fill)
                .style(theme::menu_row_button(false))
                .on_press(Message::LaunchEmulator(win_id, dev_clone)),
            );
        }
    }

    // Group 4: Wireless ADB & Android App Quick Actions
    content = content.push(horizontal_rule(1));
    let selected_android_id = pw
        .selected_device_ids
        .iter()
        .find_map(|id| {
            connected
                .iter()
                .find(|d| &d.id == id && d.platform == DevicePlatform::Android)
                .map(|d| d.id.clone())
        });

    let mut device_ops = row![
        button(text("无线 ADB 连接...").size(11))
            .padding([5, 9])
            .style(theme::selector_pill_button)
            .on_press(Message::OpenWirelessAdbModal(win_id)),
    ]
    .spacing(6);

    if let Some(android_id) = selected_android_id {
        device_ops = device_ops
            .push(
                button(text("清除应用数据").size(11))
                    .padding([5, 9])
                    .style(theme::selector_pill_button)
                    .on_press(Message::ClearAppData(win_id, android_id.clone())),
            )
            .push(
                button(text("卸载当前 App").size(11))
                    .padding([5, 9])
                    .style(theme::stop_action_button)
                    .on_press(Message::UninstallApp(win_id, android_id)),
            );
    }
    content = content.push(device_ops);

    // Bottom blue action bar (matching Image 1's "Restart Flutter Daemon" bar!)
    let bottom_label = if pw.project.kind == ProjectKind::Flutter {
        "Restart Flutter Daemon & 刷新设备"
    } else {
        "刷新 ADB 设备与模拟器列表"
    };
    content = content.push(
        button(
            row![
                icons::refresh(13.0, theme::TEXT_WHITE),
                text(bottom_label).size(12).color(theme::TEXT_WHITE),
            ]
            .spacing(7)
            .align_y(Alignment::Center),
        )
        .padding([7, 12])
        .width(Length::Fill)
        .style(theme::primary_blue_button)
        .on_press(if pw.project.kind == ProjectKind::Flutter {
            Message::RestartFlutterDaemon(win_id)
        } else {
            Message::RefreshDevices
        }),
    );

    let card = container(
        scrollable(content.padding(10))
            .height(Length::Shrink)
            .style(theme::dark_scrollable),
    )
    .width(Length::Fixed(420.0))
    .max_height(520.0)
    .style(theme::popup_card);

    dropdown_backdrop(win_id, 270.0, card.into())
}

fn view_tools_dropdown<'a>(
    app: &'a App,
    win_id: window::Id,
    pw: &'a ProjectWindow,
) -> Element<'a, Message> {
    let mut items = column![].spacing(4);

    if pw.project.kind == ProjectKind::Flutter {
        items = items
            .push(menu_action(
                "flutter pub get",
                Message::RunMaintenance(win_id, MaintenanceAction::FlutterPubGet),
            ))
            .push(menu_action(
                "flutter clean",
                Message::RunMaintenance(win_id, MaintenanceAction::FlutterClean),
            ));
    }

    items = items
        .push(menu_action(
            "./gradlew clean",
            Message::RunMaintenance(win_id, MaintenanceAction::GradleClean),
        ))
        .push(horizontal_rule(1))
        .push(menu_action(
            "重新扫描 .idea/ 运行配置",
            Message::ReloadProjectConfigs(win_id),
        ))
        .push(menu_action(
            "SDK / FVM / JDK 环境设置...",
            Message::OpenSdkModal(win_id),
        ))
        .push(menu_action(
            "无线 ADB 配对与连接...",
            Message::OpenWirelessAdbModal(win_id),
        ))
        .push(horizontal_rule(1))
        .push(menu_action(
            "打开独立 Logcat 窗口",
            Message::OpenStandaloneLogcatWindow,
        ))
        .push(menu_action(
            "打开新项目窗口... (Cmd+O)",
            Message::PickProjectFolder,
        ));

    let other_recents: Vec<_> = app
        .store
        .recent_projects
        .iter()
        .filter(|r| r.path != pw.project.root)
        .take(5)
        .collect();
    if !other_recents.is_empty() {
        items = items
            .push(horizontal_rule(1))
            .push(text("最近项目（新窗口打开）").size(10).color(theme::TEXT_MUTED));
        for rec in other_recents {
            let label = format!("[{}] {}", rec.kind.label(), rec.name);
            items = items.push(
                button(text(label).size(12))
                    .padding([5, 10])
                    .width(Length::Fill)
                    .style(theme::menu_row_button(false))
                    .on_press(Message::OpenProjectPath(rec.path.clone())),
            );
        }
    }

    let card = container(items.padding(8))
        .width(Length::Fixed(260.0))
        .style(theme::popup_card);

    // Align near top-right toolbar
    let overlay = column![
        Space::with_height(42),
        row![Space::with_width(Length::Fill), card, Space::with_width(60)],
        Space::with_height(Length::Fill),
    ]
    .width(Length::Fill)
    .height(Length::Fill);

    stack_with_close_backdrop(win_id, overlay.into(), false)
}

fn menu_action<'a>(label: &'a str, msg: Message) -> Element<'a, Message> {
    button(text(label).size(12))
        .padding([6, 10])
        .width(Length::Fill)
        .style(theme::menu_row_button(false))
        .on_press(msg)
        .into()
}

fn view_config_editor_modal<'a>(
    win_id: window::Id,
    form: &'a ConfigEditorForm,
) -> Element<'a, Message> {
    let title = if form.editing_id.is_some() {
        "编辑运行配置（保存在本地，不修改项目 .idea）"
    } else {
        "新建运行配置"
    };

    let kind_row = row![
        text("配置类型:").size(12).color(theme::TEXT_SECONDARY).width(90),
        button(text("Flutter").size(12))
            .padding([5, 14])
            .style(theme::filter_chip_button(
                form.kind == RunConfigKind::Flutter,
                theme::FLUTTER_CYAN,
            ))
            .on_press(Message::ConfigFormChanged(
                win_id,
                ConfigFormField::Kind(RunConfigKind::Flutter),
            )),
        button(text("Android (Gradle)").size(12))
            .padding([5, 14])
            .style(theme::filter_chip_button(
                form.kind == RunConfigKind::Android,
                theme::ANDROID_GREEN,
            ))
            .on_press(Message::ConfigFormChanged(
                win_id,
                ConfigFormField::Kind(RunConfigKind::Android),
            )),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let mode_row = row![
        text("构建模式:").size(12).color(theme::TEXT_SECONDARY).width(90),
        button(text("Debug").size(12))
            .padding([4, 12])
            .style(theme::filter_chip_button(
                form.build_mode == BuildMode::Debug,
                theme::ACCENT_BLUE,
            ))
            .on_press(Message::ConfigFormChanged(
                win_id,
                ConfigFormField::BuildMode(BuildMode::Debug),
            )),
        button(text("Profile").size(12))
            .padding([4, 12])
            .style(theme::filter_chip_button(
                form.build_mode == BuildMode::Profile,
                theme::ACCENT_BLUE,
            ))
            .on_press(Message::ConfigFormChanged(
                win_id,
                ConfigFormField::BuildMode(BuildMode::Profile),
            )),
        button(text("Release").size(12))
            .padding([4, 12])
            .style(theme::filter_chip_button(
                form.build_mode == BuildMode::Release,
                theme::ACCENT_BLUE,
            ))
            .on_press(Message::ConfigFormChanged(
                win_id,
                ConfigFormField::BuildMode(BuildMode::Release),
            )),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let mut fields = column![
        text(title).size(15).color(theme::TEXT_WHITE),
        horizontal_rule(1),
        kind_row,
        form_field_row("配置名称:", "如 dev / prod / staging", &form.name, move |v| {
            Message::ConfigFormChanged(win_id, ConfigFormField::Name(v))
        }),
    ]
    .spacing(10);

    match form.kind {
        RunConfigKind::Flutter => {
            fields = fields
                .push(form_field_row(
                    "入口文件:",
                    "lib/main.dart",
                    &form.entrypoint,
                    move |v| Message::ConfigFormChanged(win_id, ConfigFormField::Entrypoint(v)),
                ))
                .push(form_field_row(
                    "Flavor:",
                    "可选，如 dev / prod",
                    &form.flavor,
                    move |v| Message::ConfigFormChanged(win_id, ConfigFormField::Flavor(v)),
                ));
        }
        RunConfigKind::Android => {
            fields = fields
                .push(form_field_row(
                    "Gradle 模块:",
                    "app",
                    &form.module,
                    move |v| Message::ConfigFormChanged(win_id, ConfigFormField::Module(v)),
                ))
                .push(form_field_row(
                    "Build Variant:",
                    "可选，如 devDebug / prodRelease",
                    &form.build_variant,
                    move |v| Message::ConfigFormChanged(win_id, ConfigFormField::BuildVariant(v)),
                ))
                .push(form_field_row(
                    "启动 Activity:",
                    "可选，留空自动从 Manifest 检测",
                    &form.launch_activity,
                    move |v| Message::ConfigFormChanged(win_id, ConfigFormField::LaunchActivity(v)),
                ));
        }
    }

    fields = fields
        .push(mode_row)
        .push(form_field_row(
            "附加参数:",
            "如 --dart-define=ENV=dev 或 Gradle 参数",
            &form.extra_args,
            move |v| Message::ConfigFormChanged(win_id, ConfigFormField::ExtraArgs(v)),
        ))
        .push(horizontal_rule(1))
        .push(
            row![
                Space::with_width(Length::Fill),
                button(text("取消").size(12))
                    .padding([6, 16])
                    .style(theme::selector_pill_button)
                    .on_press(Message::CloseOverlay(win_id)),
                button(text("保存配置").size(12))
                    .padding([6, 18])
                    .style(theme::primary_blue_button)
                    .on_press(Message::SaveConfigEditor(win_id)),
            ]
            .spacing(8),
        );

    let card = container(fields.padding(18))
        .width(Length::Fixed(520.0))
        .style(theme::popup_card);

    centered_modal(win_id, card.into())
}

fn view_wireless_adb_modal<'a>(
    app: &'a App,
    win_id: window::Id,
    form: &'a WirelessAdbForm,
) -> Element<'a, Message> {
    let connect_addr_submit = form.connect_addr.clone();
    let mut col = column![
        text("无线 ADB 调试连接 (Wi-Fi Debugging)")
            .size(15)
            .color(theme::TEXT_WHITE),
        horizontal_rule(1),
        text("1. 直接连接 (IP:Port)").size(12).color(theme::TEXT_SECONDARY),
        row![
            text_input("例如 192.168.1.50:5555", &form.connect_addr)
                .size(12)
                .padding([6, 10])
                .style(theme::dark_text_input)
                .on_input(move |v| Message::WirelessConnectInput(win_id, v))
                .on_submit(Message::SubmitWirelessConnect(win_id, connect_addr_submit.clone())),
            button(text(if form.busy { "连接中..." } else { "连接" }).size(12))
                .padding([6, 16])
                .style(theme::primary_blue_button)
                .on_press(Message::SubmitWirelessConnect(
                    win_id,
                    form.connect_addr.clone(),
                )),
        ]
        .spacing(8),
    ]
    .spacing(10);

    // Recent wireless addresses
    if !app.store.wireless_history.is_empty() {
        let mut hist = row![text("最近:").size(11).color(theme::TEXT_MUTED)]
            .spacing(6)
            .align_y(Alignment::Center);
        for addr in app.store.wireless_history.iter().take(4) {
            hist = hist.push(
                button(text(addr).size(11))
                    .padding([3, 8])
                    .style(theme::selector_pill_button)
                    .on_press(Message::SubmitWirelessConnect(win_id, addr.clone())),
            );
        }
        col = col.push(hist);
    }

    // Android 11+ Pairing
    col = col
        .push(horizontal_rule(1))
        .push(
            text("2. Android 11+ 无线调试配对（首次配对需要）")
                .size(12)
                .color(theme::TEXT_SECONDARY),
        )
        .push(
            row![
                text_input("配对 IP:Port", &form.pair_addr)
                    .size(12)
                    .padding([6, 10])
                    .style(theme::dark_text_input)
                    .on_input(move |v| Message::WirelessPairAddrInput(win_id, v)),
                text_input("6位配对码", &form.pair_code)
                    .size(12)
                    .padding([6, 10])
                    .width(Length::Fixed(110.0))
                    .style(theme::dark_text_input)
                    .on_input(move |v| Message::WirelessPairCodeInput(win_id, v)),
                button(text("配对").size(12))
                    .padding([6, 14])
                    .style(theme::selector_pill_button)
                    .on_press(Message::SubmitWirelessPair(win_id)),
            ]
            .spacing(8),
        );

    // Currently connected wireless devices
    let active_wireless: Vec<_> = app
        .devices
        .iter()
        .filter(|d| d.is_wireless && d.is_runnable_now())
        .collect();
    if !active_wireless.is_empty() {
        col = col
            .push(horizontal_rule(1))
            .push(text("当前已连无线设备:").size(12).color(theme::TEXT_SECONDARY));
        for d in active_wireless {
            col = col.push(
                row![
                    text(format!("{} ({})", d.name, d.id))
                        .size(12)
                        .color(theme::ANDROID_GREEN),
                    Space::with_width(Length::Fill),
                    button(text("断开").size(11))
                        .padding([3, 10])
                        .style(theme::stop_action_button)
                        .on_press(Message::SubmitWirelessDisconnect(win_id, d.id.clone())),
                ]
                .align_y(Alignment::Center),
            );
        }
    }

    if let Some(fb) = &form.feedback {
        col = col.push(
            container(text(fb).size(12).color(theme::FLUTTER_CYAN))
                .padding([6, 10])
                .width(Length::Fill)
                .style(theme::surface_container),
        );
    }

    col = col.push(horizontal_rule(1)).push(
        row![
            Space::with_width(Length::Fill),
            button(text("关闭").size(12))
                .padding([6, 16])
                .style(theme::selector_pill_button)
                .on_press(Message::CloseOverlay(win_id)),
        ],
    );

    let card = container(col.padding(18))
        .width(Length::Fixed(520.0))
        .style(theme::popup_card);

    centered_modal(win_id, card.into())
}

fn view_sdk_settings_modal<'a>(
    app: &'a App,
    win_id: window::Id,
    pw: &'a ProjectWindow,
) -> Element<'a, Message> {
    let settings = app.store.settings_for(&pw.project.root);
    let mut col = column![
        row![
            text(format!("项目 SDK 环境 — {}", pw.project.name))
                .size(15)
                .color(theme::TEXT_WHITE),
            Space::with_width(Length::Fill),
            button(
                row![
                    icons::refresh(11.0, theme::TEXT_PRIMARY),
                    text("重扫本机 SDK").size(11),
                ]
                .spacing(5)
                .align_y(Alignment::Center),
            )
                .padding([4, 10])
                .style(theme::selector_pill_button)
                .on_press(Message::RefreshSdkCatalog),
        ]
        .align_y(Alignment::Center),
        horizontal_rule(1),
    ]
    .spacing(10);

    // Flutter SDK picker
    if pw.project.kind == ProjectKind::Flutter || !app.catalog.flutter_sdks.is_empty() {
        let cur_flutter = pw
            .project
            .resolved_sdk
            .flutter
            .as_ref()
            .map(|f| format!("{} — {}", f.display_label(), pw.project.resolved_sdk.flutter_reason))
            .unwrap_or_else(|| pw.project.resolved_sdk.flutter_reason.clone());

        col = col
            .push(text("Flutter SDK (FVM / PATH)").size(13).color(theme::FLUTTER_CYAN))
            .push(text(format!("当前生效: {cur_flutter}")).size(11).color(theme::TEXT_SECONDARY));
        if let Some(fvm_req) = &pw.project.fvm_requested_version {
            col = col.push(
                text(format!("项目 .fvmrc 声明版本: {fvm_req}"))
                    .size(11)
                    .color(theme::TEXT_MUTED),
            );
        }

        let auto_selected = settings.sdk_override.flutter_sdk_root.is_none();
        let mut fl_list = column![
            button(text("自动识别（优先项目 .fvmrc / .fvm，否则默认 Flutter）").size(12))
                .padding([5, 10])
                .width(Length::Fill)
                .style(theme::menu_row_button(auto_selected))
                .on_press(Message::SetProjectFlutterSdk(win_id, None)),
        ]
        .spacing(4);

        for sdk in &app.catalog.flutter_sdks {
            let is_sel = settings
                .sdk_override
                .flutter_sdk_root
                .as_ref()
                .is_some_and(|p| p == &sdk.root);
            fl_list = fl_list.push(
                button(
                    row![
                        text(sdk.display_label()).size(12),
                        Space::with_width(Length::Fill),
                        text(sdk.root.to_string_lossy().to_string())
                            .size(10)
                            .color(theme::TEXT_MUTED),
                    ]
                    .align_y(Alignment::Center),
                )
                .padding([5, 10])
                .width(Length::Fill)
                .style(theme::menu_row_button(is_sel))
                .on_press(Message::SetProjectFlutterSdk(win_id, Some(sdk.root.clone()))),
            );
        }
        col = col.push(fl_list).push(horizontal_rule(1));
    }

    // JDK picker
    let cur_jdk = pw
        .project
        .resolved_sdk
        .jdk
        .as_ref()
        .map(|j| format!("{} — {}", j.display_label(), pw.project.resolved_sdk.jdk_reason))
        .unwrap_or_else(|| pw.project.resolved_sdk.jdk_reason.clone());

    col = col
        .push(text("Gradle JDK (JAVA_HOME)").size(13).color(theme::ANDROID_GREEN))
        .push(text(format!("当前生效: {cur_jdk}")).size(11).color(theme::TEXT_SECONDARY));
    if let Some(idea_jvm) = &pw.project.idea_gradle_jvm {
        col = col.push(
            text(format!("项目 .idea/gradle.xml 声明 JDK: {idea_jvm}"))
                .size(11)
                .color(theme::TEXT_MUTED),
        );
    }

    let jdk_auto = settings.sdk_override.jdk_home.is_none();
    let mut jdk_list = column![
        button(text("自动识别（优先读取 .idea/gradle.xml，否则默认 JBR/JDK）").size(12))
            .padding([5, 10])
            .width(Length::Fill)
            .style(theme::menu_row_button(jdk_auto))
            .on_press(Message::SetProjectJdk(win_id, None)),
    ]
    .spacing(4);

    for jdk in &app.catalog.jdks {
        let is_sel = settings
            .sdk_override
            .jdk_home
            .as_ref()
            .is_some_and(|p| p == &jdk.home);
        jdk_list = jdk_list.push(
            button(
                row![
                    text(jdk.display_label()).size(12),
                    Space::with_width(Length::Fill),
                    text(jdk.version.clone()).size(10).color(theme::TEXT_MUTED),
                ]
                .align_y(Alignment::Center),
            )
            .padding([5, 10])
            .width(Length::Fill)
            .style(theme::menu_row_button(is_sel))
            .on_press(Message::SetProjectJdk(win_id, Some(jdk.home.clone()))),
        );
    }

    let android_sdk_str = app
        .catalog
        .android_sdk
        .as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "未检测到 ANDROID_HOME".to_string());

    col = col
        .push(jdk_list)
        .push(horizontal_rule(1))
        .push(
            text(format!("Android SDK: {android_sdk_str}"))
                .size(11)
                .color(theme::TEXT_MUTED),
        )
        .push(row![
            Space::with_width(Length::Fill),
            button(text("完成").size(12))
                .padding([6, 18])
                .style(theme::primary_blue_button)
                .on_press(Message::CloseOverlay(win_id)),
        ]);

    let card = container(
        scrollable(col.padding(18))
            .height(Length::Shrink)
            .style(theme::dark_scrollable),
    )
    .width(Length::Fixed(580.0))
    .max_height(580.0)
    .style(theme::popup_card);

    centered_modal(win_id, card.into())
}

fn form_field_row<'a>(
    label: &'a str,
    placeholder: &'a str,
    value: &'a str,
    on_input: impl Fn(String) -> Message + 'a,
) -> Element<'a, Message> {
    row![
        text(label).size(12).color(theme::TEXT_SECONDARY).width(90),
        text_input(placeholder, value)
            .size(12)
            .padding([6, 10])
            .style(theme::dark_text_input)
            .on_input(on_input),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .into()
}

fn dropdown_backdrop<'a>(
    win_id: window::Id,
    left_offset: f32,
    card: Element<'a, Message>,
) -> Element<'a, Message> {
    let positioned = column![
        Space::with_height(42),
        row![Space::with_width(left_offset), card, Space::with_width(Length::Fill)],
        Space::with_height(Length::Fill),
    ]
    .width(Length::Fill)
    .height(Length::Fill);

    stack_with_close_backdrop(win_id, positioned.into(), false)
}

fn centered_modal<'a>(win_id: window::Id, card: Element<'a, Message>) -> Element<'a, Message> {
    let centered = container(card)
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill);
    stack_with_close_backdrop(win_id, centered.into(), true)
}

fn stack_with_close_backdrop<'a>(
    win_id: window::Id,
    foreground: Element<'a, Message>,
    dimmed: bool,
) -> Element<'a, Message> {
    let bg_click = button(Space::new(Length::Fill, Length::Fill))
        .width(Length::Fill)
        .height(Length::Fill)
        .style(|_, _| button::Style::default())
        .on_press(Message::CloseOverlay(win_id));

    let backdrop: Element<'a, Message> = if dimmed {
        container(bg_click)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(theme::modal_backdrop)
            .into()
    } else {
        bg_click.into()
    };

    iced::widget::stack![backdrop, foreground]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}
