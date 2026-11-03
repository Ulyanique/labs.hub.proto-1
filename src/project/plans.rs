use super::{HubFile, Project};
use crate::config::Config;
use crate::util::{exe_exists, slug};
use std::path::{Path, PathBuf};

/// Build a runnable plan for a project: install command, auto-install
/// policy, server command and extra env. The per-stack planners (Node,
/// Python, Rust, …) are the only place that knows how each runtime runs.
#[derive(Clone)]
pub enum CmdSpec {
    Shell(String),
    Args(String, Vec<String>),
}

#[derive(Clone)]
pub enum ServerPlan {
    Cmd(CmdSpec),
    /// Serve this folder with the built-in static server.
    Static(PathBuf),
}

#[derive(Clone, Copy, PartialEq)]
pub enum InstallAuto {
    No,
    /// Install automatically when node_modules is missing.
    IfModulesMissing,
    /// Install once per app session before the first run.
    OncePerSession,
}

#[derive(Clone)]
pub struct Plans {
    pub install: Option<CmdSpec>,
    pub auto: InstallAuto,
    pub server: ServerPlan,
    /// Extra env for the server process (plan-specific, then hub.json —
    /// later entries win). `{port}` is substituted at spawn time.
    pub env: Vec<(String, String)>,
}

pub fn build_plans(p: &Project, cfg: &Config, shared: &Path, port: u16) -> Result<Plans, String> {
    match build_plans_inner(p, cfg, shared, port) {
        Ok(plans) => Ok(plans),
        Err(e) => {
            // Last resort: many (generated) projects ship their own
            // start script that knows exactly how to build+run them —
            // layouts our detectors can't guess. When detection fails
            // but such a script exists, run it instead of erroring.
            if p.hub.run.is_none() {
                if let Some(root) = p.path.as_deref() {
                    if let Some(spec) = start_script_spec(root) {
                        let mut plans = Plans {
                            install: p.hub.install.clone().map(CmdSpec::Shell),
                            auto: InstallAuto::OncePerSession,
                            server: ServerPlan::Cmd(spec),
                            env: Vec::new(),
                        };
                        if let Some(env) = &p.hub.env {
                            plans
                                .env
                                .extend(env.iter().map(|(k, v)| (k.clone(), v.clone())));
                        }
                        return Ok(plans);
                    }
                }
            }
            Err(e)
        }
    }
}

/// The project's own start script (start.ps1 / run.ps1 / start.cmd /
/// start.sh ...), as a runnable spec, when one exists at the root.
pub(crate) fn start_script_spec(root: &Path) -> Option<CmdSpec> {
    #[cfg(windows)]
    {
        for name in ["start.ps1", "run.ps1"] {
            if root.join(name).is_file() {
                let ps = if exe_exists("pwsh") {
                    "pwsh"
                } else {
                    "powershell"
                };
                return Some(CmdSpec::Args(
                    ps.into(),
                    vec![
                        "-NoProfile".into(),
                        "-ExecutionPolicy".into(),
                        "Bypass".into(),
                        "-File".into(),
                        name.into(),
                    ],
                ));
            }
        }
        for name in ["start.cmd", "start.bat", "run.cmd", "run.bat"] {
            if root.join(name).is_file() {
                return Some(CmdSpec::Shell(name.into()));
            }
        }
        None
    }
    #[cfg(not(windows))]
    {
        for name in ["start.sh", "run.sh"] {
            if root.join(name).is_file() {
                return Some(CmdSpec::Args("sh".into(), vec![name.into()]));
            }
        }
        None
    }
}

