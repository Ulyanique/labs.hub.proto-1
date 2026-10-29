use crate::detect::{detect, language, preview_file};
use crate::git::{self, AskPass};
use crate::json::{object, Json};
use crate::model::{Config, Instance, Project, Settings};
use crate::runtime::{Runtime, Status};
use crate::secure::SecretFile;
use crate::util::{
    canonical_inside, canonicalize, now, open_folder, path_arg, random_hex, redact, relative_path,
    sha256, tool_version, valid_id, Result,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock, Weak};
use std::time::Duration;

pub struct App {
    pub data_dir: PathBuf,
    pub examples_dir: PathBuf,
    pub config: Mutex<Config>,
    pub runtimes: Mutex<BTreeMap<String, Runtime>>,
    pub session: String,
    pub public_origin: Option<String>,
    pub port: u16,
    pub preview_port: u16,
    pub preview_origin: Option<String>,
    pub shutting_down: AtomicBool,
    pub sync_busy: AtomicBool,
    pub next_sync: AtomicU64,
    pub sync_info: Mutex<Json>,
    pub visible: Mutex<BTreeMap<String, u64>>,
    token: RwLock<String>,
    secret: SecretFile,
    tools: Json,
    own: Mutex<Weak<App>>,
    locks: Mutex<BTreeMap<String, Arc<Mutex<()>>>>,
    importing: Mutex<BTreeSet<String>>,
}

