//! Plain data structures shared between the git layer and the UI.
//! Everything here is `Send` so it can be produced on worker threads.

use git2::Oid;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RefKind {
    Head,
    LocalBranch,
    RemoteBranch,
    Tag,
    Stash,
}

#[derive(Clone, Debug)]
pub struct RefLabel {
    pub name: String,
    pub full: String,
    pub kind: RefKind,
    pub is_head: bool,
}

#[derive(Clone, Debug)]
pub struct BranchInfo {
    pub name: String,
    pub full_name: String,
    pub oid: Option<Oid>,
    pub is_head: bool,
    pub upstream: Option<String>,
    pub ahead: usize,
    pub behind: usize,
    /// remote name for remote-tracking branches
    pub remote: Option<String>,
    pub upstream_gone: bool,
}

#[derive(Clone, Debug)]
pub struct TagInfo {
    pub name: String,
    pub oid: Oid,
    pub target: Oid,
    pub annotated: bool,
    pub message: Option<String>,
}

#[derive(Clone, Debug)]
pub struct StashInfo {
    pub index: usize,
    pub message: String,
    pub oid: Oid,
}

#[derive(Clone, Debug)]
pub struct RemoteInfo {
    pub name: String,
    pub url: String,
    pub push_url: Option<String>,
}

#[derive(Clone, Debug)]
pub struct SubmoduleInfo {
    pub name: String,
    pub path: String,
    pub url: String,
    pub head: Option<Oid>,
    pub workdir_head: Option<Oid>,
    pub initialized: bool,
}

#[derive(Clone, Debug)]
pub struct WorktreeInfo {
    pub name: String,
    pub path: String,
    pub locked: bool,
    pub valid: bool,
    pub is_main: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RepoOpState {
    Clean,
    Merge,
    Revert,
    CherryPick,
    Bisect,
    Rebase,
    ApplyMailbox,
}

impl RepoOpState {
    pub fn label(&self) -> &'static str {
        match self {
            RepoOpState::Clean => "",
            RepoOpState::Merge => "Merge in progress",
            RepoOpState::Revert => "Revert in progress",
            RepoOpState::CherryPick => "Cherry-pick in progress",
            RepoOpState::Bisect => "Bisect in progress",
            RepoOpState::Rebase => "Rebase in progress",
            RepoOpState::ApplyMailbox => "Apply mailbox in progress",
        }
    }
}

#[derive(Clone, Debug)]
pub struct RepoInfo {
    pub workdir: Option<String>,
    pub git_dir: String,
    pub is_bare: bool,
    pub head_branch: Option<String>,
    pub head_oid: Option<Oid>,
    pub detached: bool,
    pub unborn: bool,
    pub state: RepoOpState,
    pub local: Vec<BranchInfo>,
    pub remote_branches: Vec<BranchInfo>,
    pub remotes: Vec<RemoteInfo>,
    pub tags: Vec<TagInfo>,
    pub stashes: Vec<StashInfo>,
    pub submodules: Vec<SubmoduleInfo>,
    pub worktrees: Vec<WorktreeInfo>,
    pub gitflow: Option<GitFlowConfig>,
    pub lfs_enabled: bool,
    /// git config provides user.name / user.email
    pub has_identity: bool,
}

impl RepoInfo {
    pub fn head_branch_info(&self) -> Option<&BranchInfo> {
        self.local.iter().find(|b| b.is_head)
    }
}

#[derive(Clone, Debug, Default)]
pub struct GitFlowConfig {
    pub master: String,
    pub develop: String,
    pub feature: String,
    pub release: String,
    pub hotfix: String,
    pub support: String,
    pub version_tag: String,
}

#[derive(Clone, Debug)]
pub struct CommitNode {
    pub oid: Oid,
    pub parents: Vec<Oid>,
    pub summary: String,
    pub author: String,
    pub email: String,
    pub time: i64,
    pub offset_min: i32,
}