pub(crate) fn build_plans_inner(
    p: &Project,
    cfg: &Config,
    shared: &Path,
    port: u16,
) -> Result<Plans, String> {
    let root = p
        .path
        .as_ref()
        .ok_or_else(|| "Проект ещё не скачан".to_string())?;

    // Effective run/install: hub.json, overridden field-by-field
    // by the machine-local override (cfg.overrides, never in repo).
    let base = folder_base(root);
    let ov = cfg.overrides.get(&base);
    let eff_run = ov
        .and_then(|o| o.run.clone())
        .filter(|s| !s.trim().is_empty())
        .or_else(|| p.hub.run.clone());
    let eff_install = ov
        .and_then(|o| o.install.clone())
        .filter(|s| !s.trim().is_empty())
        .or_else(|| p.hub.install.clone());
    let mut plans = if let Some(run) = &eff_run {
        Plans {
            install: eff_install.clone().map(CmdSpec::Shell),
            auto: InstallAuto::OncePerSession,
            server: ServerPlan::Cmd(CmdSpec::Shell(run.clone())),
            env: Vec::new(),
        }
    } else {
        match p.kind {
            Kind::Node => node_plans(root, cfg, shared, port).or_else(|e| {
                // package.json without a usable script but with an index.html
                match super::static_root(root, &p.hub) {
                    Some(sr) => Ok(static_plans(sr)),
                    None => Err(e),
                }
            })?,
            Kind::Deno => deno_plans(root)?,
            Kind::Bun => bun_plans(root, cfg, shared, port)?,
            Kind::Static => match super::static_root(root, &p.hub) {
                Some(sr) => static_plans(sr),
                None => return Err("Не найден index.html".to_string()),
            },
            Kind::Python => python_plans(root, shared, port)?,
            Kind::Php => php_plans(root, port),
            Kind::Ruby => ruby_plans(root, port)?,
            Kind::Rust => rust_plans(root, cfg, shared)?,
            Kind::Go => Plans {
                install: None,
                auto: InstallAuto::No,
                server: ServerPlan::Cmd(CmdSpec::Args("go".into(), vec!["run".into(), ".".into()])),
                env: Vec::new(),
            },
            Kind::DotNet => dotnet_plans(root, port)?,
            Kind::Custom => return Err("В hub.json нет команды \"run\"".to_string()),
            Kind::Unknown => {
                return Err(
                    "Не знаю, как запускать этот проект. Добавьте hub.json с командой \"run\"."
                        .to_string(),
                )
            }
        }
    };

    // A local install override replaces the detected one too
    // (custom commands run once per session, like hub.json's).
    if eff_run.is_none() {
        if let Some(inst) = &eff_install {
            plans.install = Some(CmdSpec::Shell(inst.clone()));
            plans.auto = InstallAuto::OncePerSession;
        }
    }
    // hub.json "env" applies to every kind and overrides plan defaults.
    if let Some(env) = &p.hub.env {
        plans
            .env
            .extend(env.iter().map(|(k, v)| (k.clone(), v.clone())));
    }
    // Local override env wins over hub.json (later entries win).
    if let Some(ov) = ov {
        if !ov.env.is_empty() {
            plans
                .env
                .extend(ov.env.iter().map(|(k, v)| (k.clone(), v.clone())));
        }
    }
    Ok(plans)
}

/// Rust run plan, from most to least conventional layout:
/// 1. binary in the root crate -> plain `cargo run`;
/// 2. workspace whose root has no binary -> `cargo run -p <member>`
///    (found via `cargo metadata`);
/// 3. binary crate in a first-level subfolder that is NOT a workspace
///    member (`desktop/`, `app/`, ...) -> `cargo run --manifest-path`;
/// 4. metadata worked but there is no binary anywhere -> a friendly
///    error instead of cargo's cryptic one;
/// 5. metadata unavailable -> plain `cargo run`, cargo explains.
pub(crate) fn rust_plans(root: &Path, cfg: &Config, shared: &Path) -> Result<Plans, String> {
    let args = rust_run_args(root)?;
    let mut env: Vec<(String, String)> = Vec::new();
    if cfg.shared_rust_target {
        // One target dir per repository family (folder name before
        // the "@variant" suffix): dependency rlibs compile once and
        // are reused by the main copy and every branch/commit
        // variant, instead of each copy carrying its own target/.
        let target = shared.join("cargo-target").join(slug(&folder_base(root)));
        env.push((
            "CARGO_TARGET_DIR".into(),
            target.to_string_lossy().to_string(),
        ));
        if exe_exists("sccache") {
            env.push(("RUSTC_WRAPPER".into(), "sccache".into()));
        }
    }
    Ok(Plans {
        install: None,
        auto: InstallAuto::No,
        server: ServerPlan::Cmd(CmdSpec::Args("cargo".into(), args)),
        env,
    })
}

