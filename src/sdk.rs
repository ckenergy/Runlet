use crate::model::{FlutterSdk, JdkInfo, ProjectSdkOverride, ResolvedProjectSdk, SdkCatalog};
use regex::Regex;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn discover_sdk_catalog() -> SdkCatalog {
    let android_sdk = discover_android_sdk();
    let adb_path = discover_adb(android_sdk.as_deref());
    let emulator_path = discover_emulator(android_sdk.as_deref());
    let flutter_sdks = discover_flutter_sdks();
    let jdks = discover_jdks();

    SdkCatalog {
        android_sdk,
        adb_path,
        emulator_path,
        flutter_sdks,
        jdks,
    }
}

fn exe_name(base: &str) -> String {
    if cfg!(windows) {
        format!("{base}.exe")
    } else {
        base.to_string()
    }
}

fn flutter_bin_name() -> &'static str {
    if cfg!(windows) {
        "flutter.bat"
    } else {
        "flutter"
    }
}

pub fn discover_android_sdk() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(val) = std::env::var("ANDROID_HOME") {
        candidates.push(PathBuf::from(val));
    }
    if let Ok(val) = std::env::var("ANDROID_SDK_ROOT") {
        candidates.push(PathBuf::from(val));
    }
    if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
        candidates.push(PathBuf::from(local_app_data).join("Android").join("Sdk"));
    }
    if let Some(home) = dirs::home_dir() {
        candidates.push(home.join("Library/Android/sdk"));
        candidates.push(home.join("Android/Sdk"));
    }
    candidates.into_iter().find(|p| p.is_dir())
}

fn discover_adb(android_sdk: Option<&Path>) -> Option<PathBuf> {
    let bin = exe_name("adb");
    if let Some(sdk) = android_sdk {
        let p = sdk.join("platform-tools").join(&bin);
        if p.is_file() {
            return Some(p);
        }
    }
    which_in_paths(&bin)
}

fn discover_emulator(android_sdk: Option<&Path>) -> Option<PathBuf> {
    let bin = exe_name("emulator");
    if let Some(sdk) = android_sdk {
        // Prefer modern `emulator/emulator` over legacy `tools/emulator`
        let modern = sdk.join("emulator").join(&bin);
        if modern.is_file() {
            return Some(modern);
        }
        let legacy = sdk.join("tools").join(&bin);
        if legacy.is_file() {
            return Some(legacy);
        }
    }
    which_in_paths(&bin)
}

