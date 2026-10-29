use crate::json::Json;
use crate::process::{capture, checked};
use crate::util::{
    atomic_write, normalize_path, path_arg, private_permissions, random_hex, redact, shell_command,
    Result,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

pub struct AskPass {
    path: PathBuf,
    pub token: String,
}
impl AskPass {
    pub fn new(directory: &Path, token: &str) -> Result<Self> {
        let directory = directory.join("tmp");
        fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&directory, fs::Permissions::from_mode(0o700));
        }
        let filename = if cfg!(windows) {
            format!("ask-{}.cmd", random_hex(12)?)
        } else {
            format!("ask-{}.sh", random_hex(12)?)
        };
        let path = directory.join(filename);
        #[cfg(windows)]
        let content = "@echo off\r\necho %LABS_GIT_TOKEN%\r\n".to_string();
        #[cfg(not(windows))]
        let content = "#!/bin/sh\nprintf '%s\\n' \"$LABS_GIT_TOKEN\"\n".to_string();
        atomic_write(&path, content.as_bytes())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o700))
                .map_err(|e| e.to_string())?;
        }
        Ok(Self {
            path,
            token: token.to_owned(),
        })
    }
    pub fn command(&self, path: &Path) -> Command {
        let mut command = Command::new("git");
        command.current_dir(normalize_path(path));
        command.args([
            "-c",
            "credential.helper=",
            "-c",
            "credential.interactive=false",
            "-c",
            "core.logAllRefUpdates=true",
        ]);
        command
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GCM_INTERACTIVE", "never");
        if !self.token.is_empty() {
            command
                .env("GIT_ASKPASS", &self.path)
                .env("LABS_GIT_TOKEN", &self.token);
            let ask_pass = format!("core.askPass={}", path_arg(&self.path));
            command.args(["-c", &ask_pass]);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x00000200);
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        command
    }
    pub fn run(&self, path: &Path, args: &[&str], timeout: u64) -> Result<String> {
        let mut command = self.command(path);
        command.args(args);
        checked(command, Duration::from_secs(timeout), &self.token)
    }
    pub fn authenticated_url(&self, repo: &str) -> String {
        if self.token.is_empty() {
            format!("https://github.com/{repo}.git")
        } else {
            format!("https://x-access-token@github.com/{repo}.git")
        }
    }
}
impl Drop for AskPass {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

pub fn normalize_repo(input: &str) -> Result<String> {
    let mut value = input.trim();
    for prefix in [
        "https://github.com/",
        "http://github.com/",
        "git@github.com:",
        "ssh://git@github.com/",
    ] {
        if let Some(rest) = value.strip_prefix(prefix) {
            value = rest;
            break;
        }
    }
    value = value.trim_end_matches('/').trim_end_matches(".git");
    let parts: Vec<&str> = value.split('/').collect();
    if parts.len() != 2 || parts[0].is_empty() || parts[1].is_empty() {
        return Err(
            "Укажите репозиторий в формате owner/repository или ссылку github.com/owner/repository"
                .into(),
        );
    }
    let owner_valid = parts[0]
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && !parts[0].starts_with('-')
        && !parts[0].ends_with('-');
    let repo_valid = parts[1]
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        && ![".", ".."].contains(&parts[1]);
    if !owner_valid || !repo_valid || value.len() > 240 {
        return Err("Некорректное имя репозитория GitHub".into());
    }
    Ok(format!("{}/{}", parts[0], parts[1]))
}

pub fn validate_branch(branch: &str) -> Result<()> {
    if branch.is_empty()
        || branch.len() > 250
        || branch.starts_with('-')
        || branch.contains("..")
        || branch.contains("@{")
        || branch.ends_with('.')
        || branch.ends_with(".lock")
        || branch.chars().any(char::is_whitespace)
        || branch
            .bytes()
            .any(|b| b < 32 || matches!(b, b'~' | b'^' | b':' | b'?' | b'*' | b'[' | b'\\'))
    {
        return Err("Некорректное имя ветки Git".into());
    }
    Ok(())
}

pub fn current_branch(auth: &AskPass, path: &Path) -> Result<String> {
    let result = auth.run(path, &["symbolic-ref", "--short", "HEAD"], 15)?;
    Ok(result.trim().to_owned())
}
pub fn head(auth: &AskPass, path: &Path) -> Result<String> {
    Ok(auth
        .run(path, &["rev-parse", "HEAD"], 15)?
        .trim()
        .to_owned())
}
pub fn is_dirty(auth: &AskPass, path: &Path) -> Result<bool> {
    Ok(!auth
        .run(
            path,
            &["status", "--porcelain", "--untracked-files=normal"],
            30,
        )?
        .trim()
        .is_empty())
}

#[derive(Clone)]
pub struct RemoteRepo {
    pub full_name: String,
    pub description: String,
    pub private: bool,
    pub language: String,
    pub branch: String,
    pub pushed_at: String,
    pub archived: bool,
}
impl RemoteRepo {
    fn from_json(value: &Json) -> Self {
        Self {
            full_name: value.text("full_name", ""),
            description: value.text("description", ""),
            private: value.bool("private", false),
            language: value.text("language", "Project"),
            branch: value.text("default_branch", "main"),
            pushed_at: value.text("pushed_at", ""),
            archived: value.bool("archived", false),
        }
    }
    pub fn to_json(&self) -> Json {
        crate::json::object([
            ("fullName", self.full_name.clone().into()),
            ("description", self.description.clone().into()),
            ("private", self.private.into()),
            ("language", self.language.clone().into()),
            ("branch", self.branch.clone().into()),
            ("pushedAt", self.pushed_at.clone().into()),
            ("archived", self.archived.into()),
        ])
    }
}

pub fn github_request(path: &str, token: &str, data_dir: &Path) -> Result<Json> {
    if token.is_empty() {
        return Err("Добавьте GitHub token в настройках".into());
    }
    if token
        .bytes()
        .any(|b| !(33..=126).contains(&b) || b == b'"' || b == b'\\')
    {
        return Err("Токен содержит недопустимые символы".into());
    }
    if !path.starts_with('/') || path.starts_with("//") || path.chars().any(char::is_whitespace) {
        return Err("Некорректный запрос GitHub".into());
    }
    let temp = data_dir
        .join("tmp")
        .join(format!("github-{}.curl", random_hex(12)?));
    let config = format!("silent\nshow-error\nconnect-timeout = 10\nmax-time = 45\nproto = \"=https\"\nuser-agent = \"LabsHub/0.1\"\nheader = \"Accept: application/vnd.github+json\"\nheader = \"X-GitHub-Api-Version: 2022-11-28\"\nheader = \"Authorization: Bearer {token}\"\nurl = \"https://api.github.com{path}\"\nwrite-out = \"\\n%{{http_code}}\"\n");
    atomic_write(&temp, config.as_bytes())?;
    private_permissions(&temp);
    let mut command = Command::new("curl");
    command.arg("--config").arg(&temp);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x00000200);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let result = capture(command, Duration::from_secs(50), token);
    let _ = fs::remove_file(&temp);
    let output = result?;
    let (body, status) = output
        .stdout
        .rsplit_once('\n')
        .ok_or("Пустой ответ GitHub")?;
    let status: u16 = status
        .trim()
        .parse()
        .map_err(|_| redact(&output.stderr, token))?;
    if !output.success || !(200..300).contains(&status) {
        let message = Json::parse(body)
            .ok()
            .and_then(|v| v.str("message").map(str::to_owned))
            .unwrap_or_else(|| "Нет соединения с GitHub".into());
        return Err(match status {
            401 => "GitHub не принял токен. Проверьте срок действия и права Contents: Read-only."
                .into(),
            403 | 429 => {
                if message.contains("personal access token") || message.contains("fine-grained") {
                    format!("Токену не хватает прав GitHub: {message}. Для fine-grained токена выберите нужные репозитории в Repository access и дайте Metadata: Read-only + Contents: Read-only; для classic нужен scope repo.")
                } else {
                    format!(
                        "GitHub ограничил доступ: {message}. Подождите обновления лимита запросов."
                    )
                }
            }
            404 => "Репозиторий не найден или токену недоступен этот репозиторий.".into(),
            _ => format!("GitHub ({status}): {message}"),
        });
    }
    Json::parse(body).map_err(|e| format!("Некорректный ответ GitHub: {e}"))
}

