//! Diff generation and partial (hunk / line) staging.

use super::model::*;
use anyhow::{anyhow, Result};
use git2::{Diff, DiffFindOptions, DiffOptions, Oid, Patch, Repository};
use std::collections::HashSet;

const MAX_DIFF_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiffSource {
    /// index -> workdir
    Unstaged,
    /// HEAD -> index
    Staged,
    /// first parent -> commit
    Commit(Oid),
    /// a -> b
    Range(Oid, Oid),
}

fn base_opts(path: &str, context: u32) -> DiffOptions {
    let mut o = DiffOptions::new();
    o.pathspec(path)
        .disable_pathspec_match(true)
        .context_lines(context)
        .include_untracked(true)
        .recurse_untracked_dirs(true)
        .show_untracked_content(true)
        .ignore_submodules(false);
    o
}

fn commit_tree<'r>(repo: &'r Repository, oid: Oid) -> Result<git2::Tree<'r>> {
    Ok(repo.find_commit(oid)?.tree()?)
}

fn parent_tree<'r>(repo: &'r Repository, oid: Oid) -> Option<git2::Tree<'r>> {
    repo.find_commit(oid).ok()?.parent(0).ok()?.tree().ok()
}

fn head_tree(repo: &Repository) -> Option<git2::Tree<'_>> {
    repo.head().ok()?.peel_to_tree().ok()
}

/// Diff of one file. With `ignore_ws`, hunks are computed ignoring whitespace (and line
/// endings) when the file has such changes; `noise` / `eol_changes` always describe the real diff.
pub fn file_diff(repo: &Repository, src: &DiffSource, path: &str, old_path: Option<&str>, context: u32, ignore_ws: bool) -> Result<FileDiff> {
    let mut fd = file_diff_with(repo, src, path, old_path, context, false)?;
    let has_ws = fd.noise.is_some() || fd.eol_changes != (0, 0) || fd.has_ws_changes;
    if ignore_ws && has_ws && !fd.binary && !fd.too_large && !fd.hunks.is_empty() {
        let w = file_diff_with(repo, src, path, old_path, context, true)?;
        fd.hunks = w.hunks;
        fd.additions = w.additions;
        fd.deletions = w.deletions;
        fd.ws_ignored = true;
    }
    Ok(fd)
}

fn file_diff_with(repo: &Repository, src: &DiffSource, path: &str, old_path: Option<&str>, context: u32, ignore_ws: bool) -> Result<FileDiff> {
    let mut opts = base_opts(path, context);
    if let Some(op) = old_path {
        opts.pathspec(op);
    }
    if ignore_ws {
        opts.ignore_whitespace(true);
    }
    let mut diff = match src {
        DiffSource::Unstaged => repo.diff_index_to_workdir(None, Some(&mut opts))?,
        DiffSource::Staged => {
            let t = head_tree(repo);
            repo.diff_tree_to_index(t.as_ref(), None, Some(&mut opts))?
        }
        DiffSource::Commit(oid) => {
            let new = commit_tree(repo, *oid)?;
            let old = parent_tree(repo, *oid);
            repo.diff_tree_to_tree(old.as_ref(), Some(&new), Some(&mut opts))?
        }
        DiffSource::Range(a, b) => {
            let old = commit_tree(repo, *a)?;
            let new = commit_tree(repo, *b)?;
            repo.diff_tree_to_tree(Some(&old), Some(&new), Some(&mut opts))?
        }
    };
    if old_path.is_some() {
        let mut fo = DiffFindOptions::new();
        fo.renames(true);
        diff.find_similar(Some(&mut fo))?;
    }
    let mut out = None;
    for i in 0..diff.deltas().len() {
        let delta = diff.get_delta(i).unwrap();
        let np = delta.new_file().path().map(|p| p.to_string_lossy().replace('\\', "/"));
        let op = delta.old_file().path().map(|p| p.to_string_lossy().replace('\\', "/"));
        if np.as_deref() == Some(path) || op.as_deref() == Some(path) {
            out = Some(patch_to_file_diff(&diff, i)?);
            break;
        }
    }
    let mut fd = out.unwrap_or_else(|| FileDiff { path: path.to_string(), ..Default::default() });
    if fd.path.is_empty() {
        fd.path = path.to_string();
    }
    Ok(fd)
}