fn which_in_paths(binary: &str) -> Option<PathBuf> {
    let mut dirs_to_check: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();

    if let Some(home) = dirs::home_dir() {
        dirs_to_check.push(home.join("fvm/default/bin"));
        dirs_to_check.push(home.join(".pub-cache/bin"));
        dirs_to_check.push(home.join("Library/Android/sdk/platform-tools"));
        dirs_to_check.push(home.join("Library/Android/sdk/emulator"));
        dirs_to_check.push(home.join("Library/Android/sdk/tools"));
    }
    dirs_to_check.push(PathBuf::from("/opt/homebrew/bin"));
    dirs_to_check.push(PathBuf::from("/usr/local/bin"));

    for dir in dirs_to_check {
        let candidate = dir.join(binary);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

pub fn discover_flutter_sdks() -> Vec<FlutterSdk> {
    let mut sdks = Vec::new();
    let mut seen_canonical: HashSet<PathBuf> = HashSet::new();

    let mut push_sdk = |name: String, root: PathBuf, source: &str| {
        if !root.join("bin").join(flutter_bin_name()).is_file() {
            return;
        }
        let canonical = fs::canonicalize(&root).unwrap_or_else(|_| root.clone());
        if !seen_canonical.insert(canonical.clone()) {
            return;
        }
        let version = read_flutter_version(&root);
        sdks.push(FlutterSdk {
            name,
            root,
            version,
            source: source.to_string(),
        });
    };

    if let Some(home) = dirs::home_dir() {
        // 1. FVM managed versions (`~/fvm/versions/*`)
        let fvm_versions = home.join("fvm/versions");
        if let Ok(entries) = fs::read_dir(&fvm_versions) {
            let mut dirs_list: Vec<_> = entries.flatten().collect();
            dirs_list.sort_by_key(|e| e.file_name());
            dirs_list.reverse(); // Newest versions first
            for entry in dirs_list {
                let path = entry.path();
                if path.join("bin").join(flutter_bin_name()).is_file() {
                    let name = entry.file_name().to_string_lossy().to_string();
                    push_sdk(name, path, "FVM");
                }
            }
        }

        // 2. FVM default (`~/fvm/default`)
        let fvm_default = home.join("fvm/default");
        if fvm_default.join("bin").join(flutter_bin_name()).is_file() {
            let ver = read_flutter_version(&fvm_default).unwrap_or_else(|| "default".to_string());
            push_sdk(ver, fvm_default, "FVM 默认");
        }
    }

    // 3. System PATH flutter
    if let Some(bin_path) = which_in_paths(flutter_bin_name())
        && let Some(root) = bin_path.parent().and_then(Path::parent) {
            let name = read_flutter_version(root).unwrap_or_else(|| "system".to_string());
            push_sdk(name, root.to_path_buf(), "系统 PATH");
        }

    sdks
}

pub fn read_flutter_version(root: &Path) -> Option<String> {
    // Newer Flutter stores version in `bin/cache/flutter.version.json`, older in `version` file
    let version_json = root.join("bin/cache/flutter.version.json");
    if let Ok(content) = fs::read_to_string(&version_json)
        && let Ok(val) = serde_json::from_str::<serde_json::Value>(&content) {
            if let Some(v) = val.get("frameworkVersion").and_then(|v| v.as_str()) {
                return Some(v.to_string());
            }
            if let Some(v) = val.get("flutterVersion").and_then(|v| v.as_str()) {
                return Some(v.to_string());
            }
        }
    let version_file = root.join("version");
    if let Ok(content) = fs::read_to_string(&version_file) {
        let trimmed = content.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    None
}

pub fn discover_jdks() -> Vec<JdkInfo> {
    let mut jdks = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();

    // 1. macOS `/usr/libexec/java_home -V` (prints list to stderr!)
    #[cfg(target_os = "macos")]
    if let Ok(out) = Command::new("/usr/libexec/java_home").arg("-V").output() {
        let combined = format!(
            "{}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        for jdk in parse_macos_java_home_output(&combined) {
            let canonical = fs::canonicalize(&jdk.home).unwrap_or_else(|_| jdk.home.clone());
            if seen.insert(canonical) {
                jdks.push(jdk);
            }
        }
    }

    // 2. Android Studio bundled JBR(s)
    #[cfg(target_os = "macos")]
    if let Ok(entries) = fs::read_dir("/Applications") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with("Android Studio") && name.ends_with(".app") {
                let jbr_home = entry.path().join("Contents/jbr/Contents/Home");
                if jbr_home.is_dir() {
                    let canonical = fs::canonicalize(&jbr_home).unwrap_or_else(|_| jbr_home.clone());
                    if seen.insert(canonical) {
                        let ver = read_jdk_release_version(&jbr_home)
                            .unwrap_or_else(|| "JBR".to_string());
                        let major = parse_jdk_major(&ver);
                        jdks.push(JdkInfo {
                            name: format!("Android Studio JBR {ver}"),
                            major_version: major,
                            version: ver,
                            home: jbr_home,
                            source: "Android Studio".to_string(),
                        });
                    }
                }
            }
        }
    }

    // 2b. Windows JDKs & Android Studio JBR
    #[cfg(target_os = "windows")]
    {
        let mut scan_roots = vec![
            (PathBuf::from(r"C:\Program Files\Android\Android Studio\jbr"), "Android Studio", true),
            (PathBuf::from(r"C:\Program Files\Java"), "系统 JDK", false),
            (PathBuf::from(r"C:\Program Files\Eclipse Adoptium"), "系统 JDK", false),
            (PathBuf::from(r"C:\Program Files\Microsoft"), "系统 JDK", false),
            (PathBuf::from(r"C:\Program Files\Zulu"), "系统 JDK", false),
        ];
        if let Some(home) = dirs::home_dir() {
            scan_roots.push((home.join(".jdks"), "IntelliJ JDK", false));
        }
        for (root, source, is_direct) in scan_roots {
            let dirs_to_probe: Vec<PathBuf> = if is_direct {
                vec![root]
            } else {
                fs::read_dir(&root)
                    .map(|rd| rd.flatten().map(|e| e.path()).collect())
                    .unwrap_or_default()
            };
            for candidate in dirs_to_probe {
                if candidate.join("bin").join("java.exe").is_file() {
                    let canonical = fs::canonicalize(&candidate).unwrap_or_else(|_| candidate.clone());
                    if seen.insert(canonical) {
                        let ver = read_jdk_release_version(&candidate).unwrap_or_else(|| "JDK".to_string());
                        let major = parse_jdk_major(&ver);
                        let folder = candidate
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_else(|| format!("JDK {ver}"));
                        let label = if is_direct {
                            format!("Android Studio JBR {ver}")
                        } else {
                            folder
                        };
                        jdks.push(JdkInfo {
                            name: label,
                            major_version: major,
                            version: ver,
                            home: candidate,
                            source: source.to_string(),
                        });
                    }
                }
            }
        }
    }

    // 3. Explicit JAVA_HOME env if not already listed
    if let Ok(java_home) = std::env::var("JAVA_HOME") {
        let home = PathBuf::from(java_home);
        if home.is_dir() {
            let canonical = fs::canonicalize(&home).unwrap_or_else(|_| home.clone());
            if seen.insert(canonical) {
                let ver = read_jdk_release_version(&home).unwrap_or_else(|| "unknown".to_string());
                let major = parse_jdk_major(&ver);
                jdks.push(JdkInfo {
                    name: format!("JAVA_HOME ({ver})"),
                    major_version: major,
                    version: ver,
                    home,
                    source: "环境变量".to_string(),
                });
            }
        }
    }

    jdks
}

pub fn parse_macos_java_home_output(output: &str) -> Vec<JdkInfo> {
    // Example line:
    //     21.0.12.1 (arm64) "Eclipse Adoptium" - "OpenJDK 21.0.12.1" /Users/.../Contents/Home
    let re = Regex::new(
        r#"^\s*([0-9][^\s]*)\s+\(([^)]+)\)\s+"([^"]+)"\s+-\s+"([^"]+)"\s+(.+)$"#,
    )
    .unwrap();

    let mut result = Vec::new();
    for line in output.lines() {
        if let Some(caps) = re.captures(line) {
            let version = caps[1].trim().to_string();
            let arch = caps[2].trim();
            let display = caps[4].trim();
            let home = PathBuf::from(caps[5].trim());
            if !home.is_dir() {
                continue;
            }
            let major = parse_jdk_major(&version);
            result.push(JdkInfo {
                name: format!("{display} ({arch})"),
                major_version: major,
                version,
                home,
                source: "系统 JDK".to_string(),
            });
        }
    }
    result
}

fn read_jdk_release_version(home: &Path) -> Option<String> {
    let release = fs::read_to_string(home.join("release")).ok()?;
    for line in release.lines() {
        if let Some(rest) = line.strip_prefix("JAVA_VERSION=") {
            return Some(rest.trim().trim_matches('"').to_string());
        }
    }
    None
}

pub fn parse_jdk_major(version: &str) -> Option<u32> {
    let trimmed = version.trim();
    if let Some(rest) = trimmed.strip_prefix("1.") {
        rest.split('.').next()?.parse::<u32>().ok()
    } else {
        trimmed
            .split(|c: char| !c.is_ascii_digit())
            .find(|s| !s.is_empty())?
            .parse::<u32>()
            .ok()
    }
}

pub fn read_project_fvm_version(project_root: &Path) -> Option<String> {
    // 1. `.fvmrc` (modern FVM 3.x: JSON `{"flutter": "3.38.10"}` or plain version)
    let fvmrc = project_root.join(".fvmrc");
    if let Ok(content) = fs::read_to_string(&fvmrc) {
        let trimmed = content.trim();
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) {
            if let Some(v) = val.get("flutter").and_then(|v| v.as_str()) {
                return Some(v.to_string());
            }
        } else if !trimmed.is_empty() && !trimmed.contains('\n') {
            return Some(trimmed.trim_matches('"').to_string());
        }
    }

    // 2. `.fvm/fvm_config.json` (classic FVM 2.x)
    let fvm_cfg = project_root.join(".fvm/fvm_config.json");
    if let Ok(content) = fs::read_to_string(&fvm_cfg)
        && let Ok(val) = serde_json::from_str::<serde_json::Value>(&content)
            && let Some(v) = val.get("flutterSdkVersion").and_then(|v| v.as_str()) {
                return Some(v.to_string());
            }

    None
}

