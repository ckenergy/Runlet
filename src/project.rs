use crate::model::{
    BuildMode, ProjectInfo, ProjectKind, ProjectSdkOverride, RunConfig, RunConfigKind,
    RunConfigSource, SdkCatalog,
};
use crate::sdk::resolve_project_sdk;
use regex::Regex;
use roxmltree::{Document, Node};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

pub fn inspect_project(
    root: &Path,
    catalog: &SdkCatalog,
    sdk_override: &ProjectSdkOverride,
) -> ProjectInfo {
    let kind = detect_project_kind(root);
    let name = root
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| root.to_string_lossy().to_string());

    let idea_gradle_jvm = parse_idea_gradle_jvm(root);
    let (resolved_sdk, fvm_requested_version) =
        resolve_project_sdk(root, catalog, sdk_override, idea_gradle_jvm.as_deref());

    let idea_configs = parse_idea_run_configurations(root, kind);
    let detected_configs = detect_fallback_configs(root, kind);

    let android_dir = match kind {
        ProjectKind::Flutter => root.join("android"),
        _ => root.to_path_buf(),
    };
    let default_module = detect_default_android_module(&android_dir);
    let android_package_id = detect_android_package_id(&android_dir, &default_module, None);
    let android_launch_activity = detect_android_launch_activity(&android_dir, &default_module);

    ProjectInfo {
        root: root.to_path_buf(),
        name,
        kind,
        android_package_id,
        android_launch_activity,
        idea_configs,
        detected_configs,
        idea_gradle_jvm,
        fvm_requested_version,
        resolved_sdk,
    }
}

pub fn detect_project_kind(root: &Path) -> ProjectKind {
    let pubspec = root.join("pubspec.yaml");
    if pubspec.is_file() {
        if let Ok(content) = fs::read_to_string(&pubspec)
            && (content.contains("flutter:") || root.join("lib").is_dir()) {
                return ProjectKind::Flutter;
            }
        return ProjectKind::Flutter;
    }

    let android_markers = [
        "settings.gradle",
        "settings.gradle.kts",
        "build.gradle",
        "build.gradle.kts",
        "gradlew",
        "gradlew.bat",
    ];
    if android_markers.iter().any(|m| root.join(m).is_file()) {
        return ProjectKind::AndroidNative;
    }

    ProjectKind::Unknown
}

pub fn parse_idea_gradle_jvm(root: &Path) -> Option<String> {
    let candidates = [
        root.join(".idea/gradle.xml"),
        root.join("android/.idea/gradle.xml"),
    ];
    for path in candidates {
        if let Ok(xml) = fs::read_to_string(&path)
            && let Ok(doc) = Document::parse(&xml) {
                for node in doc.descendants() {
                    if node.has_tag_name("option") && node.attribute("name") == Some("gradleJvm")
                        && let Some(val) = node.attribute("value") {
                            let trimmed = val.trim();
                            if !trimmed.is_empty() {
                                return Some(trimmed.to_string());
                            }
                        }
                }
            }
    }
    None
}

pub fn parse_idea_run_configurations(root: &Path, kind: ProjectKind) -> Vec<RunConfig> {
    let mut configs = Vec::new();
    let mut seen_names: HashSet<String> = HashSet::new();

    // 1. Standalone `.idea/runConfigurations/*.xml` (shared/committed configs)
    let run_cfgs_dir = root.join(".idea/runConfigurations");
    if let Ok(entries) = fs::read_dir(&run_cfgs_dir) {
        let mut files: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("xml"))
            .collect();
        files.sort();
        for file in files {
            if let Ok(xml) = fs::read_to_string(&file) {
                parse_run_configs_xml(&xml, kind, &mut configs, &mut seen_names);
            }
        }
    }

    // 2. `.idea/workspace.xml` (`RunManager` component — personal & recent configurations)
    let workspace_xml = root.join(".idea/workspace.xml");
    if let Ok(xml) = fs::read_to_string(&workspace_xml) {
        parse_workspace_run_manager(&xml, kind, &mut configs, &mut seen_names);
    }

    // Also inspect `android/.idea/` for Flutter projects if user configured Android runs there
    if kind == ProjectKind::Flutter {
        let android_ws = root.join("android/.idea/workspace.xml");
        if let Ok(xml) = fs::read_to_string(&android_ws) {
            parse_workspace_run_manager(&xml, ProjectKind::AndroidNative, &mut configs, &mut seen_names);
        }
    }

    configs
}

