use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct RepoInfo {
    pub name: String,
    pub full_name: String,
    #[serde(default)]
    pub private: bool,
    /// Archived on GitHub (read-only) — dimmed in the gallery.
    #[serde(default)]
    pub archived: bool,
    pub language: Option<String>,
    pub description: Option<String>,
    pub default_branch: Option<String>,
    pub clone_url: String,
    pub html_url: String,
    /// ISO-8601 time of the last push (freshness for sorting/cards).
    #[serde(default)]
    pub pushed_at: Option<String>,
    /// Repository size in KiB as reported by GitHub (0 = unknown):
    /// shown before downloading and drives smart partial clones.
    #[serde(default)]
    pub size: u64,
    /// Marked as a template repository on GitHub.
    #[serde(default)]
    pub is_template: bool,
}

fn api_err(e: ureq::Error) -> String {
    match e {
        ureq::Error::Status(401, _) => {
            "GitHub: 401 — токен недействителен. Проверьте токен в настройках.".to_string()
        }
        ureq::Error::Status(403, _) => {
            "GitHub: 403 — доступ запрещён. Проверьте права токена (кнопка «Проверить» в настройках)."
                .to_string()
        }
        ureq::Error::Status(code, _) => format!("GitHub API: HTTP {code}"),
        other => format!("GitHub: ошибка сети ({other})"),
    }
}

fn api_get(url: &str, token: &str) -> Result<ureq::Response, String> {
    api_get_match(url, token, None)
}

/// api_get with an optional If-None-Match etag (conditional request:
/// an unchanged resource answers 304 and costs no rate-limit quota).
fn api_get_match(url: &str, token: &str, etag: Option<&str>) -> Result<ureq::Response, String> {
    let req = ureq::get(url)
        .set("Accept", "application/vnd.github+json")
        .set("X-GitHub-Api-Version", "2022-11-28")
        .set("User-Agent", "labs-hub")
        .timeout(Duration::from_secs(30));
    // No token → no header at all (public endpoints still work).
    let req = if token.is_empty() {
        req
    } else {
        req.set("Authorization", &format!("Bearer {token}"))
    };
    let req = match etag {
        Some(e) => req.set("If-None-Match", e),
        None => req,
    };
    req.call().map_err(api_err)
}

/// Result of a repo-list fetch: a fresh list, or "unchanged" when
/// the cached ETag still matches (one 304, no quota spent).
pub enum ReposFetch {
    Fresh {
        repos: Vec<RepoInfo>,
        etag: Option<String>,
        /// (remaining, limit) hourly API quota, when reported.
        rate: Option<(u32, u32)>,
    },
    NotModified {
        rate: Option<(u32, u32)>,
    },
}

fn rate_of(resp: &ureq::Response) -> Option<(u32, u32)> {
    let rem: u32 = resp.header("x-ratelimit-remaining")?.trim().parse().ok()?;
    let lim: u32 = resp.header("x-ratelimit-limit")?.trim().parse().ok()?;
    Some((rem, lim))
}

/// List all repos visible to the token (owned + collaborations + orgs,
/// public + private — as far as the token's permissions allow).
/// With an ETag from a previous fetch, an unchanged list comes back
/// as NotModified. Only page 1 is conditional: the list is sorted by
/// update time, so any repo change reshapes page 1 first.
pub fn fetch_repos(token: &str, etag: Option<&str>) -> Result<ReposFetch, String> {
    let mut all = Vec::new();
    let mut first_etag = None;
    let mut rate = None;
    for page in 1..=5u32 {
        let url = format!(
            "https://api.github.com/user/repos?per_page=100&sort=updated&visibility=all&affiliation=owner,collaborator,organization_member&page={page}"
        );
        let resp = if page == 1 {
            api_get_match(&url, token, etag)?
        } else {
            api_get(&url, token)?
        };
        rate = rate_of(&resp).or(rate);
        if page == 1 && resp.status() == 304 {
            return Ok(ReposFetch::NotModified { rate });
        }
        if page == 1 {
            first_etag = resp.header("etag").map(|h| h.to_string());
        }
        let repos: Vec<RepoInfo> = resp
            .into_json()
            .map_err(|e| format!("GitHub: не удалось прочитать ответ ({e})"))?;
        let n = repos.len();
        all.extend(repos);
        if n < 100 {
            break;
        }
    }
    Ok(ReposFetch::Fresh {
        repos: all,
        etag: first_etag,
        rate,
    })
}