pub fn resolve_project_sdk(
    project_root: &Path,
    catalog: &SdkCatalog,
    override_cfg: &ProjectSdkOverride,
    idea_gradle_jvm: Option<&str>,
) -> (ResolvedProjectSdk, Option<String>) {
    let fvm_requested = read_project_fvm_version(project_root);

    // --- Resolve Flutter SDK ---
    let (flutter, flutter_reason) = resolve_flutter(project_root, catalog, override_cfg, fvm_requested.as_deref());

    // --- Resolve JDK ---
    let (jdk, jdk_reason) = resolve_jdk(catalog, override_cfg, idea_gradle_jvm);

    (
        ResolvedProjectSdk {
            flutter,
            flutter_reason,
            jdk,
            jdk_reason,
        },
        fvm_requested,
    )
}

fn resolve_flutter(
    project_root: &Path,
    catalog: &SdkCatalog,
    override_cfg: &ProjectSdkOverride,
    fvm_requested: Option<&str>,
) -> (Option<FlutterSdk>, String) {
    // 1. User manual override
    if let Some(override_root) = &override_cfg.flutter_sdk_root
        && override_root.join("bin").join(flutter_bin_name()).is_file() {
            if let Some(found) = catalog
                .flutter_sdks
                .iter()
                .find(|s| same_path(&s.root, override_root))
            {
                return (Some(found.clone()), "手动指定".to_string());
            }
            let ver = read_flutter_version(override_root);
            return (
                Some(FlutterSdk {
                    name: ver.clone().unwrap_or_else(|| "custom".to_string()),
                    root: override_root.clone(),
                    version: ver,
                    source: "手动指定".to_string(),
                }),
                "手动指定".to_string(),
            );
        }

    // 2. Project `.fvmrc` (modern FVM 3.x canonical source of truth) matched against installed FVM versions
    if let Some(req) = fvm_requested {
        if let Some(found) = catalog
            .flutter_sdks
            .iter()
            .find(|s| s.name == req || s.version.as_deref() == Some(req))
        {
            return (Some(found.clone()), format!("自动识别 (.fvmrc: {req})"));
        }
        // Also check direct `~/fvm/versions/<req>` path in case it wasn't enumerated yet
        if let Some(home) = dirs::home_dir() {
            let direct = home.join("fvm/versions").join(req);
            if direct.join("bin").join(flutter_bin_name()).is_file() {
                let ver = read_flutter_version(&direct);
                return (
                    Some(FlutterSdk {
                        name: req.to_string(),
                        root: direct,
                        version: ver,
                        source: "FVM".to_string(),
                    }),
                    format!("自动识别 (.fvmrc: {req})"),
                );
            }
        }
    }

    // 3. Project `.fvm/flutter_sdk` symlink fallback
    let local_fvm_sdk = project_root.join(".fvm/flutter_sdk");
    if local_fvm_sdk.join("bin").join(flutter_bin_name()).is_file() {
        let ver = read_flutter_version(&local_fvm_sdk);
        let name = ver.clone().unwrap_or_else(|| ".fvm".to_string());
        return (
            Some(FlutterSdk {
                name,
                root: local_fvm_sdk,
                version: ver,
                source: "项目 .fvm".to_string(),
            }),
            "自动识别 (.fvm/flutter_sdk)".to_string(),
        );
    }

    // 4. Fallback default (prefer FVM default or PATH)
    if let Some(default_sdk) = catalog
        .flutter_sdks
        .iter()
        .find(|s| s.source == "FVM 默认" || s.source == "系统 PATH")
        .or_else(|| catalog.flutter_sdks.first())
    {
        return (Some(default_sdk.clone()), "默认 Flutter".to_string());
    }

    (None, "未检测到 Flutter SDK".to_string())
}