pub(crate) fn rust_run_args(root: &Path) -> Result<Vec<String>, String> {
    if crate_has_bin(root) {
        return Ok(vec!["run".into()]);
    }
    match cargo_bin_packages(root) {
        Some(bins) if !bins.is_empty() => {
            Ok(vec!["run".into(), "-p".into(), pick_bin_package(&bins, root)])
        }
        Some(_) => match subdir_bin_args(root) {
            Some(args) => Ok(args),
            None => Err(
                "В Rust-проекте нет бинарного таргета (только библиотека и/или воркспейс без бинарников). Задайте команду запуска в hub.json: {\"run\": \"...\"}"
                    .to_string(),
            ),
        },
        None => Ok(subdir_bin_args(root).unwrap_or_else(|| vec!["run".into()])),
    }
}

/// Does the crate in `dir` produce a binary (main.rs / [[bin]] /
/// src/bin/*)? Cheap filesystem check, no cargo invocation.
pub(crate) fn crate_has_bin(dir: &Path) -> bool {
    let manifest = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap_or_default();
    dir.join("src/main.rs").is_file()
        || manifest.contains("[[bin]]")
        || std::fs::read_dir(dir.join("src/bin"))
            .map(|mut d| d.next().is_some())
            .unwrap_or(false)
}

/// `cargo run --manifest-path <sub>/Cargo.toml` for a first-level
/// subfolder holding a binary crate outside the root workspace.
pub(crate) fn subdir_bin_args(root: &Path) -> Option<Vec<String>> {
    let pick = pick_subdir_bin(&find_subdir_bin_crates(root), root)?;
    Some(vec![
        "run".into(),
        "--manifest-path".into(),
        format!("{pick}/Cargo.toml"),
    ])
}

/// First-level subfolders that are binary crates (sorted).
pub(crate) fn find_subdir_bin_crates(root: &Path) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(root) {
        for e in rd.flatten() {
            let path = e.path();
            if !path.is_dir() {
                continue;
            }
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || name == "target" {
                continue;
            }
            if path.join("Cargo.toml").is_file() && crate_has_bin(&path) {
                out.push(name);
            }
        }
    }
    out.sort();
    out
}

pub(crate) fn pick_subdir_bin(cands: &[String], root: &Path) -> Option<String> {
    if cands.is_empty() {
        return None;
    }
    if cands.len() == 1 {
        return Some(cands[0].clone());
    }
    // A crate named like the project folder wins.
    let folder = root
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let base: String = folder
        .split('@')
        .next()
        .unwrap_or("")
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    for c in cands {
        let manifest = std::fs::read_to_string(root.join(c).join("Cargo.toml")).unwrap_or_default();
        if let Some(name) = toml_package_name(&manifest) {
            if name.replace('-', "_") == base {
                return Some(c.clone());
            }
        }
    }
    // Then the conventional "the app lives here" folder names.
    for pref in [
        "desktop", "app", "gui", "client", "bin", "cli", "server", "web",
    ] {
        if let Some(c) = cands.iter().find(|c| c.eq_ignore_ascii_case(pref)) {
            return Some(c.clone());
        }
    }
    Some(cands[0].clone())
}

/// Minimal `[package] name = "..."` extraction (no toml crate).
pub(crate) fn toml_package_name(manifest: &str) -> Option<String> {
    let mut in_pkg = false;
    for line in manifest.lines() {
        let ln = line.trim();
        if ln.starts_with('[') {
            in_pkg = ln == "[package]";
            continue;
        }
        if in_pkg && ln.starts_with("name") {
            let (_, v) = ln.split_once('=')?;
            let v = v.trim();
            let q = v.chars().next().filter(|c| *c == '"' || *c == '\'')?;
            let end = v[1..].find(q)?;
            let name = &v[1..1 + end];
            if !name.is_empty() {
                return Some(name.to_string());
            }
            return None;
        }
    }
    None
}

/// Workspace packages that produce a binary, per `cargo metadata`.
/// None when cargo or its output is unavailable/unparsable.
pub(crate) fn cargo_bin_packages(root: &Path) -> Option<Vec<String>> {
    let mut cmd = std::process::Command::new("cargo");
    cmd.args([
        "metadata",
        "--no-deps",
        "--offline",
        "--format-version",
        "1",
    ])
    .current_dir(root);
    crate::util::no_window(&mut cmd);
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    parse_bin_packages(&out.stdout)
}