/// On-disk cache of the last repo list (~/.labshub/repos.json):
/// paints the cloud gallery instantly at startup, works offline,
/// and carries the ETag for conditional revalidation.
#[derive(Serialize, Deserialize)]
pub struct RepoCache {
    pub etag: Option<String>,
    pub fetched_at: i64,
    pub repos: Vec<RepoInfo>,
}

fn repo_cache_path() -> std::path::PathBuf {
    crate::config::data_dir().join("repos.json")
}

pub fn load_repo_cache() -> Option<RepoCache> {
    let text = std::fs::read_to_string(repo_cache_path()).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn save_repo_cache(etag: Option<String>, repos: &[RepoInfo]) {
    let cache = RepoCache {
        etag,
        fetched_at: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0),
        repos: repos.to_vec(),
    };
    if let Ok(text) = serde_json::to_string(&cache) {
        let _ = crate::config::write_atomic(&repo_cache_path(), &text);
    }
}

#[derive(Deserialize)]
struct BranchInfo {
    name: String,
}

/// Branch names of a repo (for not-yet-cloned projects): the default
/// branch first, the rest A–Z. The GitHub API has no "freshest first"
/// branch order, so this is the most predictable we can offer.
pub fn fetch_branches(
    token: &str,
    full_name: &str,
    default_branch: Option<&str>,
) -> Result<Vec<String>, String> {
    let mut names: Vec<String> = Vec::new();
    for page in 1..=10u32 {
        let url =
            format!("https://api.github.com/repos/{full_name}/branches?per_page=100&page={page}");
        let resp = api_get(&url, token)?;
        let list: Vec<BranchInfo> = resp
            .into_json()
            .map_err(|e| format!("GitHub: не удалось прочитать ответ ({e})"))?;
        let n = list.len();
        names.extend(list.into_iter().map(|b| b.name));
        if n < 100 {
            break;
        }
    }
    names.sort();
    names.dedup();
    if let Some(d) = default_branch {
        if let Some(pos) = names.iter().position(|b| b == d) {
            let d = names.remove(pos);
            names.insert(0, d);
        }
    }
    Ok(names)
}

/// What the token can see about its account — used to diagnose
/// "private repos are missing" situations.
#[derive(Clone, Debug)]
pub struct TokenInfo {
    pub login: String,
    /// Private repos owned by the account (>0 while sync returns none
    /// means the token simply cannot see private repos).
    pub owned_private_repos: i64,
    pub total_private_repos: i64,
    pub public_repos: i64,
    /// Classic-token scopes from the X-OAuth-Scopes header (empty for
    /// fine-grained tokens, which don't send that header).
    pub scopes: Vec<String>,
}

impl TokenInfo {
    pub fn lacks_private_access(&self, fetched_private: usize) -> bool {
        fetched_private == 0 && self.owned_private_repos > 0
    }

    /// One-line human summary for the Settings window.
    pub fn summary(&self) -> String {
        let mut s = format!(
            "Токен: @{}, публичных репо: {}, приватных своих: {} (всего приватных: {})",
            self.login, self.public_repos, self.owned_private_repos, self.total_private_repos
        );
        if !self.scopes.is_empty() {
            s.push_str(&format!(" · scopes: {}", self.scopes.join(", ")));
        }
        s
    }
}

#[derive(Deserialize)]
struct UserInfo {
    login: String,
    // Some token types return these counters as explicit null.
    #[serde(default)]
    owned_private_repos: Option<i64>,
    #[serde(default)]
    total_private_repos: Option<i64>,
    #[serde(default)]
    public_repos: Option<i64>,
}

