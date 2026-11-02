//! Pure business logic, deliberately kept free of GUI/side-effect deps so it
//! can be unit-tested in the offline harness (which does not compile
//! `src/app/*`). The app reaches these through `app::helpers` re-exports, so
//! existing call sites are untouched.

use crate::config::Config;
use crate::github::RepoInfo;
use crate::project::Project;

/// Repository a card belongs to: variants group under their base
/// folder, everything else under its own folder / repo name.
pub fn base_of_project(p: &Project) -> String {
    if let Some(v) = &p.variant_of {
        return v.clone();
    }
    p.folder_name().unwrap_or_else(|| p.id.clone())
}

/// Merge GitHub metadata into a scanned project. The last-commit timestamp
/// is the max of what the local copy reported and what GitHub reports, so a
/// behind copy never looks older than its remote.
pub fn attach_repo(mut p: Project, repo: &RepoInfo) -> Project {
    if let Some(ts) = repo
        .pushed_at
        .as_deref()
        .and_then(crate::util::parse_github_time)
    {
        p.last_commit_ts = Some(p.last_commit_ts.map_or(ts, |old| old.max(ts)));
    }
    p.repo = Some(repo.clone());
    p.repo_full_name = Some(repo.full_name.clone());
    p.language = repo.language.clone();
    p.description = repo.description.clone();
    p
}

/// A trimmed, case-insensitive search/filter substring matches a name; an
/// empty filter matches everything.
pub fn filter_match(filter: &str, name: &str) -> bool {
    let f = filter.trim().to_lowercase();
    f.is_empty() || name.to_lowercase().contains(&f)
}

/// First line of a block, clamped to 160 chars (cloud card previews).
pub fn first_line(s: &str) -> String {
    s.lines().next().unwrap_or("").chars().take(160).collect()
}

/// Clone lazily when the user opted into partial clones — or when
/// the repo is huge (>500 MiB per GitHub), where a full clone is
/// mostly waiting: blobs then fetch on demand.
pub fn want_partial_clone(cfg: &Config, repo: &RepoInfo) -> bool {
    cfg.partial_clone || repo.size > 500_000
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn project(id: &str, path: Option<&str>, variant: Option<&str>) -> Project {
        Project {
            id: id.into(),
            name: id.into(),
            description: None,
            path: path.map(PathBuf::from),
            repo: None,
            repo_full_name: None,
            kind: crate::project::Kind::Node,
            language: None,
            branch: None,
            dirty: false,
            behind: 0,
            upstream_gone: false,
            deps_stale: false,
            git_broken: false,
            variant_of: variant.map(|s| s.into()),
            is_git: false,
            hub: crate::project::HubFile::default(),
            last_commit_ts: None,
            root_commit: None,
            state: crate::project::State::Idle,
            preview_path: None,
        }
    }

    fn repo(pushed_at: Option<&str>, size: u64) -> RepoInfo {
        RepoInfo {
            name: "r".into(),
            full_name: "owner/r".into(),
            private: false,
            archived: false,
            language: Some("Rust".into()),
            description: Some("desc".into()),
            default_branch: Some("main".into()),
            clone_url: "https://x".into(),
            html_url: "https://x/r".into(),
            pushed_at: pushed_at.map(|s| s.into()),
            size,
            is_template: false,
        }
    }

    // -- base_of_project --------------------------------------------------

    #[test]
    fn base_variant_wins_over_folder() {
        let p = project("proj-123", Some("/x/y/real-folder"), Some("base-name"));
        assert_eq!(base_of_project(&p), "base-name");
    }

    #[test]
    fn base_uses_folder_name_when_no_variant() {
        let p = project("proj-123", Some("/x/y/real-folder"), None);
        assert_eq!(base_of_project(&p), "real-folder");
    }

    #[test]
    fn base_falls_back_to_id_when_no_path() {
        let p = project("proj-123", None, None);
        assert_eq!(base_of_project(&p), "proj-123");
    }

    // -- attach_repo ------------------------------------------------------

    #[test]
    fn attach_copies_metadata() {
        let p = attach_repo(
            project("t", None, None),
            &repo(Some("2026-01-02T03:04:05Z"), 10),
        );
        assert!(p.repo.is_some());
        assert_eq!(p.repo_full_name.as_deref(), Some("owner/r"));
        assert_eq!(p.language.as_deref(), Some("Rust"));
        assert_eq!(p.description.as_deref(), Some("desc"));
        assert!(p.last_commit_ts.is_some());
    }

    #[test]
    fn attach_keeps_higher_of_local_and_remote_ts() {
        let mut p = project("t", None, None);
        p.last_commit_ts = Some(i64::MAX); // local already "newer"
        let p = attach_repo(p, &repo(Some("2026-01-02T03:04:05Z"), 10));
        assert_eq!(p.last_commit_ts, Some(i64::MAX));
    }

    #[test]
    fn attach_without_pushed_at_leaves_ts_untouched() {
        let mut p = project("t", None, None);
        p.last_commit_ts = Some(42);
        let p = attach_repo(p, &repo(None, 10));
        assert_eq!(p.last_commit_ts, Some(42));
    }

    #[test]
    fn attach_unparseable_pushed_at_is_ignored() {
        let p = attach_repo(project("t", None, None), &repo(Some("not-a-date"), 10));
        assert_eq!(p.last_commit_ts, None);
    }

    // -- filter_match -----------------------------------------------------

    #[test]
    fn filter_empty_matches_all() {
        assert!(filter_match("", "Anything"));
        assert!(filter_match("   ", "Anything"));
    }

    #[test]
    fn filter_is_case_insensitive_substring() {
        assert!(filter_match("NODE", "Node.js prototype"));
        assert!(filter_match("proto", "my-prototype"));
        assert!(!filter_match("python", "Node.js prototype"));
    }

    #[test]
    fn filter_is_trimmed() {
        assert!(filter_match("  js ", "React JS app"));
    }

    // -- first_line -------------------------------------------------------

    #[test]
    fn first_line_empty_and_multiline() {
        assert_eq!(first_line(""), "");
        assert_eq!(first_line("one\ntwo\nthree"), "one");
    }

    #[test]
    fn first_line_clamped_to_160() {
        let long = "x".repeat(300);
        assert_eq!(first_line(&long).len(), 160);
        // clamp only the first line, not the whole block
        assert_eq!(first_line(&format!("{}\nrest", "x".repeat(300))).len(), 160);
    }

    // -- want_partial_clone ----------------------------------------------

    #[test]
    fn partial_clone_when_opted_in() {
        let cfg = Config {
            partial_clone: true,
            ..Config::default()
        };
        assert!(want_partial_clone(&cfg, &repo(None, 1)));
    }

    #[test]
    fn partial_clone_for_huge_repos() {
        let cfg = Config::default(); // partial_clone = false
        assert!(want_partial_clone(&cfg, &repo(None, 500_001)));
    }

    #[test]
    fn no_partial_clone_for_small_repos() {
        let cfg = Config::default(); // partial_clone = false
        assert!(!want_partial_clone(&cfg, &repo(None, 500_000)));
        assert!(!want_partial_clone(&cfg, &repo(None, 0)));
    }
}