fn parse_workspace_run_manager(
    xml: &str,
    project_kind: ProjectKind,
    out: &mut Vec<RunConfig>,
    seen: &mut HashSet<String>,
) {
    let Ok(doc) = Document::parse(xml) else {
        return;
    };
    let Some(run_manager) = doc
        .descendants()
        .find(|n| n.has_tag_name("component") && n.attribute("name") == Some("RunManager"))
    else {
        return;
    };

    // Remember selected configuration in Android Studio so we can sort it first
    let selected_attr = run_manager.attribute("selected").map(ToString::to_string);

    let mut parsed = Vec::new();
    for node in run_manager.children() {
        if node.has_tag_name("configuration")
            && let Some(cfg) = parse_configuration_node(node, project_kind) {
                let dedup_key = format!("{:?}:{}", cfg.kind, cfg.name.to_lowercase());
                if seen.insert(dedup_key) {
                    parsed.push(cfg);
                }
            }
    }

    // Put Android Studio's currently selected config at the front
    if let Some(sel) = selected_attr {
        // Format is typically `"Flutter.dev"` or `"Android App.app"`
        let sel_name = sel.split('.').nth(1).unwrap_or(&sel);
        if let Some(pos) = parsed.iter().position(|c| c.name == sel_name) {
            let item = parsed.remove(pos);
            parsed.insert(0, item);
        }
    }

    out.extend(parsed);
}

fn parse_run_configs_xml(
    xml: &str,
    project_kind: ProjectKind,
    out: &mut Vec<RunConfig>,
    seen: &mut HashSet<String>,
) {
    let Ok(doc) = Document::parse(xml) else {
        return;
    };
    for node in doc.descendants() {
        if node.has_tag_name("configuration")
            && let Some(cfg) = parse_configuration_node(node, project_kind) {
                let dedup_key = format!("{:?}:{}", cfg.kind, cfg.name.to_lowercase());
                if seen.insert(dedup_key) {
                    out.push(cfg);
                }
            }
    }
}

fn parse_configuration_node(node: Node<'_, '_>, project_kind: ProjectKind) -> Option<RunConfig> {
    if node.attribute("default") == Some("true") {
        return None;
    }
    let cfg_type = node.attribute("type")?;
    let name = node.attribute("name")?.trim().to_string();
    if name.is_empty() {
        return None;
    }

    match cfg_type {
        "FlutterRunConfigurationType" => {
            let raw_file = option_attr(node, "filePath")
                .unwrap_or_else(|| "lib/main.dart".to_string());
            let entrypoint = clean_project_dir_var(&raw_file);
            let flavor = option_attr(node, "buildFlavor").filter(|s| !s.trim().is_empty());
            let extra_args = option_attr(node, "additionalArgs").unwrap_or_default();
            let build_mode = infer_build_mode_from_args(&extra_args);
            let source_key = format!("idea:flutter:{name}");
            Some(RunConfig {
                id: source_key.clone(),
                name,
                kind: RunConfigKind::Flutter,
                source: RunConfigSource::IdeaImported,
                entrypoint,
                flavor,
                module: "app".to_string(),
                build_variant: None,
                launch_activity: None,
                build_mode,
                extra_args,
                source_key: Some(source_key),
            })
        }
        "AndroidRunConfigurationType" => {
            // Skip Android config if parent project is Flutter and it's just a default stub with empty module
            let raw_module = node
                .children()
                .find(|c| c.has_tag_name("module"))
                .and_then(|m| m.attribute("name"))
                .unwrap_or("app");
            let module = normalize_gradle_module_name(raw_module);
            if project_kind == ProjectKind::Flutter && module.is_empty() {
                return None;
            }
            let activity = option_attr(node, "ACTIVITY_CLASS").filter(|s| !s.trim().is_empty());
            let extra_args = option_attr(node, "LAUNCH_FLAGS").unwrap_or_default();
            let source_key = format!("idea:android:{name}");
            Some(RunConfig {
                id: source_key.clone(),
                name,
                kind: RunConfigKind::Android,
                source: RunConfigSource::IdeaImported,
                entrypoint: String::new(),
                flavor: None,
                module,
                build_variant: None,
                launch_activity: activity,
                build_mode: BuildMode::Debug,
                extra_args,
                source_key: Some(source_key),
            })
        }
        _ => None,
    }
}