pub fn check_token(token: &str) -> Result<TokenInfo, String> {
    let resp = api_get("https://api.github.com/user", token)?;
    let scopes: Vec<String> = resp
        .header("X-OAuth-Scopes")
        .map(|h| {
            h.split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default();
    let u: UserInfo = resp
        .into_json()
        .map_err(|e| format!("GitHub: не удалось прочитать ответ ({e})"))?;
    Ok(TokenInfo {
        login: u.login,
        owned_private_repos: u.owned_private_repos.unwrap_or(0),
        total_private_repos: u.total_private_repos.unwrap_or(0),
        public_repos: u.public_repos.unwrap_or(0),
        scopes,
    })
}

#[derive(Deserialize)]
pub(crate) struct CommitInfo {
    pub(crate) sha: String,
    #[serde(default)]
    pub(crate) commit: CommitMsg,
}

#[derive(Deserialize, Default)]
pub(crate) struct CommitMsg {
    #[serde(default)]
    pub(crate) message: String,
}

/// Archive a repository on GitHub (sets archived=true via PATCH;
/// the repo becomes read-only until unarchived on github.com).
pub fn archive_repo(token: &str, full_name: &str) -> Result<(), String> {
    let url = format!("https://api.github.com/repos/{full_name}");
    let req = ureq::patch(&url)
        .set("Accept", "application/vnd.github+json")
        .set("X-GitHub-Api-Version", "2022-11-28")
        .set("User-Agent", "labs-hub")
        .timeout(Duration::from_secs(30));
    let req = if token.is_empty() {
        req
    } else {
        req.set("Authorization", &format!("Bearer {token}"))
    };
    req.send_json(serde_json::json!({ "archived": true }))
        .map_err(api_err)?;
    Ok(())
}

/// Create a repository from a template
/// (POST /repos/{template}/generate). Empty `owner` means the
/// token's own account. Returns (name, clone_url) of the new repo.
pub fn generate_from_template(
    token: &str,
    template_full_name: &str,
    name: &str,
    owner: &str,
    private: bool,
) -> Result<(String, String), String> {
    #[derive(Deserialize)]
    struct Created {
        name: String,
        clone_url: String,
    }
    let url = format!("https://api.github.com/repos/{template_full_name}/generate");
    let req = ureq::post(&url)
        .set("Accept", "application/vnd.github+json")
        .set("X-GitHub-Api-Version", "2022-11-28")
        .set("User-Agent", "labs-hub")
        .timeout(Duration::from_secs(30));
    let req = if token.is_empty() {
        req
    } else {
        req.set("Authorization", &format!("Bearer {token}"))
    };
    let mut body = serde_json::json!({ "name": name, "private": private });
    if !owner.trim().is_empty() {
        body["owner"] = serde_json::Value::String(owner.trim().to_string());
    }
    let created: Created = req
        .send_json(body)
        .map_err(api_err)?
        .into_json()
        .map_err(|e| format!("GitHub: не удалось прочитать ответ ({e})"))?;
    Ok((created.name, created.clone_url))
}

/// The branch head commit (sha + message). The list form (?sha=) tolerates
/// branch names containing slashes, unlike the /commits/{ref} path form.
pub fn fetch_head_commit(
    token: &str,
    full_name: &str,
    branch: Option<&str>,
) -> Result<CommitInfo, String> {
    let mut url = format!("https://api.github.com/repos/{full_name}/commits?per_page=1");
    if let Some(b) = branch {
        url.push_str("&sha=");
        url.push_str(b);
    }
    let resp = api_get(&url, token)?;
    let commits: Vec<CommitInfo> = resp
        .into_json()
        .map_err(|e| format!("GitHub: не удалось прочитать ответ ({e})"))?;
    commits
        .into_iter()
        .next()
        .ok_or_else(|| "GitHub: в репозитории нет коммитов".to_string())
}

/// Latest commit sha on `branch` (the repo's default branch when None).
pub fn fetch_latest_commit(
    token: &str,
    full_name: &str,
    branch: Option<&str>,
) -> Result<String, String> {
    fetch_head_commit(token, full_name, branch).map(|c| c.sha)
}

/// True if the range `base...head` touches any file outside the CI/diag
/// allowlist — i.e. real CODE changed. Used to skip needless self-updates on
/// `.ci/`-only commits: CI writes build results back to the tracked branch,
/// and a report commit there would otherwise re-trigger a rebuild every time.
/// `Ok(false)` when there is nothing to compare.
pub fn code_changed(token: &str, full_name: &str, base: &str, head: &str) -> Result<bool, String> {
    if base.is_empty() || base == head {
        return Ok(false);
    }
    let url = format!("https://api.github.com/repos/{full_name}/compare/{base}...{head}");
    let resp = api_get(&url, token)?;
    let v: serde_json::Value = resp
        .into_json()
        .map_err(|e| format!("GitHub: не удалось прочитать ответ ({e})"))?;
    match v.get("files").and_then(|f| f.as_array()) {
        Some(files) => {
            for f in files {
                let name = f.get("filename").and_then(|x| x.as_str()).unwrap_or("");
                if !ci_only_path(name) {
                    return Ok(true);
                }
            }
            Ok(false)
        }
        // Unparseable / unexpected shape: assume code changed (safe default
        // — better an occasional needless rebuild than skipping a real one).
        None => Ok(true),
    }
}

/// Paths that do NOT count as a code change for self-update purposes (CI
/// build results, docs). Anything else is treated as "code".
fn ci_only_path(path: &str) -> bool {
    let p = path.to_lowercase();
    p.starts_with(".ci/") || p.starts_with("docs/") || p.ends_with(".md")
}

/// CI build result for the branch head, read from `.ci/STATUS`. CI writes its
/// verdict back to the tracked branch after each build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CiStatus {
    /// `.ci/STATUS` == "OK" — the latest build is green.
    Green,
    /// `.ci/STATUS` starts with "FAILED" — the latest build is red.
    Red,
    /// Not determinable (no `.ci/STATUS` at this ref, or it couldn't be read).
    Unknown,
}

/// api_get that reports a 404 (file not present at this ref) as Ok(None).
fn api_get_opt(url: &str, token: &str) -> Result<Option<ureq::Response>, String> {
    match api_get_match(url, token, None) {
        Ok(r) => Ok(Some(r)),
        Err(e) if e.contains("404") => Ok(None),
        Err(e) => Err(e),
    }
}

/// Read `.ci/STATUS` at `branch` (the CI verdict of the latest build).
/// Unknown when the file is absent (CI not run yet, or head is a code commit).
pub fn fetch_ci_status(
    token: &str,
    full_name: &str,
    branch: Option<&str>,
) -> Result<CiStatus, String> {
    let mut url = format!("https://api.github.com/repos/{full_name}/contents/.ci/STATUS");
    if let Some(b) = branch {
        url.push_str("?ref=");
        url.push_str(b);
    }
    let Some(resp) = api_get_opt(&url, token)? else {
        return Ok(CiStatus::Unknown);
    };
    let v: serde_json::Value = resp
        .into_json()
        .map_err(|e| format!("GitHub: не удалось прочитать .ci/STATUS ({e})"))?;
    let content = v.get("content").and_then(|c| c.as_str()).unwrap_or("");
    let text = crate::util::base64_decode(content)
        .map(|b| String::from_utf8_lossy(&b).trim().to_string())
        .unwrap_or_default();
    Ok(if text == "OK" {
        CiStatus::Green
    } else if text.to_lowercase().starts_with("failed") {
        CiStatus::Red
    } else {
        CiStatus::Unknown
    })
}

#[derive(Deserialize)]
struct ReadmeInfo {
    content: String,
}

/// The repo's README as text (for cloud-card preview extraction).
pub fn fetch_readme_text(token: &str, full_name: &str) -> Result<String, String> {
    let url = format!("https://api.github.com/repos/{full_name}/readme");
    let resp = api_get(&url, token)?;
    let info: ReadmeInfo = resp
        .into_json()
        .map_err(|e| format!("GitHub: не удалось прочитать README ({e})"))?;
    let bytes = crate::util::base64_decode(&info.content)
        .ok_or_else(|| "GitHub: битый base64 в README".to_string())?;
    Ok(String::from_utf8_lossy(&bytes).to_string())
}

/// Download up to `max` bytes. The token is attached ONLY for GitHub
/// hosts — README images may point anywhere, don't leak credentials.
pub fn download_bytes(token: &str, url: &str, max: u64) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let github_host = url
        .split("://")
        .nth(1)
        .map(|rest| {
            let host = rest.split('/').next().unwrap_or("");
            host == "raw.githubusercontent.com"
                || host == "api.github.com"
                || host.ends_with(".githubusercontent.com")
        })
        .unwrap_or(false);
    let mut req = ureq::get(url)
        .set("User-Agent", "labs-hub")
        .timeout(Duration::from_secs(20));
    if github_host && !token.is_empty() {
        req = req.set("Authorization", &format!("Bearer {token}"));
    }
    let resp = req.call().map_err(api_err)?;
    let mut buf = Vec::new();
    resp.into_reader()
        .take(max)
        .read_to_end(&mut buf)
        .map_err(|e| format!("Загрузка картинки: {e}"))?;
    Ok(buf)
}