pub fn patch_to_file_diff(diff: &Diff, idx: usize) -> Result<FileDiff> {
    let delta = diff.get_delta(idx).ok_or_else(|| anyhow!("missing delta"))?;
    let path = delta
        .new_file()
        .path()
        .or(delta.old_file().path())
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default();
    let old_path = if delta.status() == git2::Delta::Renamed || delta.status() == git2::Delta::Copied {
        delta.old_file().path().map(|p| p.to_string_lossy().replace('\\', "/"))
    } else {
        None
    };
    let submodule = delta.new_file().mode() == git2::FileMode::Commit || delta.old_file().mode() == git2::FileMode::Commit;
    let mut fd = FileDiff { path, old_path, submodule, ..Default::default() };
    let (om, nm) = (u32::from(delta.old_file().mode()), u32::from(delta.new_file().mode()));
    let mode_changed = om != nm && om != 0 && nm != 0;
    if mode_changed {
        fd.mode_change = Some((om, nm));
    }
    if delta.status() == git2::Delta::Modified {
        let (o, n) = (delta.old_file().id(), delta.new_file().id());
        if !o.is_zero() && o == n {
            fd.noise = Some(Noise { mode: mode_changed, ..Default::default() });
        }
    }
    if delta.new_file().size() as usize > MAX_DIFF_BYTES || delta.old_file().size() as usize > MAX_DIFF_BYTES {
        fd.too_large = true;
        return Ok(fd);
    }
    let patch = match Patch::from_diff(diff, idx)? {
        Some(p) => p,
        None => {
            fd.binary = true;
            return Ok(fd);
        }
    };
    if delta.flags().is_binary() {
        fd.binary = true;
        return Ok(fd);
    }
    let a = analyze(&patch, false);
    fd.eol_changes = (a.crlf_to_lf, a.lf_to_crlf);
    fd.has_ws_changes = a.eol || a.ws;
    if delta.status() == git2::Delta::Modified && !a.real {
        fd.noise = Some(Noise { mode: mode_changed, eol: a.eol, whitespace: a.ws });
    }
    for h in 0..patch.num_hunks() {
        let (hunk, nlines) = patch.hunk(h)?;
        let mut lines = Vec::with_capacity(nlines);
        for l in 0..nlines {
            let line = patch.line_in_hunk(h, l)?;
            let kind = match line.origin() {
                '+' => LineKind::Add,
                '-' => LineKind::Del,
                '=' | '>' | '<' => LineKind::NoNewline,
                _ => LineKind::Context,
            };
            let raw = line.content();
            let raw = raw.strip_suffix(b"\n").unwrap_or(raw);
            let content = match std::str::from_utf8(raw) {
                Ok(s) => s.to_string(),
                Err(_) => {
                    fd.lossy = true;
                    String::from_utf8_lossy(raw).into_owned()
                }
            };
            match kind {
                LineKind::Add => fd.additions += 1,
                LineKind::Del => fd.deletions += 1,
                _ => {}
            }
            if kind == LineKind::NoNewline {
                lines.push(DiffLine { kind, old_no: None, new_no: None, content: "\\ No newline at end of file".into() });
            } else {
                lines.push(DiffLine { kind, old_no: line.old_lineno(), new_no: line.new_lineno(), content });
            }
        }
        if !fd.lfs_pointer {
            fd.lfs_pointer = lines.iter().any(|l| l.content.starts_with("version https://git-lfs.github.com/spec/"));
        }
        fd.hunks.push(Hunk {
            header: String::from_utf8_lossy(hunk.header()).trim_end().to_string(),
            old_start: hunk.old_start(),
            old_lines: hunk.old_lines(),
            new_start: hunk.new_start(),
            new_lines: hunk.new_lines(),
            lines,
        });
    }
    Ok(fd)
}

#[derive(Default)]
struct Analysis {
    /// some changed line differs by more than whitespace
    real: bool,
    eol: bool,
    ws: bool,
    crlf_to_lf: usize,
    lf_to_crlf: usize,
}