fn option_attr(node: Node<'_, '_>, name: &str) -> Option<String> {
    node.children()
        .find(|c| c.has_tag_name("option") && c.attribute("name") == Some(name))
        .and_then(|c| c.attribute("value"))
        .map(ToString::to_string)
}

fn clean_project_dir_var(path: &str) -> String {
    let stripped = path
        .trim()
        .trim_start_matches("$PROJECT_DIR$/")
        .trim_start_matches("$PROJECT_DIR$\\")
        .replace('\\', "/");
    if stripped.is_empty() {
        "lib/main.dart".to_string()
    } else {
        stripped
    }
}

fn normalize_gradle_module_name(raw: &str) -> String {
    // IntelliJ formats Gradle modules as `ProjectName.app.main` or `app`
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "app".to_string();
    }
    let parts: Vec<&str> = trimmed.split('.').collect();
    if parts.len() >= 3 && matches!(parts.last().copied(), Some("main" | "androidTest" | "unitTest")) {
        return parts[parts.len() - 2].to_string();
    }
    if parts.len() == 2 {
        return parts[1].to_string();
    }
    trimmed.to_string()
}

fn infer_build_mode_from_args(args: &str) -> BuildMode {
    if args.contains("--release") {
        BuildMode::Release
    } else if args.contains("--profile") {
        BuildMode::Profile
    } else {
        BuildMode::Debug
    }
}

pub fn detect_fallback_configs(root: &Path, kind: ProjectKind) -> Vec<RunConfig> {
    match kind {
        ProjectKind::Flutter => detect_flutter_configs(root),
        ProjectKind::AndroidNative => detect_android_configs(root),
        ProjectKind::Unknown => Vec::new(),
    }
}

fn detect_flutter_configs(root: &Path) -> Vec<RunConfig> {
    let mut configs = Vec::new();
    let lib_dir = root.join("lib");
    let mut entrypoints = Vec::new();

    if let Ok(entries) = fs::read_dir(&lib_dir) {
        let mut files: Vec<String> = entries
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().to_string();
                if name == "main.dart" || (name.starts_with("main_") && name.ends_with(".dart")) {
                    Some(name)
                } else {
                    None
                }
            })
            .collect();
        files.sort();
        entrypoints = files;
    }

    // Check Android flavors under `android/app/build.gradle*`
    let flavors = detect_gradle_flavors(&root.join("android"), "app");
    let mut used_entry_names = HashSet::new();

    for flavor in &flavors {
        let flavor_entry_file = format!("main_{flavor}.dart");
        let entrypoint = if entrypoints.contains(&flavor_entry_file) {
            used_entry_names.insert(flavor_entry_file.clone());
            format!("lib/{flavor_entry_file}")
        } else {
            "lib/main.dart".to_string()
        };
        configs.push(RunConfig {
            id: format!("auto:flutter:{flavor}"),
            name: flavor.clone(),
            kind: RunConfigKind::Flutter,
            source: RunConfigSource::AutoDetected,
            entrypoint,
            flavor: Some(flavor.clone()),
            module: "app".to_string(),
            build_variant: None,
            launch_activity: None,
            build_mode: BuildMode::Debug,
            extra_args: String::new(),
            source_key: Some(format!("auto:flutter:{flavor}")),
        });
    }

    for entry in entrypoints {
        if used_entry_names.contains(&entry) {
            continue;
        }
        let name = if entry == "main.dart" {
            "main.dart".to_string()
        } else {
            entry
                .trim_start_matches("main_")
                .trim_end_matches(".dart")
                .to_string()
        };
        configs.push(RunConfig {
            id: format!("auto:flutter:{entry}"),
            name,
            kind: RunConfigKind::Flutter,
            source: RunConfigSource::AutoDetected,
            entrypoint: format!("lib/{entry}"),
            flavor: None,
            module: "app".to_string(),
            build_variant: None,
            launch_activity: None,
            build_mode: BuildMode::Debug,
            extra_args: String::new(),
            source_key: Some(format!("auto:flutter:{entry}")),
        });
    }

    if configs.is_empty() {
        configs.push(RunConfig {
            id: "auto:flutter:main.dart".to_string(),
            name: "main.dart".to_string(),
            kind: RunConfigKind::Flutter,
            source: RunConfigSource::AutoDetected,
            entrypoint: "lib/main.dart".to_string(),
            flavor: None,
            module: "app".to_string(),
            build_variant: None,
            launch_activity: None,
            build_mode: BuildMode::Debug,
            extra_args: String::new(),
            source_key: Some("auto:flutter:main.dart".to_string()),
        });
    }

    configs
}