pub fn list_repositories(token: &str, data_dir: &Path, owner: &str) -> Result<Vec<RemoteRepo>> {
    let mut result: Vec<RemoteRepo> = Vec::new();
    for page in 1..=50 {
        let value = github_request(
            &format!("/user/repos?per_page=100&page={page}&sort=pushed&visibility=all"),
            token,
            data_dir,
        )?;
        let array = value
            .as_array()
            .ok_or("GitHub вернул не список репозиториев")?;
        let count = array.len();
        for item in array {
            let repo = RemoteRepo::from_json(item);
            if normalize_repo(&repo.full_name).is_err() || repo.archived {
                continue;
            }
            if !owner.is_empty()
                && !repo
                    .full_name
                    .split('/')
                    .next()
                    .unwrap_or_default()
                    .eq_ignore_ascii_case(owner)
            {
                continue;
            }
            if !result
                .iter()
                .any(|existing| existing.full_name.eq_ignore_ascii_case(&repo.full_name))
            {
                result.push(repo);
            }
        }
        if count < 100 {
            break;
        }
    }
    Ok(result)
}

pub fn remote_branches(token: &str, data_dir: &Path, repo: &str) -> Result<Vec<String>> {
    let repo = normalize_repo(repo)?;
    let mut result = Vec::new();
    for page in 1..=20 {
        let value = github_request(
            &format!("/repos/{repo}/branches?per_page=100&page={page}"),
            token,
            data_dir,
        )?;
        let array = value.as_array().ok_or("GitHub вернул не список веток")?;
        let count = array.len();
        for item in array {
            if let Some(name) = item.str("name") {
                if validate_branch(name).is_ok() && !result.iter().any(|b| b == name) {
                    result.push(name.to_owned());
                }
            }
        }
        if count < 100 {
            break;
        }
    }
    result.sort();
    Ok(result)
}

