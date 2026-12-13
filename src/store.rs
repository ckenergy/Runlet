use crate::model::{
    AppStateStore, ProjectKind, ProjectLocalSettings, ProjectSdkOverride, RecentProject, RunConfig,
    RunConfigSource, canonical_path_key,
};
use chrono::Utc;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

pub fn state_file_path() -> PathBuf {
    let base = dirs::data_dir()
        .or_else(dirs::config_dir)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("Runlet").join("state.json")
}

pub fn load_store() -> AppStateStore {
    load_store_from(&state_file_path())
}

pub fn load_store_from(path: &Path) -> AppStateStore {
    match fs::read_to_string(path) {
        Ok(content) => serde_json::from_str(&content).unwrap_or_default(),
        Err(_) => AppStateStore::default(),
    }
}

pub fn save_store(store: &AppStateStore) -> Result<(), String> {
    save_store_to(store, &state_file_path())
}

pub fn save_store_to(store: &AppStateStore, path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("无法创建配置目录: {e}"))?;
    }
    let json = serde_json::to_string_pretty(store).map_err(|e| format!("序列化配置失败: {e}"))?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, json).map_err(|e| format!("写入临时配置失败: {e}"))?;
    fs::rename(&tmp, path).map_err(|e| format!("保存配置文件失败: {e}"))?;
    Ok(())
}

impl AppStateStore {
    pub fn record_recent_project(&mut self, path: &Path, name: &str, kind: ProjectKind) {
        let key = canonical_path_key(path);
        let canonical = PathBuf::from(&key);
        self.recent_projects
            .retain(|p| canonical_path_key(&p.path) != key);
        self.recent_projects.insert(
            0,
            RecentProject {
                path: canonical,
                name: name.to_string(),
                kind,
                last_opened_unix: Utc::now().timestamp(),
            },
        );
        self.recent_projects.truncate(20);
    }

    pub fn remove_recent_project(&mut self, path: &Path) {
        let key = canonical_path_key(path);
        self.recent_projects
            .retain(|p| canonical_path_key(&p.path) != key);
    }

    pub fn settings_for(&self, project_root: &Path) -> ProjectLocalSettings {
        let key = canonical_path_key(project_root);
        self.project_settings
            .get(&key)
            .cloned()
            .unwrap_or_default()
    }

    pub fn settings_for_mut(&mut self, project_root: &Path) -> &mut ProjectLocalSettings {
        let key = canonical_path_key(project_root);
        self.project_settings.entry(key).or_default()
    }

    /// Merge `.idea/` imported configs, auto-detected fallbacks, and user local edits/additions.
    /// User edits override matching `source_key` configs without ever touching project `.idea/`.
    pub fn merged_configs(
        &self,
        project_root: &Path,
        idea_configs: &[RunConfig],
        detected_configs: &[RunConfig],
    ) -> Vec<RunConfig> {
        let settings = self.settings_for(project_root);
        let hidden: HashSet<&str> = settings
            .hidden_source_keys
            .iter()
            .map(String::as_str)
            .collect();
        let overridden_keys: HashSet<&str> = settings
            .custom_configs
            .iter()
            .filter_map(|c| c.source_key.as_deref())
            .collect();

        let mut result: Vec<RunConfig> = Vec::new();

        // 1. User custom & overridden configs first so user-edited `.idea` items stay visible
        for custom in &settings.custom_configs {
            result.push(custom.clone());
        }

        // 2. Imported `.idea` configs (skip hidden or locally overridden ones)
        let mut has_base = !result.is_empty();
        for cfg in idea_configs {
            let key = cfg.source_key.as_deref().unwrap_or(cfg.id.as_str());
            if hidden.contains(key) || overridden_keys.contains(key) {
                continue;
            }
            result.push(cfg.clone());
            has_base = true;
        }

        // 3. Auto-detected fallback configs (show when no `.idea` configs exist, or for unique entries)
        if !has_base || idea_configs.is_empty() {
            let existing_names: HashSet<String> =
                result.iter().map(|c| c.name.to_lowercase()).collect();
            for cfg in detected_configs {
                let key = cfg.source_key.as_deref().unwrap_or(cfg.id.as_str());
                if hidden.contains(key)
                    || overridden_keys.contains(key)
                    || existing_names.contains(&cfg.name.to_lowercase())
                {
                    continue;
                }
                result.push(cfg.clone());
            }
        }

        result
    }

