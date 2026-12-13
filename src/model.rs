use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProjectKind {
    Flutter,
    AndroidNative,
    Unknown,
}

impl ProjectKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Flutter => "Flutter",
            Self::AndroidNative => "Android",
            Self::Unknown => "未知项目",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum BuildMode {
    #[default]
    Debug,
    Profile,
    Release,
}

impl BuildMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Debug => "Debug",
            Self::Profile => "Profile",
            Self::Release => "Release",
        }
    }

    pub fn flutter_flag(self) -> &'static str {
        match self {
            Self::Debug => "--debug",
            Self::Profile => "--profile",
            Self::Release => "--release",
        }
    }
}

impl fmt::Display for BuildMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RunConfigSource {
    IdeaImported,
    AutoDetected,
    UserCustom,
}

impl RunConfigSource {
    pub fn badge(self) -> &'static str {
        match self {
            Self::IdeaImported => ".idea",
            Self::AutoDetected => "自动",
            Self::UserCustom => "自定义",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RunConfigKind {
    Flutter,
    Android,
}

impl fmt::Display for RunConfigKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Flutter => f.write_str("Flutter"),
            Self::Android => f.write_str("Android"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunConfig {
    pub id: String,
    pub name: String,
    pub kind: RunConfigKind,
    pub source: RunConfigSource,
    /// Flutter entry file relative to project root (e.g. `lib/main.dart`)
    pub entrypoint: String,
    /// Optional flavor (Flutter `--flavor` or Android productFlavor)
    pub flavor: Option<String>,
    /// Android Gradle module name (e.g. `app`)
    pub module: String,
    /// Android Gradle variant (e.g. `devDebug`, `debug`)
    pub build_variant: Option<String>,
    /// Optional Android activity class name to launch
    pub launch_activity: Option<String>,
    /// Build mode (Debug / Profile / Release)
    #[serde(default)]
    pub build_mode: BuildMode,
    /// Extra CLI arguments (e.g. `--dart-define=ENV=dev`)
    pub extra_args: String,
    /// Key matching `.idea/` config for non-destructive local override/hide
    pub source_key: Option<String>,
}

impl RunConfig {
    pub fn summary(&self) -> String {
        match self.kind {
            RunConfigKind::Flutter => {
                let mut parts = vec![self.entrypoint.clone()];
                if let Some(flavor) = &self.flavor
                    && !flavor.is_empty() {
                        parts.push(format!("flavor:{flavor}"));
                    }
                if !self.extra_args.trim().is_empty() {
                    parts.push(self.extra_args.trim().to_string());
                }
                parts.join(" · ")
            }
            RunConfigKind::Android => {
                let variant = self.resolved_gradle_variant();
                let mut parts = vec![format!(":{}", self.module), variant];
                if !self.extra_args.trim().is_empty() {
                    parts.push(self.extra_args.trim().to_string());
                }
                parts.join(" · ")
            }
        }
    }

    pub fn resolved_gradle_variant(&self) -> String {
        if let Some(variant) = &self.build_variant
            && !variant.trim().is_empty() {
                return variant.trim().to_string();
            }
        let suffix = match self.build_mode {
            BuildMode::Release => "Release",
            BuildMode::Debug | BuildMode::Profile => "Debug",
        };
        if let Some(flavor) = &self.flavor {
            let trimmed = flavor.trim();
            if !trimmed.is_empty() {
                return format!("{trimmed}{suffix}");
            }
        }
        suffix.to_string()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DevicePlatform {
    Android,
    Ios,
    MacOs,
    Web,
    Other,
}

impl DevicePlatform {
    pub fn icon_label(self) -> &'static str {
        match self {
            Self::Android => "AND",
            Self::Ios => "iOS",
            Self::MacOs => "MAC",
            Self::Web => "WEB",
            Self::Other => "DEV",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DeviceState {
    Connected,
    BootableAndroidAvd,
    BootableIosSimulator,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub platform: DevicePlatform,
    pub state: DeviceState,
    pub is_emulator: bool,
    pub is_wireless: bool,
    pub detail: Option<String>,
    pub avd_name: Option<String>,
}

impl Device {
    pub fn compatible_with(&self, kind: ProjectKind) -> bool {
        match kind {
            ProjectKind::Flutter | ProjectKind::Unknown => true,
            ProjectKind::AndroidNative => self.platform == DevicePlatform::Android,
        }
    }

    pub fn is_runnable_now(&self) -> bool {
        self.state == DeviceState::Connected
    }

    pub fn display_label(&self) -> String {
        match self.state {
            DeviceState::Connected => {
                if self.is_wireless {
                    format!("{} [Wi-Fi]", self.name)
                } else {
                    self.name.clone()
                }
            }
            DeviceState::BootableAndroidAvd => {
                format!("启动 Android 模拟器: {}", self.name)
            }
            DeviceState::BootableIosSimulator => {
                format!("启动 iOS Simulator ({})", self.name)
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlutterSdk {
    pub name: String,
    pub root: PathBuf,
    pub version: Option<String>,
    pub source: String,
}

impl FlutterSdk {
    pub fn flutter_bin(&self) -> PathBuf {
        let bin_name = if cfg!(windows) {
            "flutter.bat"
        } else {
            "flutter"
        };
        self.root.join("bin").join(bin_name)
    }

    pub fn display_label(&self) -> String {
        if let Some(v) = &self.version {
            format!("Flutter {} ({})", v, self.source)
        } else {
            format!("{} ({})", self.name, self.source)
        }
    }
}

impl fmt::Display for FlutterSdk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.display_label())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JdkInfo {
    pub name: String,
    pub major_version: Option<u32>,
    pub version: String,
    pub home: PathBuf,
    pub source: String,
}

impl JdkInfo {
    pub fn display_label(&self) -> String {
        format!("{} [{}]", self.name, self.source)
    }
}

impl fmt::Display for JdkInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.display_label())
    }
}

#[derive(Debug, Clone, Default)]
pub struct SdkCatalog {
    pub android_sdk: Option<PathBuf>,
    pub adb_path: Option<PathBuf>,
    pub emulator_path: Option<PathBuf>,
    pub flutter_sdks: Vec<FlutterSdk>,
    pub jdks: Vec<JdkInfo>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectSdkOverride {
    pub flutter_sdk_root: Option<PathBuf>,
    pub jdk_home: Option<PathBuf>,
}

#[derive(Debug, Clone, Default)]
pub struct ResolvedProjectSdk {
    pub flutter: Option<FlutterSdk>,
    pub flutter_reason: String,
    pub jdk: Option<JdkInfo>,
    pub jdk_reason: String,
}

#[derive(Debug, Clone)]
pub struct ProjectInfo {
    pub root: PathBuf,
    pub name: String,
    pub kind: ProjectKind,
    pub android_package_id: Option<String>,
    pub android_launch_activity: Option<String>,
    pub idea_configs: Vec<RunConfig>,
    pub detected_configs: Vec<RunConfig>,
    pub idea_gradle_jvm: Option<String>,
    pub fvm_requested_version: Option<String>,
    pub resolved_sdk: ResolvedProjectSdk,
}

impl ProjectInfo {
    pub fn canonical_key(&self) -> String {
        canonical_path_key(&self.root)
    }
}

pub fn canonical_path_key(path: &Path) -> String {
    std::fs::canonicalize(path)
        .unwrap_or_else(|_| path.to_path_buf())
        .to_string_lossy()
        .to_string()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum LogLevel {
    Verbose,
    Debug,
    Info,
    Warn,
    Error,
    System,
}

impl LogLevel {
    pub fn short(self) -> &'static str {
        match self {
            Self::Verbose => "V",
            Self::Debug => "D",
            Self::Info => "I",
            Self::Warn => "W",
            Self::Error => "E",
            Self::System => "S",
        }
    }

    pub fn from_logcat_char(ch: char) -> Self {
        match ch {
            'V' => Self::Verbose,
            'D' => Self::Debug,
            'I' => Self::Info,
            'W' => Self::Warn,
            'E' | 'F' | 'A' => Self::Error,
            _ => Self::Info,
        }
    }
}

#[derive(Debug, Clone)]
pub struct LogLine {
    pub _seq: u64,
    pub timestamp: String,
    pub level: LogLevel,
    pub tag: Option<String>,
    pub pid: Option<String>,
    pub text: String,
    pub raw: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionStatus {
    Starting,
    Building,
    Installing,
    Running,
    Stopping,
    Stopped,
    Failed(String),
}

impl SessionStatus {
    pub fn is_active(&self) -> bool {
        matches!(
            self,
            Self::Starting | Self::Building | Self::Installing | Self::Running | Self::Stopping
        )
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Starting => "启动中",
            Self::Building => "编译中",
            Self::Installing => "安装中",
            Self::Running => "运行中",
            Self::Stopping => "停止中",
            Self::Stopped => "已停止",
            Self::Failed(_) => "失败",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecentProject {
    pub path: PathBuf,
    pub name: String,
    pub kind: ProjectKind,
    pub last_opened_unix: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProjectLocalSettings {
    #[serde(default)]
    pub custom_configs: Vec<RunConfig>,
    #[serde(default)]
    pub hidden_source_keys: Vec<String>,
    pub selected_config_id: Option<String>,
    #[serde(default)]
    pub selected_device_ids: Vec<String>,
    #[serde(default)]
    pub sdk_override: ProjectSdkOverride,
    #[serde(default)]
    pub build_mode: BuildMode,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AppStateStore {
    #[serde(default)]
    pub recent_projects: Vec<RecentProject>,
    #[serde(default)]
    pub last_open_projects: Vec<PathBuf>,
    #[serde(default)]
    pub project_settings: HashMap<String, ProjectLocalSettings>,
    #[serde(default)]
    pub wireless_history: Vec<String>,
}
