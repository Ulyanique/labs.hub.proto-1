//! Repository grouping, families and freshness bookkeeping.

use super::*;

impl App {
    /// Append one event to the activity journal (best-effort;
    /// rotates the file to ~500 entries in the background).
    pub(crate) fn journal(&mut self, kind: crate::util::JournalKind, project: &str, msg: String) {
        let ev = crate::util::JournalEvent {
            ts: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0),
            kind,
            project: project.to_string(),
            msg,
        };
        crate::util::journal_append(&crate::config::journal_path(), &ev);
        self.journal_dirty = true;
        self.journal_count += 1;
        if self.journal_count.is_multiple_of(64) {
            let path = crate::config::journal_path();
            self.spawn(move |_tx, _ctx| {
                crate::util::journal_rotate_in_place(&path, 500);
            });
        }
    }

    /// Kick off the environment probe once (results land in the
    /// same cache Settings -> Диагностика uses).
    pub(crate) fn ensure_diag_tools(&mut self) {
        if self.diag.is_some() || self.diag_busy {
            return;
        }
        self.diag_busy = true;
        self.spawn(move |tx, ctx| {
            send(&tx, &ctx, Msg::DiagReady(crate::util::detect_tools()));
        });
    }

    /// Repository groups for the gallery: every repository is ONE card,
    /// its local copies (main + branch variants) live inside, on the
    /// project page. Returns (base, representative index, local copies).
    /// Other repository bases in the same name family (iterations
    /// of one idea), freshest first, excluding `base` itself.
    pub(crate) fn family_siblings(&self, base: &str) -> Vec<String> {
        let key = crate::util::family_key(base);
        let mut seen: Vec<(String, i64)> = Vec::new();
        for p in &self.projects {
            let b = base_of_project(p);
            if b == base || crate::util::family_key(&b) != key {
                continue;
            }
            let ts = p.last_commit_ts.unwrap_or(0);
            match seen.iter_mut().find(|(x, _)| x == &b) {
                Some((_, t)) => *t = (*t).max(ts),
                None => seen.push((b, ts)),
            }
        }
        seen.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        seen.into_iter().map(|(b, _)| b).collect()
    }

    pub(crate) fn family_count(&self, base: &str) -> usize {
        self.family_siblings(base).len() + 1
    }

    /// Local copy whose GitHub repository vanished (deleted,
    /// renamed, or the token lost access), judged against the last
    /// successful repository list. Unknown until one arrives.
    pub(crate) fn missing_on_github(&self, p: &Project) -> bool {
        if !p.is_local() {
            return false;
        }
        let (Some(names), Some(full)) = (&self.github_names, &p.repo_full_name) else {
            return false;
        };
        !names.contains(full)
    }

    pub(crate) fn repo_groups(&self) -> Vec<(String, usize, usize)> {
        let mut groups: Vec<(String, usize, usize)> = Vec::new();
        // Base → position in `groups` (was: linear find per project).
        let mut index: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        for (i, p) in self.projects.iter().enumerate() {
            let base = base_of_project(p);
            // Prefer the main local copy as the face of the group,
            // then any local variant, then the cloud card.
            let score = if p.is_local() && p.variant_of.is_none() {
                0
            } else if p.is_local() {
                1
            } else {
                2
            };
            match index.get(&base).copied() {
                Some(gi) => {
                    let g = &mut groups[gi];
                    let cur = &self.projects[g.1];
                    let cur_score = if cur.is_local() && cur.variant_of.is_none() {
                        0
                    } else if cur.is_local() {
                        1
                    } else {
                        2
                    };
                    if score < cur_score {
                        g.1 = i;
                    }
                    if p.is_local() {
                        g.2 += 1;
                    }
                }
                None => {
                    index.insert(base.clone(), groups.len());
                    groups.push((base, i, usize::from(p.is_local())));
                }
            }
        }
        groups
    }

    /// Project id whose git repo provides the branch list for a group
    /// (the main copy if present, else any local copy).
    pub(crate) fn branch_anchor(&self, base: &str) -> Option<String> {
        let mut fallback: Option<String> = None;
        for p in &self.projects {
            if base_of_project(p) != base || !p.is_local() {
                continue;
            }
            if p.variant_of.is_none() {
                return Some(p.id.clone());
            }
            if fallback.is_none() {
                fallback = Some(p.id.clone());
            }
        }
        fallback
    }

    pub(crate) fn record_whatsnew(&mut self, id: &str, subjects: Vec<String>, count: usize) {
        let (name, base) = match self.project(id) {
            Some(p) => (p.name.clone(), base_of_project(p)),
            None => (id.to_string(), id.to_string()),
        };
        let at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        self.whatsnew.retain(|e| e.id != id);
        self.whatsnew.insert(
            0,
            WhatsNewEntry {
                id: id.to_string(),
                name,
                base,
                subjects,
                total: count,
                at,
            },
        );
        self.whatsnew.truncate(60);
        if !self.whatsnew_open {
            self.whatsnew_unseen = self.whatsnew_unseen.saturating_add(1);
        }
    }

    pub(crate) fn mark_deps_stale(&mut self, id: &str) {
        if let Some(p) = self.project_mut(id) {
            p.deps_stale = true;
        }
        if !self.cfg.stale_deps.iter().any(|s| s == id) {
            self.cfg.stale_deps.push(id.to_string());
            self.cfg.save();
        }
    }

    pub(crate) fn clear_deps_stale(&mut self, id: &str) {
        if let Some(p) = self.project_mut(id) {
            p.deps_stale = false;
        }
        if self.cfg.stale_deps.iter().any(|s| s == id) {
            self.cfg.stale_deps.retain(|s| s != id);
            self.cfg.save();
        }
    }
}
