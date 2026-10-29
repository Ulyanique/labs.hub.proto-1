use crate::json::{object, Json};
use crate::util::{quote, sha256, Result};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Plan {
    pub language: String,
    pub install: Option<String>,
    pub run: Option<String>,
    pub env: BTreeMap<String, String>,
    pub ready_path: String,
    pub node_cache: Option<PathBuf>,
}
impl Plan {
    pub fn static_site() -> Self {
        Self {
            language: "HTML / JS".into(),
            install: None,
            run: None,
            env: BTreeMap::new(),
            ready_path: "/".into(),
            node_cache: None,
        }
    }
    pub fn is_static(&self) -> bool {
        self.run.is_none()
    }
    pub fn to_json(&self) -> Json {
        object([
            ("language", self.language.clone().into()),
            ("install", self.install.clone().into()),
            ("run", self.run.clone().into()),
            ("static", self.is_static().into()),
            ("sharedDependencies", self.node_cache.is_some().into()),
        ])
    }
}

pub fn language(path: &Path) -> String {
    let exists = |name: &str| path.join(name).exists();
    if exists("package.json") {
        return "Node.js".into();
    }
    if exists("deno.json") || exists("deno.jsonc") {
        return "Deno".into();
    }
    if exists("Cargo.toml") {
        return "Rust".into();
    }
    if exists("go.mod") {
        return "Go".into();
    }
    if exists("pyproject.toml")
        || exists("requirements.txt")
        || exists("app.py")
        || exists("main.py")
    {
        return "Python".into();
    }
    if exists("Gemfile") {
        return "Ruby".into();
    }
    if exists("composer.json") {
        return "PHP".into();
    }
    if exists("pom.xml") {
        return "Java".into();
    }
    if exists("build.gradle") || exists("build.gradle.kts") {
        return "JVM".into();
    }
    if fs::read_dir(path)
        .map(|entries| {
            entries.flatten().any(|entry| {
                entry
                    .path()
                    .extension()
                    .is_some_and(|ext| ext == "csproj" || ext == "fsproj")
            })
        })
        .unwrap_or(false)
    {
        return ".NET".into();
    }
    if exists("build.zig") {
        return "Zig".into();
    }
    if exists("Package.swift") {
        return "Swift".into();
    }
    if exists("pubspec.yaml") {
        return "Dart".into();
    }
    if exists("mix.exs") {
        return "Elixir".into();
    }
    if exists("index.php") {
        return "PHP".into();
    }
    if exists("index.html") {
        return "HTML / JS".into();
    }
    if exists("Makefile") {
        return "C / C++".into();
    }
    "Project".into()
}

fn read_manifest(path: &Path) -> Result<Json> {
    let file = path.join("labs.hub.json");
    if !file.exists() {
        return Ok(Json::Null);
    }
    let metadata = fs::metadata(&file).map_err(|e| e.to_string())?;
    if metadata.len() > 64 * 1024 {
        return Err("labs.hub.json больше 64 КБ".into());
    }
    let text = fs::read_to_string(file).map_err(|e| e.to_string())?;
    Json::parse(&text).map_err(|e| format!("Ошибка labs.hub.json: {e}"))
}

pub fn preview_file(path: &Path) -> Option<PathBuf> {
    let manifest = read_manifest(path).unwrap_or(Json::Null);
    let mut candidates: Vec<String> = manifest
        .str("preview")
        .map(|s| vec![s.to_owned()])
        .unwrap_or_default();
    candidates.extend(
        [
            ".labs/preview.png",
            ".labs/preview.jpg",
            ".labs/preview.webp",
            "preview.png",
            "preview.jpg",
            "preview.webp",
            "docs/preview.png",
            "docs/preview.jpg",
        ]
        .into_iter()
        .map(str::to_owned),
    );
    for candidate in candidates {
        let Ok(relative) = crate::util::relative_path(&candidate) else {
            continue;
        };
        let file = path.join(relative);
        if !file.is_file() {
            continue;
        }
        let extension = file
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if !["png", "jpg", "jpeg", "webp", "gif"].contains(&extension.as_str()) {
            continue;
        }
        if fs::metadata(&file)
            .map(|m| m.len() > 12 * 1024 * 1024)
            .unwrap_or(true)
        {
            continue;
        }
        if crate::util::canonical_inside(path, &file).is_ok() {
            return Some(file);
        }
    }
    None
}