/// Parse "owner/repo" out of a git remote URL (https or ssh).
pub fn parse_full_name(remote: &str) -> Option<String> {
    let s = remote.trim().trim_end_matches(".git");
    let idx = s.find("github.com")?;
    let path = &s[idx + "github.com".len()..];
    let path = path.trim_start_matches([':', '/']);
    let mut parts = path.splitn(2, '/');
    let owner = parts.next().filter(|v| !v.is_empty())?;
    let repo = parts.next().filter(|v| !v.is_empty())?;
    Some(format!("{owner}/{repo}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_https_remotes() {
        assert_eq!(
            parse_full_name("https://github.com/Ulyanique/labs.hub.proto-1.git").as_deref(),
            Some("Ulyanique/labs.hub.proto-1")
        );
        assert_eq!(
            parse_full_name("https://github.com/owner/repo").as_deref(),
            Some("owner/repo")
        );
    }

    #[test]
    fn parses_ssh_remotes() {
        assert_eq!(
            parse_full_name("git@github.com:owner/repo.git").as_deref(),
            Some("owner/repo")
        );
        assert_eq!(
            parse_full_name("ssh://git@github.com/owner/repo.git").as_deref(),
            Some("owner/repo")
        );
    }

    #[test]
    fn rejects_non_github_and_incomplete() {
        assert_eq!(parse_full_name("https://gitlab.com/owner/repo.git"), None);
        assert_eq!(parse_full_name("https://github.com/onlyowner"), None);
        assert_eq!(parse_full_name("https://github.com/owner/"), None);
        assert_eq!(parse_full_name(""), None);
    }

    #[test]
    fn trims_surrounding_whitespace() {
        assert_eq!(
            parse_full_name("  https://github.com/owner/repo.git  ").as_deref(),
            Some("owner/repo")
        );
    }

    fn info(owned_private: i64, scopes: &[&str]) -> TokenInfo {
        TokenInfo {
            login: "me".into(),
            owned_private_repos: owned_private,
            total_private_repos: owned_private + 2,
            public_repos: 17,
            scopes: scopes.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn lacks_private_access_only_when_account_has_private() {
        assert!(info(3, &[]).lacks_private_access(0));
        assert!(!info(3, &[]).lacks_private_access(1));
        assert!(!info(0, &[]).lacks_private_access(0));
    }

    #[test]
    fn parses_latest_commit_list() {
        let v: Vec<CommitInfo> = serde_json::from_str(r#"[{"sha": "0123456789abcdef"}]"#).unwrap();
        assert_eq!(v[0].sha, "0123456789abcdef");
        let empty: Vec<CommitInfo> = serde_json::from_str("[]").unwrap();
        assert!(empty.is_empty());
    }

    #[test]
    fn summary_mentions_counts_and_scopes() {
        let s = info(3, &["repo", "read:org"]).summary();
        assert!(s.contains("@me"));
        assert!(s.contains("приватных своих: 3"));
        assert!(s.contains("scopes: repo, read:org"));
        // Fine-grained tokens send no scopes header: no scopes suffix.
        assert!(!info(3, &[]).summary().contains("scopes"));
    }

    #[test]
    fn repo_cache_roundtrips() {
        let cache = RepoCache {
            etag: Some("W/\"abc\"".into()),
            fetched_at: 42,
            repos: vec![RepoInfo {
                name: "x".into(),
                full_name: "o/x".into(),
                private: true,
                archived: false,
                language: None,
                description: None,
                default_branch: Some("main".into()),
                clone_url: "u".into(),
                html_url: "h".into(),
                pushed_at: None,
                size: 0,
                is_template: false,
            }],
        };
        let s = serde_json::to_string(&cache).unwrap();
        let back: RepoCache = serde_json::from_str(&s).unwrap();
        assert_eq!(back.repos[0].full_name, "o/x");
        assert_eq!(back.etag.as_deref(), Some("W/\"abc\""));
    }
}