/// An edge drawn between the centre of row `r - 1` and the centre of row `r`.
#[derive(Clone, Copy, Debug)]
pub struct Edge {
    pub from: u16,
    pub to: u16,
    pub color: u16,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct GraphRow {
    pub lane: u16,
    pub edge_start: u32,
    pub edge_end: u32,
    /// number of active lanes at this row (used for width)
    pub width: u16,
}

#[derive(Default)]
pub struct Graph {
    pub commits: Vec<CommitNode>,
    pub rows: Vec<GraphRow>,
    pub edges: Vec<Edge>,
    pub max_lanes: usize,
    pub index: HashMap<Oid, usize>,
    pub refs: HashMap<Oid, Vec<RefLabel>>,
    pub truncated: bool,
    pub stash_oids: std::collections::HashSet<Oid>,
}

impl Graph {
    pub fn edges_of(&self, row: usize) -> &[Edge] {
        let r = &self.rows[row];
        &self.edges[r.edge_start as usize..r.edge_end as usize]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChangeKind {
    Added,
    Modified,
    Deleted,
    Renamed,
    Typechange,
    Untracked,
    Conflicted,
    Copied,
    /// file not changed by the commit ("View all files")
    Unchanged,
}

impl ChangeKind {
    pub fn letter(&self) -> &'static str {
        match self {
            ChangeKind::Added => "A",
            ChangeKind::Modified => "M",
            ChangeKind::Deleted => "D",
            ChangeKind::Renamed => "R",
            ChangeKind::Typechange => "T",
            ChangeKind::Untracked => "+",
            ChangeKind::Conflicted => "!",
            ChangeKind::Copied => "C",
            ChangeKind::Unchanged => " ",
        }
    }
}

#[derive(Clone, Debug)]
pub struct FileChange {
    pub path: String,
    pub old_path: Option<String>,
    pub kind: ChangeKind,
    pub additions: usize,
    pub deletions: usize,
    /// Set when the change only touches the file mode, line endings or whitespace
    /// (the content is the same once whitespace is ignored).
    pub noise: Option<Noise>,
}

impl FileChange {
    pub fn new(path: String, old_path: Option<String>, kind: ChangeKind) -> Self {
        FileChange { path, old_path, kind, additions: 0, deletions: 0, noise: None }
    }
}

/// What a "no real change" modification touches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Noise {
    /// file mode changed (e.g. executable bit)
    pub mode: bool,
    /// line endings (CRLF / LF) or the newline at end of file changed
    pub eol: bool,
    /// other whitespace (indentation, trailing spaces, tabs) changed
    pub whitespace: bool,
}

impl Noise {
    /// Human description, e.g. "line endings + mode".
    pub fn label(&self) -> String {
        let mut parts = Vec::new();
        if self.eol {
            parts.push("line endings");
        }
        if self.whitespace {
            parts.push("whitespace");
        }
        if self.mode {
            parts.push("file mode");
        }
        if parts.is_empty() {
            "no content change".into()
        } else {
            format!("{} only", parts.join(" + "))
        }
    }
    /// Short badge text.
    pub fn badge(&self) -> &'static str {
        match (self.eol, self.whitespace, self.mode) {
            (true, false, false) => "EOL",
            (false, true, false) => "WS",
            (false, false, true) => "MODE",
            (false, false, false) => "SAME",
            _ => "WS",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct WorkStatus {
    pub unstaged: Vec<FileChange>,
    pub staged: Vec<FileChange>,
    pub conflicted: Vec<FileChange>,
}

impl WorkStatus {
    pub fn is_clean(&self) -> bool {
        self.unstaged.is_empty() && self.staged.is_empty() && self.conflicted.is_empty()
    }
    pub fn total(&self) -> usize {
        self.unstaged.len() + self.staged.len() + self.conflicted.len()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    Context,
    Add,
    Del,
    NoNewline,
}

#[derive(Clone, Debug)]
pub struct DiffLine {
    pub kind: LineKind,
    pub old_no: Option<u32>,
    pub new_no: Option<u32>,
    pub content: String,
}

#[derive(Clone, Debug)]
pub struct Hunk {
    pub header: String,
    pub old_start: u32,
    pub old_lines: u32,
    pub new_start: u32,
    pub new_lines: u32,
    pub lines: Vec<DiffLine>,
}

#[derive(Clone, Debug, Default)]
pub struct FileDiff {
    pub path: String,
    pub old_path: Option<String>,
    pub binary: bool,
    pub hunks: Vec<Hunk>,
    pub additions: usize,
    pub deletions: usize,
    pub old_text: Option<String>,
    pub new_text: Option<String>,
    pub lfs_pointer: bool,
    pub too_large: bool,
    /// content was not valid UTF-8 (line staging disabled)
    pub lossy: bool,
    pub submodule: bool,
    /// file modes (octal, e.g. 0o100644) when they differ
    pub mode_change: Option<(u32, u32)>,
    /// set when the change is whitespace / line-ending / mode only
    pub noise: Option<Noise>,
    /// changed lines whose line ending went CRLF -> LF, and LF -> CRLF
    pub eol_changes: (usize, usize),
    /// hunks were computed ignoring whitespace (line staging is not possible)
    pub ws_ignored: bool,
    /// some changed lines differ only by whitespace / line endings
    pub has_ws_changes: bool,
}

#[derive(Clone, Debug)]
pub struct CommitDetails {
    pub oid: Oid,
    pub parents: Vec<Oid>,
    pub summary: String,
    pub body: String,
    pub author: String,
    pub author_email: String,
    pub author_time: i64,
    pub author_offset: i32,
    pub committer: String,
    pub committer_email: String,
    pub committer_time: i64,
    pub committer_offset: i32,
    pub files: Vec<FileChange>,
    pub signature: Option<String>,
}

#[derive(Clone, Debug)]
pub struct BlameLine {
    pub oid: Oid,
    pub author: String,
    pub time: i64,
    pub summary: String,
    pub line_no: usize,
    pub content: String,
    pub first_in_hunk: bool,
}

#[derive(Clone, Debug)]
pub struct HistoryEntry {
    pub oid: Oid,
    pub summary: String,
    pub author: String,
    pub time: i64,
    pub path: String,
}

#[derive(Clone, Debug)]
pub struct ReflogEntry {
    pub old: Oid,
    pub new: Oid,
    pub message: String,
    pub committer: String,
    pub time: i64,
}
