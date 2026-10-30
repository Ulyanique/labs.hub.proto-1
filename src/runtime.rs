use crate::app::App;
use crate::detect::{detect, link_shared_modules, Plan};
use crate::json::{object, Json};
use crate::model::Instance;
use crate::process::spawn_logged;
use crate::util::{kill_tree, now, redact, sha256, Result};
use std::collections::{BTreeMap, VecDeque};
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::process::Child;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    Stopped,
    Installing,
    Starting,
    Running,
    Stopping,
    Error,
}
impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stopped => "stopped",
            Self::Installing => "installing",
            Self::Starting => "starting",
            Self::Running => "running",
            Self::Stopping => "stopping",
            Self::Error => "error",
        }
    }
    pub fn busy(self) -> bool {
        matches!(self, Self::Installing | Self::Starting | Self::Stopping)
    }
    pub fn active(self) -> bool {
        self.busy() || self == Self::Running
    }
}

pub struct ProcessControl {
    pub child: Mutex<Option<Child>>,
    pub cancelled: AtomicBool,
}
#[derive(Clone)]
pub struct Runtime {
    pub status: Status,
    pub port: Option<u16>,
    pub pid: Option<u32>,
    pub message: String,
    pub command: String,
    pub shared: bool,
    pub is_static: bool,
    pub started_at: u64,
    pub last_access: u64,
    pub stop_reason: String,
    pub restart: bool,
    pub generation: u64,
    pub control: Option<Arc<ProcessControl>>,
    pub logs: Arc<Mutex<VecDeque<Json>>>,
}
impl Default for Runtime {
    fn default() -> Self {
        Self {
            status: Status::Stopped,
            port: None,
            pid: None,
            message: String::new(),
            command: String::new(),
            shared: false,
            is_static: false,
            started_at: 0,
            last_access: 0,
            stop_reason: String::new(),
            restart: false,
            generation: 0,
            control: None,
            logs: Arc::new(Mutex::new(VecDeque::new())),
        }
    }
}
impl Runtime {
    pub fn to_json(&self, include_logs: bool) -> Json {
        let logs = self.logs.lock().unwrap();
        object([
            ("status", self.status.as_str().into()),
            ("port", self.port.into()),
            ("pid", self.pid.into()),
            ("message", self.message.clone().into()),
            ("command", self.command.clone().into()),
            ("shared", self.shared.into()),
            ("static", self.is_static.into()),
            ("startedAt", self.started_at.into()),
            ("lastAccess", self.last_access.into()),
            ("stopReason", self.stop_reason.clone().into()),
            (
                "logs",
                if include_logs {
                    Json::Array(logs.iter().cloned().collect())
                } else {
                    Json::Array(logs.iter().rev().take(5).cloned().rev().collect())
                },
            ),
        ])
    }
}