/// Pure part of cargo_bin_packages (testable without cargo).
pub(crate) fn parse_bin_packages(json: &[u8]) -> Option<Vec<String>> {
    let v: serde_json::Value = serde_json::from_slice(json).ok()?;
    let mut bins = Vec::new();
    for pkg in v.get("packages")?.as_array()? {
        let targets = pkg.get("targets")?.as_array()?;
        let has_bin = targets.iter().any(|tg| {
            tg.get("kind")
                .and_then(|k| k.as_array())
                .map(|ks| ks.iter().any(|x| x.as_str() == Some("bin")))
                .unwrap_or(false)
        });
        if has_bin {
            bins.push(pkg.get("name")?.as_str()?.to_string());
        }
    }
    Some(bins)
}

pub(crate) fn pick_bin_package(bins: &[String], root: &Path) -> String {
    // Prefer a package named like the project folder (the part
    // before "@" for variants), dashes/underscores normalized.
    let folder = root
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let base = folder.split('@').next().unwrap_or("").replace('-', "_");
    for b in bins {
        if b.replace('-', "_") == base {
            return b.clone();
        }
    }
    bins[0].clone()
}

pub(crate) fn static_plans(root: PathBuf) -> Plans {
    Plans {
        install: None,
        auto: InstallAuto::No,
        server: ServerPlan::Static(root),
        env: Vec::new(),
    }
}

/// Package manager for an npm-locked project. With the opt-in
/// "pnpm for npm projects" setting and pnpm (or corepack's shim)
/// available, pnpm wins: its shared store hard-links packages
/// instead of copying a full node_modules into every project.
pub(crate) fn pm_for_npm_lock(
    pnpm_opt_in: bool,
    has_pnpm: bool,
    has_corepack: bool,
) -> &'static str {
    if pnpm_opt_in {
        if has_pnpm {
            return "pnpm";
        }
        if has_corepack {
            return "corepack";
        }
    }
    "npm"
}

/// Install command for a Node project. pnpm gets the shared store
/// (one content-addressable store next to the projects folder:
/// packages download once and hard-link into each project, so
/// node_modules cost ~no extra disk). `import_first` converts an
/// npm lockfile via `pnpm import` before installing.
pub(crate) fn node_install_spec(
    pm: &str,
    prefix: Vec<String>,
    is_pnpm: bool,
    import_first: bool,
    shared: &Path,
) -> CmdSpec {
    let store = shared.join("pnpm-store").to_string_lossy().to_string();
    if import_first {
        let head = if pm == "corepack" {
            "corepack pnpm"
        } else {
            pm
        };
        return CmdSpec::Shell(format!(
            "{head} import && {head} install --store-dir \"{store}\""
        ));
    }
    let mut args = prefix;
    args.push("install".into());
    if is_pnpm {
        args.push("--store-dir".into());
        args.push(store);
    }
    CmdSpec::Args(pm.to_string(), args)
}