/// Compares the removed and added lines of a patch, change block by change block.
fn analyze(patch: &Patch, stop_on_real: bool) -> Analysis {
    fn strip(l: &[u8], c: u8) -> (&[u8], bool) {
        match l.strip_suffix(&[c]) {
            Some(x) => (x, true),
            None => (l, false),
        }
    }
    fn block(a: &mut Analysis, dels: &[&[u8]], adds: &[&[u8]]) {
        if dels.is_empty() && adds.is_empty() {
            return;
        }
        if dels.len() != adds.len() {
            a.real = true;
        }
        for (x, y) in dels.iter().zip(adds.iter()) {
            let (x, _) = strip(x, b'\n');
            let (y, _) = strip(y, b'\n');
            if x == y {
                // only the newline at end of file differs
                a.eol = true;
                continue;
            }
            let (xs, xcr) = strip(x, b'\r');
            let (ys, ycr) = strip(y, b'\r');
            if xcr != ycr {
                if xcr {
                    a.crlf_to_lf += 1;
                } else {
                    a.lf_to_crlf += 1;
                }
            }
            if xs == ys {
                a.eol = true;
            } else if xs.iter().filter(|c| !c.is_ascii_whitespace()).eq(ys.iter().filter(|c| !c.is_ascii_whitespace())) {
                a.ws = true;
                if xcr != ycr {
                    a.eol = true;
                }
            } else {
                a.real = true;
            }
        }
    }
    let mut a = Analysis::default();
    for h in 0..patch.num_hunks() {
        let Ok((_, n)) = patch.hunk(h) else {
            a.real = true;
            break;
        };
        let (mut dels, mut adds): (Vec<&[u8]>, Vec<&[u8]>) = (Vec::new(), Vec::new());
        for l in 0..n {
            let Ok(line) = patch.line_in_hunk(h, l) else { continue };
            match line.origin() {
                '-' => {
                    if !adds.is_empty() {
                        block(&mut a, &dels, &adds);
                        dels.clear();
                        adds.clear();
                    }
                    dels.push(line.content());
                }
                '+' => adds.push(line.content()),
                '<' | '>' => a.eol = true,
                '=' => {}
                _ => {
                    block(&mut a, &dels, &adds);
                    dels.clear();
                    adds.clear();
                }
            }
        }
        block(&mut a, &dels, &adds);
        if a.real && stop_on_real {
            break;
        }
    }
    a
}

/// Whitespace / line-ending / mode-only classification of a modified file's patch.
fn noise_of(patch: &Patch, mode: bool) -> Option<Noise> {
    let delta = patch.delta();
    if delta.flags().is_binary() {
        let (o, n) = (delta.old_file().id(), delta.new_file().id());
        return (!o.is_zero() && o == n).then_some(Noise { mode, ..Default::default() });
    }
    let a = analyze(patch, true);
    (!a.real).then_some(Noise { mode, eol: a.eol, whitespace: a.ws })
}

/// Classifies delta `i` of `diff` (see [`Noise`]); None for real content changes.
pub fn classify_delta(diff: &Diff, i: usize) -> Option<Noise> {
    let d = diff.get_delta(i)?;
    if d.status() != git2::Delta::Modified {
        return None;
    }
    let mode = d.old_file().mode() != d.new_file().mode();
    let (o, n) = (d.old_file().id(), d.new_file().id());
    if !o.is_zero() && o == n {
        return Some(Noise { mode, ..Default::default() });
    }
    if d.old_file().size() as usize > MAX_DIFF_BYTES || d.new_file().size() as usize > MAX_DIFF_BYTES {
        return None;
    }
    let patch = Patch::from_diff(diff, i).ok()??;
    noise_of(&patch, mode)
}

fn delta_kind(d: git2::Delta) -> ChangeKind {
    match d {
        git2::Delta::Added => ChangeKind::Added,
        git2::Delta::Deleted => ChangeKind::Deleted,
        git2::Delta::Renamed => ChangeKind::Renamed,
        git2::Delta::Copied => ChangeKind::Copied,
        git2::Delta::Typechange => ChangeKind::Typechange,
        git2::Delta::Untracked => ChangeKind::Untracked,
        git2::Delta::Conflicted => ChangeKind::Conflicted,
        _ => ChangeKind::Modified,
    }
}

/// Lists changed files of a diff with line statistics.
pub fn diff_files(diff: &mut Diff, with_stats: bool) -> Result<Vec<FileChange>> {
    let mut fo = DiffFindOptions::new();
    fo.renames(true).copies(false);
    diff.find_similar(Some(&mut fo))?;
    let n = diff.deltas().len();
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let d = diff.get_delta(i).unwrap();
        let path = d
            .new_file()
            .path()
            .or(d.old_file().path())
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        let kind = delta_kind(d.status());
        let old_path = if kind == ChangeKind::Renamed || kind == ChangeKind::Copied {
            d.old_file().path().map(|p| p.to_string_lossy().replace('\\', "/"))
        } else {
            None
        };
        let (mut additions, mut deletions) = (0, 0);
        let mut noise = None;
        let mode = d.old_file().mode() != d.new_file().mode();
        if kind == ChangeKind::Modified && !d.old_file().id().is_zero() && d.old_file().id() == d.new_file().id() {
            noise = Some(Noise { mode, ..Default::default() });
        } else if with_stats && n <= 3000 {
            if let Ok(Some(p)) = Patch::from_diff(diff, i) {
                if let Ok((_, a, dl)) = p.line_stats() {
                    additions = a;
                    deletions = dl;
                }
                if kind == ChangeKind::Modified {
                    noise = noise_of(&p, mode);
                }
            }
        }
        out.push(FileChange { path, old_path, kind, additions, deletions, noise });
    }
    Ok(out)
}

