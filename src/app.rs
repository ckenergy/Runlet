use crate::devices::{
    adb_clear_app_data, adb_connect_wireless, adb_disconnect_wireless, adb_pair_wireless,
    adb_uninstall_app, discover_devices, launch_android_emulator, launch_ios_simulator,
    list_installed_packages, restart_flutter_daemon,
};
use crate::ipc::{IpcRequest, cleanup_socket, socket_path, spawn_ipc_listener};
use crate::logcat::{LogcatEvent, LogcatHandle, start_logcat_stream};
use crate::model::{
    AppStateStore, BuildMode, Device, DevicePlatform, DeviceState, LogLevel, LogLine, ProjectInfo,
    ProjectKind, RunConfig, RunConfigKind, RunConfigSource, SdkCatalog, SessionStatus,
    canonical_path_key,
};
use crate::process_guard::kill_all_tracked_children;
use crate::project::{detect_android_package_id, inspect_project};
use crate::runner::{
    MaintenanceAction, RunnerEvent, RunnerHandle, make_system_log, spawn_maintenance_task,
    spawn_command_task, spawn_run_session,
};
use crate::sdk::discover_sdk_catalog;
use crate::store::{load_store, save_store};
use crate::theme;
use crate::ui;
use iced::keyboard;
use iced::widget::scrollable;
use iced::{Element, Size, Subscription, Task, Theme, clipboard, window};
use regex::Regex;
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;
use uuid::Uuid;

pub const MAX_LOG_LINES: usize = 15_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamView {
    RunOutput,
    AppLogcat,
}

#[derive(Debug, Clone)]
pub struct LogFilter {
    pub show_verbose: bool,
    pub show_debug: bool,
    pub show_info: bool,
    pub show_warn: bool,
    pub show_error: bool,
    pub show_system: bool,
    pub search: String,
    pub use_regex: bool,
    pub auto_scroll: bool,
    pub log_font_size: u16,
}

impl Default for LogFilter {
    fn default() -> Self {
        Self {
            show_verbose: true,
            show_debug: true,
            show_info: true,
            show_warn: true,
            show_error: true,
            show_system: true,
            search: String::new(),
            use_regex: false,
            auto_scroll: true,
            log_font_size: 12,
        }
    }
}

impl LogFilter {
    pub fn level_enabled(&self, level: LogLevel) -> bool {
        match level {
            LogLevel::Verbose => self.show_verbose,
            LogLevel::Debug => self.show_debug,
            LogLevel::Info => self.show_info,
            LogLevel::Warn => self.show_warn,
            LogLevel::Error => self.show_error,
            LogLevel::System => self.show_system,
        }
    }

    pub fn toggle_level(&mut self, level: LogLevel) {
        match level {
            LogLevel::Verbose => self.show_verbose = !self.show_verbose,
            LogLevel::Debug => self.show_debug = !self.show_debug,
            LogLevel::Info => self.show_info = !self.show_info,
            LogLevel::Warn => self.show_warn = !self.show_warn,
            LogLevel::Error => self.show_error = !self.show_error,
            LogLevel::System => self.show_system = !self.show_system,
        }
    }

    pub fn matches(&self, line: &LogLine, compiled_regex: Option<&Regex>) -> bool {
        if !self.level_enabled(line.level) {
            return false;
        }
        let q = self.search.trim();
        if q.is_empty() {
            return true;
        }
        if self.use_regex {
            if let Some(re) = compiled_regex {
                return re.is_match(&line.raw) || re.is_match(&line.text);
            }
            return true;
        }
        let q_lower = q.to_lowercase();
        line.text.to_lowercase().contains(&q_lower)
            || line
                .tag
                .as_deref()
                .is_some_and(|t| t.to_lowercase().contains(&q_lower))
    }

    pub fn compile_regex(&self) -> Option<Regex> {
        if self.use_regex && !self.search.trim().is_empty() {
            Regex::new(&format!("(?i){}", self.search.trim())).ok()
        } else {
            None
        }
    }
}

pub enum TabKind {
    RunSession {
        device_id: String,
        device_name: String,
        device_platform: DevicePlatform,
        config_kind: RunConfigKind,
        package_id: Option<String>,
        status: SessionStatus,
        devtools_url: Option<String>,
        runner: Option<RunnerHandle>,
        run_logs: VecDeque<LogLine>,
        app_logcat_logs: VecDeque<LogLine>,
        app_logcat: Option<LogcatHandle>,
        app_logcat_pid: Option<String>,
        view: StreamView,
    },
    Maintenance {
        status: SessionStatus,
        runner: Option<RunnerHandle>,
        logs: VecDeque<LogLine>,
    },
    StandaloneLogcat {
        device_id: Option<String>,
        device_name: String,
        package_filter: Option<String>,
        custom_pkg_input: String,
        available_packages: Vec<String>,
        pid: Option<String>,
        logcat: Option<LogcatHandle>,
        logs: VecDeque<LogLine>,
    },
    CommandLine {
        status: SessionStatus,
        runner: Option<RunnerHandle>,
        command_input: String,
        command_history: Vec<String>,
        history_index: Option<usize>,
        history_draft: String,
        command_queue: VecDeque<String>,
        active_command: Option<String>,
        logs: VecDeque<LogLine>,
    },
}

pub struct ConsoleTab {
    pub id: String,
    pub title: String,
    pub kind: TabKind,
    pub filter: LogFilter,
    pub scroll_id: scrollable::Id,
    /// When auto_scroll is paused, pin the top rendered line `seq` so existing visible lines never shift
    /// while newly arriving logs still append below and remain scrollable.
    pub paused_anchor_seq: Option<u64>,
    pub new_lines_while_paused: usize,
}

impl ConsoleTab {
    pub fn pin_current_view_anchor(&mut self) {
        if self.paused_anchor_seq.is_some() {
            return;
        }
        let compiled = self.filter.compile_regex();
        let matching_seqs: Vec<u64> = self
            .active_logs()
            .iter()
            .filter(|l| self.filter.matches(l, compiled.as_ref()))
            .map(|l| l.seq)
            .collect();
        let start_idx = matching_seqs.len().saturating_sub(800);
        self.paused_anchor_seq = matching_seqs.get(start_idx).copied();
    }

    pub fn resume_auto_scroll(&mut self) {
        self.filter.auto_scroll = true;
        self.paused_anchor_seq = None;
        self.new_lines_while_paused = 0;
    }

    pub fn clear_active_logs(&mut self) {
        self.active_logs_mut().clear();
        self.paused_anchor_seq = None;
        self.new_lines_while_paused = 0;
    }
    pub fn active_logs(&self) -> &VecDeque<LogLine> {
        match &self.kind {
            TabKind::RunSession {
                run_logs,
                app_logcat_logs,
                view,
                ..
            } => match view {
                StreamView::RunOutput => run_logs,
                StreamView::AppLogcat => app_logcat_logs,
            },
            TabKind::Maintenance { logs, .. } => logs,
            TabKind::StandaloneLogcat { logs, .. } => logs,
            TabKind::CommandLine { logs, .. } => logs,
        }
    }

    pub fn active_logs_mut(&mut self) -> &mut VecDeque<LogLine> {
        match &mut self.kind {
            TabKind::RunSession {
                run_logs,
                app_logcat_logs,
                view,
                ..
            } => match view {
                StreamView::RunOutput => run_logs,
                StreamView::AppLogcat => app_logcat_logs,
            },
            TabKind::Maintenance { logs, .. } => logs,
            TabKind::StandaloneLogcat { logs, .. } => logs,
            TabKind::CommandLine { logs, .. } => logs,
        }
    }

    pub fn is_running(&self) -> bool {
        match &self.kind {
            TabKind::RunSession { status, .. }
            | TabKind::Maintenance { status, .. }
            | TabKind::CommandLine { status, .. } => {
                status.is_active()
            }
            TabKind::StandaloneLogcat { logcat, .. } => logcat.is_some(),
        }
    }