pub fn detect(path: &Path, shared: &Path, instance_id: &str) -> Result<Plan> {
    let manifest = read_manifest(path)?;
    let mut plan = if manifest.str("run").is_some() {
        Plan::static_site()
    } else {
        detect_default(path, shared)?
    };
    if let Some(install) = manifest.str("install") {
        plan.install = if install.trim().is_empty() {
            None
        } else {
            Some(install.to_owned())
        };
        plan.node_cache = None;
    }
    if manifest.str("run").is_some() {
        let run = manifest.required("run")?;
        plan.run = Some(run);
        plan.node_cache = None;
    }
    if let Some(language) = manifest.str("language") {
        plan.language = language.chars().take(40).collect();
    }
    if let Some(env) = manifest.get("env").as_object() {
        for (key, value) in env {
            if key.is_empty()
                || key.len() > 100
                || key.contains('=')
                || key.contains('\0')
                || key.eq_ignore_ascii_case("PATH")
                || key.starts_with("LD_")
                || key.starts_with("DYLD_")
            {
                return Err(format!("Недопустимая переменная окружения: {key}"));
            }
            plan.env.insert(
                key.clone(),
                value
                    .as_str()
                    .ok_or("Значения env должны быть строками")?
                    .to_owned(),
            );
        }
    }
    if let Some(ready) = manifest.str("readyPath") {
        if !ready.starts_with('/') || ready.starts_with("//") || ready.len() > 1000 {
            return Err("readyPath должен быть относительным путём сайта, начиная с /".into());
        }
        plan.ready_path = ready.into();
    }
    for command in [plan.install.as_ref(), plan.run.as_ref()]
        .into_iter()
        .flatten()
    {
        if command.len() > 8192 || command.contains('\0') {
            return Err("Некорректная команда в labs.hub.json".into());
        }
    }
    let base = format!("/preview/{instance_id}/");
    if let Some(run) = &mut plan.run {
        *run = run.replace("{base}", &base);
    }
    for value in plan.env.values_mut() {
        *value = value.replace("{base}", &base);
    }
    Ok(plan)
}