pub(crate) fn node_plans(
    root: &Path,
    cfg: &Config,
    shared: &Path,
    port: u16,
) -> Result<Plans, String> {
    let txt = std::fs::read_to_string(root.join("package.json")).map_err(|e| e.to_string())?;
    let v: serde_json::Value =
        serde_json::from_str(&txt).map_err(|e| format!("package.json: {e}"))?;

    let scripts = v.get("scripts").and_then(|s| s.as_object());
    let mut script: Option<String> = None;
    if let Some(s) = scripts {
        for k in ["dev", "start", "preview", "serve"] {
            if s.contains_key(k) {
                script = Some(k.to_string());
                break;
            }
        }
    }
    let script = match script {
        Some(s) => s,
        None => return Err("В package.json нет скриптов dev / start / preview".to_string()),
    };
    let script_cmd = scripts
        .and_then(|s| s.get(&script))
        .and_then(|s| s.as_str())
        .unwrap_or("")
        .to_string();

    let mut deps: Vec<String> = Vec::new();
    for key in ["dependencies", "devDependencies"] {
        if let Some(o) = v.get(key).and_then(|d| d.as_object()) {
            deps.extend(o.keys().cloned());
        }
    }

    let pm = pick_pm(root, cfg);
    // "corepack" acts as pnpm via `corepack pnpm ...` (Node's built-in
    // shim when pnpm itself is not installed).
    let is_pnpm = pm == "pnpm" || pm == "corepack";
    let prefix: Vec<String> = if pm == "corepack" {
        vec!["pnpm".into()]
    } else {
        Vec::new()
    };
    let mut run_args: Vec<String> = prefix.clone();
    run_args.extend(["run".into(), script.clone()]);

    let is_vite = deps.iter().any(|d| d == "vite") || script_cmd.contains("vite");
    let is_next = deps.iter().any(|d| d == "next") && script_cmd.contains("next");
    if pm == "npm" || is_pnpm {
        if is_vite {
            run_args.extend([
                "--".into(),
                "--port".into(),
                port.to_string(),
                "--strictPort".into(),
                "--host".into(),
                "127.0.0.1".into(),
            ]);
        } else if is_next {
            run_args.extend(["--".into(), "-p".into(), port.to_string()]);
        }
    }

    // Opt-in pnpm for npm-locked projects: convert the lockfile once
    // (`pnpm import` keeps the pinned versions), then install.
    let import_first = cfg.pnpm_for_npm
        && is_pnpm
        && root.join("package-lock.json").exists()
        && !root.join("pnpm-lock.yaml").exists();
    let install = node_install_spec(&pm, prefix, is_pnpm, import_first, shared);

    Ok(Plans {
        install: Some(install),
        auto: InstallAuto::IfModulesMissing,
        server: ServerPlan::Cmd(CmdSpec::Args(pm, run_args)),
        env: Vec::new(),
    })
}

/// Repository-group key of a copy folder: the part before the
/// "@variant" suffix (main copies have no suffix).
pub(crate) fn folder_base(root: &Path) -> String {
    let folder = root
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "repo".into());
    folder.split('@').next().unwrap_or("repo").to_string()
}

pub(crate) fn pick_pm(root: &Path, cfg: &Config) -> String {
    if cfg.package_manager != "auto" && !cfg.package_manager.is_empty() {
        return cfg.package_manager.clone();
    }
    // Learned the hard way: pnpm failed on this repo before.
    if cfg.npm_fallback.iter().any(|b| *b == folder_base(root)) {
        return "npm".into();
    }
    if root.join("pnpm-lock.yaml").exists() {
        return "pnpm".into();
    }
    if root.join("yarn.lock").exists() {
        return "yarn".into();
    }
    if root.join("bun.lockb").exists() || root.join("bun.lock").exists() {
        return "bun".into();
    }
    if root.join("package-lock.json").exists() {
        return pm_for_npm_lock(cfg.pnpm_for_npm, exe_exists("pnpm"), exe_exists("corepack"))
            .into();
    }
    // Prefer pnpm: its global store makes dependencies shared across projects.
    if exe_exists("pnpm") {
        return "pnpm".into();
    }
    // Node ships corepack, which can run pnpm without a global install.
    if exe_exists("corepack") {
        return "corepack".into();
    }
    "npm".into()
}

