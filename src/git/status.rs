//! Working directory status.

use super::model::*;
use anyhow::Result;
use git2::{Repository, Status, StatusOptions};

/// A file (absolute path under `root`, the working directory) that git ignores and does
/// not track: its changes never show in the status. Tracked files matching an ignore rule do.
pub fn is_untracked_ignored(repo: &Repository, root: &std::path::Path, path: &std::path::Path) -> bool {
    let Ok(rel) = path.strip_prefix(root) else { return false };
    if rel.as_os_str().is_empty() || !repo.is_path_ignored(rel).unwrap_or(false) {
        return false;
    }
    let Ok(mut index) = repo.index() else { return false };
    let _ = index.read(false);
    index.get_path(rel, 0).is_none()
}

pub fn load_status(repo: &Repository) -> Result<WorkStatus> {
    if repo.is_bare() {
        return Ok(WorkStatus::default());
    }
    let mut opts = StatusOptions::new();
    opts.include_untracked(true)
        .recurse_untracked_dirs(true)
        .include_ignored(false)
        .renames_head_to_index(true)
        .renames_index_to_workdir(true)
        .exclude_submodules(false);
    let statuses = repo.statuses(Some(&mut opts))?;
    let mut st = WorkStatus::default();
    for e in statuses.iter() {
        let s = e.status();
        if s.contains(Status::IGNORED) {
            continue;
        }
        if s.contains(Status::CONFLICTED) {
            st.conflicted.push(FileChange::new(e.path().unwrap_or_default().to_string(), None, ChangeKind::Conflicted));
            continue;
        }
        // index (staged)
        if s.intersects(
            Status::INDEX_NEW | Status::INDEX_MODIFIED | Status::INDEX_DELETED | Status::INDEX_RENAMED | Status::INDEX_TYPECHANGE,
        ) {
            let kind = if s.contains(Status::INDEX_NEW) {
                ChangeKind::Added
            } else if s.contains(Status::INDEX_DELETED) {
                ChangeKind::Deleted
            } else if s.contains(Status::INDEX_RENAMED) {
                ChangeKind::Renamed
            } else if s.contains(Status::INDEX_TYPECHANGE) {
                ChangeKind::Typechange
            } else {
                ChangeKind::Modified
            };
            let (path, old_path) = match e.head_to_index() {
                Some(d) => {
                    let np = d.new_file().path().map(|p| p.to_string_lossy().replace('\\', "/"));
                    let op = d.old_file().path().map(|p| p.to_string_lossy().replace('\\', "/"));
                    let path = np.clone().or(op.clone()).unwrap_or_default();
                    (path, if kind == ChangeKind::Renamed { op } else { None })
                }
                None => (e.path().unwrap_or_default().to_string(), None),
            };
            st.staged.push(FileChange::new(path, old_path, kind));
        }
        if s.intersects(
            Status::WT_NEW | Status::WT_MODIFIED | Status::WT_DELETED | Status::WT_RENAMED | Status::WT_TYPECHANGE,
        ) {
            let kind = if s.contains(Status::WT_NEW) {
                ChangeKind::Untracked
            } else if s.contains(Status::WT_DELETED) {
                ChangeKind::Deleted
            } else if s.contains(Status::WT_RENAMED) {
                ChangeKind::Renamed
            } else if s.contains(Status::WT_TYPECHANGE) {
                ChangeKind::Typechange
            } else {
                ChangeKind::Modified
            };
            let (path, old_path) = match e.index_to_workdir() {
                Some(d) => {
                    let np = d.new_file().path().map(|p| p.to_string_lossy().replace('\\', "/"));
                    let op = d.old_file().path().map(|p| p.to_string_lossy().replace('\\', "/"));
                    let path = np.clone().or(op.clone()).unwrap_or_default();
                    (path, if kind == ChangeKind::Renamed { op } else { None })
                }
                None => (e.path().unwrap_or_default().to_string(), None),
            };
            st.unstaged.push(FileChange::new(path, old_path, kind));
        }
    }
    st.unstaged.sort_by(|a, b| a.path.cmp(&b.path));
    st.staged.sort_by(|a, b| a.path.cmp(&b.path));
    st.conflicted.sort_by(|a, b| a.path.cmp(&b.path));
    classify(repo, &mut st.unstaged, false);
    classify(repo, &mut st.staged, true);
    Ok(st)
}

/// Above this many modified files, whitespace / mode-only detection is skipped.
const CLASSIFY_LIMIT: usize = 5000;

/// Flags modified files whose change is only about whitespace, line endings or file mode.
fn classify(repo: &Repository, files: &mut [FileChange], staged: bool) {
    let modified: Vec<usize> = (0..files.len()).filter(|&i| files[i].kind == ChangeKind::Modified).collect();
    if modified.is_empty() || modified.len() > CLASSIFY_LIMIT {
        return;
    }
    let mut opts = git2::DiffOptions::new();
    opts.context_lines(0).include_untracked(false).ignore_submodules(true);
    if modified.len() <= 64 {
        // a few files: restrict the diff to them
        opts.disable_pathspec_match(true);
        for &i in &modified {
            opts.pathspec(&files[i].path);
        }
    }
    let diff = if staged {
        let head = repo.head().ok().and_then(|h| h.peel_to_tree().ok());
        repo.diff_tree_to_index(head.as_ref(), None, Some(&mut opts))
    } else {
        repo.diff_index_to_workdir(None, Some(&mut opts))
    };
    let Ok(diff) = diff else { return };
    let mut found = std::collections::HashMap::new();
    for i in 0..diff.deltas().len() {
        let Some(d) = diff.get_delta(i) else { continue };
        if d.status() != git2::Delta::Modified {
            continue;
        }
        let Some(p) = d.new_file().path() else { continue };
        if let Some(n) = super::diff::classify_delta(&diff, i) {
            found.insert(p.to_string_lossy().replace('\\', "/"), n);
        }
    }
    for &i in &modified {
        files[i].noise = found.get(&files[i].path).copied();
    }
}