    pub fn upsert_config(&mut self, project_root: &Path, mut config: RunConfig) {
        config.source = RunConfigSource::UserCustom;
        let settings = self.settings_for_mut(project_root);
        if let Some(sk) = &config.source_key {
            settings.hidden_source_keys.retain(|k| k != sk);
        }
        if let Some(existing) = settings
            .custom_configs
            .iter_mut()
            .find(|c| c.id == config.id || (config.source_key.is_some() && c.source_key == config.source_key))
        {
            *existing = config;
        } else {
            settings.custom_configs.insert(0, config);
        }
    }

    pub fn delete_config(&mut self, project_root: &Path, config: &RunConfig) {
        let settings = self.settings_for_mut(project_root);
        settings.custom_configs.retain(|c| c.id != config.id);
        if let Some(sk) = &config.source_key {
            if !settings.hidden_source_keys.contains(sk) {
                settings.hidden_source_keys.push(sk.clone());
            }
        } else if config.source != RunConfigSource::UserCustom
            && !settings.hidden_source_keys.contains(&config.id)
        {
            settings.hidden_source_keys.push(config.id.clone());
        }
        if settings.selected_config_id.as_deref() == Some(config.id.as_str()) {
            settings.selected_config_id = None;
        }
    }

    pub fn set_sdk_override(&mut self, project_root: &Path, sdk_override: ProjectSdkOverride) {
        let settings = self.settings_for_mut(project_root);
        settings.sdk_override = sdk_override;
    }

    pub fn add_wireless_history(&mut self, address: &str) {
        let addr = address.trim().to_string();
        if addr.is_empty() {
            return;
        }
        self.wireless_history.retain(|a| a != &addr);
        self.wireless_history.insert(0, addr);
        self.wireless_history.truncate(12);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{BuildMode, RunConfigKind};
    use tempfile::tempdir;

    #[test]
    fn merge_override_and_hide_without_touching_idea() {
        let dir = tempdir().unwrap();
        let idea_dev = RunConfig {
            id: "idea:dev".into(),
            name: "dev".into(),
            kind: RunConfigKind::Flutter,
            source: RunConfigSource::IdeaImported,
            entrypoint: "lib/main_dev.dart".into(),
            flavor: Some("dev".into()),
            module: "app".into(),
            build_variant: None,
            launch_activity: None,
            build_mode: BuildMode::Debug,
            extra_args: String::new(),
            source_key: Some("idea:dev".into()),
        };
        let idea_prod = RunConfig {
            id: "idea:prod".into(),
            name: "prod".into(),
            kind: RunConfigKind::Flutter,
            source: RunConfigSource::IdeaImported,
            entrypoint: "lib/main_prod.dart".into(),
            flavor: Some("prod".into()),
            module: "app".into(),
            build_variant: None,
            launch_activity: None,
            build_mode: BuildMode::Debug,
            extra_args: String::new(),
            source_key: Some("idea:prod".into()),
        };

        let mut store = AppStateStore::default();
        let mut edited_dev = idea_dev.clone();
        edited_dev.extra_args = "--dart-define=FOO=bar".into();
        store.upsert_config(dir.path(), edited_dev);
        store.delete_config(dir.path(), &idea_prod);

        let merged = store.merged_configs(dir.path(), &[idea_dev, idea_prod], &[]);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].name, "dev");
        assert_eq!(merged[0].extra_args, "--dart-define=FOO=bar");
        assert_eq!(merged[0].source, RunConfigSource::UserCustom);
    }
}