pub(crate) fn python_plans(root: &Path, shared: &Path, port: u16) -> Result<Plans, String> {
    let py = if exe_exists("python") {
        "python"
    } else if exe_exists("python3") {
        "python3"
    } else if exe_exists("py") {
        "py"
    } else {
        "python"
    };

    let mut entry: Option<String> = None;
    for f in ["main.py", "app.py", "server.py", "run.py", "manage.py"] {
        if root.join(f).is_file() {
            entry = Some(f.to_string());
            break;
        }
    }
    let entry = match entry {
        Some(e) => e,
        None => {
            return Err("Не найдена точка входа Python (main.py / app.py / server.py)".to_string())
        }
    };

    let mut args: Vec<String> = vec![entry.clone()];
    if entry == "manage.py" {
        args.push("runserver".into());
        args.push(format!("127.0.0.1:{port}"));
        args.push("--noreload".into());
    }

    // Projects with declared dependencies get an isolated .venv so
    // versions never clash between projects. Package downloads come
    // from shared pip/uv caches on this volume (wired below) —
    // fetched once for all projects; uv additionally hard-links
    // installed files out of its cache instead of copying per .venv.
    let has_reqs = root.join("requirements.txt").is_file();
    let has_pyproject = root.join("pyproject.toml").is_file();
    let venv = root.join(".venv");
    let venv_py = if cfg!(windows) {
        venv.join("Scripts").join("python.exe")
    } else {
        venv.join("bin").join("python")
    };
    let venv_exists = venv_py.is_file();
    let use_venv = has_reqs || has_pyproject || venv_exists;

    if !use_venv {
        return Ok(Plans {
            install: None,
            auto: InstallAuto::OncePerSession,
            server: ServerPlan::Cmd(CmdSpec::Args(py.into(), args)),
            env: Vec::new(),
        });
    }

    let has_uv = exe_exists("uv");
    let req_arg: Vec<String> = if has_reqs {
        vec!["-r".into(), "requirements.txt".into()]
    } else if has_uv {
        vec!["-r".into(), "pyproject.toml".into()]
    } else {
        vec![".".into()]
    };
    let pip_cache = shared.join("pip-cache").to_string_lossy().to_string();
    let uv_cache = shared.join("uv-cache").to_string_lossy().to_string();
    let install = if !has_reqs && !has_pyproject {
        None
    } else if venv_exists && !has_uv {
        Some(CmdSpec::Args(
            venv_py.to_string_lossy().to_string(),
            [
                vec![
                    "-m".into(),
                    "pip".into(),
                    "install".into(),
                    "--cache-dir".into(),
                    pip_cache.clone(),
                ],
                req_arg.clone(),
            ]
            .concat(),
        ))
    } else if venv_exists {
        Some(CmdSpec::Args(
            "uv".into(),
            [
                vec![
                    "pip".into(),
                    "install".into(),
                    "--cache-dir".into(),
                    uv_cache.clone(),
                    "--python".into(),
                    ".venv".into(),
                ],
                req_arg.clone(),
            ]
            .concat(),
        ))
    } else if has_uv {
        Some(CmdSpec::Shell(format!(
            "uv venv .venv && uv pip install --cache-dir \"{uv_cache}\" --python .venv {}",
            req_arg.join(" ")
        )))
    } else {
        let rel = if cfg!(windows) {
            ".venv\\Scripts\\python.exe"
        } else {
            ".venv/bin/python"
        };
        Some(CmdSpec::Shell(format!(
            "{py} -m venv .venv && {rel} -m pip install --cache-dir \"{pip_cache}\" {}",
            req_arg.join(" ")
        )))
    };

    Ok(Plans {
        install,
        auto: InstallAuto::OncePerSession,
        server: ServerPlan::Cmd(CmdSpec::Args(venv_py.to_string_lossy().to_string(), args)),
        env: Vec::new(),
    })
}

pub(crate) fn deno_plans(root: &Path) -> Result<Plans, String> {
    let mut server: Option<CmdSpec> = None;

    // Prefer a task from deno.json ("deno.jsonc" may hold comments —
    // a failed parse simply falls through to the entry-file branch).
    if let Ok(txt) = std::fs::read_to_string(root.join("deno.json")) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&txt) {
            if let Some(tasks) = v.get("tasks").and_then(|t| t.as_object()) {
                for k in ["dev", "start", "serve"] {
                    if tasks.contains_key(k) {
                        server = Some(CmdSpec::Args("deno".into(), vec!["task".into(), k.into()]));
                        break;
                    }
                }
            }
        }
    }

    if server.is_none() {
        for f in [
            "main.ts",
            "main.tsx",
            "server.ts",
            "app.ts",
            "index.ts",
            "main.js",
            "index.js",
        ] {
            if root.join(f).is_file() {
                server = Some(CmdSpec::Args(
                    "deno".into(),
                    vec!["run".into(), "-A".into(), f.into()],
                ));
                break;
            }
        }
    }

    match server {
        Some(s) => Ok(Plans {
            install: None,
            auto: InstallAuto::No,
            server: ServerPlan::Cmd(s),
            env: Vec::new(),
        }),
        None => Err(
            "Не найдена задача dev/start в deno.json и нет точки входа (main.ts / server.ts)"
                .to_string(),
        ),
    }
}