pub fn commit_details(repo: &Repository, oid: Oid) -> Result<CommitDetails> {
    let c = repo.find_commit(oid)?;
    let new = c.tree()?;
    let old = c.parent(0).ok().and_then(|p| p.tree().ok());
    let mut opts = DiffOptions::new();
    opts.ignore_submodules(false);
    let mut diff = repo.diff_tree_to_tree(old.as_ref(), Some(&new), Some(&mut opts))?;
    let files = diff_files(&mut diff, true)?;
    let msg = String::from_utf8_lossy(c.message_bytes()).to_string();
    let mut it = msg.splitn(2, '\n');
    let summary = it.next().unwrap_or_default().trim_end().to_string();
    let body = it.next().unwrap_or_default().trim().to_string();
    let a = c.author();
    let cm = c.committer();
    let signature = repo.extract_signature(&oid, None).ok().map(|(s, _)| String::from_utf8_lossy(&s).to_string()).filter(|s| !s.trim().is_empty());
    Ok(CommitDetails {
        oid,
        parents: c.parent_ids().collect(),
        summary,
        body,
        author: String::from_utf8_lossy(a.name_bytes()).into(),
        author_email: String::from_utf8_lossy(a.email_bytes()).into(),
        author_time: a.when().seconds(),
        author_offset: a.when().offset_minutes(),
        committer: String::from_utf8_lossy(cm.name_bytes()).into(),
        committer_email: String::from_utf8_lossy(cm.email_bytes()).into(),
        committer_time: cm.when().seconds(),
        committer_offset: cm.when().offset_minutes(),
        files,
        signature,
    })
}

/// All file paths of the tree of a commit.
pub fn tree_files(repo: &Repository, oid: Oid) -> Result<Vec<String>> {
    let tree = repo.find_commit(oid)?.tree()?;
    let mut out = Vec::new();
    tree.walk(git2::TreeWalkMode::PreOrder, |root, entry| {
        if entry.kind() == Some(git2::ObjectType::Blob) || entry.kind() == Some(git2::ObjectType::Commit) {
            out.push(format!("{root}{}", String::from_utf8_lossy(entry.name_bytes())));
        }
        git2::TreeWalkResult::Ok
    })?;
    Ok(out)
}

pub fn compare_commits(repo: &Repository, a: Oid, b: Oid) -> Result<Vec<FileChange>> {
    let old = commit_tree(repo, a)?;
    let new = commit_tree(repo, b)?;
    let mut diff = repo.diff_tree_to_tree(Some(&old), Some(&new), None)?;
    diff_files(&mut diff, true)
}

/// One commit of a branch comparison.
#[derive(Clone, Debug)]
pub struct RangeCommit {
    pub oid: Oid,
    pub summary: String,
    pub author: String,
    pub time: i64,
}

/// What a branch brings compared to another (a pull request): its commits since the
/// merge base, and the files changed between the merge base and the branch tip.
#[derive(Clone, Debug)]
pub struct BranchChanges {
    pub base: Oid,
    pub tip: Oid,
    pub target_tip: Oid,
    /// refs actually used, e.g. "origin/feature" and "origin/main"
    pub source_ref: String,
    pub target_ref: String,
    pub commits: Vec<RangeCommit>,
    /// more commits than listed
    pub truncated: bool,
    pub files: Vec<FileChange>,
}

fn first_commit(repo: &Repository, refs: &[String]) -> Option<(String, Oid)> {
    refs.iter().find_map(|r| {
        let c = repo.revparse_single(r).ok()?.peel_to_commit().ok()?;
        Some((r.trim_start_matches("refs/remotes/").trim_start_matches("refs/heads/").to_string(), c.id()))
    })
}

/// Compares the first existing ref of `source_refs` with the first of `target_refs`.
pub fn branch_changes(repo: &Repository, source_refs: &[String], target_refs: &[String]) -> Result<BranchChanges> {
    const MAX_COMMITS: usize = 300;
    let names = |refs: &[String]| refs.first().map(|r| r.trim_start_matches("refs/remotes/").trim_start_matches("refs/heads/").to_string()).unwrap_or_default();
    let (source_ref, tip) = first_commit(repo, source_refs).ok_or_else(|| anyhow!("Branch {} is not in this repository yet", names(source_refs)))?;
    let (target_ref, target_tip) = first_commit(repo, target_refs).ok_or_else(|| anyhow!("Branch {} is not in this repository yet", names(target_refs)))?;
    let base = repo.merge_base(target_tip, tip)?;
    let mut walk = repo.revwalk()?;
    walk.push(tip)?;
    walk.hide(target_tip)?;
    walk.set_sorting(git2::Sort::TOPOLOGICAL | git2::Sort::TIME)?;
    let mut commits = Vec::new();
    let mut truncated = false;
    for oid in walk {
        if commits.len() >= MAX_COMMITS {
            truncated = true;
            break;
        }
        let c = repo.find_commit(oid?)?;
        commits.push(RangeCommit {
            oid: c.id(),
            summary: super::util::StrExt::s(c.summary()),
            author: c.author().name().unwrap_or_default().to_string(),
            time: c.time().seconds(),
        });
    }
    let files = compare_commits(repo, base, tip)?;
    Ok(BranchChanges { base, tip, target_tip, source_ref, target_ref, commits, truncated, files })
}

