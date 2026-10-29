use crate::json::{object, Json};
use crate::util::{atomic_write, now, random_hex, relative_path, Result};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Settings {
    pub auto_import: bool,
    pub private_only: bool,
    pub github_owner: String,
    pub auto_update: bool,
    pub sync_minutes: u64,
    pub auto_preview: bool,
    pub max_running: usize,
    pub idle_minutes: u64,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            auto_import: true,
            private_only: true,
            github_owner: String::new(),
            auto_update: true,
            sync_minutes: 5,
            auto_preview: true,
            max_running: 3,
            idle_minutes: 15,
        }
    }
}
impl Settings {
    pub(crate) fn from_json(value: &Json) -> Self {
        let d = Self::default();
        Self {
            auto_import: value.bool("autoImport", d.auto_import),
            private_only: value.bool("privateOnly", d.private_only),
            github_owner: value.text("githubOwner", "").chars().take(100).collect(),
            auto_update: value.bool("autoUpdate", d.auto_update),
            sync_minutes: value.number("syncMinutes", d.sync_minutes).clamp(1, 1440),
            auto_preview: value.bool("autoPreview", d.auto_preview),
            max_running: (value.number("maxRunning", d.max_running as u64) as usize).clamp(1, 8),
            idle_minutes: value.number("idleMinutes", d.idle_minutes).clamp(1, 240),
        }
    }
    pub fn to_json(&self) -> Json {
        object([
            ("autoImport", self.auto_import.into()),
            ("privateOnly", self.private_only.into()),
            ("githubOwner", self.github_owner.clone().into()),
            ("autoUpdate", self.auto_update.into()),
            ("syncMinutes", self.sync_minutes.into()),
            ("autoPreview", self.auto_preview.into()),
            ("maxRunning", self.max_running.into()),
            ("idleMinutes", self.idle_minutes.into()),
        ])
    }
}

#[derive(Clone, Debug)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub description: String,
    pub repo: Option<String>,
    pub source: String,
    pub path: String,
    pub language: String,
    pub branch: String,
    pub created_at: u64,
    pub last_sync: Option<u64>,
    pub sync_error: Option<String>,
    pub auto_sync: bool,
}
impl Project {
    pub fn new(
        name: String,
        repo: Option<String>,
        path: String,
        branch: String,
        language: String,
    ) -> Self {
        let source = if repo.is_some() { "github" } else { "local" }.to_owned();
        Self {
            id: random_hex(8).unwrap_or_else(|_| now().to_string()),
            name,
            description: String::new(),
            repo,
            source,
            path,
            language,
            branch,
            created_at: now(),
            last_sync: None,
            sync_error: None,
            auto_sync: true,
        }
    }
    pub fn to_json(&self) -> Json {
        object([
            ("id", self.id.clone().into()),
            ("name", self.name.clone().into()),
            ("description", self.description.clone().into()),
            ("repo", self.repo.clone().into()),
            ("source", self.source.clone().into()),
            ("path", self.path.clone().into()),
            ("language", self.language.clone().into()),
            ("branch", self.branch.clone().into()),
            ("createdAt", self.created_at.into()),
            ("lastSync", self.last_sync.into()),
            ("syncError", self.sync_error.clone().into()),
            ("autoSync", self.auto_sync.into()),
        ])
    }
    fn from_json(value: &Json) -> Result<Self> {
        let id = value.required("id")?;
        if !crate::util::valid_id(&id) {
            return Err("Некорректный ID проекта".into());
        }
        let path = value.required("path")?;
        let source = value.text("source", "local");
        if source == "github" || !Path::new(&path).is_absolute() {
            relative_path(&path)?;
        }
        Ok(Self {
            id,
            name: value.required("name")?,
            description: value.text("description", ""),
            repo: value.str("repo").map(str::to_owned),
            source,
            path,
            language: value.text("language", "Project"),
            branch: value.text("branch", "main"),
            created_at: value.number("createdAt", now()),
            last_sync: value.get("lastSync").as_f64().map(|v| v as u64),
            sync_error: value.str("syncError").map(str::to_owned),
            auto_sync: value.bool("autoSync", true),
        })
    }
}

#[derive(Clone, Debug)]
pub struct Instance {
    pub id: String,
    pub project_id: String,
    pub name: String,
    pub path: String,
    pub branch: String,
    pub base_commit: String,
    pub primary: bool,
    pub created_at: u64,
    pub auto_update: bool,
}
impl Instance {
    pub fn primary(project: &Project, commit: String) -> Self {
        Self {
            id: random_hex(12).unwrap_or_else(|_| now().to_string()),
            project_id: project.id.clone(),
            name: "Основная версия".into(),
            path: project.path.clone(),
            branch: project.branch.clone(),
            base_commit: commit,
            primary: true,
            created_at: now(),
            auto_update: true,
        }
    }
    pub fn to_json(&self) -> Json {
        object([
            ("id", self.id.clone().into()),
            ("projectId", self.project_id.clone().into()),
            ("name", self.name.clone().into()),
            ("path", self.path.clone().into()),
            ("branch", self.branch.clone().into()),
            ("baseCommit", self.base_commit.clone().into()),
            ("primary", self.primary.into()),
            ("createdAt", self.created_at.into()),
            ("autoUpdate", self.auto_update.into()),
        ])
    }
    fn from_json(value: &Json) -> Result<Self> {
        let id = value.required("id")?;
        let project_id = value.required("projectId")?;
        if !crate::util::valid_id(&id) || !crate::util::valid_id(&project_id) {
            return Err("Некорректный ID версии".into());
        }
        let path = value.required("path")?;
        if !Path::new(&path).is_absolute() {
            relative_path(&path)?;
        }
        Ok(Self {
            id,
            project_id,
            name: value.required("name")?,
            path,
            branch: value.required("branch")?,
            base_commit: value.text("baseCommit", ""),
            primary: value.bool("primary", false),
            created_at: value.number("createdAt", now()),
            auto_update: value.bool("autoUpdate", true),
        })
    }
}

