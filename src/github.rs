use serde::Deserialize;
use std::time::Duration;

#[derive(Clone, Debug, Deserialize)]
pub struct RepoInfo {
    pub name: String,
    pub full_name: String,
    #[serde(default)]
    pub private: bool,
    pub language: Option<String>,
    pub description: Option<String>,
    pub default_branch: Option<String>,
    pub clone_url: String,
    pub html_url: String,
    #[serde(default)]
    pub fork: bool,
    #[serde(default)]
    pub archived: bool,
}

/// List all repos owned by the token's user (public + private).
pub fn fetch_repos(token: &str) -> Result<Vec<RepoInfo>, String> {
    let mut all = Vec::new();
    for page in 1..=5u32 {
        let url = format!(
            "https://api.github.com/user/repos?per_page=100&sort=updated&affiliation=owner&page={page}"
        );
        let resp = ureq::get(&url)
            .set("Authorization", &format!("Bearer {token}"))
            .set("Accept", "application/vnd.github+json")
            .set("X-GitHub-Api-Version", "2022-11-28")
            .set("User-Agent", "labs-hub")
            .timeout(Duration::from_secs(30))
            .call()
            .map_err(|e| match e {
                ureq::Error::Status(401, _) => {
                    "GitHub: 401 — токен недействителен. Проверьте токен в настройках.".to_string()
                }
                ureq::Error::Status(403, _) => {
                    "GitHub: 403 — доступ запрещён (нужен classic-токен со scope «repo»)."
                        .to_string()
                }
                ureq::Error::Status(code, _) => format!("GitHub API: HTTP {code}"),
                other => format!("GitHub: ошибка сети ({other})"),
            })?;
        let repos: Vec<RepoInfo> = resp
            .into_json()
            .map_err(|e| format!("GitHub: не удалось прочитать ответ ({e})"))?;
        let n = repos.len();
        all.extend(repos);
        if n < 100 {
            break;
        }
    }
    Ok(all)
}

/// Parse "owner/repo" out of a git remote URL (https or ssh).
pub fn parse_full_name(remote: &str) -> Option<String> {
    let s = remote.trim().trim_end_matches(".git");
    let idx = s.find("github.com")?;
    let path = &s[idx + "github.com".len()..];
    let path = path.trim_start_matches(|c| c == ':' || c == '/');
    let mut parts = path.splitn(2, '/');
    let owner = parts.next().filter(|v| !v.is_empty())?;
    let repo = parts.next().filter(|v| !v.is_empty())?;
    Some(format!("{owner}/{repo}"))
}