fn detect_default(path: &Path, shared: &Path) -> Result<Plan> {
    let exists = |name: &str| path.join(name).is_file();
    if exists("package.json") {
        return node_plan(path, shared);
    }
    if exists("index.html") {
        return Ok(Plan::static_site());
    }
    let mut plan = Plan::static_site();
    plan.language = language(path);
    if exists("Cargo.toml") {
        plan.run = Some("cargo run".into());
    } else if exists("go.mod") {
        plan.run = Some("go run .".into());
        plan.env.insert(
            "GOMODCACHE".into(),
            shared.join("go/pkg/mod").to_string_lossy().into_owned(),
        );
        plan.env.insert(
            "GOCACHE".into(),
            shared.join("go/build").to_string_lossy().into_owned(),
        );
    } else if exists("deno.json") || exists("deno.jsonc") {
        let entry = ["main.ts", "server.ts", "mod.ts", "main.js"]
            .into_iter()
            .find(|name| exists(name));
        plan.run = Some(match entry {
            Some(entry) => format!("deno run --allow-net --allow-read --allow-env {entry}"),
            None => "deno task dev".into(),
        });
    } else if let Some(entry) = [
        "app.py",
        "main.py",
        "server.py",
        "run.py",
        "manage.py",
        "wsgi.py",
        "asgi.py",
        "bot.py",
    ]
    .into_iter()
    .find(|name| exists(name))
    {
        let python = if cfg!(windows) { "python" } else { "python3" };
        let venv_python = if cfg!(windows) {
            ".venv\\Scripts\\python.exe"
        } else {
            ".venv/bin/python"
        };
        let has_deps = exists("requirements.txt") || exists("pyproject.toml");
        let runner = if has_deps {
            quote(venv_python)
        } else {
            python.to_owned()
        };
        if has_deps {
            plan.install = Some(format!(
                "{python} -m venv .venv && {} -m pip install {}",
                quote(venv_python),
                if exists("requirements.txt") {
                    "-r requirements.txt".to_owned()
                } else {
                    "-e .".to_owned()
                }
            ));
        }
        let requirements = fs::read_to_string(path.join("requirements.txt"))
            .unwrap_or_default()
            .to_lowercase();
        let pyproject = fs::read_to_string(path.join("pyproject.toml"))
            .unwrap_or_default()
            .to_lowercase();
        let deps = format!("{requirements} {pyproject}");
        if entry == "manage.py" {
            plan.run = Some(format!("{runner} manage.py runserver 0.0.0.0:{{port}}"));
        } else if deps.contains("fastapi") || deps.contains("uvicorn") {
            plan.run = Some(format!(
                "{runner} -m uvicorn {}:app --host 0.0.0.0 --port {{port}}",
                entry.trim_end_matches(".py")
            ));
        } else if deps.contains("flask") {
            plan.run = Some(format!(
                "{runner} -m flask --app {entry} run --host 0.0.0.0 --port {{port}}"
            ));
        } else {
            plan.env.insert("PORT".into(), "{port}".into());
            plan.env.insert("HOST".into(), "0.0.0.0".into());
            plan.run = Some(format!("{runner} {entry}"));
        }
        plan.env.insert(
            "PIP_CACHE_DIR".into(),
            shared.join("pip").to_string_lossy().into_owned(),
        );
    } else if exists("pyproject.toml") || exists("requirements.txt") {
        return Err("Python-проект без точки входа. Добавьте run в labs.hub.json.".into());
    } else if exists("Gemfile") || exists("config/application.rb") {
        plan.language = "Ruby".into();
        if exists("Gemfile") {
            plan.install = Some("bundle install".into());
        }
        if exists("config/application.rb") || exists("bin/rails") {
            plan.run = Some("bundle exec rails server -b 0.0.0.0 -p {port}".into());
        } else if let Some(entry) = ["server.rb", "app.rb", "main.rb"]
            .into_iter()
            .find(|name| exists(name))
        {
            plan.run = Some(format!("bundle exec ruby {entry}"));
        } else {
            plan.run = Some("bundle exec ruby".into());
        }
    } else if exists("composer.json") || exists("index.php") {
        plan.language = "PHP".into();
        if exists("composer.json") {
            plan.install = Some("composer install --no-interaction".into());
        }
        let docroot = if path.join("public").is_dir() {
            " -t public"
        } else {
            ""
        };
        plan.run = Some(format!("php -S 0.0.0.0:{{port}}{docroot}"));
    } else if fs::read_dir(path)
        .map_err(|e| e.to_string())?
        .flatten()
        .any(|e| {
            e.path()
                .extension()
                .is_some_and(|ext| ext == "csproj" || ext == "fsproj" || ext == "sln")
        })
    {
        plan.language = ".NET".into();
        plan.run = Some("dotnet run --urls http://0.0.0.0:{port}".into());
    } else if exists("pom.xml") {
        plan.language = "Java".into();
        let mvn = if exists("mvnw") {
            if cfg!(windows) {
                "mvnw.cmd"
            } else {
                "./mvnw"
            }
        } else {
            "mvn"
        };
        plan.run = Some(format!("{mvn} spring-boot:run"));
        plan.env.insert("SERVER_PORT".into(), "{port}".into());
    } else if exists("build.gradle") || exists("build.gradle.kts") {
        plan.language = "JVM".into();
        let gradle = if cfg!(windows) {
            "gradlew.bat"
        } else {
            "./gradlew"
        };
        plan.run = Some(format!(
            "{} bootRun",
            if path.join(gradle).exists() {
                gradle
            } else {
                "gradle"
            }
        ));
        plan.env.insert("SERVER_PORT".into(), "{port}".into());
    } else if exists("build.zig") {
        plan.language = "Zig".into();
        plan.run = Some("zig build run".into());
    } else if exists("Package.swift") {
        plan.language = "Swift".into();
        plan.run = Some("swift run".into());
    } else if exists("pubspec.yaml") {
        plan.language = "Dart".into();
        plan.run = Some("dart run".into());
    } else if exists("mix.exs") {
        plan.language = "Elixir".into();
        let mix = fs::read_to_string(path.join("mix.exs")).unwrap_or_default();
        plan.install = Some("mix deps.get".into());
        plan.run = Some(if mix.contains(":phoenix") {
            "mix phx.server".into()
        } else {
            "mix run --no-halt".into()
        });
        plan.env.insert("PORT".into(), "{port}".into());
    } else if exists("Makefile") {
        let makefile = fs::read_to_string(path.join("Makefile")).unwrap_or_default();
        if makefile.lines().any(|line| line.starts_with("run:")) {
            plan.run = Some("make run".into());
        } else if makefile.lines().any(|line| line.starts_with("serve:")) {
            plan.run = Some("make serve".into());
        } else {
            return Err("В Makefile нет цели run или serve. Добавьте run в labs.hub.json.".into());
        }
    } else if has_web_entry(path) {
        return Ok(Plan::static_site());
    } else {
        return Err(
            "Не удалось определить команду запуска. Добавьте labs.hub.json с полями install и run."
                .into(),
        );
    }
    Ok(plan)
}