pub fn stage_paths(repo: &Repository, paths: &[String]) -> Result<()> {
    let mut index = repo.index()?;
    let workdir = repo.workdir().ok_or_else(|| anyhow::anyhow!("bare repository"))?.to_path_buf();
    for p in paths {
        let full = workdir.join(p);
        if full.exists() || full.symlink_metadata().is_ok() {
            index.add_path(std::path::Path::new(p))?;
        } else {
            index.remove_path(std::path::Path::new(p))?;
        }
    }
    index.write()?;
    Ok(())
}

pub fn stage_all(repo: &Repository) -> Result<()> {
    let mut index = repo.index()?;
    index.add_all(["*"].iter(), git2::IndexAddOption::DEFAULT, None)?;
    index.update_all(["*"].iter(), None)?;
    index.write()?;
    Ok(())
}

pub fn unstage_paths(repo: &Repository, paths: &[String]) -> Result<()> {
    match repo.head().ok().and_then(|h| h.peel_to_commit().ok()) {
        Some(head) => {
            let objs: Vec<&str> = paths.iter().map(|s| s.as_str()).collect();
            repo.reset_default(Some(head.as_object()), objs.iter())?;
        }
        None => {
            // unborn branch: remove from index
            let mut index = repo.index()?;
            for p in paths {
                let _ = index.remove_path(std::path::Path::new(p));
            }
            index.write()?;
        }
    }
    Ok(())
}

pub fn unstage_all(repo: &Repository) -> Result<()> {
    match repo.head().ok().and_then(|h| h.peel_to_commit().ok()) {
        Some(head) => {
            repo.reset(head.as_object(), git2::ResetType::Mixed, None)?;
        }
        None => {
            let mut index = repo.index()?;
            index.clear()?;
            index.write()?;
        }
    }
    Ok(())
}

/// Discards working directory changes of the given paths (restores from index,
/// removes untracked files).
pub fn discard_paths(repo: &Repository, changes: &[FileChange]) -> Result<()> {
    let workdir = repo.workdir().ok_or_else(|| anyhow::anyhow!("bare repository"))?.to_path_buf();
    let mut checkout_paths = Vec::new();
    for c in changes {
        if c.kind == ChangeKind::Untracked {
            let p = workdir.join(&c.path);
            if p.is_dir() {
                std::fs::remove_dir_all(&p)?;
            } else if p.exists() {
                std::fs::remove_file(&p)?;
            }
        } else {
            checkout_paths.push(c.path.clone());
            if let Some(o) = &c.old_path {
                checkout_paths.push(o.clone());
            }
        }
    }
    if !checkout_paths.is_empty() {
        let mut cb = git2::build::CheckoutBuilder::new();
        cb.force();
        for p in &checkout_paths {
            cb.path(p);
        }
        repo.checkout_index(None, Some(&mut cb))?;
    }
    Ok(())
}

/// Appends a pattern to .gitignore.
pub fn ignore_pattern(repo: &Repository, pattern: &str) -> Result<()> {
    let workdir = repo.workdir().ok_or_else(|| anyhow::anyhow!("bare repository"))?;
    let path = workdir.join(".gitignore");
    let mut content = std::fs::read_to_string(&path).unwrap_or_default();
    if !content.is_empty() && !content.ends_with('\n') {
        content.push('\n');
    }
    content.push_str(pattern);
    content.push('\n');
    std::fs::write(path, content)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignored_files_do_not_count_unless_tracked() {
        let dir = std::env::temp_dir().join(format!("fg-ignored-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let repo = Repository::init(&dir).unwrap();
        std::fs::create_dir_all(dir.join("build/deep")).unwrap();
        for f in ["build/deep/a.o", "keep.log", "other.log", "src.txt"] {
            std::fs::write(dir.join(f), "x").unwrap();
        }
        // keep.log is tracked although it matches a rule added later
        let mut index = repo.index().unwrap();
        index.add_path(std::path::Path::new("keep.log")).unwrap();
        index.write().unwrap();
        std::fs::write(dir.join(".gitignore"), "build/\n*.log\n").unwrap();
        let ignored = |f: &str| is_untracked_ignored(&repo, &dir, &dir.join(f));
        assert!(ignored("build/deep/a.o"));
        assert!(ignored("other.log"));
        assert!(!ignored("keep.log"));
        assert!(!ignored("src.txt"));
        assert!(!ignored(".gitignore"));
        assert!(!is_untracked_ignored(&repo, &dir, &dir));
        assert!(!is_untracked_ignored(&repo, &dir, std::path::Path::new("/elsewhere/other.log")));
        // the rules are read again when they change
        std::fs::write(dir.join(".gitignore"), "build/\n# no more log rule\n").unwrap();
        assert!(!ignored("other.log"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