fn resolve_jdk(
    catalog: &SdkCatalog,
    override_cfg: &ProjectSdkOverride,
    idea_gradle_jvm: Option<&str>,
) -> (Option<JdkInfo>, String) {
    // 1. User manual override
    if let Some(override_home) = &override_cfg.jdk_home
        && override_home.is_dir() {
            if let Some(found) = catalog
                .jdks
                .iter()
                .find(|j| same_path(&j.home, override_home))
            {
                return (Some(found.clone()), "手动指定".to_string());
            }
            let ver = read_jdk_release_version(override_home).unwrap_or_else(|| "JDK".to_string());
            return (
                Some(JdkInfo {
                    name: format!("JDK {ver}"),
                    major_version: parse_jdk_major(&ver),
                    version: ver,
                    home: override_home.clone(),
                    source: "手动指定".to_string(),
                }),
                "手动指定".to_string(),
            );
        }

    // 2. Match `.idea/gradle.xml` gradleJvm
    if let Some(jvm_spec) = idea_gradle_jvm {
        let lower = jvm_spec.to_lowercase();
        if (lower.contains("android studio") || lower == "#gradle_local_java_home" || lower.contains("embedded"))
            && let Some(as_jbr) = catalog.jdks.iter().find(|j| j.source == "Android Studio") {
                return (Some(as_jbr.clone()), format!("自动识别 (.idea: {jvm_spec})"));
            }
        // Try matching major version number mentioned in gradleJvm (e.g. `jbr-17`, `temurin-21`, `17`)
        let digits_re = Regex::new(r"(\d{1,2})").unwrap();
        if let Some(caps) = digits_re.captures(&lower)
            && let Ok(target_major) = caps[1].parse::<u32>() {
                // Prefer JBR if `jbr` mentioned, otherwise first matching major (preferring arm64)
                let prefer_jbr = lower.contains("jbr");
                if let Some(matched) = catalog
                    .jdks
                    .iter()
                    .find(|j| {
                        j.major_version == Some(target_major)
                            && (!prefer_jbr || j.name.to_lowercase().contains("jbr"))
                    })
                    .or_else(|| catalog.jdks.iter().find(|j| j.major_version == Some(target_major)))
                {
                    return (Some(matched.clone()), format!("自动识别 (.idea: {jvm_spec})"));
                }
            }
    }

    // 3. Android Studio bundled JBR or JDK 17/21 default
    if let Some(as_jbr) = catalog.jdks.iter().find(|j| j.source == "Android Studio") {
        return (Some(as_jbr.clone()), "默认 (Android Studio JBR)".to_string());
    }
    if let Some(first) = catalog.jdks.first() {
        return (Some(first.clone()), "系统默认 JDK".to_string());
    }

    (None, "未检测到 JDK".to_string())
}