fn has_web_entry(path: &Path) -> bool {
    fs::read_dir(path)
        .map(|entries| {
            entries.flatten().any(|entry| {
                entry
                    .path()
                    .extension()
                    .is_some_and(|ext| ext == "html" || ext == "htm")
            })
        })
        .unwrap_or(false)
}

fn node_exec(manager: &str, tool: &str) -> String {
    match manager {
        "pnpm" => format!("pnpm exec {tool}"),
        "yarn" => format!("yarn {tool}"),
        "bun" => format!("bunx {tool}"),
        _ => format!("npx --yes {tool}"),
    }
}

fn node_plan(path: &Path, shared: &Path) -> Result<Plan> {
    let bytes = fs::read(path.join("package.json")).map_err(|e| e.to_string())?;
    if bytes.len() > 2 * 1024 * 1024 {
        return Err("package.json слишком большой".into());
    }
    let package = Json::parse(&String::from_utf8_lossy(&bytes))
        .map_err(|e| format!("Ошибка package.json: {e}"))?;
    let mut plan = Plan::static_site();
    plan.language = "Node.js".into();
    let scripts = package.get("scripts");
    let dependencies = package.get("dependencies").to_string()
        + package.get("devDependencies").to_string().as_str();
    let manager = package
        .str("packageManager")
        .and_then(|s| s.split('@').next())
        .unwrap_or_else(|| {
            if path.join("pnpm-lock.yaml").exists() {
                "pnpm"
            } else if path.join("yarn.lock").exists() {
                "yarn"
            } else if path.join("bun.lock").exists() || path.join("bun.lockb").exists() {
                "bun"
            } else {
                "npm"
            }
        });
    if !["npm", "pnpm", "yarn", "bun"].contains(&manager) {
        return Err(format!(
            "Неизвестный package manager: {manager}. Укажите команды в labs.hub.json."
        ));
    }
    let lock_name = match manager {
        "pnpm" => "pnpm-lock.yaml",
        "yarn" => "yarn.lock",
        "bun" => {
            if path.join("bun.lock").exists() {
                "bun.lock"
            } else {
                "bun.lockb"
            }
        }
        _ => "package-lock.json",
    };
    let has_lock = path.join(lock_name).exists();
    let mut install = match manager {
        "npm" => if has_lock {
            "npm ci --no-audit --no-fund"
        } else {
            "npm install --no-audit --no-fund"
        }
        .to_owned(),
        "pnpm" => format!(
            "pnpm install --store-dir {} {}",
            quote(&shared.join("pnpm-store").to_string_lossy()),
            if has_lock { "--frozen-lockfile" } else { "" }
        ),
        "yarn" => format!(
            "yarn install {}",
            if has_lock {
                if package
                    .str("packageManager")
                    .is_some_and(|s| s.starts_with("yarn@") && !s.starts_with("yarn@1"))
                {
                    "--immutable"
                } else {
                    "--frozen-lockfile"
                }
            } else {
                ""
            }
        ),
        "bun" => {
            if has_lock {
                "bun install --frozen-lockfile".into()
            } else {
                "bun install".into()
            }
        }
        _ => unreachable!(),
    };
    let script = [
        "dev", "start", "serve", "preview", "develop", "server", "watch",
    ]
    .into_iter()
    .find(|name| scripts.str(name).is_some())
    .unwrap_or("");
    if !script.is_empty() {
        let mut run = format!("{manager} run {script}");
        if script == "dev" {
            if dependencies.contains("\"vite\"") {
                run.push_str(" -- --host 0.0.0.0 --port {port} --strictPort --base {base}");
            } else if dependencies.contains("\"next\"") {
                run.push_str(" -- --hostname 0.0.0.0 --port {port}");
            } else if dependencies.contains("\"nuxt\"") || dependencies.contains("\"astro\"") {
                run.push_str(" -- --host 0.0.0.0 --port {port}");
            }
        }
        plan.run = Some(run);
    } else if let Some(main) = package.str("main") {
        if crate::util::relative_path(main).is_err() {
            return Err("Поле main должно быть относительным путём".into());
        }
        plan.run = Some(format!("node {}", quote(main)));
    } else if let Some(entry) = [
        "server.js",
        "app.js",
        "index.js",
        "src/index.js",
        "src/server.js",
    ]
    .into_iter()
    .find(|name| path.join(name).is_file())
    {
        plan.run = Some(format!("node {}", quote(entry)));
    } else if dependencies.contains("\"vite\"") {
        plan.run = Some(format!(
            "{} --host 0.0.0.0 --port {{port}} --strictPort --base {{base}}",
            node_exec(manager, "vite")
        ));
    } else if dependencies.contains("\"next\"") {
        plan.run = Some(format!(
            "{} --hostname 0.0.0.0 --port {{port}}",
            node_exec(manager, "next dev")
        ));
    } else if dependencies.contains("\"@angular/cli\"") {
        plan.run = Some(format!(
            "{} --host 0.0.0.0 --port {{port}}",
            node_exec(manager, "ng serve")
        ));
    } else if dependencies.contains("\"react-scripts\"") {
        plan.env.insert("PORT".into(), "{port}".into());
        plan.env.insert("HOST".into(), "0.0.0.0".into());
        plan.run = Some(node_exec(manager, "react-scripts start"));
    } else if !path.join("index.html").exists() {
        return Err(
            "Не удалось определить команду запуска по package.json. Добавьте run в labs.hub.json."
                .into(),
        );
    }
    plan.env.insert(
        "npm_config_cache".into(),
        shared.join("npm-cache").to_string_lossy().into_owned(),
    );
    plan.env
        .insert("NPM_CONFIG_UPDATE_NOTIFIER".into(), "false".into());
    plan.env.insert("NPM_CONFIG_FUND".into(), "false".into());
    plan.env.insert(
        "YARN_CACHE_FOLDER".into(),
        shared.join("yarn-cache").to_string_lossy().into_owned(),
    );
    plan.env.insert(
        "BUN_INSTALL_CACHE_DIR".into(),
        shared.join("bun-cache").to_string_lossy().into_owned(),
    );
    plan.env.insert("BROWSER".into(), "none".into());
    plan.env.insert("PUBLIC_URL".into(), "{base}".into());
    let has_dependencies = ["dependencies", "devDependencies", "optionalDependencies"]
        .iter()
        .any(|key| {
            package
                .get(key)
                .as_object()
                .is_some_and(|map| !map.is_empty())
        });
    if manager == "npm" && has_dependencies && !path.join("node_modules").exists() {
        // Only exact, self-contained dependency graphs are shared. Workspace and
        // file/link dependencies, private registry config, and other PMs stay local.
        let text = String::from_utf8_lossy(&bytes);
        let self_contained = !text.contains("\"workspaces\"")
            && !text.contains("\"file:")
            && !text.contains("\"link:")
            && !text.contains("\"workspace:")
            && !path.join(".npmrc").exists()
            && !path.join(".yarnrc").exists()
            && !path.join(".yarnrc.yml").exists();
        if self_contained {
            let mut key_input = format!(
                "v1\n{}\n{}\n{}\n",
                std::env::consts::OS,
                std::env::consts::ARCH,
                text
            );
            if has_lock {
                key_input.push_str(&fs::read_to_string(path.join(lock_name)).unwrap_or_default());
            }
            let key = sha256(key_input.as_bytes());
            let cache = shared.join("node").join(key);
            fs::create_dir_all(&cache).map_err(|e| e.to_string())?;
            fs::copy(path.join("package.json"), cache.join("package.json"))
                .map_err(|e| e.to_string())?;
            if has_lock {
                fs::copy(path.join(lock_name), cache.join(lock_name)).map_err(|e| e.to_string())?;
            }
            plan.node_cache = Some(cache.clone());
            install = format!(
                "npm --prefix {} {}",
                quote(&cache.to_string_lossy()),
                if has_lock { "ci" } else { "install" }
            )
            .to_owned()
                + " --no-audit --no-fund";
        }
    }
    plan.install = if has_dependencies {
        plan.run.as_ref().map(|_| install)
    } else {
        None
    };
    if !has_dependencies {
        plan.node_cache = None;
    }
    Ok(plan)
}