pub fn verify_token(token: &str, data_dir: &Path) -> Result<String> {
    let value = github_request("/user", token, data_dir)?;
    value
        .str("login")
        .map(str::to_owned)
        .ok_or_else(|| "GitHub не вернул имя пользователя".into())
}

pub fn clone(auth: &AskPass, repo: &str, branch: Option<&str>, path: &Path) -> Result<()> {
    let repo = normalize_repo(repo)?;
    if let Some(branch) = branch {
        validate_branch(branch)?;
    }
    if path.exists() {
        return Err("Папка назначения уже существует".into());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut args = vec!["clone", "--filter=blob:none", "--quiet"];
    if let Some(branch) = branch {
        args.extend(["--branch", branch]);
    }
    let url = auth.authenticated_url(&repo);
    args.extend(["--", &url]);
    let destination = path_arg(path);
    args.push(&destination);
    let result = auth.run(path.parent().unwrap_or(Path::new(".")), &args, 900);
    if result.is_err() {
        let _ = fs::remove_dir_all(path);
    }
    result.map(|_| ())
}

pub fn branches(auth: &AskPass, path: &Path) -> Result<Vec<String>> {
    let output = auth.run(
        path,
        &[
            "for-each-ref",
            "--format=%(refname:short)",
            "refs/remotes/origin",
            "refs/heads",
        ],
        30,
    )?;
    let mut result: Vec<String> = output
        .lines()
        .filter(|line| !line.ends_with("/HEAD"))
        .map(|line| line.strip_prefix("origin/").unwrap_or(line).to_owned())
        .filter(|line| validate_branch(line).is_ok())
        .collect();
    result.sort();
    result.dedup();
    Ok(result)
}

pub fn checkout(auth: &AskPass, path: &Path, branch: &str, commit: Option<&str>) -> Result<String> {
    validate_branch(branch)?;
    if is_dirty(auth, path)? {
        return Err("Есть незакоммиченные изменения. Сохраните их или создайте отдельную версию — хаб не перезапишет вашу работу.".into());
    }
    if let Some(commit) = commit {
        if !(4..=40).contains(&commit.len()) || !commit.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("Укажите корректный Git commit hash".into());
        }
        let resolved = auth
            .run(
                path,
                &["rev-parse", "--verify", &format!("{commit}^{{commit}}")],
                20,
            )?
            .trim()
            .to_owned();
        auth.run(path, &["checkout", "--detach", &resolved], 120)?;
    } else {
        let local = auth
            .command(path)
            .args([
                "show-ref",
                "--verify",
                "--quiet",
                &format!("refs/heads/{branch}"),
            ])
            .output()
            .map_err(|e| e.to_string())?
            .status
            .success();
        if local {
            auth.run(path, &["checkout", branch], 120)?;
        } else {
            auth.run(
                path,
                &["checkout", "--track", &format!("origin/{branch}")],
                120,
            )?;
        }
    }
    head(auth, path)
}

pub fn check_git() -> Result<()> {
    checked(shell_command("git --version"), Duration::from_secs(10), "")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repository_normalization() {
        for input in [
            "a/b",
            "https://github.com/a/b.git",
            "git@github.com:a/b.git",
            "https://github.com/a/b/",
        ] {
            assert_eq!(normalize_repo(input).unwrap(), "a/b");
        }
        for input in [
            "https://evil.test/a/b",
            "a/b?x=1",
            "a/b#c",
            "--help/x",
            "../x",
            "a/b/c",
            "x--/b",
            "a/..",
        ] {
            assert!(normalize_repo(input).is_err(), "accepted {input}");
        }
    }
    #[test]
    fn branch_validation() {
        assert!(validate_branch("feature/compare-ui").is_ok());
        for branch in ["--help", "a..b", "main branch", "x@{1}", "a.lock", ""] {
            assert!(validate_branch(branch).is_err());
        }
    }
}

#[cfg(test)]
mod auth_tests {
    use super::*;
    #[test]
    fn token_never_enters_askpass_file_or_remote_url() {
        let dir =
            std::env::temp_dir().join(format!("labs-auth-{}", crate::util::random_hex(6).unwrap()));
        let token = "github_pat_TEST_SECRET_123";
        let auth = AskPass::new(&dir, token).unwrap();
        let script = fs::read_to_string(&auth.path).unwrap();
        assert!(!script.contains(token));
        assert!(!auth.authenticated_url("owner/repo").contains(token));
        let args: Vec<String> = auth
            .command(&dir)
            .args(["fetch", "origin"])
            .get_args()
            .map(|s| s.to_string_lossy().into_owned())
            .collect();
        assert!(!args.join(" ").contains(token));
        drop(auth);
        fs::remove_dir_all(dir).unwrap();
    }
}