fn same_path(a: &Path, b: &Path) -> bool {
    let ca = fs::canonicalize(a).unwrap_or_else(|_| a.to_path_buf());
    let cb = fs::canonicalize(b).unwrap_or_else(|_| b.to_path_buf());
    ca == cb
}

/// Build clean environment variables for child processes (works even when launched from macOS `.app` bundle).
pub fn build_process_env(
    catalog: &SdkCatalog,
    resolved: Option<&ResolvedProjectSdk>,
) -> Vec<(String, String)> {
    let mut env = Vec::new();
    let mut path_entries: Vec<PathBuf> = Vec::new();

    if let Some(res) = resolved {
        if let Some(flutter) = &res.flutter {
            path_entries.push(flutter.root.join("bin"));
        }
        if let Some(jdk) = &res.jdk {
            env.push(("JAVA_HOME".to_string(), jdk.home.to_string_lossy().to_string()));
            path_entries.push(jdk.home.join("bin"));
        }
    }

    if let Some(android_sdk) = &catalog.android_sdk {
        let sdk_str = android_sdk.to_string_lossy().to_string();
        env.push(("ANDROID_HOME".to_string(), sdk_str.clone()));
        env.push(("ANDROID_SDK_ROOT".to_string(), sdk_str));
        path_entries.push(android_sdk.join("platform-tools"));
        path_entries.push(android_sdk.join("emulator"));
        path_entries.push(android_sdk.join("cmdline-tools/latest/bin"));
    }

    if let Some(home) = dirs::home_dir() {
        path_entries.push(home.join("fvm/default/bin"));
        path_entries.push(home.join(".pub-cache/bin"));
        path_entries.push(home.join(".rbenv/shims"));
    }
    path_entries.push(PathBuf::from("/opt/homebrew/bin"));
    path_entries.push(PathBuf::from("/usr/local/bin"));

    if let Ok(existing_path) = std::env::var("PATH") {
        for p in std::env::split_paths(&existing_path) {
            if !path_entries.contains(&p) {
                path_entries.push(p);
            }
        }
    }

    if let Ok(joined) = std::env::join_paths(&path_entries) {
        env.push(("PATH".to_string(), joined.to_string_lossy().to_string()));
    }
    env.push(("LANG".to_string(), "en_US.UTF-8".to_string()));
    env.push(("LC_ALL".to_string(), "en_US.UTF-8".to_string()));
    env
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_jdk_major_versions() {
        assert_eq!(parse_jdk_major("21.0.12.1"), Some(21));
        assert_eq!(parse_jdk_major("17.0.8"), Some(17));
        assert_eq!(parse_jdk_major("1.8.0_352"), Some(8));
    }

    #[test]
    fn parses_java_home_output_lines() {
        let sample = r#"Matching Java Virtual Machines (2):
    21.0.12.1 (arm64) "Eclipse Adoptium" - "OpenJDK 21.0.12.1" /tmp
    17.0.8 (arm64) "JetBrains s.r.o." - "JBR-17.0.8" /tmp
"#;
        let parsed = parse_macos_java_home_output(sample);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].major_version, Some(21));
        assert_eq!(parsed[1].major_version, Some(17));
    }
}