    pub fn stop_all(&mut self) {
        match &mut self.kind {
            TabKind::RunSession {
                runner,
                app_logcat,
                status,
                ..
            } => {
                if let Some(h) = runner.take() {
                    h.stop();
                }
                if let Some(l) = app_logcat.take() {
                    l.stop();
                }
                if status.is_active() {
                    *status = SessionStatus::Stopped;
                }
            }
            TabKind::Maintenance { runner, status, .. } => {
                if let Some(h) = runner.take() {
                    h.stop();
                }
                if status.is_active() {
                    *status = SessionStatus::Stopped;
                }
            }
            TabKind::CommandLine { runner, status, .. } => {
                if let Some(h) = runner.take() {
                    h.stop();
                }
                if status.is_active() {
                    *status = SessionStatus::Stopped;
                }
            }
            TabKind::StandaloneLogcat { logcat, .. } => {
                if let Some(l) = logcat.take() {
                    l.stop();
                }
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct ConfigEditorForm {
    pub editing_id: Option<String>,
    pub source_key: Option<String>,
    pub name: String,
    pub kind: RunConfigKind,
    pub entrypoint: String,
    pub flavor: String,
    pub module: String,
    pub build_variant: String,
    pub launch_activity: String,
    pub build_mode: BuildMode,
    pub extra_args: String,
}

impl ConfigEditorForm {
    pub fn new_for_project(kind: ProjectKind) -> Self {
        let cfg_kind = match kind {
            ProjectKind::AndroidNative => RunConfigKind::Android,
            _ => RunConfigKind::Flutter,
        };
        Self {
            editing_id: None,
            source_key: None,
            name: String::new(),
            kind: cfg_kind,
            entrypoint: "lib/main.dart".to_string(),
            flavor: String::new(),
            module: "app".to_string(),
            build_variant: String::new(),
            launch_activity: String::new(),
            build_mode: BuildMode::Debug,
            extra_args: String::new(),
        }
    }

    pub fn from_config(cfg: &RunConfig) -> Self {
        Self {
            editing_id: Some(cfg.id.clone()),
            source_key: cfg.source_key.clone(),
            name: cfg.name.clone(),
            kind: cfg.kind,
            entrypoint: cfg.entrypoint.clone(),
            flavor: cfg.flavor.clone().unwrap_or_default(),
            module: cfg.module.clone(),
            build_variant: cfg.build_variant.clone().unwrap_or_default(),
            launch_activity: cfg.launch_activity.clone().unwrap_or_default(),
            build_mode: cfg.build_mode,
            extra_args: cfg.extra_args.clone(),
        }
    }

    pub fn into_run_config(self) -> RunConfig {
        let id = self
            .editing_id
            .unwrap_or_else(|| format!("custom:{}", Uuid::new_v4()));
        let name = if self.name.trim().is_empty() {
            match self.kind {
                RunConfigKind::Flutter => "flutter-run".to_string(),
                RunConfigKind::Android => "android-run".to_string(),
            }
        } else {
            self.name.trim().to_string()
        };
        RunConfig {
            id,
            name,
            kind: self.kind,
            source: RunConfigSource::UserCustom,
            entrypoint: self.entrypoint.trim().to_string(),
            flavor: non_empty(self.flavor),
            module: if self.module.trim().is_empty() {
                "app".to_string()
            } else {
                self.module.trim().to_string()
            },
            build_variant: non_empty(self.build_variant),
            launch_activity: non_empty(self.launch_activity),
            build_mode: self.build_mode,
            extra_args: self.extra_args.trim().to_string(),
            source_key: self.source_key,
        }
    }
}

fn non_empty(s: String) -> Option<String> {
    let t = s.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.to_string())
    }
}

#[derive(Debug, Clone, Default)]
pub struct WirelessAdbForm {
    pub connect_addr: String,
    pub pair_addr: String,
    pub pair_code: String,
    pub busy: bool,
    pub feedback: Option<String>,
}

#[derive(Debug, Clone)]
pub enum ActiveOverlay {
    None,
    ConfigDropdown,
    DeviceDropdown,
    ToolsDropdown,
    ConfigEditor(ConfigEditorForm),
    WirelessAdb(WirelessAdbForm),
    SdkSettings,
}

pub struct ProjectWindow {
    pub project: ProjectInfo,
    pub configs: Vec<RunConfig>,
    pub selected_config_id: Option<String>,
    /// Supports single or simultaneous multi-device selection
    pub selected_device_ids: Vec<String>,
    pub build_mode: BuildMode,
    pub tabs: Vec<ConsoleTab>,
    pub active_tab_id: Option<String>,
    pub overlay: ActiveOverlay,
    pub toast: Option<String>,
}

impl ProjectWindow {
    pub fn selected_config(&self) -> Option<&RunConfig> {
        let id = self.selected_config_id.as_deref()?;
        self.configs.iter().find(|c| c.id == id)
    }

    pub fn active_tab(&self) -> Option<&ConsoleTab> {
        let id = self.active_tab_id.as_deref()?;
        self.tabs.iter().find(|t| t.id == id)
    }

    pub fn active_tab_mut(&mut self) -> Option<&mut ConsoleTab> {
        let id = self.active_tab_id.clone()?;
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    pub fn stop_all_sessions(&mut self) {
        for tab in &mut self.tabs {
            tab.stop_all();
        }
    }
}

pub struct LogcatWindow {
    pub tab: ConsoleTab,
    pub toast: Option<String>,
}

pub enum WindowState {
    Launcher,
    Project(Box<ProjectWindow>),
    StandaloneLogcat(Box<LogcatWindow>),
}

#[derive(Debug, Clone)]
pub enum BackendEvent {
    Runner {
        win_id: window::Id,
        tab_id: String,
        event: RunnerEvent,
    },
    Logcat {
        win_id: window::Id,
        tab_id: String,
        is_app_paired: bool,
        event: LogcatEvent,
    },
    Ipc(IpcRequest),
}

#[derive(Debug, Clone)]
pub enum Message {
    WindowOpened(window::Id),
    WindowCloseRequested(window::Id),
    WindowClosed(window::Id),
    QuitApp,
    Backend(BackendEvent),

    // Device discovery & actions
    RefreshDevices,
    PollAdbDevices,
    DevicesLoaded {
        devices: Vec<Device>,
        adb_only: bool,
    },
    RestartFlutterDaemon(window::Id),
    LaunchEmulator(window::Id, Device),
    DeviceActionDone(window::Id, Result<String, String>),
    UninstallApp(window::Id, String),
    ClearAppData(window::Id, String),

    // Project / Window navigation
    PickProjectFolder,
    ProjectFolderPicked(Option<PathBuf>),
    OpenProjectPath(PathBuf),
    OpenStandaloneLogcatWindow,
    RemoveRecentProject(PathBuf),
    ReloadProjectConfigs(window::Id),

    // Toolbar & Overlays
    ToggleOverlay(window::Id, OverlayToggle),
    CloseOverlay(window::Id),
    SelectConfig(window::Id, String),
    SelectSingleDevice(window::Id, String),
    ToggleMultiDevice(window::Id, String),
    SetBuildMode(window::Id, BuildMode),

    // Execution controls
    RunSelected(window::Id),
    RunConfigDirect(window::Id, String),
    StopActiveTab(window::Id),
    HotReloadActiveTab(window::Id),
    HotRestartActiveTab(window::Id),
    OpenDevTools(window::Id),
    RunMaintenance(window::Id, MaintenanceAction),

    // Tabs & Logcat
    SelectTab(window::Id, String),
    CloseTab(window::Id, String),
    AddStandaloneLogcatTab(window::Id),
    AddCommandLineTab(window::Id),
    CommandLineInputChanged(window::Id, String, String),
    CommandHistoryNavigate(window::Id, String, bool),
    RunCommandLine(window::Id, String),
    StopCommandLine(window::Id, String),
    SwitchStreamView(window::Id, String, StreamView),
    StandaloneLogcatPickDevice(window::Id, String, String),
    StandaloneLogcatPackagesLoaded(window::Id, String, Vec<String>),
    StandaloneLogcatPickPackage(window::Id, String, Option<String>),
    StandaloneLogcatCustomPkgInput(window::Id, String, String),
    StandaloneLogcatApplyCustomPkg(window::Id, String),
    StandaloneLogcatRefreshPackages(window::Id, String),

    // Log filtering & AI copy
    ToggleLogLevel(window::Id, String, LogLevel),
    AdjustLogFontSize(window::Id, String, i8),
    LogSearchChanged(window::Id, String, String),
    ToggleRegex(window::Id, String),
    ToggleAutoScroll(window::Id, String),
    LogScrolled(window::Id, String, scrollable::Viewport),
    ClearTabLogs(window::Id, String),
    CopyLogs(window::Id, String, CopyMode),
    CopySingleLine(window::Id, String),

    // Config Editor modal
    OpenNewConfigEditor(window::Id),
    OpenEditConfigEditor(window::Id, String),
    DeleteConfig(window::Id, String),
    ConfigFormChanged(window::Id, ConfigFormField),
    SaveConfigEditor(window::Id),

    // Wireless ADB modal
    OpenWirelessAdbModal(window::Id),
    WirelessConnectInput(window::Id, String),
    WirelessPairAddrInput(window::Id, String),
    WirelessPairCodeInput(window::Id, String),
    SubmitWirelessConnect(window::Id, String),
    SubmitWirelessPair(window::Id),
    SubmitWirelessDisconnect(window::Id, String),
    WirelessOpFinished(window::Id, Result<String, String>, Option<String>),

    // SDK Override modal
    OpenSdkModal(window::Id),
    SetProjectFlutterSdk(window::Id, Option<PathBuf>),
    SetProjectJdk(window::Id, Option<PathBuf>),
    RefreshSdkCatalog,

    // Global keyboard shortcut
    KeyPressed(keyboard::Key, keyboard::Modifiers),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayToggle {
    Config,
    Device,
    Tools,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyMode {
    ErrorsOnly,
    FilteredAll,
    Last100,
}

#[derive(Debug, Clone)]
pub enum ConfigFormField {
    Name(String),
    Kind(RunConfigKind),
    Entrypoint(String),
    Flavor(String),
    Module(String),
    BuildVariant(String),
    LaunchActivity(String),
    BuildMode(BuildMode),
    ExtraArgs(String),
}

pub struct App {
    pub catalog: SdkCatalog,
    pub store: AppStateStore,
    pub devices: Vec<Device>,
    pub refreshing_devices: bool,
    pub windows: BTreeMap<window::Id, WindowState>,
    pub focused_window: Option<window::Id>,
    event_tx: mpsc::UnboundedSender<BackendEvent>,
    event_rx: Arc<Mutex<Option<mpsc::UnboundedReceiver<BackendEvent>>>>,
}

impl App {
    pub fn new(cli_paths: Vec<PathBuf>, open_logcat_only: bool) -> (Self, Task<Message>) {
        let catalog = discover_sdk_catalog();
        let store = load_store();
        let (event_tx, event_rx) = mpsc::unbounded_channel::<BackendEvent>();

        // Start single-instance Unix socket IPC listener
        let (ipc_tx, mut ipc_rx) = mpsc::unbounded_channel::<IpcRequest>();
        spawn_ipc_listener(ipc_tx);
        let fwd_tx = event_tx.clone();
        tokio::spawn(async move {
            while let Some(req) = ipc_rx.recv().await {
                let _ = fwd_tx.send(BackendEvent::Ipc(req));
            }
        });

        let mut app = Self {
            catalog,
            store,
            devices: Vec::new(),
            refreshing_devices: true,
            windows: BTreeMap::new(),
            focused_window: None,
            event_tx,
            event_rx: Arc::new(Mutex::new(Some(event_rx))),
        };

        let mut tasks: Vec<Task<Message>> = Vec::new();

        // Determine initial windows to open:
        // 1. CLI `--logcat` flag -> standalone logcat window
        // 2. CLI paths -> open each path in its own window
        // 3. Restore `last_open_projects` (matching Android Studio behavior!)
        // 4. Fallback -> Launcher window
        if open_logcat_only {
            tasks.push(app.spawn_standalone_logcat_window());
        } else if !cli_paths.is_empty() {
            for p in cli_paths {
                tasks.push(app.open_project_window(p));
            }
        } else {
            let valid_last: Vec<PathBuf> = app
                .store
                .last_open_projects
                .iter()
                .filter(|p| p.is_dir())
                .cloned()
                .collect();
            if valid_last.is_empty() {
                tasks.push(app.spawn_launcher_window());
            } else {
                for p in valid_last {
                    tasks.push(app.open_project_window(p));
                }
            }
        }

        // Kick off initial device discovery
        tasks.push(app.trigger_device_refresh(true));

        (app, Task::batch(tasks))
    }

    pub fn title(&self, win_id: window::Id) -> String {
        match self.windows.get(&win_id) {
            Some(WindowState::Launcher) => "Runlet".to_string(),
            Some(WindowState::Project(pw)) => {
                format!("{} — Runlet ({})", pw.project.name, pw.project.kind.label())
            }
            Some(WindowState::StandaloneLogcat(lw)) => {
                format!("{} — Runlet", lw.tab.title)
            }
            None => "Runlet".to_string(),
        }
    }

    pub fn theme(&self, _win_id: window::Id) -> Theme {
        theme::app_theme()
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let rx_arc = Arc::clone(&self.event_rx);
        let backend_sub = Subscription::run_with_id(
            "runlet-backend-events",
            iced::stream::channel(256, move |mut output| async move {
                let maybe_rx = rx_arc.lock().ok().and_then(|mut guard| guard.take());
                if let Some(mut rx) = maybe_rx {
                    while let Some(ev) = rx.recv().await {
                        use iced::futures::SinkExt;
                        let _ = output.send(Message::Backend(ev)).await;
                    }
                }
                std::future::pending::<()>().await;
            }),
        );

        let close_req_sub = window::close_requests().map(Message::WindowCloseRequested);
        let close_sub = window::close_events().map(Message::WindowClosed);
        // Periodic lightweight ADB-only poll (never invokes `flutter devices`, avoiding Flutter's startup lock!)
        let refresh_tick = iced::time::every(Duration::from_secs(8)).map(|_| Message::PollAdbDevices);
        let keys = keyboard::on_key_press(|key, modifiers| Some(Message::KeyPressed(key, modifiers)));

        Subscription::batch([backend_sub, close_req_sub, close_sub, refresh_tick, keys])
    }

    pub fn view(&self, win_id: window::Id) -> Element<'_, Message> {
        ui::view_window(self, win_id)
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::WindowOpened(id) => {
                self.focused_window = Some(id);
                Task::none()
            }
            Message::WindowCloseRequested(id) => self.close_window_cleanly(id, true),
            Message::WindowClosed(id) => self.close_window_cleanly(id, false),
            Message::QuitApp => {
                self.shutdown_and_exit_now();
            }
            Message::Backend(ev) => self.handle_backend_event(ev),

            Message::RefreshDevices => self.trigger_device_refresh(true),
            Message::PollAdbDevices => self.trigger_device_refresh(false),
            Message::DevicesLoaded { devices: devs, adb_only } => {
                self.refreshing_devices = false;
                if adb_only {
                    // Preserve previously discovered non-Android Flutter targets (macOS / Chrome / iOS)
                    let mut merged = devs;
                    for existing in &self.devices {
                        if existing.platform != DevicePlatform::Android
                            && !merged.iter().any(|d| d.id == existing.id)
                        {
                            merged.push(existing.clone());
                        }
                    }
                    self.devices = merged;
                } else {
                    self.devices = devs;
                }
                // Auto-select first compatible connected device in windows that have no valid selection yet
                for state in self.windows.values_mut() {
                    if let WindowState::Project(pw) = state {
                        let valid_ids: Vec<String> = pw
                            .selected_device_ids
                            .iter()
                            .filter(|id| {
                                self.devices.iter().any(|d| {
                                    &d.id == *id
                                        && d.is_runnable_now()
                                        && d.compatible_with(pw.project.kind)
                                })
                            })
                            .cloned()
                            .collect();
                        if valid_ids.is_empty() {
                            if let Some(first) = self
                                .devices
                                .iter()
                                .find(|d| d.is_runnable_now() && d.compatible_with(pw.project.kind))
                            {
                                pw.selected_device_ids = vec![first.id.clone()];
                            }
                        } else {
                            pw.selected_device_ids = valid_ids;
                        }
                    }
                }
                Task::none()
            }
            Message::RestartFlutterDaemon(win_id) => {
                if let Some(WindowState::Project(pw)) = self.windows.get_mut(&win_id) {
                    pw.overlay = ActiveOverlay::None;
                    pw.toast = Some("正在重启 Flutter Daemon 并刷新设备...".to_string());
                }
                let catalog = self.catalog.clone();
                let resolved = match self.windows.get(&win_id) {
                    Some(WindowState::Project(pw)) => Some(pw.project.resolved_sdk.clone()),
                    _ => None,
                };
                self.refreshing_devices = true;
                Task::perform(
                    async move {
                        
                        restart_flutter_daemon(catalog, resolved).await
                    },
                    move |res| Message::DeviceActionDone(win_id, res),
                )
            }
            Message::LaunchEmulator(win_id, device) => {
                if let Some(WindowState::Project(pw)) = self.windows.get_mut(&win_id) {
                    pw.overlay = ActiveOverlay::None;
                    pw.toast = Some(format!("正在启动 {}...", device.name));
                }
                let catalog = self.catalog.clone();
                Task::perform(
                    async move {
                        match device.state {
                            DeviceState::BootableAndroidAvd => {
                                let avd = device.avd_name.unwrap_or(device.name);
                                launch_android_emulator(catalog, avd).await
                            }
                            DeviceState::BootableIosSimulator => launch_ios_simulator().await,
                            DeviceState::Connected => Ok("设备已就绪".to_string()),
                        }
                    },
                    move |res| Message::DeviceActionDone(win_id, res),
                )
            }
            Message::UninstallApp(win_id, device_id) => {
                let pkg = self.resolved_package_for_window(win_id);
                if let Some(WindowState::Project(pw)) = self.windows.get_mut(&win_id) {
                    pw.overlay = ActiveOverlay::None;
                }
                let Some(pkg_id) = pkg else {
                    self.set_toast(win_id, "未识别到当前项目的 Android applicationId".to_string());
                    return Task::none();
                };
                self.set_toast(win_id, format!("正在卸载 {pkg_id}..."));
                let catalog = self.catalog.clone();
                Task::perform(
                    async move { adb_uninstall_app(catalog, device_id, pkg_id).await },
                    move |res| Message::DeviceActionDone(win_id, res),
                )
            }
            Message::ClearAppData(win_id, device_id) => {
                let pkg = self.resolved_package_for_window(win_id);
                if let Some(WindowState::Project(pw)) = self.windows.get_mut(&win_id) {
                    pw.overlay = ActiveOverlay::None;
                }
                let Some(pkg_id) = pkg else {
                    self.set_toast(win_id, "未识别到当前项目的 Android applicationId".to_string());
                    return Task::none();
                };
                self.set_toast(win_id, format!("正在清除 {pkg_id} 应用数据..."));
                let catalog = self.catalog.clone();
                Task::perform(
                    async move { adb_clear_app_data(catalog, device_id, pkg_id).await },
                    move |res| Message::DeviceActionDone(win_id, res),
                )
            }
            Message::DeviceActionDone(win_id, res) => {
                let msg = match res {
                    Ok(ok) => ok,
                    Err(err) => format!("⚠ {err}"),
                };
                self.set_toast(win_id, msg);
                self.trigger_device_refresh(true)
            }

            Message::PickProjectFolder => Task::perform(
                async {
                    rfd::AsyncFileDialog::new()
                        .set_title("选择 Flutter 或 Android 项目目录")
                        .pick_folder()
                        .await
                        .map(|h| h.path().to_path_buf())
                },
                Message::ProjectFolderPicked,
            ),
            Message::ProjectFolderPicked(Some(path)) => self.open_project_window(path),
            Message::ProjectFolderPicked(None) => Task::none(),
            Message::OpenProjectPath(path) => self.open_project_window(path),
            Message::OpenStandaloneLogcatWindow => self.spawn_standalone_logcat_window(),
            Message::RemoveRecentProject(path) => {
                self.store.remove_recent_project(&path);
                let _ = save_store(&self.store);
                Task::none()
            }
            Message::ReloadProjectConfigs(win_id) => {
                if let Some(WindowState::Project(pw)) = self.windows.get_mut(&win_id) {
                    pw.overlay = ActiveOverlay::None;
                    let settings = self.store.settings_for(&pw.project.root);
                    pw.project = inspect_project(&pw.project.root, &self.catalog, &settings.sdk_override);
                    pw.configs = self.store.merged_configs(
                        &pw.project.root,
                        &pw.project.idea_configs,
                        &pw.project.detected_configs,
                    );
                    if pw.selected_config().is_none() {
                        pw.selected_config_id = pw.configs.first().map(|c| c.id.clone());
                    }
                    pw.toast = Some(format!("已重新扫描项目配置，共 {} 项", pw.configs.len()));
                }
                Task::none()
            }

            Message::ToggleOverlay(win_id, target) => {
                self.focused_window = Some(win_id);
                if let Some(WindowState::Project(pw)) = self.windows.get_mut(&win_id) {
                    pw.overlay = match (&pw.overlay, target) {
                        (ActiveOverlay::ConfigDropdown, OverlayToggle::Config)
                        | (ActiveOverlay::DeviceDropdown, OverlayToggle::Device)
                        | (ActiveOverlay::ToolsDropdown, OverlayToggle::Tools) => ActiveOverlay::None,
                        (_, OverlayToggle::Config) => ActiveOverlay::ConfigDropdown,
                        (_, OverlayToggle::Device) => ActiveOverlay::DeviceDropdown,
                        (_, OverlayToggle::Tools) => ActiveOverlay::ToolsDropdown,
                    };
                }
                Task::none()
            }
            Message::CloseOverlay(win_id) => {
                if let Some(WindowState::Project(pw)) = self.windows.get_mut(&win_id) {
                    pw.overlay = ActiveOverlay::None;
                }
                Task::none()
            }
            Message::SelectConfig(win_id, cfg_id) => {
                if let Some(WindowState::Project(pw)) = self.windows.get_mut(&win_id) {
                    pw.selected_config_id = Some(cfg_id.clone());
                    if let Some(cfg) = pw.configs.iter().find(|c| c.id == cfg_id) {
                        pw.build_mode = cfg.build_mode;
                    }
                    pw.overlay = ActiveOverlay::None;
                    let root = pw.project.root.clone();
                    let mode = pw.build_mode;
                    let settings = self.store.settings_for_mut(&root);
                    settings.selected_config_id = Some(cfg_id);
                    settings.build_mode = mode;
                    let _ = save_store(&self.store);
                }
                Task::none()
            }
            Message::SelectSingleDevice(win_id, dev_id) => {
                if let Some(WindowState::Project(pw)) = self.windows.get_mut(&win_id) {
                    pw.selected_device_ids = vec![dev_id];
                    pw.overlay = ActiveOverlay::None;
                    let root = pw.project.root.clone();
                    self.store.settings_for_mut(&root).selected_device_ids =
                        pw.selected_device_ids.clone();
                    let _ = save_store(&self.store);
                }
                Task::none()
            }
            Message::ToggleMultiDevice(win_id, dev_id) => {
                if let Some(WindowState::Project(pw)) = self.windows.get_mut(&win_id) {
                    if let Some(pos) = pw.selected_device_ids.iter().position(|id| id == &dev_id) {
                        if pw.selected_device_ids.len() > 1 {
                            pw.selected_device_ids.remove(pos);
                        }
                    } else {
                        pw.selected_device_ids.push(dev_id);
                    }
                    let root = pw.project.root.clone();
                    self.store.settings_for_mut(&root).selected_device_ids =
                        pw.selected_device_ids.clone();
                    let _ = save_store(&self.store);
                }
                Task::none()
            }
            Message::SetBuildMode(win_id, mode) => {
                if let Some(WindowState::Project(pw)) = self.windows.get_mut(&win_id) {
                    pw.build_mode = mode;
                    let root = pw.project.root.clone();
                    self.store.settings_for_mut(&root).build_mode = mode;
                    let _ = save_store(&self.store);
                }
                Task::none()
            }

            Message::RunSelected(win_id) => {
                self.launch_run_for_window(win_id, None);
                Task::none()
            }
            Message::RunConfigDirect(win_id, cfg_id) => {
                if let Some(WindowState::Project(pw)) = self.windows.get_mut(&win_id) {
                    pw.selected_config_id = Some(cfg_id.clone());
                    pw.overlay = ActiveOverlay::None;
                }
                self.launch_run_for_window(win_id, Some(cfg_id));
                Task::none()
            }
            Message::StopActiveTab(win_id) => {
                if let Some(WindowState::Project(pw)) = self.windows.get_mut(&win_id)
                    && let Some(tab) = pw.active_tab_mut() {
                        tab.stop_all();
                    }
                Task::none()
            }
            Message::HotReloadActiveTab(win_id) => {
                if let Some(WindowState::Project(pw)) = self.windows.get_mut(&win_id)
                    && let Some(tab) = pw.active_tab()
                        && let TabKind::RunSession {
                            runner: Some(h),
                            config_kind: RunConfigKind::Flutter,
                            ..
                        } = &tab.kind
                        {
                            h.hot_reload();
                        }
                Task::none()
            }
            Message::HotRestartActiveTab(win_id) => {
                if let Some(WindowState::Project(pw)) = self.windows.get_mut(&win_id)
                    && let Some(tab) = pw.active_tab()
                        && let TabKind::RunSession {
                            runner: Some(h),
                            config_kind: RunConfigKind::Flutter,
                            ..
                        } = &tab.kind
                        {
                            h.hot_restart();
                        }
                Task::none()
            }
            Message::OpenDevTools(win_id) => {
                if let Some(WindowState::Project(pw)) = self.windows.get_mut(&win_id) {
                    let tab_info = pw.active_tab().and_then(|t| match &t.kind {
                        TabKind::RunSession {
                            status,
                            devtools_url,
                            ..
                        } => Some((status.is_active(), devtools_url.clone())),
                        _ => None,
                    });
                    match tab_info {
                        Some((true, Some(url))) => {
                            let _ = open::that(&url);
                            pw.toast = Some("已在浏览器打开 Flutter DevTools".to_string());
                        }
                        Some((false, _)) => {
                            pw.toast = Some("当前运行会话已停止，DevTools 服务已关闭".to_string());
                        }
                        _ => {
                            pw.toast = Some("尚未检测到 DevTools 地址（需等待 Flutter 启动完成）".to_string());
                        }
                    }
                }
                Task::none()
            }
            Message::RunMaintenance(win_id, action) => {
                self.launch_maintenance(win_id, action);
                Task::none()
            }

            Message::SelectTab(win_id, tab_id) => {
                if let Some(WindowState::Project(pw)) = self.windows.get_mut(&win_id) {
                    pw.active_tab_id = Some(tab_id);
                }
                Task::none()
            }
            Message::CloseTab(win_id, tab_id) => {
                if let Some(WindowState::Project(pw)) = self.windows.get_mut(&win_id)
                    && let Some(pos) = pw.tabs.iter().position(|t| t.id == tab_id) {
                        let mut removed = pw.tabs.remove(pos);
                        removed.stop_all();
                        if pw.active_tab_id.as_deref() == Some(&tab_id) {
                            pw.active_tab_id = pw.tabs.last().map(|t| t.id.clone());
                        }
                    }
                Task::none()
            }
            Message::AddStandaloneLogcatTab(win_id) => {
                self.add_standalone_logcat_tab(win_id)
            }
            Message::AddCommandLineTab(win_id) => {
                self.add_command_line_tab(win_id);
                Task::none()
            }
            Message::CommandLineInputChanged(win_id, tab_id, value) => {
                if let Some(tab) = self.find_tab_mut(win_id, &tab_id)
                    && let TabKind::CommandLine { command_input, history_index, history_draft, .. } = &mut tab.kind {
                        *command_input = value;
                        *history_index = None;
                        *history_draft = command_input.clone();
                    }
                Task::none()
            }
            Message::CommandHistoryNavigate(win_id, tab_id, older) => {
                if let Some(tab) = self.find_tab_mut(win_id, &tab_id)
                    && let TabKind::CommandLine { command_input, command_history, history_index, history_draft, .. } = &mut tab.kind {
                        if command_history.is_empty() { return Task::none(); }
                        if older {
                            let next = history_index.map_or(command_history.len() - 1, |i| i.saturating_sub(1));
                            if history_index.is_none() { *history_draft = command_input.clone(); }
                            *history_index = Some(next);
                            *command_input = command_history[next].clone();
                        } else if let Some(index) = *history_index {
                            if index + 1 < command_history.len() {
                                *history_index = Some(index + 1);
                                *command_input = command_history[index + 1].clone();
                            } else {
                                *history_index = None;
                                *command_input = history_draft.clone();
                            }
                        }
                    }
                Task::none()
            }
            Message::RunCommandLine(win_id, tab_id) => {
                self.run_command_line(win_id, &tab_id);
                Task::none()
            }
            Message::StopCommandLine(win_id, tab_id) => {
                if let Some(tab) = self.find_tab_mut(win_id, &tab_id)
                    && let TabKind::CommandLine { runner, active_command, command_queue, logs, .. } = &mut tab.kind
                    && let Some(runner) = runner.as_ref() {
                        if let Some(command) = active_command.take() {
                            push_logs(logs, vec![make_command_result(format!("■ 已停止：{command}"), LogLevel::Warn)]);
                        }
                        while let Some(command) = command_queue.pop_front() {
                            push_logs(logs, vec![make_command_result(format!("■ 已取消排队命令：{command}"), LogLevel::Warn)]);
                        }
                        runner.stop();
                    }
                Task::none()
            }
            Message::SwitchStreamView(win_id, tab_id, target_view) => {
                self.switch_session_stream_view(win_id, &tab_id, target_view);
                Task::none()
            }
            Message::StandaloneLogcatPickDevice(win_id, tab_id, device_id) => {
                self.attach_standalone_logcat(win_id, &tab_id, Some(device_id), None)
            }
            Message::StandaloneLogcatPackagesLoaded(win_id, tab_id, pkgs) => {
                if let Some(tab) = self.find_tab_mut(win_id, &tab_id)
                    && let TabKind::StandaloneLogcat {
                        available_packages, ..
                    } = &mut tab.kind
                    {
                        *available_packages = pkgs;
                    }
                Task::none()
            }
            Message::StandaloneLogcatPickPackage(win_id, tab_id, pkg) => {
                let device_id = self.find_tab(win_id, &tab_id).and_then(|t| match &t.kind {
                    TabKind::StandaloneLogcat { device_id, .. } => device_id.clone(),
                    _ => None,
                });
                self.attach_standalone_logcat(win_id, &tab_id, device_id, Some(pkg))
            }
            Message::StandaloneLogcatCustomPkgInput(win_id, tab_id, text) => {
                if let Some(tab) = self.find_tab_mut(win_id, &tab_id)
                    && let TabKind::StandaloneLogcat {
                        custom_pkg_input, ..
                    } = &mut tab.kind
                    {
                        *custom_pkg_input = text;
                    }
                Task::none()
            }
            Message::StandaloneLogcatApplyCustomPkg(win_id, tab_id) => {
                let (dev, custom) = match self.find_tab(win_id, &tab_id) {
                    Some(t) => match &t.kind {
                        TabKind::StandaloneLogcat {
                            device_id,
                            custom_pkg_input,
                            ..
                        } => (device_id.clone(), non_empty(custom_pkg_input.clone())),
                        _ => (None, None),
                    },
                    None => (None, None),
                };
                self.attach_standalone_logcat(win_id, &tab_id, dev, Some(custom))
            }
            Message::StandaloneLogcatRefreshPackages(win_id, tab_id) => {
                let device_id = self.find_tab(win_id, &tab_id).and_then(|t| match &t.kind {
                    TabKind::StandaloneLogcat { device_id, .. } => device_id.clone(),
                    _ => None,
                });
                if let Some(dev) = device_id {
                    let catalog = self.catalog.clone();
                    return Task::perform(
                        async move { list_installed_packages(catalog, dev).await },
                        move |pkgs| Message::StandaloneLogcatPackagesLoaded(win_id, tab_id.clone(), pkgs),
                    );
                }
                Task::none()
            }

            Message::ToggleLogLevel(win_id, tab_id, level) => {
                if let Some(tab) = self.find_tab_mut(win_id, &tab_id) {
                    tab.filter.toggle_level(level);
                }
                Task::none()
            }
            Message::AdjustLogFontSize(win_id, tab_id, delta) => {
                if let Some(tab) = self.find_tab_mut(win_id, &tab_id) {
                    tab.filter.log_font_size = (tab.filter.log_font_size as i16 + delta as i16)
                        .clamp(9, 24) as u16;
                }
                Task::none()
            }
            Message::LogSearchChanged(win_id, tab_id, q) => {
                if let Some(tab) = self.find_tab_mut(win_id, &tab_id) {
                    tab.filter.search = q;
                }
                Task::none()
            }
            Message::ToggleRegex(win_id, tab_id) => {
                if let Some(tab) = self.find_tab_mut(win_id, &tab_id) {
                    tab.filter.use_regex = !tab.filter.use_regex;
                }
                Task::none()
            }
            Message::ToggleAutoScroll(win_id, tab_id) => {
                let snap_id = if let Some(tab) = self.find_tab_mut(win_id, &tab_id) {
                    if tab.filter.auto_scroll {
                        tab.filter.auto_scroll = false;
                        tab.pin_current_view_anchor();
                        tab.new_lines_while_paused = 0;
                        None
                    } else {
                        tab.resume_auto_scroll();
                        Some(tab.scroll_id.clone())
                    }
                } else {
                    None
                };
                if let Some(id) = snap_id {
                    return scrollable::snap_to(id, scrollable::RelativeOffset::END);
                }
                Task::none()
            }
            Message::LogScrolled(win_id, tab_id, viewport) => {
                if let Some(tab) = self.find_tab_mut(win_id, &tab_id) {
                    let max_y = viewport.content_bounds().height - viewport.bounds().height;
                    let abs_y = viewport.absolute_offset().y;
                    if tab.filter.auto_scroll {
                        // Auto-pause when the user scrolls up >24px from bottom
                        if max_y > 24.0 && abs_y < max_y - 24.0 {
                            tab.filter.auto_scroll = false;
                            tab.pin_current_view_anchor();
                            tab.new_lines_while_paused = 0;
                        }
                    } else if max_y > 24.0 && abs_y >= max_y - 4.0 && tab.new_lines_while_paused > 0 {
                        // User scrolled all the way down to the latest lines -> smoothly resume auto-scroll
                        tab.resume_auto_scroll();
                    }
                }
                Task::none()
            }
            Message::ClearTabLogs(win_id, tab_id) => {
                if let Some(tab) = self.find_tab_mut(win_id, &tab_id) {
                    tab.clear_active_logs();
                }
                Task::none()
            }
            Message::CopyLogs(win_id, tab_id, mode) => {
                let Some(tab) = self.find_tab(win_id, &tab_id) else {
                    return Task::none();
                };
                let compiled = tab.filter.compile_regex();
                let logs = tab.active_logs();
                let collected: Vec<String> = match mode {
                    CopyMode::ErrorsOnly => logs
                        .iter()
                        .filter(|l| matches!(l.level, LogLevel::Error | LogLevel::Warn))
                        .map(format_log_for_clipboard)
                        .collect(),
                    CopyMode::FilteredAll => logs
                        .iter()
                        .filter(|l| tab.filter.matches(l, compiled.as_ref()))
                        .map(format_log_for_clipboard)
                        .collect(),
                    CopyMode::Last100 => {
                        let filtered: Vec<&LogLine> = logs
                            .iter()
                            .filter(|l| tab.filter.matches(l, compiled.as_ref()))
                            .collect();
                        let start = filtered.len().saturating_sub(100);
                        filtered[start..]
                            .iter()
                            .map(|l| format_log_for_clipboard(l))
                            .collect()
                    }
                };
                let count = collected.len();
                let label = match mode {
                    CopyMode::ErrorsOnly => "报错/警告",
                    CopyMode::FilteredAll => "过滤日志",
                    CopyMode::Last100 => "最近100行",
                };
                if count == 0 {
                    self.set_toast(win_id, format!("当前没有可复制的{label}"));
                    return Task::none();
                }
                self.set_toast(win_id, format!("✓ 已复制 {count} 行{label}到剪贴板，可直接发给 AI"));
                clipboard::write(collected.join("\n"))
            }
            Message::CopySingleLine(win_id, text) => {
                self.set_toast(win_id, "✓ 已复制该行日志".to_string());
                clipboard::write(text)
            }

            // Config Editor
            Message::OpenNewConfigEditor(win_id) => {
                if let Some(WindowState::Project(pw)) = self.windows.get_mut(&win_id) {
                    let form = ConfigEditorForm::new_for_project(pw.project.kind);
                    pw.overlay = ActiveOverlay::ConfigEditor(form);
                }
                Task::none()
            }
            Message::OpenEditConfigEditor(win_id, cfg_id) => {
                if let Some(WindowState::Project(pw)) = self.windows.get_mut(&win_id)
                    && let Some(cfg) = pw.configs.iter().find(|c| c.id == cfg_id).cloned() {
                        pw.overlay = ActiveOverlay::ConfigEditor(ConfigEditorForm::from_config(&cfg));
                    }
                Task::none()
            }
            Message::DeleteConfig(win_id, cfg_id) => {
                if let Some(WindowState::Project(pw)) = self.windows.get_mut(&win_id)
                    && let Some(cfg) = pw.configs.iter().find(|c| c.id == cfg_id).cloned() {
                        self.store.delete_config(&pw.project.root, &cfg);
                        let _ = save_store(&self.store);
                        pw.configs = self.store.merged_configs(
                            &pw.project.root,
                            &pw.project.idea_configs,
                            &pw.project.detected_configs,
                        );
                        if pw.selected_config_id.as_deref() == Some(&cfg_id) {
                            pw.selected_config_id = pw.configs.first().map(|c| c.id.clone());
                        }
                        pw.toast = Some(format!("已移除配置: {}", cfg.name));
                    }
                Task::none()
            }
            Message::ConfigFormChanged(win_id, field) => {
                if let Some(WindowState::Project(pw)) = self.windows.get_mut(&win_id)
                    && let ActiveOverlay::ConfigEditor(form) = &mut pw.overlay {
                        match field {
                            ConfigFormField::Name(v) => form.name = v,
                            ConfigFormField::Kind(v) => form.kind = v,
                            ConfigFormField::Entrypoint(v) => form.entrypoint = v,
                            ConfigFormField::Flavor(v) => form.flavor = v,
                            ConfigFormField::Module(v) => form.module = v,
                            ConfigFormField::BuildVariant(v) => form.build_variant = v,
                            ConfigFormField::LaunchActivity(v) => form.launch_activity = v,
                            ConfigFormField::BuildMode(v) => form.build_mode = v,
                            ConfigFormField::ExtraArgs(v) => form.extra_args = v,
                        }
                    }
                Task::none()
            }
            Message::SaveConfigEditor(win_id) => {
                if let Some(WindowState::Project(pw)) = self.windows.get_mut(&win_id)
                    && let ActiveOverlay::ConfigEditor(form) = pw.overlay.clone() {
                        let saved = form.into_run_config();
                        let saved_id = saved.id.clone();
                        let saved_name = saved.name.clone();
                        let saved_mode = saved.build_mode;
                        self.store.upsert_config(&pw.project.root, saved);
                        self.store.settings_for_mut(&pw.project.root).selected_config_id =
                            Some(saved_id.clone());
                        let _ = save_store(&self.store);
                        pw.configs = self.store.merged_configs(
                            &pw.project.root,
                            &pw.project.idea_configs,
                            &pw.project.detected_configs,
                        );
                        pw.selected_config_id = Some(saved_id);
                        pw.build_mode = saved_mode;
                        pw.overlay = ActiveOverlay::None;
                        pw.toast = Some(format!("✓ 已保存运行配置: {saved_name}（存于本地，不影响项目 Git）"));
                    }
                Task::none()
            }

            // Wireless ADB
            Message::OpenWirelessAdbModal(win_id) => {
                if let Some(WindowState::Project(pw)) = self.windows.get_mut(&win_id) {
                    let default_addr = self
                        .store
                        .wireless_history
                        .first()
                        .cloned()
                        .unwrap_or_default();
                    pw.overlay = ActiveOverlay::WirelessAdb(WirelessAdbForm {
                        connect_addr: default_addr,
                        ..Default::default()
                    });
                }
                Task::none()
            }
            Message::WirelessConnectInput(win_id, v) => {
                if let Some(WindowState::Project(pw)) = self.windows.get_mut(&win_id)
                    && let ActiveOverlay::WirelessAdb(f) = &mut pw.overlay {
                        f.connect_addr = v;
                    }
                Task::none()
            }
            Message::WirelessPairAddrInput(win_id, v) => {
                if let Some(WindowState::Project(pw)) = self.windows.get_mut(&win_id)
                    && let ActiveOverlay::WirelessAdb(f) = &mut pw.overlay {
                        f.pair_addr = v;
                    }
                Task::none()
            }
            Message::WirelessPairCodeInput(win_id, v) => {
                if let Some(WindowState::Project(pw)) = self.windows.get_mut(&win_id)
                    && let ActiveOverlay::WirelessAdb(f) = &mut pw.overlay {
                        f.pair_code = v;
                    }
                Task::none()
            }
            Message::SubmitWirelessConnect(win_id, addr) => {
                let trimmed = addr.trim().to_string();
                if trimmed.is_empty() {
                    return Task::none();
                }
                if let Some(WindowState::Project(pw)) = self.windows.get_mut(&win_id)
                    && let ActiveOverlay::WirelessAdb(f) = &mut pw.overlay {
                        f.busy = true;
                        f.feedback = Some(format!("正在连接 {trimmed}..."));
                    }
                let catalog = self.catalog.clone();
                let hist_addr = trimmed.clone();
                Task::perform(
                    async move { adb_connect_wireless(catalog, trimmed).await },
                    move |res| Message::WirelessOpFinished(win_id, res, Some(hist_addr.clone())),
                )
            }
            Message::SubmitWirelessPair(win_id) => {
                let (addr, code) = match self.windows.get_mut(&win_id) {
                    Some(WindowState::Project(pw)) => match &mut pw.overlay {
                        ActiveOverlay::WirelessAdb(f) => {
                            if f.pair_addr.trim().is_empty() || f.pair_code.trim().is_empty() {
                                f.feedback = Some("请输入配对地址 (IP:Port) 和 6 位配对码".to_string());
                                return Task::none();
                            }
                            f.busy = true;
                            f.feedback = Some(format!("正在配对 {}...", f.pair_addr.trim()));
                            (f.pair_addr.trim().to_string(), f.pair_code.trim().to_string())
                        }
                        _ => return Task::none(),
                    },
                    _ => return Task::none(),
                };
                let catalog = self.catalog.clone();
                Task::perform(
                    async move { adb_pair_wireless(catalog, addr, code).await },
                    move |res| Message::WirelessOpFinished(win_id, res, None),
                )
            }
            Message::SubmitWirelessDisconnect(win_id, addr) => {
                let catalog = self.catalog.clone();
                Task::perform(
                    async move { adb_disconnect_wireless(catalog, addr).await },
                    move |res| Message::WirelessOpFinished(win_id, res, None),
                )
            }
            Message::WirelessOpFinished(win_id, res, save_addr) => {
                if res.is_ok()
                    && let Some(addr) = save_addr {
                        self.store.add_wireless_history(&addr);
                        let _ = save_store(&self.store);
                    }
                let text = match res {
                    Ok(ok) => format!("✓ {ok}"),
                    Err(e) => format!("✕ {e}"),
                };
                if let Some(WindowState::Project(pw)) = self.windows.get_mut(&win_id) {
                    if let ActiveOverlay::WirelessAdb(f) = &mut pw.overlay {
                        f.busy = false;
                        f.feedback = Some(text.clone());
                    }
                    pw.toast = Some(text);
                }
                self.trigger_device_refresh(true)
            }

            // SDK Settings Modal
            Message::OpenSdkModal(win_id) => {
                if let Some(WindowState::Project(pw)) = self.windows.get_mut(&win_id) {
                    pw.overlay = ActiveOverlay::SdkSettings;
                }
                Task::none()
            }
            Message::SetProjectFlutterSdk(win_id, root_opt) => {
                if let Some(WindowState::Project(pw)) = self.windows.get_mut(&win_id) {
                    let mut ov = self.store.settings_for(&pw.project.root).sdk_override;
                    ov.flutter_sdk_root = root_opt;
                    self.store.set_sdk_override(&pw.project.root, ov.clone());
                    let _ = save_store(&self.store);
                    pw.project = inspect_project(&pw.project.root, &self.catalog, &ov);
                    pw.toast = Some(format!(
                        "Flutter SDK 已切换为: {} ({})",
                        pw.project
                            .resolved_sdk
                            .flutter
                            .as_ref()
                            .map(|f| f.display_label())
                            .unwrap_or_else(|| "无".to_string()),
                        pw.project.resolved_sdk.flutter_reason
                    ));
                }
                self.trigger_device_refresh(true)
            }
            Message::SetProjectJdk(win_id, home_opt) => {
                if let Some(WindowState::Project(pw)) = self.windows.get_mut(&win_id) {
                    let mut ov = self.store.settings_for(&pw.project.root).sdk_override;
                    ov.jdk_home = home_opt;
                    self.store.set_sdk_override(&pw.project.root, ov.clone());
                    let _ = save_store(&self.store);
                    pw.project = inspect_project(&pw.project.root, &self.catalog, &ov);
                    pw.toast = Some(format!(
                        "JDK 已切换为: {} ({})",
                        pw.project
                            .resolved_sdk
                            .jdk
                            .as_ref()
                            .map(|j| j.display_label())
                            .unwrap_or_else(|| "无".to_string()),
                        pw.project.resolved_sdk.jdk_reason
                    ));
                }
                Task::none()
            }
            Message::RefreshSdkCatalog => {
                self.catalog = discover_sdk_catalog();
                for state in self.windows.values_mut() {
                    if let WindowState::Project(pw) = state {
                        let ov = self.store.settings_for(&pw.project.root).sdk_override;
                        pw.project = inspect_project(&pw.project.root, &self.catalog, &ov);
                    }
                }
                self.trigger_device_refresh(true)
            }

            // Keyboard Shortcuts
            Message::KeyPressed(key, modifiers) => self.handle_key_press(key, modifiers),
        }
    }

    fn handle_key_press(&mut self, key: keyboard::Key, modifiers: keyboard::Modifiers) -> Task<Message> {
        let Some(win_id) = self.focused_window.or_else(|| self.windows.keys().next().copied()) else {
            return Task::none();
        };

        if key == keyboard::Key::Named(keyboard::key::Named::Escape) {
            if let Some(WindowState::Project(pw)) = self.windows.get_mut(&win_id) {
                pw.overlay = ActiveOverlay::None;
            }
            return Task::none();
        }

        if !modifiers.command() && !modifiers.alt() {
            let history_direction = match key {
                keyboard::Key::Named(keyboard::key::Named::ArrowUp) => Some(true),
                keyboard::Key::Named(keyboard::key::Named::ArrowDown) => Some(false),
                _ => None,
            };
            if let Some(older) = history_direction
                && let Some(tab_id) = match self.windows.get(&win_id) {
                    Some(WindowState::Project(pw)) => pw.active_tab().and_then(|tab| {
                        matches!(tab.kind, TabKind::CommandLine { .. }).then(|| tab.id.clone())
                    }),
                    _ => None,
                }
            {
                return self.update(Message::CommandHistoryNavigate(win_id, tab_id, older));
            }
        }

        if modifiers.command()
            && let keyboard::Key::Character(ref ch) = key {
                match ch.to_lowercase().as_str() {
                    "q" => return self.update(Message::QuitApp),
                    "w" => return self.update(Message::WindowCloseRequested(win_id)),
                    "o" => return self.update(Message::PickProjectFolder),
                    "k" => {
                        let active_tab_id = match self.windows.get(&win_id) {
                            Some(WindowState::Project(pw)) => pw.active_tab_id.clone(),
                            Some(WindowState::StandaloneLogcat(lw)) => Some(lw.tab.id.clone()),
                            _ => None,
                        };
                        if let Some(tid) = active_tab_id {
                            return self.update(Message::ClearTabLogs(win_id, tid));
                        }
                    }
                    "r" => {
                        if modifiers.shift() {
                            return self.update(Message::HotRestartActiveTab(win_id));
                        }
                        let is_running_flutter = matches!(
                            self.windows.get(&win_id),
                            Some(WindowState::Project(pw))
                                if matches!(
                                    pw.active_tab().map(|t| &t.kind),
                                    Some(TabKind::RunSession {
                                        config_kind: RunConfigKind::Flutter,
                                        status,
                                        ..
                                    }) if status.is_active()
                                )
                        );
                        if is_running_flutter {
                            return self.update(Message::HotReloadActiveTab(win_id));
                        } else {
                            return self.update(Message::RunSelected(win_id));
                        }
                    }
                    _ => {}
                }
            }
        Task::none()
    }

    fn handle_backend_event(&mut self, ev: BackendEvent) -> Task<Message> {
        match ev {
            BackendEvent::Ipc(req) => match req {
                IpcRequest::OpenProject(path) => self.open_project_window(path),
                IpcRequest::OpenLogcat => self.spawn_standalone_logcat_window(),
                IpcRequest::FocusApp => {
                    if let Some(id) = self.windows.keys().next().copied() {
                        window::gain_focus(id)
                    } else {
                        self.spawn_launcher_window()
                    }
                }
            },
            BackendEvent::Runner {
                win_id,
                tab_id,
                event,
            } => {
                let mut should_snap: Option<scrollable::Id> = None;
                let mut auto_start_android_logcat = false;

                if let Some(tab) = self.find_tab_mut(win_id, &tab_id) {
                    match event {
                        RunnerEvent::Lines(lines) => {
                            let is_showing_run = match &tab.kind {
                                TabKind::RunSession { view, .. } => *view == StreamView::RunOutput,
                                _ => true,
                            };
                            let added = lines.len();
                            match &mut tab.kind {
                                TabKind::RunSession { run_logs, .. } => push_logs(run_logs, lines),
                                TabKind::Maintenance { logs, .. } => push_logs(logs, lines),
                                TabKind::StandaloneLogcat { logs, .. } => push_logs(logs, lines),
                                TabKind::CommandLine { logs, .. } => push_logs(logs, lines),
                            }
                            if is_showing_run {
                                if tab.filter.auto_scroll {
                                    should_snap = Some(tab.scroll_id.clone());
                                } else {
                                    tab.new_lines_while_paused += added;
                                }
                            }
                        }
                        RunnerEvent::Status(new_status) => {
                            match &mut tab.kind {
                                TabKind::RunSession {
                                    status,
                                    config_kind,
                                    app_logcat,
                                    ..
                                } => {
                                    if *config_kind == RunConfigKind::Android
                                        && new_status == SessionStatus::Running
                                        && app_logcat.is_none()
                                    {
                                        auto_start_android_logcat = true;
                                    }
                                    *status = new_status;
                                }
                                TabKind::Maintenance { status, .. } => {
                                    *status = new_status;
                                }
                                TabKind::CommandLine { status, .. } => {
                                    *status = new_status;
                                }
                                _ => {}
                            }
                        }
                        RunnerEvent::DevToolsUrl(url) => {
                            if let TabKind::RunSession { devtools_url, .. } = &mut tab.kind {
                                *devtools_url = Some(url);
                            }
                        }
                        RunnerEvent::CommandFinished(exit_code) => {
                            if let TabKind::CommandLine {
                                active_command, command_queue, runner, logs, ..
                            } = &mut tab.kind {
                                let completed = active_command.take().unwrap_or_else(|| "命令".to_string());
                                let result_line = match exit_code {
                                    Some(0) => make_command_result(format!("✓ 完成：{completed}（退出码 0）"), LogLevel::System),
                                    Some(code) => make_command_result(format!("✕ 失败：{completed}（退出码 {code}）"), LogLevel::Error),
                                    None => make_command_result(format!("命令结束：{completed}（退出码未知）"), LogLevel::Warn),
                                };
                                push_logs(logs, vec![result_line]);
                                if let Some(next) = command_queue.pop_front() {
                                    *active_command = Some(next.clone());
                                    if let Some(runner) = runner.as_ref() {
                                        runner.input(next);
                                    }
                                }
                            }
                        }
                        RunnerEvent::Exited => match &mut tab.kind {
                            TabKind::RunSession {
                                runner,
                                devtools_url,
                                ..
                            } => {
                                *runner = None;
                                *devtools_url = None;
                            }
                            TabKind::Maintenance { runner, .. } => {
                                *runner = None;
                            }
                            TabKind::CommandLine {
                                runner, active_command, command_queue, logs, ..
                            } => {
                                *runner = None;
                                if let Some(command) = active_command.take() {
                                    push_logs(logs, vec![make_command_result(
                                        format!("Shell 已结束：{command}"),
                                        LogLevel::Warn,
                                    )]);
                                }
                                while let Some(command) = command_queue.pop_front() {
                                    push_logs(logs, vec![make_command_result(
                                        format!("Shell 已结束，未执行：{command}"),
                                        LogLevel::Warn,
                                    )]);
                                }
                            }
                            _ => {}
                        },
                    }
                }

                if auto_start_android_logcat {
                    self.switch_session_stream_view(win_id, &tab_id, StreamView::AppLogcat);
                }

                if let Some(id) = should_snap {
                    scrollable::snap_to(id, scrollable::RelativeOffset::END)
                } else {
                    Task::none()
                }
            }
            BackendEvent::Logcat {
                win_id,
                tab_id,
                is_app_paired,
                event,
            } => {
                let mut should_snap: Option<scrollable::Id> = None;
                if let Some(tab) = self.find_tab_mut(win_id, &tab_id) {
                    match event {
                        LogcatEvent::Lines(lines) => {
                            let is_visible = match &tab.kind {
                                TabKind::RunSession { view, .. } => {
                                    is_app_paired && *view == StreamView::AppLogcat
                                }
                                TabKind::StandaloneLogcat { .. } => true,
                                _ => false,
                            };
                            let added = lines.len();
                            match &mut tab.kind {
                                TabKind::RunSession {
                                    app_logcat_logs, ..
                                } => push_logs(app_logcat_logs, lines),
                                TabKind::StandaloneLogcat { logs, .. } => push_logs(logs, lines),
                                _ => {}
                            }
                            if is_visible {
                                if tab.filter.auto_scroll {
                                    should_snap = Some(tab.scroll_id.clone());
                                } else {
                                    tab.new_lines_while_paused += added;
                                }
                            }
                        }
                        LogcatEvent::PidUpdated(new_pid) => match &mut tab.kind {
                            TabKind::RunSession { app_logcat_pid, .. } => {
                                *app_logcat_pid = new_pid;
                            }
                            TabKind::StandaloneLogcat { pid, .. } => {
                                *pid = new_pid;
                            }
                            _ => {}
                        },
                        LogcatEvent::Status(msg) => {
                            let line = make_system_log(msg, LogLevel::System);
                            match &mut tab.kind {
                                TabKind::RunSession {
                                    app_logcat_logs, ..
                                } => push_logs(app_logcat_logs, vec![line]),
                                TabKind::StandaloneLogcat { logs, .. } => {
                                    push_logs(logs, vec![line])
                                }
                                _ => {}
                            }
                        }
                        LogcatEvent::Ended(msg) => {
                            let line = make_system_log(msg, LogLevel::Warn);
                            match &mut tab.kind {
                                TabKind::RunSession {
                                    app_logcat_logs,
                                    app_logcat,
                                    ..
                                } => {
                                    *app_logcat = None;
                                    push_logs(app_logcat_logs, vec![line]);
                                }
                                TabKind::StandaloneLogcat { logs, logcat, .. } => {
                                    *logcat = None;
                                    push_logs(logs, vec![line]);
                                }
                                _ => {}
                            }
                        }
                    }
                }
                if let Some(id) = should_snap {
                    scrollable::snap_to(id, scrollable::RelativeOffset::END)
                } else {
                    Task::none()
                }
            }
        }
    }

    fn spawn_launcher_window(&mut self) -> Task<Message> {
        let (id, task) = window::open(window::Settings {
            size: Size::new(680.0, 500.0),
            min_size: Some(Size::new(520.0, 380.0)),
            exit_on_close_request: false,
            ..Default::default()
        });
        self.windows.insert(id, WindowState::Launcher);
        self.focused_window = Some(id);
        task.map(Message::WindowOpened)
    }

    fn spawn_standalone_logcat_window(&mut self) -> Task<Message> {
        let (id, task) = window::open(window::Settings {
            size: Size::new(1080.0, 680.0),
            min_size: Some(Size::new(760.0, 440.0)),
            exit_on_close_request: false,
            ..Default::default()
        });
        let tab_id = format!("logcat-{}", Uuid::new_v4());
        let first_android = self
            .devices
            .iter()
            .find(|d| d.platform == DevicePlatform::Android && d.is_runnable_now())
            .cloned();

        let tab = ConsoleTab {
            id: tab_id.clone(),
            title: first_android
                .as_ref()
                .map(|d| format!("Logcat · {}", d.name))
                .unwrap_or_else(|| "独立 Logcat".to_string()),
            kind: TabKind::StandaloneLogcat {
                device_id: first_android.as_ref().map(|d| d.id.clone()),
                device_name: first_android
                    .as_ref()
                    .map(|d| d.name.clone())
                    .unwrap_or_else(|| "未选择设备".to_string()),
                package_filter: None,
                custom_pkg_input: String::new(),
                available_packages: Vec::new(),
                pid: None,
                logcat: None,
                logs: VecDeque::new(),
            },
            filter: LogFilter::default(),
            scroll_id: scrollable::Id::unique(),
            paused_anchor_seq: None,
            new_lines_while_paused: 0,
        };

        self.windows.insert(
            id,
            WindowState::StandaloneLogcat(Box::new(LogcatWindow { tab, toast: None })),
        );
        self.focused_window = Some(id);

        let open_task = task.map(Message::WindowOpened);
        if let Some(dev) = first_android {
            let attach_task = self.attach_standalone_logcat(id, &tab_id, Some(dev.id), None);
            Task::batch([open_task, attach_task])
        } else {
            open_task
        }
    }

    fn open_project_window(&mut self, path: PathBuf) -> Task<Message> {
        let key = canonical_path_key(&path);

        // If this project is already open in a window, focus it instead of duplicating
        if let Some((existing_id, _)) = self.windows.iter().find(|(_, state)| {
            matches!(state, WindowState::Project(pw) if pw.project.canonical_key() == key)
        }) {
            return window::gain_focus(*existing_id);
        }

        let settings = self.store.settings_for(&path);
        let project = inspect_project(&path, &self.catalog, &settings.sdk_override);
        let configs = self.store.merged_configs(
            &project.root,
            &project.idea_configs,
            &project.detected_configs,
        );
        let selected_config_id = settings
            .selected_config_id
            .filter(|id| configs.iter().any(|c| &c.id == id))
            .or_else(|| configs.first().map(|c| c.id.clone()));

        let build_mode = selected_config_id
            .as_deref()
            .and_then(|id| configs.iter().find(|c| c.id == id))
            .map(|c| c.build_mode)
            .unwrap_or(settings.build_mode);

        let mut selected_device_ids = settings.selected_device_ids;
        if selected_device_ids.is_empty()
            && let Some(first) = self
                .devices
                .iter()
                .find(|d| d.is_runnable_now() && d.compatible_with(project.kind))
            {
                selected_device_ids.push(first.id.clone());
            }

        self.store
            .record_recent_project(&project.root, &project.name, project.kind);

        // Close initial Launcher window once a project is opened
        let launcher_ids: Vec<window::Id> = self
            .windows
            .iter()
            .filter_map(|(id, w)| matches!(w, WindowState::Launcher).then_some(*id))
            .collect();

        let (id, open_task) = window::open(window::Settings {
            size: Size::new(1160.0, 740.0),
            min_size: Some(Size::new(820.0, 480.0)),
            exit_on_close_request: false,
            ..Default::default()
        });

        let pw = ProjectWindow {
            project,
            configs,
            selected_config_id,
            selected_device_ids,
            build_mode,
            tabs: Vec::new(),
            active_tab_id: None,
            overlay: ActiveOverlay::None,
            toast: None,
        };
        self.windows.insert(id, WindowState::Project(Box::new(pw)));
        self.focused_window = Some(id);
        self.persist_open_projects();

        let mut tasks = vec![open_task.map(Message::WindowOpened)];
        for lid in launcher_ids {
            self.windows.remove(&lid);
            tasks.push(window::close(lid));
        }
        tasks.push(self.trigger_device_refresh(true));
        Task::batch(tasks)
    }

    fn persist_open_projects(&mut self) {
        let paths: Vec<PathBuf> = self
            .windows
            .values()
            .filter_map(|w| match w {
                WindowState::Project(pw) => Some(pw.project.root.clone()),
                _ => None,
            })
            .collect();
        if !paths.is_empty() {
            self.store.last_open_projects = paths;
        }
        let _ = save_store(&self.store);
    }

    fn close_window_cleanly(&mut self, id: window::Id, issue_close_cmd: bool) -> Task<Message> {
        let open_project_count = self
            .windows
            .values()
            .filter(|w| matches!(w, WindowState::Project(_)))
            .count();
        if let Some(mut state) = self.windows.remove(&id) {
            match &mut state {
                WindowState::Project(pw) => pw.stop_all_sessions(),
                WindowState::StandaloneLogcat(lw) => lw.tab.stop_all(),
                WindowState::Launcher => {}
            }
        }
        if open_project_count > 1 {
            self.persist_open_projects();
        }
        if self.focused_window == Some(id) {
            self.focused_window = self.windows.keys().next().copied();
        }
        if self.windows.is_empty() {
            self.shutdown_and_exit_now();
        }
        if issue_close_cmd {
            window::close(id)
        } else {
            Task::none()
        }
    }

    fn stop_all_and_cleanup(&mut self) {
        self.persist_open_projects();
        for state in self.windows.values_mut() {
            match state {
                WindowState::Project(pw) => pw.stop_all_sessions(),
                WindowState::StandaloneLogcat(lw) => lw.tab.stop_all(),
                WindowState::Launcher => {}
            }
        }
        kill_all_tracked_children();
        cleanup_socket(&socket_path());
    }

    fn shutdown_and_exit_now(&mut self) -> ! {
        self.stop_all_and_cleanup();
        std::process::exit(0);
    }

    fn trigger_device_refresh(&mut self, include_flutter_cli: bool) -> Task<Message> {
        let any_flutter_running = self.windows.values().any(|w| {
            matches!(
                w,
                WindowState::Project(pw)
                    if pw.tabs.iter().any(|t| matches!(
                        &t.kind,
                        TabKind::RunSession {
                            config_kind: RunConfigKind::Flutter,
                            status,
                            ..
                        } if matches!(status, SessionStatus::Starting | SessionStatus::Building | SessionStatus::Installing)
                    ))
            )
        });
        let run_flutter = include_flutter_cli && !self.catalog.flutter_sdks.is_empty() && !any_flutter_running;
        if run_flutter {
            self.refreshing_devices = true;
        }
        let catalog = self.catalog.clone();
        // Prefer Flutter SDK from focused project if available
        let resolved = self
            .focused_window
            .and_then(|id| self.windows.get(&id))
            .and_then(|w| match w {
                WindowState::Project(pw) => Some(pw.project.resolved_sdk.clone()),
                _ => None,
            })
            .or_else(|| {
                self.windows.values().find_map(|w| match w {
                    WindowState::Project(pw) if pw.project.kind == ProjectKind::Flutter => {
                        Some(pw.project.resolved_sdk.clone())
                    }
                    _ => None,
                })
            });
        let adb_only = !run_flutter;
        Task::perform(
            async move { discover_devices(catalog, resolved, run_flutter).await },
            move |devices| Message::DevicesLoaded { devices, adb_only },
        )
    }

    fn launch_run_for_window(&mut self, win_id: window::Id, explicit_cfg_id: Option<String>) {
        let Some(WindowState::Project(pw)) = self.windows.get_mut(&win_id) else {
            return;
        };
        let cfg = explicit_cfg_id
            .as_deref()
            .and_then(|id| pw.configs.iter().find(|c| c.id == id))
            .or_else(|| pw.selected_config())
            .cloned();
        let Some(config) = cfg else {
            pw.toast = Some("请先选择或新建一个运行配置".to_string());
            return;
        };

        let target_devices: Vec<Device> = pw
            .selected_device_ids
            .iter()
            .filter_map(|id| {
                self.devices
                    .iter()
                    .find(|d| &d.id == id && d.is_runnable_now() && d.compatible_with(pw.project.kind))
                    .cloned()
            })
            .collect();

        if target_devices.is_empty() {
            pw.toast = Some("请先选择至少一台已连接的运行设备（或从设备菜单启动模拟器）".to_string());
            return;
        }

        let catalog = self.catalog.clone();
        let project = pw.project.clone();
        let build_mode = pw.build_mode;

        for device in target_devices {
            // Stop any existing running session targeting the same device in this project window
            if let Some(existing) = pw.tabs.iter_mut().find(|t| {
                matches!(&t.kind, TabKind::RunSession { device_id, .. } if device_id == &device.id)
            }) {
                existing.stop_all();
            }

            let tab_id = format!("run-{}", Uuid::new_v4());
            let (tx, mut rx) = mpsc::unbounded_channel::<RunnerEvent>();
            let fwd_tx = self.event_tx.clone();
            let fwd_tab = tab_id.clone();
            tokio::spawn(async move {
                while let Some(ev) = rx.recv().await {
                    if fwd_tx
                        .send(BackendEvent::Runner {
                            win_id,
                            tab_id: fwd_tab.clone(),
                            event: ev,
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            });

            let handle = spawn_run_session(
                catalog.clone(),
                project.clone(),
                config.clone(),
                device.clone(),
                build_mode,
                tx,
            );

            let android_dir = if project.kind == ProjectKind::Flutter {
                project.root.join("android")
            } else {
                project.root.clone()
            };
            let pkg_id = detect_android_package_id(
                &android_dir,
                &config.module,
                config.flavor.as_deref(),
            )
            .or_else(|| project.android_package_id.clone());

            let tab = ConsoleTab {
                id: tab_id.clone(),
                title: format!("{} · {}", config.name, device.name),
                kind: TabKind::RunSession {
                    device_id: device.id.clone(),
                    device_name: device.name.clone(),
                    device_platform: device.platform,
                    config_kind: config.kind,
                    package_id: pkg_id,
                    status: SessionStatus::Starting,
                    devtools_url: None,
                    runner: Some(handle),
                    run_logs: VecDeque::new(),
                    app_logcat_logs: VecDeque::new(),
                    app_logcat: None,
                    app_logcat_pid: None,
                    view: StreamView::RunOutput,
                },
                filter: LogFilter::default(),
                scroll_id: scrollable::Id::unique(),
                paused_anchor_seq: None,
                new_lines_while_paused: 0,
            };
            pw.tabs.push(tab);
            pw.active_tab_id = Some(tab_id);
        }
        pw.toast = None;
    }

    fn launch_maintenance(&mut self, win_id: window::Id, action: MaintenanceAction) {
        let Some(WindowState::Project(pw)) = self.windows.get_mut(&win_id) else {
            return;
        };
        pw.overlay = ActiveOverlay::None;

        let tab_id = format!("maint-{}", Uuid::new_v4());
        let (tx, mut rx) = mpsc::unbounded_channel::<RunnerEvent>();
        let fwd_tx = self.event_tx.clone();
        let fwd_tab = tab_id.clone();
        tokio::spawn(async move {
            while let Some(ev) = rx.recv().await {
                if fwd_tx
                    .send(BackendEvent::Runner {
                        win_id,
                        tab_id: fwd_tab.clone(),
                        event: ev,
                    })
                    .is_err()
                {
                    break;
                }
            }
        });

        let handle = spawn_maintenance_task(
            self.catalog.clone(),
            pw.project.clone(),
            action,
            tx,
        );

        let tab = ConsoleTab {
            id: tab_id.clone(),
            title: action.title().to_string(),
            kind: TabKind::Maintenance {
                status: SessionStatus::Starting,
                runner: Some(handle),
                logs: VecDeque::new(),
            },
            filter: LogFilter::default(),
            scroll_id: scrollable::Id::unique(),
            paused_anchor_seq: None,
            new_lines_while_paused: 0,
        };
        pw.tabs.push(tab);
        pw.active_tab_id = Some(tab_id);
    }

    fn add_standalone_logcat_tab(&mut self, win_id: window::Id) -> Task<Message> {
        let first_android = self
            .devices
            .iter()
            .find(|d| d.platform == DevicePlatform::Android && d.is_runnable_now())
            .cloned();
        let default_pkg = self.resolved_package_for_window(win_id);

        let tab_id = format!("logcat-{}", Uuid::new_v4());
        let tab = ConsoleTab {
            id: tab_id.clone(),
            title: first_android
                .as_ref()
                .map(|d| format!("Logcat · {}", d.name))
                .unwrap_or_else(|| "Logcat".to_string()),
            kind: TabKind::StandaloneLogcat {
                device_id: first_android.as_ref().map(|d| d.id.clone()),
                device_name: first_android
                    .as_ref()
                    .map(|d| d.name.clone())
                    .unwrap_or_else(|| "选择 Android 设备".to_string()),
                package_filter: default_pkg.clone(),
                custom_pkg_input: default_pkg.clone().unwrap_or_default(),
                available_packages: Vec::new(),
                pid: None,
                logcat: None,
                logs: VecDeque::new(),
            },
            filter: LogFilter::default(),
            scroll_id: scrollable::Id::unique(),
            paused_anchor_seq: None,
            new_lines_while_paused: 0,
        };

        if let Some(WindowState::Project(pw)) = self.windows.get_mut(&win_id) {
            pw.tabs.push(tab);
            pw.active_tab_id = Some(tab_id.clone());
        }

        if let Some(dev) = first_android {
            self.attach_standalone_logcat(win_id, &tab_id, Some(dev.id), Some(default_pkg))
        } else {
            Task::none()
        }
    }

    fn add_command_line_tab(&mut self, win_id: window::Id) {
        let tab_id = format!("command-{}", Uuid::new_v4());
        let tab = ConsoleTab {
            id: tab_id.clone(),
            title: "命令行".to_string(),
            kind: TabKind::CommandLine {
                status: SessionStatus::Stopped,
                runner: None,
                command_input: String::new(),
                command_history: Vec::new(),
                history_index: None,
                history_draft: String::new(),
                command_queue: VecDeque::new(),
                active_command: None,
                logs: VecDeque::new(),
            },
            filter: LogFilter::default(),
            scroll_id: scrollable::Id::unique(),
            paused_anchor_seq: None,
            new_lines_while_paused: 0,
        };
        if let Some(WindowState::Project(pw)) = self.windows.get_mut(&win_id) {
            pw.tabs.push(tab);
            pw.active_tab_id = Some(tab_id);
        }
    }

    fn run_command_line(&mut self, win_id: window::Id, tab_id: &str) {
        let Some(WindowState::Project(pw)) = self.windows.get_mut(&win_id) else { return; };
        let Some(tab) = pw.tabs.iter_mut().find(|t| t.id == tab_id) else { return; };
        let TabKind::CommandLine {
            status, runner, command_input, command_history, history_index,
            history_draft, command_queue, active_command, logs,
        } = &mut tab.kind else { return; };
        let command = command_input.trim().to_string();
        if command.is_empty() { return; }
        if command_history.last() != Some(&command) {
            command_history.push(command.clone());
        }
        *history_index = None;
        *history_draft = String::new();
        *command_input = String::new();

        if status.is_active() {
            if active_command.is_some() {
                let queue_position = command_queue.len() + 1;
                push_logs(logs, vec![make_command_queued_log(&command, queue_position)]);
                command_queue.push_back(command);
            } else if let Some(runner) = runner.as_ref() {
                *active_command = Some(command.clone());
                runner.input(command);
            }
            return;
        }

        let project = pw.project.clone();
        *status = SessionStatus::Starting;
        *runner = None;
        *active_command = Some(command.clone());

        let (tx, mut rx) = mpsc::unbounded_channel::<RunnerEvent>();
        let fwd_tx = self.event_tx.clone();
        let fwd_tab = tab_id.to_string();
        tokio::spawn(async move {
            while let Some(ev) = rx.recv().await {
                if fwd_tx.send(BackendEvent::Runner { win_id, tab_id: fwd_tab.clone(), event: ev }).is_err() { break; }
            }
        });
        let handle = spawn_command_task(self.catalog.clone(), project, command, tx);
        if let Some(tab) = self.find_tab_mut(win_id, tab_id)
            && let TabKind::CommandLine { runner, .. } = &mut tab.kind {
                *runner = Some(handle);
            }
    }

    fn switch_session_stream_view(&mut self, win_id: window::Id, tab_id: &str, target: StreamView) {
        let catalog = self.catalog.clone();
        let fwd_tx = self.event_tx.clone();
        let Some(tab) = self.find_tab_mut(win_id, tab_id) else {
            return;
        };
        if let TabKind::RunSession {
            device_id,
            device_platform,
            package_id,
            app_logcat,
            view,
            ..
        } = &mut tab.kind
        {
            *view = target;
            if target == StreamView::AppLogcat
                && *device_platform == DevicePlatform::Android
                && app_logcat.is_none()
            {
                let (tx, mut rx) = mpsc::unbounded_channel::<LogcatEvent>();
                let tid = tab_id.to_string();
                tokio::spawn(async move {
                    while let Some(ev) = rx.recv().await {
                        if fwd_tx
                            .send(BackendEvent::Logcat {
                                win_id,
                                tab_id: tid.clone(),
                                is_app_paired: true,
                                event: ev,
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                });
                let handle =
                    start_logcat_stream(catalog, device_id.clone(), package_id.clone(), tx);
                *app_logcat = Some(handle);
            }
        }
    }

    fn attach_standalone_logcat(
        &mut self,
        win_id: window::Id,
        tab_id: &str,
        new_device_id: Option<String>,
        new_pkg_filter: Option<Option<String>>,
    ) -> Task<Message> {
        let dev_name = new_device_id
            .as_deref()
            .and_then(|id| self.devices.iter().find(|d| d.id == id))
            .map(|d| d.name.clone())
            .or_else(|| new_device_id.clone())
            .unwrap_or_else(|| "未选择设备".to_string());

        let catalog = self.catalog.clone();
        let fwd_tx = self.event_tx.clone();
        let mut need_load_packages_for: Option<String> = None;

        if let Some(tab) = self.find_tab_mut(win_id, tab_id)
            && let TabKind::StandaloneLogcat {
                device_id,
                device_name,
                package_filter,
                custom_pkg_input,
                pid,
                logcat,
                logs,
                ..
            } = &mut tab.kind
            {
                let device_changed = *device_id != new_device_id;
                let pkg_changed = new_pkg_filter
                    .as_ref()
                    .is_some_and(|pf| pf != package_filter);

                // If device & package filter are unchanged and stream is already running, do nothing
                if !device_changed && !pkg_changed && logcat.is_some() {
                    return Task::none();
                }

                if let Some(old) = logcat.take() {
                    old.stop();
                }
                *device_id = new_device_id.clone();
                *device_name = dev_name.clone();
                if let Some(pf) = new_pkg_filter {
                    *custom_pkg_input = pf.clone().unwrap_or_default();
                    *package_filter = pf;
                }
                *pid = None;
                // Only clear logs when switching to a different device; keep existing logs when applying/changing package filter
                if device_changed {
                    logs.clear();
                    tab.paused_anchor_seq = None;
                    tab.new_lines_while_paused = 0;
                }

                let pkg_suffix = package_filter
                    .as_deref()
                    .map(|p| format!(" ({})", p.rsplit('.').next().unwrap_or(p)))
                    .unwrap_or_default();
                tab.title = format!("Logcat · {dev_name}{pkg_suffix}");

                if let Some(dev_id) = device_id.clone() {
                    let (tx, mut rx) = mpsc::unbounded_channel::<LogcatEvent>();
                    let tid = tab_id.to_string();
                    tokio::spawn(async move {
                        while let Some(ev) = rx.recv().await {
                            if fwd_tx
                                .send(BackendEvent::Logcat {
                                    win_id,
                                    tab_id: tid.clone(),
                                    is_app_paired: false,
                                    event: ev,
                                })
                                .is_err()
                            {
                                break;
                            }
                        }
                    });
                    *logcat = Some(start_logcat_stream(
                        catalog.clone(),
                        dev_id.clone(),
                        package_filter.clone(),
                        tx,
                    ));
                    if device_changed {
                        need_load_packages_for = Some(dev_id);
                    }
                }
            }

        if let Some(dev_id) = need_load_packages_for {
            let tid = tab_id.to_string();
            Task::perform(
                async move { list_installed_packages(catalog, dev_id).await },
                move |pkgs| Message::StandaloneLogcatPackagesLoaded(win_id, tid.clone(), pkgs),
            )
        } else {
            Task::none()
        }
    }

    fn find_tab(&self, win_id: window::Id, tab_id: &str) -> Option<&ConsoleTab> {
        match self.windows.get(&win_id)? {
            WindowState::Project(pw) => pw.tabs.iter().find(|t| t.id == tab_id),
            WindowState::StandaloneLogcat(lw) if lw.tab.id == tab_id => Some(&lw.tab),
            _ => None,
        }
    }

    fn find_tab_mut(&mut self, win_id: window::Id, tab_id: &str) -> Option<&mut ConsoleTab> {
        match self.windows.get_mut(&win_id)? {
            WindowState::Project(pw) => pw.tabs.iter_mut().find(|t| t.id == tab_id),
            WindowState::StandaloneLogcat(lw) if lw.tab.id == tab_id => Some(&mut lw.tab),
            _ => None,
        }
    }

    fn resolved_package_for_window(&self, win_id: window::Id) -> Option<String> {
        let WindowState::Project(pw) = self.windows.get(&win_id)? else {
            return None;
        };
        let android_dir = if pw.project.kind == ProjectKind::Flutter {
            pw.project.root.join("android")
        } else {
            pw.project.root.clone()
        };
        if let Some(cfg) = pw.selected_config()
            && let Some(pkg) =
                detect_android_package_id(&android_dir, &cfg.module, cfg.flavor.as_deref())
            {
                return Some(pkg);
            }
        pw.project.android_package_id.clone()
    }

    fn set_toast(&mut self, win_id: window::Id, msg: String) {
        match self.windows.get_mut(&win_id) {
            Some(WindowState::Project(pw)) => pw.toast = Some(msg),
            Some(WindowState::StandaloneLogcat(lw)) => lw.toast = Some(msg),
            _ => {}
        }
    }

    pub fn compatible_devices(&self, kind: ProjectKind) -> Vec<&Device> {
        self.devices
            .iter()
            .filter(|d| d.compatible_with(kind))
            .collect()
    }

    pub fn connected_android_devices(&self) -> Vec<&Device> {
        self.devices
            .iter()
            .filter(|d| d.platform == DevicePlatform::Android && d.is_runnable_now())
            .collect()
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.stop_all_and_cleanup();
    }
}

fn push_logs(buf: &mut VecDeque<LogLine>, lines: Vec<LogLine>) {
    for line in lines {
        if buf.len() >= MAX_LOG_LINES {
            buf.pop_front();
        }
        buf.push_back(line);
    }
}

fn make_command_queued_log(command: &str, position: usize) -> LogLine {
    let text = format!("⏳ 排队 #{position}：{command}");
    LogLine {
        seq: crate::logcat::next_log_seq(),
        timestamp: chrono::Local::now().format("%H:%M:%S%.3f").to_string(),
        level: LogLevel::Warn,
        tag: Some("命令行".to_string()),
        pid: None,
        raw: text.clone(),
        text,
    }
}

fn make_command_result(text: String, level: LogLevel) -> LogLine {
    LogLine {
        seq: crate::logcat::next_log_seq(),
        timestamp: chrono::Local::now().format("%H:%M:%S%.3f").to_string(),
        level,
        tag: Some("命令行".to_string()),
        pid: None,
        raw: text.clone(),
        text,
    }
}

pub fn format_log_for_clipboard(line: &LogLine) -> String {
    match &line.tag {
        Some(tag) => format!("{} [{}] {}: {}", line.timestamp, line.level.short(), tag, line.text),
        None => format!("{} [{}] {}", line.timestamp, line.level.short(), line.text),
    }
}

pub fn parse_cli_args(args: &[String]) -> (Vec<PathBuf>, bool) {
    let mut paths = Vec::new();
    let mut logcat_only = false;

    for arg in args.iter().skip(1) {
        if arg == "--logcat" || arg == "-l" {
            logcat_only = true;
            continue;
        }
        if arg.starts_with('-') {
            continue;
        }
        let candidate = Path::new(arg);
        let resolved = if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            std::env::current_dir()
                .map(|cwd| cwd.join(candidate))
                .unwrap_or_else(|_| candidate.to_path_buf())
        };
        if resolved.is_dir() {
            paths.push(std::fs::canonicalize(&resolved).unwrap_or(resolved));
        }
    }

    (paths, logcat_only)
}