/// Returns the content of a file at a commit (or the working copy when `oid` is None).
pub fn file_at(repo: &Repository, oid: Option<Oid>, path: &str) -> Result<Vec<u8>> {
    match oid {
        Some(o) => {
            let tree = commit_tree(repo, o)?;
            let entry = tree.get_path(std::path::Path::new(path))?;
            let blob = repo.find_blob(entry.id())?;
            Ok(blob.content().to_vec())
        }
        None => {
            let wd = repo.workdir().ok_or_else(|| anyhow!("bare repository"))?;
            Ok(std::fs::read(wd.join(path))?)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatchMode {
    /// stage selected lines (unstaged diff -> index)
    Stage,
    /// unstage selected lines (staged diff -> index, reversed)
    Unstage,
    /// discard selected lines (unstaged diff -> workdir, reversed)
    Discard,
}

/// Part of a file to stage / unstage / discard: a hunk and its selected lines (`None` = all).
pub type PatchPart = (Hunk, Option<HashSet<usize>>);

/// Builds a single-hunk unified patch containing only the selected lines.
/// `selected == None` means the whole hunk.
pub fn build_partial_patch(path: &str, hunk: &Hunk, selected: Option<&HashSet<usize>>, mode: PatchMode) -> Option<String> {
    let reverse = mode != PatchMode::Stage;
    let is_sel = |i: usize| selected.map(|s| s.contains(&i)).unwrap_or(true);
    let mut body = String::new();
    let (mut old_n, mut new_n) = (0u32, 0u32);
    let mut changed = false;
    let mut last_emitted = false;
    for (i, l) in hunk.lines.iter().enumerate() {
        let emit = |body: &mut String, prefix: char| {
            body.push(prefix);
            body.push_str(&l.content);
            body.push('\n');
        };
        match l.kind {
            LineKind::Context => {
                emit(&mut body, ' ');
                old_n += 1;
                new_n += 1;
                last_emitted = true;
            }
            LineKind::NoNewline => {
                if last_emitted {
                    body.push_str("\\ No newline at end of file\n");
                }
            }
            LineKind::Add => {
                let sel = is_sel(i);
                if !reverse {
                    if sel {
                        emit(&mut body, '+');
                        new_n += 1;
                        changed = true;
                        last_emitted = true;
                    } else {
                        last_emitted = false;
                    }
                } else if sel {
                    emit(&mut body, '-');
                    old_n += 1;
                    changed = true;
                    last_emitted = true;
                } else {
                    emit(&mut body, ' ');
                    old_n += 1;
                    new_n += 1;
                    last_emitted = true;
                }
            }
            LineKind::Del => {
                let sel = is_sel(i);
                if !reverse {
                    if sel {
                        emit(&mut body, '-');
                        old_n += 1;
                        changed = true;
                    } else {
                        emit(&mut body, ' ');
                        old_n += 1;
                        new_n += 1;
                    }
                    last_emitted = true;
                } else if sel {
                    emit(&mut body, '+');
                    new_n += 1;
                    changed = true;
                    last_emitted = true;
                } else {
                    last_emitted = false;
                }
            }
        }
    }
    if !changed {
        return None;
    }
    // position of the preimage in the target file (0-based)
    let pos = if !reverse {
        if hunk.old_lines == 0 { hunk.old_start } else { hunk.old_start.saturating_sub(1) }
    } else if hunk.new_lines == 0 {
        hunk.new_start
    } else {
        hunk.new_start.saturating_sub(1)
    };
    let new_file = old_n == 0 && pos == 0 && !reverse && hunk.old_start == 0;
    let old_start = if old_n == 0 { pos } else { pos + 1 };
    let new_start = pos + 1;
    let mut patch = String::new();
    patch.push_str(&format!("diff --git a/{path} b/{path}\n"));
    if new_file {
        patch.push_str("new file mode 100644\n");
        patch.push_str("--- /dev/null\n");
    } else {
        patch.push_str(&format!("--- a/{path}\n"));
    }
    patch.push_str(&format!("+++ b/{path}\n"));
    patch.push_str(&format!("@@ -{old_start},{old_n} +{new_start},{new_n} @@\n"));
    patch.push_str(&body);
    Some(patch)
}

pub fn apply_partial(repo: &Repository, path: &str, hunk: &Hunk, selected: Option<&HashSet<usize>>, mode: PatchMode) -> Result<()> {
    let patch = build_partial_patch(path, hunk, selected, mode).ok_or_else(|| anyhow!("Nothing selected"))?;
    let diff = Diff::from_buffer(patch.as_bytes())?;
    let loc = match mode {
        PatchMode::Stage | PatchMode::Unstage => git2::ApplyLocation::Index,
        PatchMode::Discard => git2::ApplyLocation::WorkDir,
    };
    repo.apply(&diff, loc, None)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hunk() -> Hunk {
        Hunk {
            header: String::new(),
            old_start: 1,
            old_lines: 3,
            new_start: 1,
            new_lines: 3,
            lines: vec![
                DiffLine { kind: LineKind::Context, old_no: Some(1), new_no: Some(1), content: "a".into() },
                DiffLine { kind: LineKind::Del, old_no: Some(2), new_no: None, content: "b".into() },
                DiffLine { kind: LineKind::Add, old_no: None, new_no: Some(2), content: "B".into() },
                DiffLine { kind: LineKind::Context, old_no: Some(3), new_no: Some(3), content: "c".into() },
            ],
        }
    }

    #[test]
    fn stage_only_addition() {
        let sel: HashSet<usize> = [2].into_iter().collect();
        let p = build_partial_patch("f.txt", &hunk(), Some(&sel), PatchMode::Stage).unwrap();
        assert!(p.contains("@@ -1,3 +1,4 @@"));
        assert!(p.contains("\n b\n+B\n"));
    }

    #[test]
    fn unstage_only_deletion() {
        let sel: HashSet<usize> = [1].into_iter().collect();
        let p = build_partial_patch("f.txt", &hunk(), Some(&sel), PatchMode::Unstage).unwrap();
        // reverse: deletion re-added, unselected addition kept as context
        assert!(p.contains("@@ -1,3 +1,4 @@"));
        assert!(p.contains("+b\n B\n"));
    }

    #[test]
    fn real_apply_roundtrip() {
        let dir = std::env::temp_dir().join(format!("fg-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let repo = Repository::init(&dir).unwrap();
        let mut cfg = repo.config().unwrap();
        cfg.set_str("user.name", "t").unwrap();
        cfg.set_str("user.email", "t@t").unwrap();
        std::fs::write(dir.join("f.txt"), "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n").unwrap();
        super::super::status::stage_all(&repo).unwrap();
        super::super::ops::commit(&repo, "init", false, None, None).unwrap();
        std::fs::write(dir.join("f.txt"), "1\nX\n3\n4\n5\n6\n7\n8\nY\n10\n").unwrap();
        let fd = file_diff(&repo, &DiffSource::Unstaged, "f.txt", None, 1, false).unwrap();
        assert_eq!(fd.hunks.len(), 2);
        // stage only the second hunk
        apply_partial(&repo, "f.txt", &fd.hunks[1], None, PatchMode::Stage).unwrap();
        let staged = file_diff(&repo, &DiffSource::Staged, "f.txt", None, 1, false).unwrap();
        assert_eq!(staged.hunks.len(), 1);
        assert!(staged.hunks[0].lines.iter().any(|l| l.content == "Y"));
        // unstage it again
        apply_partial(&repo, "f.txt", &staged.hunks[0], None, PatchMode::Unstage).unwrap();
        let staged = file_diff(&repo, &DiffSource::Staged, "f.txt", None, 1, false).unwrap();
        assert!(staged.hunks.is_empty());
        // discard first hunk from workdir
        let fd = file_diff(&repo, &DiffSource::Unstaged, "f.txt", None, 1, false).unwrap();
        apply_partial(&repo, "f.txt", &fd.hunks[0], None, PatchMode::Discard).unwrap();
        let content = std::fs::read_to_string(dir.join("f.txt")).unwrap();
        assert_eq!(content, "1\n2\n3\n4\n5\n6\n7\n8\nY\n10\n");
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn partial_lines_full_file_and_several_hunks() {
        let dir = std::env::temp_dir().join(format!("fg-partial-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let repo = Repository::init(&dir).unwrap();
        let mut cfg = repo.config().unwrap();
        cfg.set_str("user.name", "t").unwrap();
        cfg.set_str("user.email", "t@t").unwrap();
        let base: String = (1..=30).map(|i| format!("{i}\n")).collect();
        std::fs::write(dir.join("f.txt"), &base).unwrap();
        super::super::status::stage_all(&repo).unwrap();
        super::super::ops::commit(&repo, "init", false, None, None).unwrap();
        // three blocks: an insertion of 2 lines near the top, a change in the middle, a deletion at the end
        let work = base.replacen("2\n", "2\nA\nB\n", 1).replacen("15\n", "XV\n", 1).replacen("28\n", "", 1);
        std::fs::write(dir.join("f.txt"), &work).unwrap();
        let index_text = |repo: &Repository| {
            let idx = repo.index().unwrap();
            let e = idx.get_path(std::path::Path::new("f.txt"), 0).unwrap();
            String::from_utf8(repo.find_blob(e.id).unwrap().content().to_vec()).unwrap()
        };

        // full-file diff (inline / split views): a single hunk; stage "A" and the deletion of 28
        let fd = file_diff(&repo, &DiffSource::Unstaged, "f.txt", None, 1_000_000, false).unwrap();
        assert_eq!(fd.hunks.len(), 1);
        let h = &fd.hunks[0];
        let pick = |kind: LineKind, text: &str| h.lines.iter().position(|l| l.kind == kind && l.content == text).unwrap();
        let sel: HashSet<usize> = [pick(LineKind::Add, "A"), pick(LineKind::Del, "28")].into_iter().collect();
        apply_partial(&repo, "f.txt", h, Some(&sel), PatchMode::Stage).unwrap();
        assert_eq!(index_text(&repo), base.replacen("2\n", "2\nA\n", 1).replacen("28\n", "", 1));

        // regular hunks: one line from each hunk, applied bottom-up like the UI does
        let fd = file_diff(&repo, &DiffSource::Unstaged, "f.txt", None, 3, false).unwrap();
        assert_eq!(fd.hunks.len(), 2);
        let line_of = |h: &Hunk, kind: LineKind, text: &str| -> HashSet<usize> { [h.lines.iter().position(|l| l.kind == kind && l.content == text).unwrap()].into_iter().collect() };
        let parts = [(&fd.hunks[1], line_of(&fd.hunks[1], LineKind::Add, "XV")), (&fd.hunks[0], line_of(&fd.hunks[0], LineKind::Add, "B"))];
        for (h, sel) in parts {
            apply_partial(&repo, "f.txt", h, Some(&sel), PatchMode::Stage).unwrap();
        }
        // "15" is still in the index: only the addition of XV was staged
        assert_eq!(index_text(&repo), base.replacen("2\n", "2\nA\nB\n", 1).replacen("15\n", "15\nXV\n", 1).replacen("28\n", "", 1));

        // discard one line of the working copy
        let fd = file_diff(&repo, &DiffSource::Unstaged, "f.txt", None, 3, false).unwrap();
        let h = &fd.hunks[0];
        apply_partial(&repo, "f.txt", h, Some(&line_of(h, LineKind::Del, "15")), PatchMode::Discard).unwrap();
        let content = std::fs::read_to_string(dir.join("f.txt")).unwrap();
        assert_eq!(content, work.replacen("XV\n", "15\nXV\n", 1));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn whitespace_eol_mode_noise() {
        let dir = std::env::temp_dir().join(format!("fg-noise-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let repo = Repository::init(&dir).unwrap();
        let mut cfg = repo.config().unwrap();
        cfg.set_str("user.name", "t").unwrap();
        cfg.set_str("user.email", "t@t").unwrap();
        cfg.set_bool("core.autocrlf", false).unwrap();
        cfg.set_bool("core.filemode", true).unwrap();
        let body = "fn a() {\n    x();\n}\n";
        for f in ["eol.rs", "ws.rs", "mode.sh", "real.rs", "mixed.rs"] {
            std::fs::write(dir.join(f), body).unwrap();
        }
        let mut idx = repo.index().unwrap();
        idx.add_all(["*"].iter(), git2::IndexAddOption::DEFAULT, None).unwrap();
        idx.write().unwrap();
        let tree = repo.find_tree(idx.write_tree().unwrap()).unwrap();
        let sig = repo.signature().unwrap();
        repo.commit(Some("HEAD"), &sig, &sig, "init", &tree, &[]).unwrap();
        std::fs::write(dir.join("eol.rs"), body.replace('\n', "\r\n")).unwrap();
        std::fs::write(dir.join("ws.rs"), "fn a() {\n\tx();  \n}\n").unwrap();
        std::fs::write(dir.join("real.rs"), "fn a() {\n    y();\n}\n").unwrap();
        std::fs::write(dir.join("mixed.rs"), "fn a() {\r\n    y();\n}\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(dir.join("mode.sh"), std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let st = crate::git::status::load_status(&repo).unwrap();
        let noise = |p: &str| st.unstaged.iter().find(|f| f.path == p).unwrap().noise;
        assert_eq!(noise("eol.rs"), Some(Noise { mode: false, eol: true, whitespace: false }));
        assert_eq!(noise("ws.rs"), Some(Noise { mode: false, eol: false, whitespace: true }));
        assert_eq!(noise("real.rs"), None);
        assert_eq!(noise("mixed.rs"), None);
        #[cfg(unix)]
        assert_eq!(noise("mode.sh"), Some(Noise { mode: true, eol: false, whitespace: false }));
        // diff details
        let fd = file_diff(&repo, &DiffSource::Unstaged, "eol.rs", None, 3, false).unwrap();
        assert_eq!(fd.eol_changes, (0, 3));
        assert!(!fd.ws_ignored && !fd.hunks.is_empty());
        let fd = file_diff(&repo, &DiffSource::Unstaged, "eol.rs", None, 3, true).unwrap();
        assert!(fd.ws_ignored && fd.hunks.is_empty());
        let fd = file_diff(&repo, &DiffSource::Unstaged, "mixed.rs", None, 3, true).unwrap();
        assert!(fd.ws_ignored);
        assert_eq!(fd.additions, 1);
        let fd = file_diff(&repo, &DiffSource::Unstaged, "real.rs", None, 3, true).unwrap();
        assert!(!fd.ws_ignored && fd.noise.is_none());
        #[cfg(unix)]
        {
            let fd = file_diff(&repo, &DiffSource::Unstaged, "mode.sh", None, 3, false).unwrap();
            assert_eq!(fd.mode_change, Some((0o100644, 0o100755)));
        }
        // staged side and commit lists
        crate::git::status::stage_all(&repo).unwrap();
        let st = crate::git::status::load_status(&repo).unwrap();
        assert!(st.staged.iter().find(|f| f.path == "eol.rs").unwrap().noise.is_some());
        assert!(st.staged.iter().find(|f| f.path == "real.rs").unwrap().noise.is_none());
        let mut idx = repo.index().unwrap();
        let tree = repo.find_tree(idx.write_tree().unwrap()).unwrap();
        let head = repo.head().unwrap().peel_to_commit().unwrap();
        let oid = repo.commit(Some("HEAD"), &sig, &sig, "noise", &tree, &[&head]).unwrap();
        let det = commit_details(&repo, oid).unwrap();
        let n = |p: &str| det.files.iter().find(|f| f.path == p).unwrap().noise;
        assert!(n("ws.rs").unwrap().whitespace);
        assert!(n("eol.rs").unwrap().eol);
        assert_eq!(n("real.rs"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pull_request_changes() {
        let dir = std::env::temp_dir().join(format!("fg-prchanges-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let repo = Repository::init(&dir).unwrap();
        let mut cfg = repo.config().unwrap();
        cfg.set_str("user.name", "t").unwrap();
        cfg.set_str("user.email", "t@t").unwrap();
        let commit = |repo: &Repository, file: &str, text: &str, msg: &str| {
            std::fs::write(dir.join(file), text).unwrap();
            super::super::status::stage_all(repo).unwrap();
            super::super::ops::commit(repo, msg, false, None, None).unwrap();
            repo.head().unwrap().peel_to_commit().unwrap().id()
        };
        let base = commit(&repo, "a.txt", "1\n", "base");
        let main_ref = repo.head().unwrap().name().unwrap().to_string();
        repo.branch("feature", &repo.find_commit(base).unwrap(), false).unwrap();
        // the target moves on after the branch point: its changes must not show up
        commit(&repo, "main.txt", "m\n", "on main");
        repo.set_head("refs/heads/feature").unwrap();
        repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force())).unwrap();
        commit(&repo, "a.txt", "1\n2\n", "feature 1");
        let tip = commit(&repo, "b.txt", "b\n", "feature 2");
        let ch = branch_changes(&repo, &["refs/remotes/origin/feature".into(), "refs/heads/feature".into()], &[main_ref.clone()]).unwrap();
        assert_eq!(ch.base, base);
        assert_eq!(ch.tip, tip);
        assert_eq!(ch.source_ref, "feature");
        let msgs: Vec<&str> = ch.commits.iter().map(|c| c.summary.as_str()).collect();
        assert_eq!(msgs, ["feature 2", "feature 1"]);
        let mut files: Vec<&str> = ch.files.iter().map(|f| f.path.as_str()).collect();
        files.sort();
        assert_eq!(files, ["a.txt", "b.txt"]);
        let err = branch_changes(&repo, &["refs/remotes/origin/nope".into()], &[main_ref]).unwrap_err();
        assert!(err.to_string().contains("origin/nope"), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