impl Json {
    pub fn as_object(&self) -> Option<&BTreeMap<String, Json>> {
        match self {
            Json::Object(map) => Some(map),
            _ => None,
        }
    }
}

pub fn link_shared_modules(project: &Path, cache: &Path) -> Result<()> {
    let target = cache.join("node_modules");
    if !target.is_dir() {
        return Err("Установка зависимостей не создала node_modules".into());
    }
    let link = project.join("node_modules");
    if link.exists() {
        return Ok(());
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&target, &link)
            .map_err(|e| format!("Не удалось подключить общие модули: {e}"))?;
    }
    #[cfg(windows)]
    {
        if std::os::windows::fs::symlink_dir(&target, &link).is_err() {
            // Junctions do not require Developer Mode or elevation on Windows.
            let output = crate::process::checked(
                crate::util::shell_command(&format!(
                    "mklink /J {} {}",
                    quote(&crate::util::path_arg(&link)),
                    quote(&crate::util::path_arg(&target))
                )),
                std::time::Duration::from_secs(15),
                "",
            )?;
            let _ = output;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn static_requires_no_runtime() {
        let dir = std::env::temp_dir().join(format!(
            "labs-detect-{}",
            crate::util::random_hex(6).unwrap()
        ));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("index.html"), "<h1>Hi</h1>").unwrap();
        let plan = detect(&dir, &dir.join("shared"), "test").unwrap();
        assert!(plan.is_static());
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn npm_environments_share_exact_lockfiles_only() {
        let root = std::env::temp_dir().join(format!(
            "labs-detect-{}",
            crate::util::random_hex(6).unwrap()
        ));
        let a = root.join("a");
        let b = root.join("b");
        fs::create_dir_all(&a).unwrap();
        fs::create_dir_all(&b).unwrap();
        for dir in [&a, &b] {
            fs::write(
                dir.join("package.json"),
                r#"{"scripts":{"dev":"vite"},"devDependencies":{"vite":"6.0.0"}}"#,
            )
            .unwrap();
            fs::write(dir.join("package-lock.json"), "{\"lockfileVersion\":3}").unwrap();
        }
        let first = detect(&a, &root.join("shared"), "a").unwrap();
        let second = detect(&b, &root.join("shared"), "b").unwrap();
        assert_eq!(first.node_cache, second.node_cache);
        assert!(
            first.run.as_ref().unwrap().contains("--base /preview/a/"),
            "{first:?}"
        );
        fs::write(b.join("package-lock.json"), "{\"lockfileVersion\":2}").unwrap();
        let changed = detect(&b, &root.join("shared"), "b").unwrap();
        assert_ne!(first.node_cache, changed.node_cache);
        fs::write(b.join(".npmrc"), "registry=https://example.invalid").unwrap();
        assert!(detect(&b, &root.join("shared"), "b")
            .unwrap()
            .node_cache
            .is_none());
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn node_entry_without_scripts_is_detected() {
        let dir =
            std::env::temp_dir().join(format!("labs-node-{}", crate::util::random_hex(6).unwrap()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("package.json"),
            r#"{"name":"x","version":"1.0.0"}"#,
        )
        .unwrap();
        fs::write(dir.join("server.js"), "console.log('hi')").unwrap();
        let plan = detect(&dir, &dir.join("shared"), "test").unwrap();
        assert!(plan.run.unwrap().contains("server.js"));
        assert!(plan.install.is_none());
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn python_main_without_dependencies_is_detected() {
        let dir =
            std::env::temp_dir().join(format!("labs-py-{}", crate::util::random_hex(6).unwrap()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("main.py"), "print('hi')").unwrap();
        let plan = detect(&dir, &dir.join("shared"), "test").unwrap();
        assert!(plan.install.is_none());
        assert!(plan.run.unwrap().ends_with("main.py"));
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn html_file_without_index_is_static() {
        let dir =
            std::env::temp_dir().join(format!("labs-html-{}", crate::util::random_hex(6).unwrap()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("page.html"), "<h1>Hi</h1>").unwrap();
        let plan = detect(&dir, &dir.join("shared"), "test").unwrap();
        assert!(plan.is_static());
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn makefile_run_target_is_detected() {
        let dir =
            std::env::temp_dir().join(format!("labs-make-{}", crate::util::random_hex(6).unwrap()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("Makefile"), "run:\n\techo hi\n").unwrap();
        let plan = detect(&dir, &dir.join("shared"), "test").unwrap();
        assert_eq!(plan.run.unwrap(), "make run");
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn custom_command_supports_any_language() {
        let dir = std::env::temp_dir().join(format!(
            "labs-detect-{}",
            crate::util::random_hex(6).unwrap()
        ));
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("labs.hub.json"),
            r#"{"run":"zig build run -- {port}","language":"Zig","env":{"BASE":"{base}"}}"#,
        )
        .unwrap();
        let plan = detect(&dir, &dir, "abc").unwrap();
        assert_eq!(plan.language, "Zig");
        assert_eq!(plan.env["BASE"], "/preview/abc/");
        fs::remove_dir_all(dir).unwrap();
    }
}