#[derive(Clone, Debug)]
pub struct Config {
    pub settings: Settings,
    pub projects: Vec<Project>,
    pub instances: Vec<Instance>,
    pub dismissed_repos: Vec<String>,
    pub github_account: String,
    path: PathBuf,
}
impl Config {
    pub fn load(directory: &Path) -> Result<Self> {
        fs::create_dir_all(directory)
            .map_err(|e| format!("Не удалось создать папку данных: {e}"))?;
        let path = directory.join("config.json");
        let mut config = Self {
            settings: Settings::default(),
            projects: Vec::new(),
            instances: Vec::new(),
            dismissed_repos: Vec::new(),
            github_account: String::new(),
            path,
        };
        if !config.path.exists() {
            return Ok(config);
        }
        let text = fs::read_to_string(&config.path).map_err(|e| {
            format!("Не удалось прочитать config.json: {e}. Старый файл не изменён.")
        })?;
        let value = Json::parse(&text)
            .map_err(|e| format!("Повреждён config.json: {e}. Старый файл не изменён."))?;
        config.settings = Settings::from_json(value.get("settings"));
        config.github_account = value.text("githubAccount", "");
        if let Some(projects) = value.get("projects").as_array() {
            for project in projects {
                config.projects.push(Project::from_json(project)?);
            }
        }
        if let Some(instances) = value.get("instances").as_array() {
            for instance in instances {
                config.instances.push(Instance::from_json(instance)?);
            }
        }
        if let Some(repos) = value.get("dismissedRepos").as_array() {
            config.dismissed_repos = repos
                .iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect();
        }
        for project in &config.projects {
            if config
                .instances
                .iter()
                .filter(|i| i.project_id == project.id && i.primary)
                .count()
                != 1
            {
                return Err(format!(
                    "У проекта «{}» должна быть одна основная версия. Конфигурация не изменена.",
                    project.name
                ));
            }
        }
        let mut ids = std::collections::BTreeSet::new();
        for instance in &config.instances {
            if !ids.insert(&instance.id)
                || !config.projects.iter().any(|p| p.id == instance.project_id)
            {
                return Err(
                    "В конфигурации есть конфликтующие версии проектов. Файл не изменён.".into(),
                );
            }
        }
        Ok(config)
    }
    pub fn save(&self) -> Result<()> {
        let value = object([
            ("version", 1.into()),
            ("settings", self.settings.to_json()),
            (
                "projects",
                self.projects
                    .iter()
                    .map(Project::to_json)
                    .collect::<Vec<_>>()
                    .into(),
            ),
            (
                "instances",
                self.instances
                    .iter()
                    .map(Instance::to_json)
                    .collect::<Vec<_>>()
                    .into(),
            ),
            ("dismissedRepos", self.dismissed_repos.clone().into()),
            ("githubAccount", self.github_account.clone().into()),
        ]);
        atomic_write(&self.path, format!("{value}\n").as_bytes())
    }
    pub fn project(&self, id: &str) -> Result<Project> {
        self.projects
            .iter()
            .find(|p| p.id == id)
            .cloned()
            .ok_or_else(|| "Проект не найден".into())
    }
    pub fn instance(&self, id: &str) -> Result<Instance> {
        self.instances
            .iter()
            .find(|i| i.id == id)
            .cloned()
            .ok_or_else(|| "Версия проекта не найдена".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn config_roundtrip_preserves_local_and_demo_paths() {
        let dir = std::env::temp_dir().join(format!(
            "labs-config-{}",
            crate::util::random_hex(6).unwrap()
        ));
        let mut config = Config::load(&dir).unwrap();
        let mut project = Project::new(
            "Demo".into(),
            None,
            dir.join("demo").to_string_lossy().into_owned(),
            "local".into(),
            "HTML / JS".into(),
        );
        project.source = "demo".into();
        let instance = Instance::primary(&project, String::new());
        let project_id = project.id.clone();
        let instance_id = instance.id.clone();
        config.projects.push(project);
        config.instances.push(instance);
        config.save().unwrap();
        let loaded = Config::load(&dir).unwrap();
        assert_eq!(loaded.project(&project_id).unwrap().source, "demo");
        assert!(Path::new(&loaded.instance(&instance_id).unwrap().path).is_absolute());
        fs::remove_dir_all(dir).unwrap();
    }
}
