<div align="center">

# Runlet

**Ultra-lightweight Rust + Iced runner & log viewer for Flutter and Android projects — built for the AI-coding era.**

**专为 AI 写代码时代打造的极致轻量 Flutter & 原生 Android 项目运行器与日志台（纯 Rust + Iced 原生 GUI）。**

[![Rust](https://img.shields.io/badge/Rust-1.85%2B-orange?logo=rust)](https://www.rust-lang.org/)
[![GUI](https://img.shields.io/badge/GUI-Iced%200.13-3574F0)](https://iced.rs/)
[![Platform](https://img.shields.io/badge/Platform-macOS%20%7C%20Windows-lightgrey)](#building-from-source)
[![Binary Size](https://img.shields.io/badge/Binary-~8.6%20MB-3DDC84)](#why-runlet)

[English](#english) · [简体中文](#简体中文)

</div>

---

<a id="english"></a>

## English

### Why Runlet?

In the AI-assisted coding workflow (Cursor, Antigravity, Claude Code, Codex, Windsurf, etc.), **AI already writes and edits your code**. Yet whenever you want to actually run your Flutter or Android app on a phone/emulator and inspect logs, you still have to launch **Android Studio** — a massive JVM IDE that immediately eats **4–8 GB of RAM**, re-indexes the entire repository, spins up background inspections, and keeps fans running even though you never touch its editor.

**Runlet** strips away the heavy editor and keeps **only what you actually need**:

- Pick a **Run Configuration** (auto-imported directly from your existing `.idea/` — zero migration).
- Pick one or more **Devices / Emulators** (physical phones, Wireless ADB, Android AVDs, iOS Simulator, macOS, Chrome).
- Click **Run**, trigger **Hot Reload / Hot Restart**, read filtered **Run Console & Logcat** logs, and **copy errors to your AI assistant in one click**.

| Dimension | Android Studio | Runlet |
| :--- | :--- | :--- |
| **Memory (RAM)** | 4,000 – 8,000 MB | **~95 MB** (1 window) / **~100 MB** (2 windows, shared process) |
| **Idle CPU** | Frequent indexing & GC spikes | **0.0%** event-driven native loop |
| **Binary Size** | 3+ GB installation | **~8.6 MB** native binary (no Electron / no WebView) |
| **Startup Speed** | 10–30+ seconds | **Instant (<1s)** |
| **`.idea/` Compatibility** | Native | **Read-only auto-import** (`workspace.xml`, `runConfigurations/*.xml`, `gradle.xml`) without dirtying Git |
| **AI Coding Ergonomics** | Heavy IDE first | **One-click Copy Errors / Filtered Logs / Last 100 Lines**, manual Hot Reload (no mid-edit AI reload storms) |

---

### Key Features

- **Unified Flutter & Native Android (Gradle)**: Automatically detects `pubspec.yaml` vs Gradle projects; Android native projects automatically filter the device list to Android targets only.
- **Zero-Migration Run Configurations**: Reads Android Studio `.idea/workspace.xml` and `.idea/runConfigurations/*.xml` (`dev`, `prod`, `main.dart`, flavors, `--dart-define`, Gradle modules & launch activities). Falls back to scanning `lib/main*.dart` and Gradle `productFlavors` when `.idea/` is absent. Custom edits are stored locally in app data so your repository stays clean.
- **Complete Device & Emulator Management**:
  - Lists connected Android/iOS physical devices, booted emulators, macOS desktop, and Chrome web targets.
  - One-click launch for offline **Android Emulators (AVDs)** and **iOS Simulator** (macOS), plus bottom **Restart Flutter Daemon & Refresh** action.
  - **Simultaneous Multi-Device Run**: Check multiple devices to run the same config in parallel (Gradle installs are scoped per device via `ANDROID_SERIAL` / `-Pandroid.injected.device.serial`), each with its own console tab.
  - **Wireless ADB** (`IP:Port` connect, Android 11+ pairing code, history, disconnect) & quick app actions (**Uninstall App**, **Clear App Data**).
- **Runtime Controls & Quick Maintenance**:
  - Run / Stop, **manual** Flutter Hot Reload (`r`) and Hot Restart (`R`), `Debug / Profile / Release` mode switcher, auto-extracted **Flutter DevTools** link, and quick maintenance tasks (`flutter pub get`, `flutter clean`, `./gradlew clean`).
- **Multi-Tab Console & Standalone Logcat**:
  - Per-session console tabs with instant switching between **Run Output** and **App Logcat** (automatically tracks live app PID across restarts).
  - Open `+ Logcat` tabs or a dedicated **Standalone Logcat Window** for any connected Android device (all processes or filtered by any installed/custom package name).
  - **Project Command Line** tab for running shell commands from the project root, streaming output, and stopping long-running commands.
  - Level filters (`V / D / I / W / E`), keyword & regex (`.*`) search, auto-scroll pause, click-to-copy line, and AI-ready copy buttons (**Copy Errors**, **Copy Filtered**, **Last 100 Lines**).
- **Multi-Version FVM & Multi-JDK Support**:
  - Automatically resolves per-project Flutter SDK (`.fvm/flutter_sdk`, `.fvmrc`, `.fvm/fvm_config.json`, FVM default, or `PATH`) and Gradle JDK (`.idea/gradle.xml` `gradleJvm` matched against local JDKs & Android Studio JBR), with per-project override pickers.
- **Multi-Window & Single-Instance CLI**:
  - One window per project (matching Android Studio habits), auto-restores previously open project windows on launch, and supports `runlet <path>` from terminal to open new project windows inside the single running daemon.

---

<a id="building-from-source"></a>

### Building from Source

#### Prerequisites (All Platforms)

1. **Rust Toolchain** (`rustc` + `cargo`, stable 1.85+):
   - Install from [rustup.rs](https://rustup.rs/).
2. **Runtime SDKs** (only what you use for your projects):
   - **Android SDK** (`adb`, `emulator`) — set `ANDROID_HOME` or install in default Android Studio path.
   - **Flutter SDK** (and optionally **FVM**) if running Flutter projects.
   - **JDK** (or Android Studio's bundled JBR) for Gradle builds.

---

#### Build on macOS (Apple Silicon & Intel)

1. **Install Rust** (if not installed):
   ```bash
   curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
   source "$HOME/.cargo/env"
   ```

2. **Clone and test**:
   ```bash
   git clone https://github.com/<your-username>/Runlet.git
   cd Runlet
   cargo test
   ```

3. **Build & bundle `Runlet.app` + link CLI**:
   ```bash
   chmod +x scripts/bundle_macos.sh
   ./scripts/bundle_macos.sh
   ```
   This builds the optimized release binary (`dist/Runlet.app`, ~8.6 MB), generates `AppIcon.icns`, and symlinks the CLI to `~/.cargo/bin/runlet`.

4. **Install & Launch**:
   ```bash
   # Optional: install into /Applications for Spotlight & Dock
   cp -R dist/Runlet.app /Applications/

   # Launch GUI
   open dist/Runlet.app
   ```

---

#### Build on Windows (x64 / ARM64)

1. **Install Prerequisites**:
   - Install **Visual Studio Build Tools 2022** (or Visual Studio) with the **"Desktop development with C++"** workload (required by Rust MSVC toolchain).
   - Install **Rust** via [rustup-init.exe](https://rustup.rs/) (default `x86_64-pc-windows-msvc` toolchain).

2. **Clone and test** (PowerShell):
   ```powershell
   git clone https://github.com/<your-username>/Runlet.git
   cd Runlet
   cargo test
   ```

3. **Build & package `runlet.exe`**:
   ```powershell
   powershell -ExecutionPolicy Bypass -File .\scripts\bundle_windows.ps1
   ```
   Or build directly with Cargo:
   ```powershell
   cargo build --release
   # Output: target\release\runlet.exe
   ```

4. **Run & Add to PATH**:
   - Output is packaged into `dist\Runlet-windows-x64\runlet.exe`.
   - Add `dist\Runlet-windows-x64` to your User `PATH` environment variable so you can run `runlet .` from PowerShell / Windows Terminal.
   - **Windows Auto-Detection Notes**:
     - Android SDK: checks `ANDROID_HOME`, `ANDROID_SDK_ROOT`, and `%LOCALAPPDATA%\Android\Sdk` (`adb.exe` / `emulator.exe`).
     - Flutter & FVM: detects `%USERPROFILE%\fvm\versions\*`, `%USERPROFILE%\fvm\default`, and `PATH` (`flutter.bat`).
     - JDKs: automatically scans `JAVA_HOME`, `C:\Program Files\Android\Android Studio\jbr`, `C:\Program Files\Java\*`, `Eclipse Adoptium`, `Microsoft`, `Zulu`, and `%USERPROFILE%\.jdks\*`.
     - Gradle builds automatically invoke `gradlew.bat` via `cmd /C`; single-instance CLI handoff uses local TCP loopback.

---

### CLI Usage & Keyboard Shortcuts

```bash
runlet /path/to/project   # Open project in a new window (reuses running instance)
runlet .                  # Open current directory
runlet --logcat           # Open a standalone Logcat window directly
runlet --check            # Print detected Android SDK, Flutter/FVM, JDKs, and devices
```

| Shortcut (macOS / Windows) | Action |
| :--- | :--- |
| `⌘R` / `Ctrl+R` | Run selected config, or trigger **Hot Reload** if Flutter is running |
| `⇧⌘R` / `Ctrl+Shift+R` | Trigger **Hot Restart** on active Flutter session |
| `⌘K` / `Ctrl+K` | Clear active console / Logcat logs |
| `⌘O` / `Ctrl+O` | Open another project folder in a new window |
| `Esc` | Close active dropdown or modal dialog |

---

### Architecture

```text
src/
├── main.rs         # CLI entrypoint, --check diagnostics, single-instance IPC handoff
├── app.rs          # Iced multi-window daemon state machine & async event hub
├── model.rs        # Core domain types (projects, configs, devices, SDKs, logs)
├── store.rs        # Atomic JSON persistence (recent projects, window restore, local config overrides)
├── sdk.rs          # Cross-platform Android SDK, FVM/Flutter, and multi-JDK discovery
├── project.rs      # .idea/ XML run configuration & Gradle flavor/package parser
├── devices.rs      # ADB, AVD emulator, iOS Simulator, Flutter devices & Wireless ADB
├── runner.rs       # Multi-device Flutter/Gradle runner, Hot Reload/Restart, DevTools parser
├── logcat.rs       # Async adb logcat streamer with automatic PID tracking
├── ipc.rs          # Cross-platform single-instance IPC (Unix socket / Windows loopback)
├── theme.rs        # JetBrains / Android Studio New UI dark palette & widget styles
└── ui/             # Modular Iced views (toolbar, console/logcat, dropdowns & modals)
```

---

<a id="简体中文"></a>

## 简体中文

### 为什么要用 Runlet？

在如今的 **AI 写代码时代**（Cursor、Antigravity、Claude Code、Codex、Windsurf 等），代码编辑、重构和补全已经完全交给 AI 了。但每当你想把 Flutter 或原生 Android 项目**跑在手机/模拟器上看效果、查日志**时，依然不得不打开笨重的 **Android Studio**：

- 一启动就吃掉 **4–8 GB 内存**，机器瞬间变卡、风扇狂转；
- 后台不断执行全库索引、Gradle Sync、代码检查和 JVM GC——而你根本不会去点它的代码编辑器；
- 仅仅为了点一下「选设备 → 选配置 → 运行 → 看日志 / 复制报错给 AI」，代价实在太高。

**Runlet** 就是为了彻底替代「只用来跑项目和看日志的 Android Studio」而生的：采用 **纯 Rust + Iced 原生 GUI**（无 JVM、无 Electron、无 WebView），只保留高频刚需的运行与日志工作流：

| 对比项 | Android Studio | Runlet |
| :--- | :--- | :--- |
| **常驻内存占用** | 4,000 – 8,000 MB | **约 95 MB**（单窗口）/ **约 100 MB**（双窗口共享单进程） |
| **空闲 CPU** | 频繁后台索引与 GC 抖动 | **0.0%**（纯事件驱动原生循环） |
| **安装体积** | 3 GB+ | **约 8.6 MB** 原生二进制 |
| **启动速度** | 10–30 秒以上 | **秒开（<1 秒）** |
| **老项目迁移成本** | 原生 | **零迁移**：只读导入 `.idea/` 配置与 `gradle.xml`，本地覆盖不污染 Git |
| **AI 写代码配合度** | 重编辑器形态 | **一键复制报错 / 过滤日志 / 近 100 行给 AI**；纯手动热重载避免 AI 连续改文件时中途误触发编译报错 |

---

### 核心特性

- **Flutter + 原生 Android (Gradle) 双支持**：打开目录自动识别项目类型；原生 Android 项目自动仅筛选 Android 设备与模拟器。
- **零迁移导入 `.idea/` 运行配置**：自动只读解析 `.idea/workspace.xml` 和 `.idea/runConfigurations/*.xml`（如 `dev`、`prod`、`main.dart`、flavor、`--dart-define`、Gradle module 和启动 Activity）；无 `.idea/` 时自动扫描 `lib/main*.dart` 和 Gradle `productFlavors` 兜底；支持在工具内新建/编辑/隐藏配置，保存在本地应用目录，不修改项目 Git 文件。
- **设备与模拟器管理 + 增强能力**：
  - 统一列出已连接的 Android/iOS 真机、已启动模拟器、macOS、Chrome，并在下方分组展示未启动的 **iOS Simulator**（macOS）与 **Android 模拟器（AVD）**（点击一键拉起），底部支持一键 `Restart Flutter Daemon & 刷新设备`。
  - **多设备并行运行**：勾选多台设备即可一次同时运行（Gradle 通过 `ANDROID_SERIAL` 与 `-Pandroid.injected.device.serial` 精准隔离目标设备），每个实例独占日志标签页。
  - **无线 ADB 调试**：内置 `IP:Port` 直连、Android 11+ 6 位配对码配对、历史记录与断开管理；支持一键**卸载当前 App** / **清除应用数据**。
- **运行控制与维护快捷命令**：
  - 支持 Run / Stop、**纯手动** Flutter Hot Reload (`r`) 与 Hot Restart (`R`)、一键切换 `Debug / Profile / Release`、自动解析并打开 **Flutter DevTools**，以及常用清理命令（`flutter pub get`、`flutter clean`、`./gradlew clean`）。
- **多标签日志台 + 独立增强型 Logcat**：
  - 每个运行会话独立标签页，Android 目标支持随时切换「**Run 输出**」与自动锁包名、跨重启追踪 PID 的「**应用 Logcat**」。
  - 无需启动项目，随时可点 `+ Logcat` 或打开**独立 Logcat 窗口**连接任意 Android 设备，支持全量日志或按任意包名过滤。
  - **项目命令行**标签可在项目根目录执行 Shell 命令、实时查看输出并停止长时间运行的命令。
  - 支持日志级别过滤（`V / D / I / W / E`）、关键词与正则（`.*`）检索、自动滚底开关、单行点击复制，以及「**复制报错 / 复制过滤 / 近 100 行**」一键发给 AI 排查。
- **FVM 多版本 Flutter & 多版本 JDK 自动识别**：
  - 按项目自动识别 `.fvm/flutter_sdk` / `.fvmrc` / `.fvm/fvm_config.json` 与 `.idea/gradle.xml` 的 `gradleJvm`，并枚举本机全部 FVM 版本、系统 JDK 与 Android Studio 内置 JBR，支持按项目手动切换覆盖。
- **多窗口体验 & 终端单实例唤起**：
  - 每个项目独立窗口（贴合 Android Studio 习惯），双击启动自动恢复上次打开的项目窗口，所有窗口共享同一个 Rust 进程；终端执行 `runlet <项目路径>` 可直接唤起新窗口。

---

### 如何编译（macOS & Windows）

#### 通用前置依赖

1. **Rust 工具链**（`rustc` + `cargo`，stable 1.85+）：前往 [rustup.rs](https://rustup.rs/) 安装。
2. **运行环境**（按你实际开发的项目准备即可）：
   - **Android SDK**（含 `adb`、`emulator`），配置 `ANDROID_HOME` 或安装在 Android Studio 默认路径。
   - **Flutter SDK**（可选 **FVM**），用于运行 Flutter 项目。
   - **JDK**（或 Android Studio 内置 JBR），用于 Gradle 编译。

---

#### macOS 编译与打包（Apple Silicon / Intel）

1. **安装 Rust 工具链**（如尚未安装）：
   ```bash
   curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
   source "$HOME/.cargo/env"
   ```

2. **拉取代码并运行测试**：
   ```bash
   git clone https://github.com/<your-username>/Runlet.git
   cd Runlet
   cargo test
   ```

3. **一键编译 Release 并打包 `Runlet.app` + 配置 CLI**：
   ```bash
   chmod +x scripts/bundle_macos.sh
   ./scripts/bundle_macos.sh
   ```
   脚本会自动完成：
   - 编译优化后的 Release 二进制（体积约 **8.6 MB**）；
   - 生成应用图标并组装 `dist/Runlet.app`；
   - 自动软链 `runlet` 命令到 `~/.cargo/bin/runlet`。

4. **安装与运行**：
   ```bash
   # 可选：复制到「应用程序」目录，支持 Spotlight 聚焦和程序坞启动
   cp -R dist/Runlet.app /Applications/

   # 直接启动
   open dist/Runlet.app
   ```

---

#### Windows 编译与打包（x64 / ARM64）

1. **安装编译前置工具**：
   - 安装 **Visual Studio Build Tools 2022**（或 Visual Studio），勾选 **「使用 C++ 的桌面开发」**（Rust MSVC 编译链路必需）。
   - 下载并运行 [rustup-init.exe](https://rustup.rs/) 安装 Rust（保持默认 `x86_64-pc-windows-msvc` 工具链）。

2. **拉取代码并运行测试**（PowerShell）：
   ```powershell
   git clone https://github.com/<your-username>/Runlet.git
   cd Runlet
   cargo test
   ```

3. **一键编译并打包 `runlet.exe`**：
   ```powershell
   powershell -ExecutionPolicy Bypass -File .\scripts\bundle_windows.ps1
   ```
   也可以直接使用 Cargo 编译：
   ```powershell
   cargo build --release
   # 产物位于: target\release\runlet.exe
   ```

4. **运行与配置环境变量**：
   - 打包产物位于 `dist\Runlet-windows-x64\runlet.exe`，直接双击即可运行。
   - 将 `dist\Runlet-windows-x64` 加入系统/用户的 `PATH` 环境变量后，即可在 PowerShell / Windows Terminal 中使用 `runlet .` 快捷打开项目。
   - **Windows 平台自动识别说明**：
     - Android SDK：自动查找 `ANDROID_HOME`、`ANDROID_SDK_ROOT` 以及 `%LOCALAPPDATA%\Android\Sdk`（使用 `adb.exe` / `emulator.exe`）。
     - Flutter / FVM：自动识别 `%USERPROFILE%\fvm\versions\*`、`%USERPROFILE%\fvm\default` 及 `PATH` 中的 `flutter.bat`。
     - JDK：自动扫描 `JAVA_HOME`、`C:\Program Files\Android\Android Studio\jbr`、`C:\Program Files\Java\*`、`Eclipse Adoptium`、`Microsoft`、`Zulu` 以及 `%USERPROFILE%\.jdks\*`。
     - Gradle 自动通过 `cmd /C gradlew.bat` 执行；单实例 CLI 通信在 Windows 上自动切换为本地回环 TCP 通信。

---

### 终端快捷命令与快捷键

```bash
runlet /path/to/project   # 在已有实例中直接弹出对应项目的新窗口
runlet .                  # 打开当前目录项目
runlet --logcat           # 直接打开独立 Logcat 窗口
runlet --check            # 自检本机 Android SDK、Flutter/FVM、JDK 与已发现设备
```

| 快捷键（macOS / Windows） | 功能 |
| :--- | :--- |
| `⌘R` / `Ctrl+R` | 运行当前配置；Flutter 会话运行中时触发 **Hot Reload** |
| `⇧⌘R` / `Ctrl+Shift+R` | 对当前 Flutter 会话触发 **Hot Restart** |
| `⌘K` / `Ctrl+K` | 清空当前控制台 / Logcat 日志 |
| `⌘O` / `Ctrl+O` | 选择目录并打开新的项目窗口 |
| `Esc` | 关闭当前下拉菜单或弹窗 |

---

### 项目结构

```text
src/
├── main.rs         # CLI 入口、--check 环境自检、单实例 IPC 转发
├── app.rs          # Iced 多窗口守护状态机与统一异步事件总线
├── model.rs        # 核心领域模型（项目、配置、设备、SDK、日志）
├── store.rs        # 原子化 JSON 持久化（最近项目、窗口恢复、本地配置覆盖）
├── sdk.rs          # 跨平台 Android SDK、FVM/Flutter 与多版本 JDK 自动发现
├── project.rs      # .idea/ XML 运行配置解析与 Gradle flavor / 包名识别
├── devices.rs      # ADB、AVD 模拟器、iOS Simulator、Flutter 设备与无线 ADB
├── runner.rs       # 多设备并行 Flutter/Gradle 运行引擎、热重载、DevTools 解析
├── logcat.rs       # 异步 adb logcat 日志流与包名 PID 自动追踪
├── ipc.rs          # 跨平台单实例通信（macOS/Linux Unix Socket，Windows 回环 TCP）
├── theme.rs        # 仿 Android Studio New UI 暗色配色与控件样式
└── ui/             # 模块化 Iced 视图（顶栏、控制台/Logcat、图1/图2下拉与弹窗）
```