fn detect_android_configs(root: &Path) -> Vec<RunConfig> {
    let module = detect_default_android_module(root);
    let flavors = detect_gradle_flavors(root, &module);
    let mut configs = Vec::new();

    if flavors.is_empty() {
        configs.push(RunConfig {
            id: format!("auto:android:{module}:debug"),
            name: format!("{module} (Debug)"),
            kind: RunConfigKind::Android,
            source: RunConfigSource::AutoDetected,
            entrypoint: String::new(),
            flavor: None,
            module: module.clone(),
            build_variant: Some("Debug".to_string()),
            launch_activity: None,
            build_mode: BuildMode::Debug,
            extra_args: String::new(),
            source_key: Some(format!("auto:android:{module}:debug")),
        });
    } else {
        for flavor in flavors {
            let cap_variant = format!("{}Debug", capitalize_first(&flavor));
            configs.push(RunConfig {
                id: format!("auto:android:{module}:{flavor}"),
                name: format!("{flavor} ({module})"),
                kind: RunConfigKind::Android,
                source: RunConfigSource::AutoDetected,
                entrypoint: String::new(),
                flavor: Some(flavor.clone()),
                module: module.clone(),
                build_variant: Some(cap_variant),
                launch_activity: None,
                build_mode: BuildMode::Debug,
                extra_args: String::new(),
                source_key: Some(format!("auto:android:{module}:{flavor}")),
            });
        }
    }

    configs
}

pub fn capitalize_first(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        None => String::new(),
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
    }
}

pub fn detect_default_android_module(android_root: &Path) -> String {
    if android_root.join("app/build.gradle").is_file()
        || android_root.join("app/build.gradle.kts").is_file()
    {
        return "app".to_string();
    }
    if let Ok(entries) = fs::read_dir(android_root) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir()
                && (path.join("build.gradle").is_file() || path.join("build.gradle.kts").is_file())
            {
                let content = read_module_gradle(&path).unwrap_or_default();
                if content.contains("com.android.application") || content.contains("android.application") {
                    return entry.file_name().to_string_lossy().to_string();
                }
            }
        }
    }
    "app".to_string()
}

fn read_module_gradle(module_dir: &Path) -> Option<String> {
    fs::read_to_string(module_dir.join("build.gradle.kts"))
        .or_else(|_| fs::read_to_string(module_dir.join("build.gradle")))
        .ok()
}

pub fn detect_gradle_flavors(android_root: &Path, module: &str) -> Vec<String> {
    let Some(content) = read_module_gradle(&android_root.join(module)) else {
        return Vec::new();
    };
    parse_gradle_flavors_from_str(&content)
}