impl App {
    pub fn runtime(&self, id: &str) -> Runtime {
        self.runtimes
            .lock()
            .unwrap()
            .get(id)
            .cloned()
            .unwrap_or_default()
    }
    pub fn active_count(&self) -> usize {
        self.runtimes
            .lock()
            .unwrap()
            .values()
            .filter(|r| r.status.active())
            .count()
    }
    pub fn log(&self, id: &str, line: &str) {
        if line.trim().is_empty() {
            return;
        }
        let line = redact(line, &self.token())
            .chars()
            .take(16_384)
            .collect::<String>();
        let runtime = self.runtime(id);
        let entry = object([("time", now().into()), ("text", line.clone().into())]);
        runtime.logs.lock().unwrap().push_back(entry);
        if runtime.logs.lock().unwrap().len() > 600 {
            runtime.logs.lock().unwrap().pop_front();
        }
        let path = self.data_dir.join("logs").join(format!("{id}.log"));
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if fs::metadata(&path)
            .map(|m| m.len() > 5 * 1024 * 1024)
            .unwrap_or(false)
        {
            let _ = fs::rename(&path, path.with_extension("log.1"));
        }
        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(file, "{line}");
        }
    }
    fn set_message(&self, id: &str, status: Status, message: &str) {
        let mut runtimes = self.runtimes.lock().unwrap();
        let runtime = runtimes.entry(id.to_owned()).or_default();
        runtime.status = status;
        runtime.message = redact(message, &self.token());
        if status == Status::Error {
            runtime.port = None;
            runtime.pid = None;
        }
    }
    pub fn start(&self, id: &str, automatic: bool) -> Result<()> {
        let instance = self.config.lock().unwrap().instance(id)?;
        let path = self.instance_path(&instance)?;
        let max_running = self.config.lock().unwrap().settings.max_running;
        {
            let mut runtimes = self.runtimes.lock().unwrap();
            let active = runtimes.values().filter(|r| r.status.active()).count();
            let current = runtimes.entry(id.to_owned()).or_default();
            if current.status.active() {
                if current.status == Status::Running {
                    current.last_access = now();
                }
                return Ok(());
            }
            if self.shutting_down.load(Ordering::Relaxed) {
                return Err("Хаб завершает работу".into());
            }
            if active >= max_running {
                if automatic {
                    return Ok(());
                }
                return Err("Достигнут лимит одновременно запущенных проектов. Остановите один проект или увеличьте лимит в настройках.".into());
            }
            current.status = Status::Installing;
            current.message = "Подготовка проекта…".into();
            current.stop_reason.clear();
            current.restart = false;
            current.port = None;
            current.pid = None;
            current.started_at = now();
            current.last_access = now();
            current.generation += 1;
            current.control = Some(Arc::new(ProcessControl {
                child: Mutex::new(None),
                cancelled: AtomicBool::new(false),
            }));
        }
        let app = self.shared();
        let id = id.to_owned();
        let error_id = id.clone();
        std::thread::Builder::new()
            .name(format!("run-{id}"))
            .spawn(move || {
                let result = app.run_instance(&id, &instance, &path);
                app.finish_instance(&id, result);
            })
            .map_err(|e| {
                self.set_message(&error_id, Status::Error, &e.to_string());
                e.to_string()
            })?;
        Ok(())
    }
    pub fn stop(&self, id: &str, reason: &str, restart: bool) -> Result<()> {
        let control = {
            let mut runtimes = self.runtimes.lock().unwrap();
            let runtime = runtimes.entry(id.to_owned()).or_default();
            runtime.restart = restart;
            runtime.stop_reason = reason.into();
            if runtime.status == Status::Stopped || runtime.status == Status::Error {
                runtime.port = None;
                runtime.pid = None;
                runtime.control = None;
                return Ok(());
            }
            if runtime.status == Status::Stopping {
                return Ok(());
            }
            let control = runtime.control.clone();
            if let Some(control) = &control {
                control.cancelled.store(true, Ordering::SeqCst);
            }
            runtime.status = Status::Stopping;
            runtime.message = "Остановка…".into();
            if runtime.is_static {
                runtime.status = Status::Stopped;
                runtime.port = None;
                runtime.control = None;
                runtime.message = "Остановлен".into();
            }
            control
        };
        if let Some(control) = control {
            std::thread::spawn(move || {
                if let Some(child) = control.child.lock().unwrap().as_mut() {
                    kill_tree(child);
                }
            });
        }
        Ok(())
    }
    fn finish_instance(&self, id: &str, result: Result<()>) {
        let (restart, generation) = {
            let mut runtimes = self.runtimes.lock().unwrap();
            let runtime = runtimes.entry(id.to_owned()).or_default();
            runtime.control = None;
            runtime.port = None;
            runtime.pid = None;
            let cancelled = runtime.stop_reason == "manual"
                || runtime.stop_reason == "idle"
                || runtime.stop_reason == "shutdown"
                || runtime.stop_reason == "restart"
                || runtime.stop_reason == "delete";
            match result {
                Ok(()) => {
                    runtime.status = Status::Stopped;
                    runtime.message = if runtime.stop_reason == "idle" {
                        "Остановлен после простоя".into()
                    } else {
                        "Остановлен".into()
                    };
                }
                Err(_) if cancelled => {
                    runtime.status = Status::Stopped;
                    runtime.message = "Остановлен".into();
                }
                Err(error) => {
                    runtime.status = Status::Error;
                    runtime.message = error;
                }
            }
            if self.shutting_down.load(Ordering::Relaxed) {
                runtime.restart = false;
            }
            (runtime.restart, runtime.generation)
        };
        if restart {
            let mut runtimes = self.runtimes.lock().unwrap();
            if let Some(runtime) = runtimes.get_mut(id) {
                if runtime.generation == generation {
                    runtime.restart = false;
                    drop(runtimes);
                    let _ = self.start(id, false);
                }
            }
        }
    }
    fn run_instance(&self, id: &str, instance: &Instance, path: &Path) -> Result<()> {
        let control = self.runtime(id).control.ok_or("Запуск отменён")?;
        let plan = detect(path, &self.data_dir.join("shared"), id)?;
        let project = self.config.lock().unwrap().project(&instance.project_id)?;
        let mut env: BTreeMap<String, String> = plan.env.clone();
        env.insert("HUB_PROJECT_ID".into(), project.id.clone());
        env.insert("HUB_INSTANCE_ID".into(), id.into());
        env.insert("LABS_BASE_PATH".into(), format!("/preview/{id}/"));
        env.insert("HOST".into(), "0.0.0.0".into());
        env.insert("BROWSER".into(), "none".into());
        env.insert("FORCE_COLOR".into(), "0".into());
        env.insert("NO_COLOR".into(), "1".into());
        if plan.language == "Rust" {
            env.insert(
                "CARGO_TARGET_DIR".into(),
                self.data_dir
                    .join("shared/cargo-target")
                    .join(&project.id)
                    .to_string_lossy()
                    .into_owned(),
            );
        }
        if let Some(install) = &plan.install {
            self.set_message(id, Status::Installing, "Проверка общих зависимостей…");
            self.log(id, &format!("→ {install}"));
            let dependency_lock = plan
                .node_cache
                .as_ref()
                .map(|cache| self.dependency_lock(&cache.to_string_lossy()));
            let _dependency_guard = dependency_lock
                .as_ref()
                .map(|lock| lock.lock().unwrap_or_else(|e| e.into_inner()));
            self.install_dependencies(id, path, &plan, &env, &control)?;
        }
        if control.cancelled.load(Ordering::SeqCst) {
            return Err("Запуск отменён".into());
        }
        let Some(run) = &plan.run else {
            let mut runtimes = self.runtimes.lock().unwrap();
            let runtime = runtimes.get_mut(id).ok_or("Версия удалена")?;
            runtime.status = Status::Running;
            runtime.is_static = true;
            runtime.shared = false;
            runtime.command = "Встроенный статический сервер Rust".into();
            runtime.message = "Статический сайт · без установки зависимостей".into();
            drop(runtimes);
            while !control.cancelled.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(200));
            }
            return Ok(());
        };
        let port = self.allocate_port()?;
        let run = run
            .replace("{port}", &port.to_string())
            .replace("{base}", &format!("/preview/{id}/"));
        for value in env.values_mut() {
            *value = value.replace("{port}", &port.to_string());
        }
        env.insert("PORT".into(), port.to_string());
        env.insert("HUB_PORT".into(), port.to_string());
        {
            let mut runtimes = self.runtimes.lock().unwrap();
            let runtime = runtimes.get_mut(id).ok_or("Версия удалена")?;
            runtime.status = Status::Starting;
            runtime.port = Some(port);
            runtime.command = run.clone();
            runtime.shared = plan.node_cache.is_some();
            runtime.message = "Запуск сервера…".into();
        }
        self.log(id, &format!("→ {run}"));
        let mut child = spawn_logged(
            &run,
            path,
            &env.iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect::<Vec<_>>(),
        )?;
        let pid = child.id();
        if let Some(stdout) = child.stdout.take() {
            pipe_logs(self.shared(), id, stdout);
        }
        if let Some(stderr) = child.stderr.take() {
            pipe_logs(self.shared(), id, stderr);
        }
        *control.child.lock().unwrap() = Some(child);
        if control.cancelled.load(Ordering::SeqCst) {
            if let Some(child) = control.child.lock().unwrap().as_mut() {
                kill_tree(child);
            }
            return Err("Запуск отменён".into());
        }
        self.runtimes
            .lock()
            .unwrap()
            .get_mut(id)
            .ok_or("Версия удалена")?
            .pid = Some(pid);
        let started = Instant::now();
        let address = SocketAddr::from(([127, 0, 0, 1], port));
        let mut ready = false;
        loop {
            if control.cancelled.load(Ordering::SeqCst) {
                if let Some(child) = control.child.lock().unwrap().as_mut() {
                    kill_tree(child);
                }
                return Err("Остановлен".into());
            }
            if let Some(status) = control
                .child
                .lock()
                .unwrap()
                .as_mut()
                .ok_or("Процесс потерян")?
                .try_wait()
                .map_err(|e| e.to_string())?
            {
                return Err(format!("Сервер завершился (код {status}). Откройте журнал. Возможно, нужна команда запуска в labs.hub.json или другой порт."));
            }
            if !ready && TcpStream::connect_timeout(&address, Duration::from_millis(180)).is_ok() {
                ready = true;
                let mut runtimes = self.runtimes.lock().unwrap();
                let runtime = runtimes.get_mut(id).ok_or("Версия удалена")?;
                runtime.status = Status::Running;
                runtime.message = "Сервер готов".into();
                runtime.last_access = now();
                drop(runtimes);
                self.log(id, &format!("✓ Превью готово: /preview/{id}/"));
            }
            if !ready && started.elapsed() > Duration::from_secs(180) {
                if let Some(child) = control.child.lock().unwrap().as_mut() {
                    kill_tree(child);
                }
                return Err("Сервер не открыл порт за 180 секунд. Проверьте журнал и поддержку переменной PORT.".into());
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }
    fn install_dependencies(
        &self,
        id: &str,
        path: &Path,
        plan: &Plan,
        env: &BTreeMap<String, String>,
        control: &Arc<ProcessControl>,
    ) -> Result<()> {
        let install = plan.install.as_ref().ok_or("Нет команды установки")?;
        let mut fingerprint = String::new();
        let marker = if let Some(cache) = &plan.node_cache {
            cache.join(".labs-complete")
        } else if plan.language == "Node.js" {
            fingerprint = sha256(
                &(fs::read(path.join("package.json"))
                    .unwrap_or_default()
                    .into_iter()
                    .chain(fs::read(path.join("package-lock.json")).unwrap_or_default())
                    .collect::<Vec<_>>()),
            );
            path.join("node_modules/.labs-hub-deps")
        } else if plan.language == "Python" {
            fingerprint = sha256(
                &(fs::read(path.join("requirements.txt"))
                    .unwrap_or_default()
                    .into_iter()
                    .chain(fs::read(path.join("pyproject.toml")).unwrap_or_default())
                    .collect::<Vec<_>>()),
            );
            path.join(".venv/.labs-hub-deps")
        } else {
            path.join(".labs-hub-install")
        };
        if plan.node_cache.is_none() {
            let mut material = install.as_bytes().to_vec();
            for file in [
                "package.json",
                "package-lock.json",
                "pnpm-lock.yaml",
                "yarn.lock",
                "bun.lock",
                "requirements.txt",
                "pyproject.toml",
            ] {
                if let Ok(bytes) = fs::read(path.join(file)) {
                    material.extend_from_slice(&bytes);
                }
            }
            fingerprint = sha256(&material);
        }
        let artifacts_ready = if let Some(cache) = &plan.node_cache {
            cache.join("node_modules").is_dir()
        } else if plan.language == "Python" {
            path.join(if cfg!(windows) {
                ".venv/Scripts/python.exe"
            } else {
                ".venv/bin/python"
            })
            .exists()
        } else {
            true
        };
        if marker.exists()
            && artifacts_ready
            && (fingerprint.is_empty()
                || fs::read_to_string(&marker).unwrap_or_default() == fingerprint)
        {
            if let Some(cache) = &plan.node_cache {
                link_shared_modules(path, cache)?;
            }
            self.log(id, "✓ Зависимости уже готовы — общее хранилище");
            return Ok(());
        }
        if control.cancelled.load(Ordering::SeqCst) {
            return Err("Установка отменена".into());
        }
        self.set_message(
            id,
            Status::Installing,
            if plan.node_cache.is_some() {
                "Установка в общее хранилище…"
            } else {
                "Установка зависимостей…"
            },
        );
        let cwd = plan.node_cache.as_deref().unwrap_or(path);
        let mut child = spawn_logged(
            install,
            cwd,
            &env.iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect::<Vec<_>>(),
        )?;
        if let Some(stdout) = child.stdout.take() {
            pipe_logs(self.shared(), id, stdout);
        }
        if let Some(stderr) = child.stderr.take() {
            pipe_logs(self.shared(), id, stderr);
        }
        *control.child.lock().unwrap() = Some(child);
        if control.cancelled.load(Ordering::SeqCst) {
            if let Some(child) = control.child.lock().unwrap().as_mut() {
                kill_tree(child);
            }
            return Err("Установка отменена".into());
        }
        let started = Instant::now();
        let status = loop {
            if control.cancelled.load(Ordering::SeqCst) {
                if let Some(child) = control.child.lock().unwrap().as_mut() {
                    kill_tree(child);
                }
                return Err("Установка отменена".into());
            }
            if let Some(status) = control
                .child
                .lock()
                .unwrap()
                .as_mut()
                .ok_or("Процесс потерян")?
                .try_wait()
                .map_err(|e| e.to_string())?
            {
                break status;
            }
            if started.elapsed() > Duration::from_secs(900) {
                if let Some(child) = control.child.lock().unwrap().as_mut() {
                    kill_tree(child);
                }
                return Err(
                    "Установка зависимостей превысила 15 минут. Подробности в журнале.".into(),
                );
            }
            std::thread::sleep(Duration::from_millis(150));
        };
        *control.child.lock().unwrap() = None;
        if !status.success() {
            return Err(format!(
                "Установка зависимостей завершилась с кодом {status}. Откройте журнал."
            ));
        }
        if let Some(cache) = &plan.node_cache {
            link_shared_modules(path, cache)?;
        }
        if let Some(parent) = marker.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::write(marker, fingerprint).map_err(|e| e.to_string())?;
        Ok(())
    }
    fn allocate_port(&self) -> Result<u16> {
        let occupied: Vec<u16> = self
            .runtimes
            .lock()
            .unwrap()
            .values()
            .filter_map(|r| r.port)
            .collect();
        for port in 5100..5999 {
            if occupied.contains(&port) {
                continue;
            }
            if std::net::TcpListener::bind(("0.0.0.0", port)).is_ok() {
                return Ok(port);
            }
        }
        Err("Нет свободного порта в диапазоне 5100–5998".into())
    }
    pub fn touch(&self, id: &str) {
        let mut runtimes = self.runtimes.lock().unwrap();
        if let Some(runtime) = runtimes.get_mut(id) {
            if now().saturating_sub(runtime.last_access) >= 5 {
                runtime.last_access = now();
            }
        }
    }
    pub fn auto_preview(&self, ids: &[String]) {
        if !self.config.lock().unwrap().settings.auto_preview {
            return;
        }
        for id in ids.iter().take(24) {
            let runtime = self.runtime(id);
            if runtime.status.active()
                || !runtime.stop_reason.is_empty()
                || runtime.status == Status::Error
            {
                continue;
            }
            if self.active_count() >= self.config.lock().unwrap().settings.max_running {
                break;
            }
            let _ = self.start(id, true);
        }
    }
    pub fn shutdown(&self) {
        self.shutting_down.store(true, Ordering::SeqCst);
        let ids: Vec<String> = self
            .runtimes
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, r)| r.status.active())
            .map(|(id, _)| id.clone())
            .collect();
        let controls: Vec<Arc<ProcessControl>> = self
            .runtimes
            .lock()
            .unwrap()
            .values()
            .filter_map(|r| r.control.clone())
            .collect();
        for id in ids {
            let _ = self.stop(&id, "shutdown", false);
        }
        for control in controls {
            control.cancelled.store(true, Ordering::SeqCst);
            if let Some(child) = control.child.lock().unwrap().as_mut() {
                kill_tree(child);
            }
        }
        // Reap children and let log workers flush. Do not delete project files.
        for _ in 0..30 {
            if self.active_count() == 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

fn pipe_logs(app: Arc<App>, id: &str, reader: impl Read + Send + 'static) {
    let id = id.to_owned();
    std::thread::spawn(move || {
        let mut reader = reader;
        let mut buffer = [0u8; 8192];
        let mut line = Vec::with_capacity(1024);
        let mut truncated = false;
        loop {
            let count = match reader.read(&mut buffer) {
                Ok(0) => break,
                Ok(count) => count,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            };
            for byte in &buffer[..count] {
                if *byte == b'\n' {
                    if truncated {
                        line.extend_from_slice(b" ... [line truncated]");
                    }
                    app.log(&id, &String::from_utf8_lossy(&line));
                    line.clear();
                    truncated = false;
                } else if line.len() < 16_384 {
                    line.push(*byte);
                } else {
                    truncated = true;
                }
            }
        }
        if !line.is_empty() {
            app.log(&id, &String::from_utf8_lossy(&line));
        }
    });
}