impl App {
    pub fn new(
        data_dir: PathBuf,
        examples_dir: PathBuf,
        port: u16,
        preview_port: u16,
        public_origin: Option<String>,
        preview_origin: Option<String>,
    ) -> Result<Arc<Self>> {
        fs::create_dir_all(data_dir.join("tmp")).map_err(|e| e.to_string())?;
        fs::create_dir_all(data_dir.join("projects")).map_err(|e| e.to_string())?;
        let config = Config::load(&data_dir)?;
        let secret = SecretFile::new(&data_dir);
        let token = secret.load()?;
        let tools = object([
            ("git", tool_version("git").into()),
            ("curl", tool_version("curl").into()),
            ("node", tool_version("node").into()),
            ("npm", tool_version("npm").into()),
            (
                "python",
                tool_version(if cfg!(windows) { "python" } else { "python3" }).into(),
            ),
            ("cargo", tool_version("cargo").into()),
        ]);
        let sync_minutes = config.settings.sync_minutes;
        let app = Arc::new(Self {
            data_dir: canonicalize(&data_dir).map_err(|e| e.to_string())?,
            examples_dir,
            config: Mutex::new(config),
            runtimes: Mutex::new(BTreeMap::new()),
            session: random_hex(24)?,
            public_origin,
            port,
            preview_port,
            preview_origin,
            shutting_down: AtomicBool::new(false),
            sync_busy: AtomicBool::new(false),
            next_sync: AtomicU64::new(now() + sync_minutes * 60),
            sync_info: Mutex::new(object([
                ("status", "idle".into()),
                ("message", "Всё актуально".into()),
                ("lastAt", 0.into()),
            ])),
            visible: Mutex::new(BTreeMap::new()),
            token: RwLock::new(token),
            secret,
            tools,
            own: Mutex::new(Weak::new()),
            locks: Mutex::new(BTreeMap::new()),
            importing: Mutex::new(BTreeSet::new()),
        });
        *app.own.lock().unwrap() = Arc::downgrade(&app);
        Ok(app)
    }
    pub fn shared(&self) -> Arc<App> {
        self.own
            .lock()
            .unwrap()
            .upgrade()
            .expect("application is alive")
    }
    pub fn token(&self) -> String {
        self.token.read().unwrap().clone()
    }
    fn lock_for(&self, key: &str) -> Arc<Mutex<()>> {
        self.locks
            .lock()
            .unwrap()
            .entry(key.to_owned())
            .or_default()
            .clone()
    }
    pub fn dependency_lock(&self, key: &str) -> Arc<Mutex<()>> {
        self.lock_for(&format!("dep:{key}"))
    }
    pub fn instance_path(&self, instance: &Instance) -> Result<PathBuf> {
        let path = if Path::new(&instance.path).is_absolute() {
            PathBuf::from(&instance.path)
        } else {
            self.data_dir.join(relative_path(&instance.path)?)
        };
        let canonical = canonicalize(&path).map_err(|_| {
            "Папка проекта не найдена. Проверьте, что диск с проектами подключён.".to_string()
        })?;
        if !canonical.is_dir() {
            return Err("Путь проекта не является папкой".into());
        }
        if !Path::new(&instance.path).is_absolute() {
            canonical_inside(&self.data_dir.join("projects"), &canonical)?;
        }
        Ok(canonical)
    }
    pub fn primary_path(&self, project: &Project) -> Result<PathBuf> {
        let instance = self
            .config
            .lock()
            .unwrap()
            .instances
            .iter()
            .find(|i| i.project_id == project.id && i.primary)
            .cloned()
            .ok_or("Основная версия не найдена")?;
        self.instance_path(&instance)
    }
    pub fn state(&self) -> Json {
        let config = self.config.lock().unwrap().clone();
        let projects: Vec<Json> = config
            .projects
            .iter()
            .map(|project| {
                let value = project.to_json();
                let instances: Vec<Json> = config
                    .instances
                    .iter()
                    .filter(|i| i.project_id == project.id)
                    .map(|instance| {
                        let mut value = instance.to_json();
                        value.set("runtime", self.runtime(&instance.id).to_json(false));
                        value.set(
                            "hasPreview",
                            preview_file(&self.instance_path(instance).unwrap_or_default())
                                .is_some()
                                .into(),
                        );
                        value
                    })
                    .collect();
                let mut value = value;
                value.set("instances", instances.into());
                value
            })
            .collect();
        object([
            ("version", env!("CARGO_PKG_VERSION").into()),
            ("build", crate::build::id().into()),
            ("hubPort", self.port.into()),
            ("projects", projects.into()),
            ("settings", config.settings.to_json()),
            (
                "tokenFingerprint",
                {
                    let token = self.token();
                    if token.is_empty() {
                        String::new()
                    } else {
                        sha256(token.as_bytes()).chars().take(12).collect()
                    }
                }
                .into(),
            ),
            ("tokenSet", (!self.token().is_empty()).into()),
            ("githubAccount", config.github_account.clone().into()),
            ("tokenStorage", self.secret.storage_description().into()),
            (
                "dataDir",
                self.data_dir.to_string_lossy().into_owned().into(),
            ),
            ("tools", self.tools.clone()),
            ("sync", self.sync_info.lock().unwrap().clone()),
            ("active", self.active_count().into()),
            ("platform", std::env::consts::OS.into()),
            ("previewPort", self.preview_port.into()),
        ])
    }
    pub fn save_settings(&self, input: &Json) -> Result<Json> {
        let settings = Settings::from_json(input.get("settings"));
        if !settings.github_owner.is_empty()
            && !settings
                .github_owner
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return Err("Имя владельца GitHub может содержать только буквы, цифры и дефис".into());
        }
        if let Some(token) = input.str("token") {
            if !token.is_empty() {
                let account = git::verify_token(token, &self.data_dir)?;
                self.secret.save(token)?;
                *self.token.write().unwrap() = token.to_owned();
                self.config.lock().unwrap().github_account = account;
            }
        }
        if input.bool("clearToken", false) {
            self.secret.save("")?;
            *self.token.write().unwrap() = String::new();
            self.config.lock().unwrap().github_account.clear();
        }
        {
            let mut config = self.config.lock().unwrap();
            config.settings = settings;
            config.save()?;
        }
        self.next_sync.store(
            now() + self.config.lock().unwrap().settings.sync_minutes * 60,
            Ordering::SeqCst,
        );
        Ok(self.state())
    }
    pub fn github_status(&self) -> Result<Json> {
        let token = self.token();
        if token.is_empty() {
            return Err("Добавьте GitHub token в настройках".into());
        }
        let account = git::verify_token(&token, &self.data_dir)?;
        let repos = git::list_repositories(&token, &self.data_dir, "")?;
        let private = repos.iter().filter(|repo| repo.private).count();
        let public = repos.len().saturating_sub(private);
        Ok(object([
            ("account", account.into()),
            ("total", repos.len().into()),
            ("private", private.into()),
            ("public", public.into()),
            (
                "tokenFingerprint",
                sha256(token.as_bytes())
                    .chars()
                    .take(12)
                    .collect::<String>()
                    .into(),
            ),
            ("storage", self.secret.storage_description().into()),
        ]))
    }
    pub fn github_branches(&self, repo: &str) -> Result<Json> {
        let repo = git::normalize_repo(repo)?;
        let branches = git::remote_branches(&self.token(), &self.data_dir, &repo)?;
        Ok(object([
            ("repo", repo.into()),
            (
                "branches",
                branches
                    .into_iter()
                    .map(Json::from)
                    .collect::<Vec<_>>()
                    .into(),
            ),
        ]))
    }
    pub fn repositories(&self) -> Result<Json> {
        let owner = self.config.lock().unwrap().settings.github_owner.clone();
        let repos = git::list_repositories(&self.token(), &self.data_dir, &owner)?;
        Ok(Json::Array(repos.iter().map(|r| r.to_json()).collect()))
    }
    pub fn add_project(&self, input: &Json) -> Result<Json> {
        let repo = git::normalize_repo(&input.required("repo")?)?;
        let branch = input.str("branch").filter(|s| !s.trim().is_empty());
        if let Some(branch) = branch {
            git::validate_branch(branch)?;
        }
        {
            let config = self.config.lock().unwrap();
            if config.projects.iter().any(|p| {
                p.repo
                    .as_ref()
                    .is_some_and(|r| r.eq_ignore_ascii_case(&repo))
            }) {
                return Err("Этот репозиторий уже есть в хабе".into());
            }
        }
        if !self.importing.lock().unwrap().insert(repo.to_lowercase()) {
            return Err("Этот репозиторий уже импортируется".into());
        }
        let result = self.clone_project(&repo, branch, input.str("name").unwrap_or_default());
        self.importing.lock().unwrap().remove(&repo.to_lowercase());
        result
    }
    fn clone_project(&self, repo: &str, branch: Option<&str>, name: &str) -> Result<Json> {
        git::check_git()?;
        let auth = AskPass::new(&self.data_dir, &self.token())?;
        let mut project = Project::new(
            String::new(),
            Some(repo.to_owned()),
            String::new(),
            String::new(),
            String::new(),
        );
        project.path = format!("projects/{}/main", project.id);
        let path = self.data_dir.join(&project.path);
        git::clone(&auth, repo, branch, &path)?;
        project.branch = git::current_branch(&auth, &path)?;
        let commit = git::head(&auth, &path)?;
        project.language = language(&path);
        project.name = if !name.trim().is_empty() {
            name.chars().take(80).collect()
        } else {
            repo.split('/').nth(1).unwrap_or(repo).to_owned()
        };
        project.last_sync = Some(now());
        self.read_project_metadata(&mut project, &path);
        self.exclude_runtime_files(&auth, &path)?;
        let instance = Instance::primary(&project, commit);
        let mut config = self.config.lock().unwrap();
        if config.projects.iter().any(|p| {
            p.repo
                .as_ref()
                .is_some_and(|r| r.eq_ignore_ascii_case(repo))
        }) {
            return Err("Репозиторий уже добавлен".into());
        }
        config
            .dismissed_repos
            .retain(|r| !r.eq_ignore_ascii_case(repo));
        config.projects.push(project.clone());
        config.instances.push(instance);
        config.save()?;
        Ok(object([("project", project.to_json())]))
    }
    fn read_project_metadata(&self, project: &mut Project, path: &Path) {
        if let Ok(text) = fs::read_to_string(path.join("labs.hub.json")) {
            if let Ok(manifest) = Json::parse(&text) {
                if let Some(name) = manifest.str("name") {
                    project.name = name.chars().take(80).collect();
                }
                if let Some(description) = manifest.str("description") {
                    project.description = description.chars().take(240).collect();
                }
                if let Some(language) = manifest.str("language") {
                    project.language = language.chars().take(40).collect();
                }
            }
        }
        if project.description.is_empty() {
            if let Ok(text) = fs::read_to_string(path.join("package.json")) {
                if let Ok(package) = Json::parse(&text) {
                    project.description =
                        package.text("description", "").chars().take(240).collect();
                }
            }
        }
    }
    fn exclude_runtime_files(&self, auth: &AskPass, path: &Path) -> Result<()> {
        let common = auth
            .run(path, &["rev-parse", "--git-common-dir"], 15)?
            .trim()
            .to_owned();
        let git_dir = if Path::new(&common).is_absolute() {
            PathBuf::from(common)
        } else {
            path.join(common)
        };
        let info = git_dir.join("info");
        fs::create_dir_all(&info).map_err(|e| e.to_string())?;
        let exclude = info.join("exclude");
        let mut text = fs::read_to_string(&exclude).unwrap_or_default();
        for pattern in [
            "node_modules/",
            ".venv/",
            ".labs-hub-install",
            "__pycache__/",
        ] {
            if !text.lines().any(|line| line.trim() == pattern) {
                text.push_str(&format!("\n{pattern}"));
            }
        }
        fs::write(exclude, text).map_err(|e| e.to_string())
    }
    pub fn add_local(&self, input: &Json, demo: bool) -> Result<Json> {
        let raw = input.required("path")?.trim().trim_matches('"').to_owned();
        let expanded = if raw.starts_with("~/") || raw == "~" {
            PathBuf::from(
                std::env::var_os("HOME")
                    .or_else(|| std::env::var_os("USERPROFILE"))
                    .unwrap_or_default(),
            )
            .join(raw.strip_prefix("~/").unwrap_or(""))
        } else {
            PathBuf::from(raw)
        };
        let path = canonicalize(&expanded)
            .map_err(|_| "Папка не найдена. Укажите полный путь к проекту.".to_string())?;
        if !path.is_dir() {
            return Err("Выберите папку проекта".into());
        }
        if self.config.lock().unwrap().projects.iter().any(|p| {
            p.source != "github" && canonicalize(Path::new(&p.path)).ok().as_ref() == Some(&path)
        }) {
            return Err("Эта папка уже добавлена".into());
        }
        let mut project = Project::new(
            input
                .str("name")
                .filter(|s| !s.is_empty())
                .map(|s| s.chars().take(80).collect())
                .unwrap_or_else(|| {
                    path.file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned()
                }),
            None,
            path.to_string_lossy().into_owned(),
            "local".into(),
            language(&path),
        );
        if demo {
            project.source = "demo".into();
        }
        project.description = input.text("description", "");
        let auth = AskPass::new(&self.data_dir, "")?;
        if path.join(".git").exists() {
            project.branch = git::current_branch(&auth, &path).unwrap_or_else(|_| "HEAD".into());
            let _ = self.exclude_runtime_files(&auth, &path);
        }
        let commit = if path.join(".git").exists() {
            git::head(&auth, &path).unwrap_or_default()
        } else {
            String::new()
        };
        let instance = Instance::primary(&project, commit);
        let mut config = self.config.lock().unwrap();
        config.projects.push(project.clone());
        config.instances.push(instance);
        config.save()?;
        Ok(object([("project", project.to_json())]))
    }
    pub fn seed_demos(&self) -> Result<()> {
        for (directory, name, description) in [
            ("orbital", "Orbital", "Генеративная графика · Canvas API"),
            ("pulse", "Pulse", "Живые метрики · Node.js"),
            (
                "type-study",
                "Type study",
                "Интерактивная типографика · HTML / JS",
            ),
        ] {
            let path = self.examples_dir.join(directory);
            if !path.join("index.html").exists() {
                continue;
            }
            if self
                .config
                .lock()
                .unwrap()
                .projects
                .iter()
                .any(|p| p.source == "demo" && p.name == name)
            {
                continue;
            }
            self.add_local(
                &object([
                    ("path", path.to_string_lossy().into_owned().into()),
                    ("name", name.into()),
                    ("description", description.into()),
                ]),
                true,
            )?;
        }
        Ok(())
    }
    pub fn remove_project(&self, id: &str) -> Result<Json> {
        let project = self.config.lock().unwrap().project(id)?;
        let ids: Vec<String> = self
            .config
            .lock()
            .unwrap()
            .instances
            .iter()
            .filter(|i| i.project_id == id)
            .map(|i| i.id.clone())
            .collect();
        for id in ids {
            let _ = self.stop(&id, "delete", false);
        }
        let mut config = self.config.lock().unwrap();
        if let Some(repo) = &project.repo {
            if !config
                .dismissed_repos
                .iter()
                .any(|r| r.eq_ignore_ascii_case(repo))
            {
                config.dismissed_repos.push(repo.clone());
            }
        }
        config.projects.retain(|p| p.id != id);
        config.instances.retain(|i| i.project_id != id);
        config.save()?;
        Ok(object([(
            "message",
            "Проект убран из хаба. Все файлы остались на диске.".into(),
        )]))
    }
    pub fn remove_instance(&self, id: &str) -> Result<Json> {
        let instance = self.config.lock().unwrap().instance(id)?;
        if instance.primary {
            return Err("Основную версия можно удалить только вместе с проектом".into());
        }
        let project = self.config.lock().unwrap().project(&instance.project_id)?;
        let project_lock = self.lock_for(&project.id);
        let _guard = project_lock.lock().unwrap();
        self.stop(id, "delete", false)?;
        for _ in 0..100 {
            if !self.runtime(id).status.active() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        if self.runtime(id).status.active() {
            return Err("Сервер ещё останавливается. Попробуйте ещё раз.".into());
        }
        let auth = AskPass::new(&self.data_dir, &self.token())?;
        let path = self.instance_path(&instance)?;
        if git::is_dirty(&auth, &path)? {
            return Err("В этой версии есть незакоммиченные изменения. Сначала сохраните их — удаление отменено.".into());
        }
        let primary = self.primary_path(&project)?;
        auth.run(&primary, &["worktree", "remove", &path_arg(&path)], 60)?;
        let mut config = self.config.lock().unwrap();
        config.instances.retain(|i| i.id != id);
        config.save()?;
        drop(config);
        self.runtimes.lock().unwrap().remove(id);
        Ok(object([(
            "message",
            "Версия удалена. Основная версия не изменена.".into(),
        )]))
    }
    pub fn branch_info(&self, project_id: &str, branch: Option<&str>) -> Result<Json> {
        let project = self.config.lock().unwrap().project(project_id)?;
        if project.source != "github" && !self.primary_path(&project)?.join(".git").exists() {
            return Err(
                "Ветки доступны для Git-репозиториев. Подключите этот проект через GitHub.".into(),
            );
        }
        let lock = self.lock_for(project_id);
        let _guard = lock.lock().unwrap();
        let auth = AskPass::new(&self.data_dir, &self.token())?;
        let path = self.primary_path(&project)?;
        if project.repo.is_some() {
            auth.run(&path, &["fetch", "--prune", "--quiet", "origin"], 180)?;
        }
        let branches = git::branches(&auth, &path)?;
        let selected = branch.unwrap_or(&project.branch);
        git::validate_branch(selected)?;
        let mut reference = format!("refs/remotes/origin/{selected}");
        if !auth
            .command(&path)
            .args(["rev-parse", "--verify", &reference])
            .output()
            .map_err(|e| e.to_string())?
            .status
            .success()
        {
            reference = format!("refs/heads/{selected}");
        }
        let log = auth
            .run(
                &path,
                &["log", "--format=%H%x1f%s%x1f%ct", "-25", &reference],
                30,
            )
            .unwrap_or_default();
        let commits: Vec<Json> = log
            .lines()
            .filter_map(|line| {
                let parts: Vec<&str> = line.split('\u{1f}').collect();
                if parts.len() != 3 {
                    return None;
                }
                Some(object([
                    ("hash", parts[0].into()),
                    ("message", parts[1].into()),
                    ("time", parts[2].parse::<u64>().unwrap_or_default().into()),
                ]))
            })
            .collect();
        Ok(object([
            ("branches", branches.into()),
            ("commits", commits.into()),
            (
                "current",
                git::current_branch(&auth, &path)
                    .unwrap_or_else(|_| "HEAD".into())
                    .into(),
            ),
            ("dirty", git::is_dirty(&auth, &path).unwrap_or(false).into()),
        ]))
    }
    pub fn create_instance(&self, project_id: &str, input: &Json) -> Result<Json> {
        let project = self.config.lock().unwrap().project(project_id)?;
        let branch = input.required("branch")?;
        git::validate_branch(&branch)?;
        let commit = input.str("commit").filter(|s| !s.is_empty());
        let lock = self.lock_for(project_id);
        let _guard = lock.lock().unwrap();
        if self
            .config
            .lock()
            .unwrap()
            .instances
            .iter()
            .filter(|i| i.project_id == project_id)
            .count()
            >= 12
        {
            return Err("Не больше 12 версий одного проекта. Удалите ненужные версии.".into());
        }
        let primary = self.primary_path(&project)?;
        if !primary.join(".git").exists() {
            return Err("Для создания версий нужен Git-репозиторий".into());
        }
        let auth = AskPass::new(&self.data_dir, &self.token())?;
        let mut reference = format!("refs/remotes/origin/{branch}");
        if !auth
            .command(&primary)
            .args(["rev-parse", "--verify", &reference])
            .output()
            .map_err(|e| e.to_string())?
            .status
            .success()
        {
            reference = format!("refs/heads/{branch}");
        }
        let mut hash = auth
            .run(&primary, &["rev-parse", "--verify", &reference], 20)?
            .trim()
            .to_owned();
        if let Some(commit) = commit {
            if !(4..=40).contains(&commit.len()) || !commit.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err("Некорректный commit hash".into());
            }
            hash = auth
                .run(
                    &primary,
                    &["rev-parse", "--verify", &format!("{commit}^{{commit}}")],
                    20,
                )?
                .trim()
                .to_owned();
        }
        let id = random_hex(12)?;
        let relative = format!("projects/{project_id}/{id}");
        let path = self.data_dir.join(&relative);
        let result = auth.run(
            &primary,
            &["worktree", "add", "--detach", &path_arg(&path), &hash],
            180,
        );
        if let Err(error) = result {
            let _ = fs::remove_dir_all(&path);
            return Err(error);
        }
        let name = input
            .str("name")
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.chars().take(60).collect())
            .unwrap_or_else(|| format!("{branch} · копия"));
        let instance = Instance {
            id,
            project_id: project_id.into(),
            name,
            path: if project.source == "github" {
                relative
            } else {
                path.to_string_lossy().into_owned()
            },
            branch,
            base_commit: hash,
            primary: false,
            created_at: now(),
            auto_update: commit.is_none(),
        };
        let mut config = self.config.lock().unwrap();
        config.instances.push(instance.clone());
        if let Err(error) = config.save() {
            let _ = auth.run(
                &primary,
                &["worktree", "remove", "--force", &path_arg(&path)],
                60,
            );
            return Err(error);
        }
        Ok(object([("instance", instance.to_json())]))
    }
    pub fn checkout(&self, project_id: &str, input: &Json) -> Result<Json> {
        self.config.lock().unwrap().project(project_id)?;
        let branch = input.required("branch")?;
        let commit = input.str("commit").filter(|s| !s.is_empty());
        let lock = self.lock_for(project_id);
        let _guard = lock.lock().unwrap();
        let primary = self
            .config
            .lock()
            .unwrap()
            .instances
            .iter()
            .find(|i| i.project_id == project_id && i.primary)
            .cloned()
            .ok_or("Версия не найдена")?;
        let path = self.instance_path(&primary)?;
        let auth = AskPass::new(&self.data_dir, &self.token())?;
        if git::is_dirty(&auth, &path)? {
            return Err("Сначала сохраните локальные изменения. Переключение ветки не перезапишет вашу работу.".into());
        }
        self.stop(&primary.id, "manual", false)?;
        for _ in 0..100 {
            if !self.runtime(&primary.id).status.active() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        if self.runtime(&primary.id).status.active() {
            return Err("Дождитесь остановки сервера".into());
        }
        let hash = git::checkout(&auth, &path, &branch, commit)?;
        let mut config = self.config.lock().unwrap();
        if let Some(project) = config.projects.iter_mut().find(|p| p.id == project_id) {
            project.branch = branch.clone();
        }
        if let Some(instance) = config.instances.iter_mut().find(|i| i.id == primary.id) {
            instance.branch = branch.clone();
            instance.base_commit = hash;
            instance.auto_update = commit.is_none();
        }
        config.save()?;
        Ok(object([(
            "message",
            "Ветка основной версии переключена".into(),
        )]))
    }
    pub fn sync_async(&self, project_id: Option<String>) -> Result<Json> {
        if self
            .sync_busy
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Ok(object([("message", "Синхронизация уже идёт".into())]));
        }
        *self.sync_info.lock().unwrap() = object([
            ("status", "running".into()),
            ("message", "Проверка GitHub…".into()),
            ("lastAt", now().into()),
        ]);
        let app = self.shared();
        let result = std::thread::Builder::new()
            .name("github-sync".into())
            .spawn(move || {
                let result = app.sync_all(project_id);
                let (status, message) = match &result {
                    Ok(message) => ("idle", message.clone()),
                    Err(error) => ("error", error.clone()),
                };
                *app.sync_info.lock().unwrap() = object([
                    ("status", status.into()),
                    ("message", redact(&message, &app.token()).into()),
                    ("lastAt", now().into()),
                ]);
                app.sync_busy.store(false, Ordering::SeqCst);
                app.next_sync.store(
                    now() + app.config.lock().unwrap().settings.sync_minutes * 60,
                    Ordering::SeqCst,
                );
            });
        if let Err(error) = result {
            self.sync_busy.store(false, Ordering::SeqCst);
            return Err(error.to_string());
        }
        Ok(object([("message", "Синхронизация запущена".into())]))
    }
    fn sync_all(&self, project_id: Option<String>) -> Result<String> {
        let settings = self.config.lock().unwrap().settings.clone();
        let mut imported = 0;
        let mut errors = Vec::new();
        if project_id.is_none() && settings.auto_import && !self.token().is_empty() {
            match git::list_repositories(&self.token(), &self.data_dir, &settings.github_owner) {
                Ok(repos) => {
                    for repo in repos {
                        if self.shutting_down.load(Ordering::Relaxed) {
                            break;
                        }
                        if settings.private_only && !repo.private {
                            continue;
                        }
                        if let Ok(repo) = git::normalize_repo(&repo.full_name) {
                            let config = self.config.lock().unwrap();
                            if config.projects.iter().any(|p| {
                                p.repo
                                    .as_ref()
                                    .is_some_and(|r| r.eq_ignore_ascii_case(&repo))
                            }) || config
                                .dismissed_repos
                                .iter()
                                .any(|r| r.eq_ignore_ascii_case(&repo))
                            {
                                continue;
                            }
                            drop(config);
                            if !self.importing.lock().unwrap().insert(repo.to_lowercase()) {
                                continue;
                            }
                            *self.sync_info.lock().unwrap() = object([
                                ("status", "running".into()),
                                ("message", format!("Импорт {repo}…").into()),
                                ("lastAt", now().into()),
                            ]);
                            let result = self.clone_project(&repo, None, "");
                            self.importing.lock().unwrap().remove(&repo.to_lowercase());
                            match result {
                                Ok(_) => imported += 1,
                                Err(error) => errors.push(format!("{repo}: {error}")),
                            }
                        }
                    }
                }
                Err(error) => errors.push(error),
            }
        }
        let projects: Vec<Project> = {
            let config = self.config.lock().unwrap();
            match project_id {
                Some(id) => vec![config.project(&id)?],
                None => config.projects.clone(),
            }
        };
        let mut updated = 0;
        for project in projects {
            if self.shutting_down.load(Ordering::Relaxed) {
                break;
            }
            if project.repo.is_none() || !project.auto_sync {
                continue;
            }
            *self.sync_info.lock().unwrap() = object([
                ("status", "running".into()),
                ("message", format!("Обновление {}…", project.name).into()),
                ("lastAt", now().into()),
            ]);
            match self.sync_project(&project, settings.auto_update) {
                Ok(changes) => updated += changes,
                Err(error) => {
                    errors.push(format!("{}: {error}", project.name));
                    let mut config = self.config.lock().unwrap();
                    if let Some(p) = config.projects.iter_mut().find(|p| p.id == project.id) {
                        p.sync_error = Some(redact(&error, &self.token()));
                    }
                    let _ = config.save();
                }
            }
        }
        if !errors.is_empty() {
            return Err(format!(
                "Импортировано: {imported}. Обновлено: {updated}. {}",
                errors.join(" · ").chars().take(1600).collect::<String>()
            ));
        }
        Ok(if imported + updated == 0 {
            "Всё актуально".into()
        } else {
            format!("Импортировано: {imported} · обновлено версий: {updated}")
        })
    }
    fn sync_project(&self, project: &Project, auto_update: bool) -> Result<usize> {
        let lock = self.lock_for(&project.id);
        let _guard = lock.lock().unwrap();
        let path = self.primary_path(project)?;
        let auth = AskPass::new(&self.data_dir, &self.token())?;
        auth.run(&path, &["fetch", "--prune", "--quiet", "origin"], 180)?;
        let instances: Vec<Instance> = self
            .config
            .lock()
            .unwrap()
            .instances
            .iter()
            .filter(|i| i.project_id == project.id)
            .cloned()
            .collect();
        let mut changed = 0;
        let mut messages: Vec<String> = Vec::new();
        for instance in instances {
            if !auto_update || !instance.auto_update || self.runtime(&instance.id).status.active() {
                continue;
            }
            let path = self.instance_path(&instance)?;
            if git::current_branch(&auth, &path).unwrap_or_default() != instance.branch
                || git::is_dirty(&auth, &path)?
            {
                continue;
            }
            let before = git::head(&auth, &path)?;
            let reference = format!("refs/remotes/origin/{}", instance.branch);
            let remote = auth
                .run(&path, &["rev-parse", "--verify", &reference], 20)?
                .trim()
                .to_owned();
            if before == remote {
                continue;
            }
            if !auth
                .command(&path)
                .args(["merge-base", "--is-ancestor", &before, &remote])
                .output()
                .map_err(|e| e.to_string())?
                .status
                .success()
            {
                messages.push("история расходится".into());
                continue;
            }
            auth.run(&path, &["merge", "--ff-only", &reference], 120)?;
            changed += 1;
            let mut config = self.config.lock().unwrap();
            if let Some(i) = config.instances.iter_mut().find(|i| i.id == instance.id) {
                i.base_commit = remote;
            }
        }
        let mut config = self.config.lock().unwrap();
        if let Some(p) = config.projects.iter_mut().find(|p| p.id == project.id) {
            p.last_sync = Some(now());
            p.sync_error = if messages.is_empty() {
                None
            } else {
                Some(messages.join("; "))
            };
        }
        config.save()?;
        Ok(changed)
    }
    pub fn instance_details(&self, id: &str) -> Result<Json> {
        let instance = self.config.lock().unwrap().instance(id)?;
        let path = self.instance_path(&instance)?;
        let plan = detect(&path, &self.data_dir.join("shared"), id).ok();
        let auth = AskPass::new(&self.data_dir, "")?;
        Ok(object([
            ("instance", instance.to_json()),
            ("runtime", self.runtime(id).to_json(true)),
            ("plan", plan.map(|p| p.to_json()).unwrap_or(Json::Null)),
            ("path", path.to_string_lossy().into_owned().into()),
            ("commit", git::head(&auth, &path).unwrap_or_default().into()),
            ("dirty", git::is_dirty(&auth, &path).unwrap_or(false).into()),
        ]))
    }
    pub fn reveal(&self, id: &str) -> Result<Json> {
        let instance = self.config.lock().unwrap().instance(id)?;
        open_folder(&self.instance_path(&instance)?)?;
        Ok(object([("message", "Папка открыта".into())]))
    }
    pub fn set_visible(&self, input: &Json) -> Result<Json> {
        let ids: Vec<String> = input
            .get("ids")
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str())
                    .filter(|id| valid_id(id))
                    .take(24)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let known = self.config.lock().unwrap();
        let ids: Vec<String> = ids
            .into_iter()
            .filter(|id| known.instances.iter().any(|i| i.id == *id))
            .collect();
        drop(known);
        let mut visible = self.visible.lock().unwrap();
        visible.retain(|_, time| now().saturating_sub(*time) < 20);
        for id in &ids {
            visible.insert(id.clone(), now());
        }
        drop(visible);
        self.auto_preview(&ids);
        for id in &ids {
            if self.runtime(id).status == Status::Running {
                self.touch(id);
            }
        }
        Ok(object([("ok", true.into())]))
    }
    pub fn background_tick(&self) {
        if self.shutting_down.load(Ordering::Relaxed) {
            return;
        }
        let idle = self.config.lock().unwrap().settings.idle_minutes * 60;
        let inactive: Vec<String> = self
            .runtimes
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, r)| {
                r.status == Status::Running && now().saturating_sub(r.last_access) > idle
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in inactive {
            let _ = self.stop(&id, "idle", false);
        }
        if now() >= self.next_sync.load(Ordering::SeqCst) && !self.token().is_empty() {
            let _ = self.sync_async(None);
        }
    }
}

impl Json {
    pub fn set(&mut self, key: &str, value: Json) {
        if let Json::Object(map) = self {
            map.insert(key.to_owned(), value);
        }
    }
}