pub(crate) fn bun_plans(
    root: &Path,
    cfg: &Config,
    shared: &Path,
    port: u16,
) -> Result<Plans, String> {
    if root.join("package.json").is_file() {
        // pick_pm returns "bun" thanks to the lockfile (unless the user
        // forced another package manager in settings).
        return node_plans(root, cfg, shared, port);
    }
    for f in [
        "index.ts",
        "main.ts",
        "server.ts",
        "app.ts",
        "index.js",
        "main.js",
    ] {
        if root.join(f).is_file() {
            return Ok(Plans {
                install: None,
                auto: InstallAuto::No,
                server: ServerPlan::Cmd(CmdSpec::Args("bun".into(), vec!["run".into(), f.into()])),
                env: Vec::new(),
            });
        }
    }
    Err("Не найден package.json и нет точки входа Bun (index.ts / main.ts)".to_string())
}

pub(crate) fn php_plans(root: &Path, port: u16) -> Plans {
    let server = if root.join("artisan").is_file() {
        // Laravel
        CmdSpec::Args(
            "php".into(),
            vec![
                "artisan".into(),
                "serve".into(),
                "--host=127.0.0.1".into(),
                format!("--port={port}"),
            ],
        )
    } else {
        let docroot = if root.join("public").is_dir() {
            "public"
        } else {
            "."
        };
        CmdSpec::Args(
            "php".into(),
            vec![
                "-S".into(),
                format!("127.0.0.1:{port}"),
                "-t".into(),
                docroot.into(),
            ],
        )
    };
    let install = if root.join("composer.json").is_file() {
        Some(CmdSpec::Args("composer".into(), vec!["install".into()]))
    } else {
        None
    };
    Plans {
        install,
        auto: InstallAuto::OncePerSession,
        server: ServerPlan::Cmd(server),
        env: Vec::new(),
    }
}

pub(crate) fn ruby_plans(root: &Path, port: u16) -> Result<Plans, String> {
    let bind = "127.0.0.1".to_string();
    let server = if root.join("bin/rails").is_file() {
        CmdSpec::Args(
            "bundle".into(),
            vec![
                "exec".into(),
                "rails".into(),
                "server".into(),
                "-b".into(),
                bind,
                "-p".into(),
                port.to_string(),
            ],
        )
    } else if root.join("config.ru").is_file() {
        CmdSpec::Args(
            "bundle".into(),
            vec![
                "exec".into(),
                "rackup".into(),
                "-o".into(),
                bind,
                "-p".into(),
                port.to_string(),
            ],
        )
    } else {
        let mut found: Option<CmdSpec> = None;
        for f in ["main.rb", "app.rb", "server.rb"] {
            if root.join(f).is_file() {
                found = Some(CmdSpec::Args("ruby".into(), vec![f.into()]));
                break;
            }
        }
        match found {
            Some(s) => s,
            None => {
                return Err(
                    "Не найдена точка входа Ruby (bin/rails / config.ru / app.rb)".to_string(),
                )
            }
        }
    };
    Ok(Plans {
        install: Some(CmdSpec::Args("bundle".into(), vec!["install".into()])),
        auto: InstallAuto::OncePerSession,
        server: ServerPlan::Cmd(server),
        env: Vec::new(),
    })
}

pub(crate) fn dotnet_plans(root: &Path, port: u16) -> Result<Plans, String> {
    let proj = super::find_dotnet_project(root)
        .ok_or_else(|| "Не найден файл проекта .NET (*.csproj)".to_string())?;
    Ok(Plans {
        install: None,
        auto: InstallAuto::No,
        server: ServerPlan::Cmd(CmdSpec::Args(
            "dotnet".into(),
            vec!["run".into(), "--project".into(), proj],
        )),
        // ASP.NET Core listens where ASPNETCORE_URLS says (PORT is not
        // read by Kestrel). hub.json "env" can override this.
        env: vec![("ASPNETCORE_URLS".into(), format!("http://127.0.0.1:{port}"))],
    })
}