pub fn parse_gradle_flavors_from_str(content: &str) -> Vec<String> {
    let Some(start) = content.find("productFlavors") else {
        return Vec::new();
    };
    let slice = &content[start..];
    let Some(open_idx) = slice.find('{') else {
        return Vec::new();
    };

    // Extract the balanced `{ ... }` block of `productFlavors`
    let mut depth = 0i32;
    let mut block_end = slice.len();
    for (i, ch) in slice[open_idx..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    block_end = open_idx + i;
                    break;
                }
            }
            _ => {}
        }
    }
    let body = &slice[open_idx + 1..block_end];

    let mut flavors = Vec::new();
    // Kotlin DSL: `create("dev") {` or `register("dev") {`
    let kts_re = Regex::new(r#"(?:create|register)\s*\(\s*"([A-Za-z0-9_-]+)"\s*\)"#).unwrap();
    for caps in kts_re.captures_iter(body) {
        let name = caps[1].to_string();
        if !flavors.contains(&name) {
            flavors.push(name);
        }
    }

    // Groovy DSL: top-level `dev {` inside productFlavors (depth == 0)
    if flavors.is_empty() {
        let groovy_re = Regex::new(r#"^\s*([A-Za-z][A-Za-z0-9_]*)\s*\{"#).unwrap();
        let mut inner_depth = 0i32;
        for line in body.lines() {
            let trimmed = line.trim();
            if inner_depth == 0 && !trimmed.starts_with("//")
                && let Some(caps) = groovy_re.captures(line) {
                    let name = caps[1].to_string();
                    if !matches!(name.as_str(), "dimension" | "manifestPlaceholders")
                        && !flavors.contains(&name)
                    {
                        flavors.push(name);
                    }
                }
            for ch in line.chars() {
                if ch == '{' {
                    inner_depth += 1;
                } else if ch == '}' {
                    inner_depth = (inner_depth - 1).max(0);
                }
            }
        }
    }

    flavors
}

pub fn detect_android_package_id(
    android_root: &Path,
    module: &str,
    flavor: Option<&str>,
) -> Option<String> {
    let module_dir = android_root.join(module);
    let mut base_id: Option<String> = None;

    if let Some(gradle) = read_module_gradle(&module_dir) {
        let app_id_re = Regex::new(r#"applicationId\s*=?\s*["']([A-Za-z0-9._]+)["']"#).unwrap();
        if let Some(caps) = app_id_re.captures(&gradle) {
            base_id = Some(caps[1].to_string());
        } else {
            let ns_re = Regex::new(r#"namespace\s*=?\s*["']([A-Za-z0-9._]+)["']"#).unwrap();
            if let Some(caps) = ns_re.captures(&gradle) {
                base_id = Some(caps[1].to_string());
            }
        }

        // Check for flavor-specific `applicationIdSuffix` if flavor is given
        if let (Some(base), Some(fl)) = (&base_id, flavor)
            && let Some(suffix) = find_flavor_application_id_suffix(&gradle, fl) {
                return Some(format!("{base}{suffix}"));
            }
    }

    if base_id.is_some() {
        return base_id;
    }

    // Fallback to AndroidManifest.xml `package="..."`
    let manifest = module_dir.join("src/main/AndroidManifest.xml");
    if let Ok(xml) = fs::read_to_string(&manifest)
        && let Ok(doc) = Document::parse(&xml)
            && let Some(pkg) = doc.root_element().attribute("package") {
                return Some(pkg.to_string());
            }
    None
}

fn find_flavor_application_id_suffix(gradle: &str, flavor: &str) -> Option<String> {
    let pat = format!(r#"(?:create\s*\(\s*"{0}"\s*\)|{0})\s*\{{([\s\S]{{0,500}}?)\}}"#, regex::escape(flavor));
    let block_re = Regex::new(&pat).ok()?;
    let block = block_re.captures(gradle)?.get(1)?.as_str();
    let suffix_re = Regex::new(r#"applicationIdSuffix\s*=?\s*["']([^"']+)["']"#).ok()?;
    Some(suffix_re.captures(block)?[1].to_string())
}

pub fn detect_android_launch_activity(android_root: &Path, module: &str) -> Option<String> {
    let manifest = android_root.join(module).join("src/main/AndroidManifest.xml");
    let xml = fs::read_to_string(&manifest).ok()?;
    let doc = Document::parse(&xml).ok()?;

    for activity in doc.descendants().filter(|n| n.has_tag_name("activity") || n.has_tag_name("activity-alias")) {
        let has_main = activity.descendants().any(|n| {
            n.has_tag_name("action")
                && n.attributes().any(|a| a.value() == "android.intent.action.MAIN")
        });
        let has_launcher = activity.descendants().any(|n| {
            n.has_tag_name("category")
                && n.attributes()
                    .any(|a| a.value() == "android.intent.category.LAUNCHER")
        });
        if has_main && has_launcher
            && let Some(name_attr) = activity
                .attributes()
                .find(|a| a.name() == "name" || a.name().ends_with(":name"))
            {
                return Some(name_attr.value().to_string());
            }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn parses_idea_flutter_workspace_configs() {
        let dir = tempdir().unwrap();
        fs::create_dir_all(dir.path().join(".idea")).unwrap();
        fs::write(dir.path().join("pubspec.yaml"), "name: demo\nflutter:\n  uses-material-design: true\n").unwrap();
        fs::write(
            dir.path().join(".idea/workspace.xml"),
            r#"<?xml version="1.0" encoding="UTF-8"?>
<project version="4">
  <component name="RunManager" selected="Flutter.dev">
    <configuration name="dev" type="FlutterRunConfigurationType" factoryName="Flutter">
      <option name="additionalArgs" value="--dart-define=ENV=dev" />
      <option name="buildFlavor" value="dev" />
      <option name="filePath" value="$PROJECT_DIR$/lib/main_dev.dart" />
    </configuration>
    <configuration name="prod" type="FlutterRunConfigurationType" factoryName="Flutter">
      <option name="buildFlavor" value="prod" />
      <option name="filePath" value="$PROJECT_DIR$/lib/main_prod.dart" />
    </configuration>
    <configuration name="main.dart" type="FlutterRunConfigurationType" factoryName="Flutter" temporary="true">
      <option name="filePath" value="$PROJECT_DIR$/lib/main.dart" />
    </configuration>
    <configuration default="true" type="FlutterRunConfigurationType" factoryName="Flutter" />
  </component>
</project>"#,
        )
        .unwrap();

        let configs = parse_idea_run_configurations(dir.path(), ProjectKind::Flutter);
        assert_eq!(configs.len(), 3);
        assert_eq!(configs[0].name, "dev");
        assert_eq!(configs[0].entrypoint, "lib/main_dev.dart");
        assert_eq!(configs[0].flavor.as_deref(), Some("dev"));
        assert_eq!(configs[0].extra_args, "--dart-define=ENV=dev");
        assert_eq!(configs[1].name, "prod");
        assert_eq!(configs[2].name, "main.dart");
    }

    #[test]
    fn parses_groovy_and_kts_product_flavors() {
        let groovy = r#"
android {
    productFlavors {
        dev {
            applicationIdSuffix ".dev"
        }
        prod {
            dimension "env"
        }
    }
}
"#;
        assert_eq!(parse_gradle_flavors_from_str(groovy), vec!["dev", "prod"]);

        let kts = r#"
android {
    productFlavors {
        create("staging") {
            applicationIdSuffix = ".staging"
        }
        register("releaseProd") {
        }
    }
}
"#;
        assert_eq!(
            parse_gradle_flavors_from_str(kts),
            vec!["staging", "releaseProd"]
        );
    }

    #[test]
    fn parses_idea_android_config_and_gradle_jvm() {
        let dir = tempdir().unwrap();
        fs::create_dir_all(dir.path().join(".idea")).unwrap();
        fs::create_dir_all(dir.path().join("app/src/main")).unwrap();
        fs::write(dir.path().join("settings.gradle.kts"), "include(\":app\")\n").unwrap();
        fs::write(
            dir.path().join("app/build.gradle.kts"),
            r#"android { namespace = "com.demo.hub"; defaultConfig { applicationId = "com.demo.hub" } }"#,
        )
        .unwrap();
        fs::write(
            dir.path().join(".idea/gradle.xml"),
            r#"<project><component name="GradleSettings"><option name="gradleJvm" value="jbr-17" /></component></project>"#,
        )
        .unwrap();
        fs::write(
            dir.path().join(".idea/workspace.xml"),
            r#"<project><component name="RunManager">
                <configuration name="app" type="AndroidRunConfigurationType">
                    <module name="Demo.app.main" />
                    <option name="ACTIVITY_CLASS" value="com.demo.hub.MainActivity" />
                </configuration>
            </component></project>"#,
        )
        .unwrap();

        assert_eq!(detect_project_kind(dir.path()), ProjectKind::AndroidNative);
        assert_eq!(parse_idea_gradle_jvm(dir.path()).as_deref(), Some("jbr-17"));
        let cfgs = parse_idea_run_configurations(dir.path(), ProjectKind::AndroidNative);
        assert_eq!(cfgs.len(), 1);
        assert_eq!(cfgs[0].module, "app");
        assert_eq!(
            cfgs[0].launch_activity.as_deref(),
            Some("com.demo.hub.MainActivity")
        );
        assert_eq!(
            detect_android_package_id(dir.path(), "app", None).as_deref(),
            Some("com.demo.hub")
        );
    }
}
