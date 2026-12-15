//! State of one open repository tab and the operations it can run.

use crate::app::FalconApp;
use crate::git::{
    self,
    diff::{DiffSource, PatchMode},
    graph::GraphOptions,
    ops::{MergeOutcome, ResetMode},
    remote::PullMode,
    BlameLine, ChangeKind, CommitDetails, FileChange, FileDiff, Graph, HistoryEntry, RepoInfo, WorkStatus,
};
use crate::jobs::{next_id, Apply, JobCtx, Jobs};
use crate::settings::{DiffMode, Settings};
use anyhow::{anyhow, Result};
use git2::{Oid, Repository};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Selection {
    None,
    Wip,
    Commit(Oid),
    Compare(Oid, Oid),
}

pub struct DiffState {
    pub source: DiffSource,
    pub path: String,
    pub old_path: Option<String>,
    pub file: Option<FileDiff>,
    pub error: Option<String>,
    pub gen: u64,
    pub mode: DiffMode,
    pub full_file: bool,
    /// (hunk index, line index)
    pub selected: HashSet<(usize, usize)>,
    pub anchor: Option<(usize, usize)>,
    /// for staging context: is this file in the staged list?
    pub staged: bool,
    /// split view: horizontal scroll offset of the old (0) and new (1) side
    pub split_x: [f32; 2],
    /// lines are being staged / discarded: the shown diff is about to change
    pub applying: bool,
    /// line selection by dragging over the line numbers
    pub drag_select: bool,
    /// visual comparison of an image or a video
    pub media: Option<Box<crate::ui::media_view::MediaState>>,
}

pub struct BlameState {
    pub path: String,
    pub at: Option<Oid>,
    /// show the blame columns (false = plain file content)
    pub blame: bool,
    pub lines: Option<Vec<BlameLine>>,
    pub blame_requested: bool,
    /// plain file content (None while loading)
    pub text: Option<Vec<String>>,
    pub binary: bool,
    pub error: Option<String>,
}

pub struct HistoryState {
    pub path: String,
    pub entries: Option<Vec<HistoryEntry>>,
    pub selected: Option<usize>,
    pub diff: Option<FileDiff>,
    pub error: Option<String>,
}

pub struct MergeToolState {
    pub path: String,
    pub segments: Vec<git::conflict::Segment>,
    pub choices: Vec<git::conflict::Choice>,
    pub output: String,
    pub output_edited: bool,
    /// origin of each output line (cached, recomputed when the output or the choices change)
    pub origins: Vec<git::conflict::Origin>,
    pub origins_key: u64,
    /// shown above the output (e.g. manual edits that had to be reset)
    pub notice: Option<String>,
    /// current branch side ("ours") and incoming side ("theirs")
    pub ours: git::ops::MergeSide,
    pub theirs: git::ops::MergeSide,
    pub binary: bool,
    pub loaded: bool,
    pub error: Option<String>,
    /// conflict shown / navigated to
    pub current: usize,
    /// scroll both sides and the output to this conflict on the next frame
    pub scroll_to: Option<usize>,
    /// horizontal scroll of the two side panes
    pub pane_x: f32,
}

pub struct RebaseState {
    pub base: Oid,
    pub onto_label: String,
    pub items: Vec<git::history::RebaseItem>,
    pub error: Option<String>,
    pub loaded: bool,
    pub editing: Option<usize>,
}

pub enum CenterView {
    Graph,
    Diff(Box<DiffState>),
    Blame(Box<BlameState>),
    History(Box<HistoryState>),
    Merge(Box<MergeToolState>),
    Rebase(Box<RebaseState>),
    Pr(Box<crate::ui::integrations_ui::PrView>),
    Issue(Box<crate::ui::integrations_ui::IssueView>),
    Editor(Box<EditorState>),
}

pub struct EditorState {
    pub path: String,
    pub content: String,
    pub original: String,
    pub error: Option<String>,
}

impl CenterView {
    pub fn is_graph(&self) -> bool {
        matches!(self, CenterView::Graph)
    }
}

#[derive(Clone, Debug)]
pub struct Busy {
    pub job: u64,
    pub label: String,
    pub progress: String,
    pub started: Instant,
}

#[derive(Clone, Debug)]
pub struct LogEntry {
    pub time: chrono::DateTime<chrono::Local>,
    pub text: String,
    pub ok: bool,
}

#[derive(Clone, Debug)]
pub enum UndoAction {
    /// HEAD (branch) moved from `before` to `after`; undo resets back.
    HeadMove { label: String, before: Oid, after: Oid, hard: bool },
    Checkout { from: CheckoutTarget, to: CheckoutTarget },
    CreateBranch { name: String, oid: Oid },
    DeleteBranch { name: String, oid: Oid },
    CreateTag { name: String, oid: Oid },
    Discard { files: Vec<(String, Option<Oid>)> },
}

pub enum Rewrite {
    Reword(String),
    Drop,
    MoveDown,
    MoveUp,
}

#[derive(Clone, Debug)]
pub enum CheckoutTarget {
    Branch(String),
    Detached(Oid),
}

impl UndoAction {
    pub fn label(&self) -> String {
        match self {
            UndoAction::HeadMove { label, .. } => label.clone(),
            UndoAction::Checkout { to, .. } => match to {
                CheckoutTarget::Branch(b) => format!("checkout {b}"),
                CheckoutTarget::Detached(o) => format!("checkout {}", &o.to_string()[..7]),
            },
            UndoAction::CreateBranch { name, .. } => format!("create branch {name}"),
            UndoAction::DeleteBranch { name, .. } => format!("delete branch {name}"),
            UndoAction::CreateTag { name, .. } => format!("create tag {name}"),
            UndoAction::Discard { files } => format!("discard {} file(s)", files.len()),
        }
    }
}

/// Result of an operation executed on a worker thread.
#[derive(Default)]
pub struct Done {
    pub message: Option<String>,
    pub undo: Option<UndoAction>,
    pub conflicts: bool,
    pub select_wip: bool,
    pub select: Option<Oid>,
    pub follow_up: Option<FollowUp>,
}

impl Done {
    pub fn msg(m: impl Into<String>) -> Self {
        Done { message: Some(m.into()), ..Default::default() }
    }
    pub fn silent() -> Self {
        Done::default()
    }
    pub fn with_undo(mut self, u: UndoAction) -> Self {
        self.undo = Some(u);
        self
    }
}

pub enum FollowUp {
    /// push was rejected: offer to force push
    OfferForcePush { remote: String, local: String, remote_branch: String },
    /// commit done with "push after commit": push `branch` (None: detached HEAD) to its
    /// upstream (remote, remote branch), or ask for one
    PushAfterCommit { branch: Option<String>, upstream: Option<(String, String)> },
}

pub struct SidebarState {
    pub filter: String,
    pub collapsed: HashSet<String>,
}

#[derive(Clone)]
pub struct DropMenu {
    pub src: crate::git::RefLabel,
    /// commit of the dragged label
    pub src_oid: Oid,
    pub dst: crate::git::RefLabel,
    /// every ref label at the target commit
    pub dst_all: Vec<crate::git::RefLabel>,
    pub dst_oid: Oid,
    pub pos: egui::Pos2,
}

pub struct GraphUi {
    pub search: String,
    pub search_open: bool,
    pub search_focus: bool,
    pub matches: Vec<usize>,
    pub match_idx: usize,
    pub scroll_to_row: Option<usize>,
    /// ref being dragged in the graph (label, row)
    pub drag_src: Option<(crate::git::RefLabel, usize)>,
    /// drop menu: (source ref, target ref, position)
    pub drop_menu: Option<DropMenu>,
}

pub struct RepoTab {
    pub id: u64,
    pub path: String,
    pub name: String,
    pub info: Option<RepoInfo>,
    pub graph: Arc<Graph>,
    pub status: WorkStatus,
    pub load_error: Option<String>,
    pub loading: bool,
    pub load_gen: u64,
    pub status_gen: u64,
    pub refs_signature: u64,
    /// view to go back to when the diff opened from it (a pull request) is closed
    pub return_view: Option<CenterView>,
    pub selection: Selection,
    pub details: HashMap<Oid, CommitDetails>,
    pub details_pending: HashSet<Oid>,
    pub all_files: Option<(Oid, Vec<String>)>,
    pub autofetch_failed: bool,
    pub compare_files: Option<(Oid, Oid, Vec<FileChange>)>,
    pub view: CenterView,
    pub commit_summary: String,
    pub commit_body: String,
    pub amend: bool,
    pub busy: Vec<Busy>,
    pub log: Vec<LogEntry>,
    pub undo: Vec<UndoAction>,
    pub redo: Vec<UndoAction>,
    pub sidebar: SidebarState,
    pub graph_ui: GraphUi,
    pub dialog: Option<crate::ui::dialogs::TabDialog>,
    pub last_fetch: Instant,
    pub pending_status_refresh: Option<Instant>,
    pub pending_full_refresh: Option<Instant>,
    pub watcher: Option<notify::RecommendedWatcher>,
    pub pull_mode: PullMode,
    /// collapsed folders of the file trees ("<list>:<dir>")
    pub collapsed_dirs: HashSet<String>,
    pub integ: crate::ui::integrations_ui::TabIntegrations,
    pub show_log: bool,
    pub terminal: Option<crate::ui::terminal::Terminal>,
    pub show_terminal: bool,
    pub files_cache: Option<Vec<String>>,
    pub needs_diff_reload: bool,
    /// open the merge tool on the first conflicted file (other than the given one) once the status shows it
    pub pending_merge_tool: Option<(Instant, Option<String>)>,
}

pub fn identity_of(settings: &Settings, path: &str) -> Option<(String, String)> {
    settings.identity_for(path)
}

impl RepoTab {
    pub fn new(path: &str) -> Self {
        let path = git::repo::normalize_path(path);
        Self {
            id: next_id(),
            name: git::repo::repo_name(&path),
            path,
            info: None,
            graph: Arc::new(Graph::default()),
            status: WorkStatus::default(),
            load_error: None,
            loading: true,
            load_gen: 0,
            status_gen: 0,
            refs_signature: 0,
            return_view: None,
            selection: Selection::None,
            details: HashMap::new(),
            details_pending: HashSet::new(),
            all_files: None,
            autofetch_failed: false,
            compare_files: None,
            view: CenterView::Graph,
            commit_summary: String::new(),
            commit_body: String::new(),
            amend: false,
            busy: Vec::new(),
            log: Vec::new(),
            undo: Vec::new(),
            redo: Vec::new(),
            sidebar: SidebarState { filter: String::new(), collapsed: HashSet::new() },
            graph_ui: GraphUi {
                search: String::new(),
                search_open: false,
                search_focus: false,
                matches: Vec::new(),
                match_idx: 0,
                scroll_to_row: None,
                drag_src: None,
                drop_menu: None,
            },
            dialog: None,
            last_fetch: Instant::now(),
            pending_status_refresh: None,
            pending_full_refresh: None,
            watcher: None,
            pull_mode: PullMode::Merge,
            collapsed_dirs: HashSet::new(),
            integ: Default::default(),
            show_log: false,
            terminal: None,
            show_terminal: false,
            files_cache: None,
            needs_diff_reload: false,
            pending_merge_tool: None,
        }
    }

    pub fn is_busy(&self) -> bool {
        !self.busy.is_empty()
    }

    pub fn log(&mut self, text: impl Into<String>, ok: bool) {
        self.log.push(LogEntry { time: chrono::Local::now(), text: text.into(), ok });
        if self.log.len() > 500 {
            self.log.remove(0);
        }
    }

    pub fn head_branch(&self) -> Option<&str> {
        self.info.as_ref().and_then(|i| i.head_branch.as_deref())
    }

    pub fn head_oid(&self) -> Option<Oid> {
        self.info.as_ref().and_then(|i| i.head_oid)
    }

    pub fn workdir(&self) -> String {
        self.info.as_ref().and_then(|i| i.workdir.clone()).unwrap_or_else(|| self.path.clone())
    }

    fn graph_options(&self, settings: &Settings) -> GraphOptions {
        let rs = settings.per_repo.get(&self.path).cloned().unwrap_or_default();
        GraphOptions {
            max_commits: settings.max_commits.max(100),
            include_remote: settings.show_remote_branches,
            include_tags: settings.show_tags,
            include_stashes: settings.show_stashes,
            hidden_refs: rs.hidden_refs.into_iter().collect(),
            solo_refs: rs.solo_refs.into_iter().collect(),
        }
    }

    // ------------------------------------------------------------ loading

    /// Reloads refs, graph (if refs changed or `force`) and status.
    pub fn refresh(&mut self, jobs: &Jobs, settings: &Settings, force: bool) {
        let gen = next_id();
        self.load_gen = gen;
        self.status_gen = gen;
        self.loading = self.info.is_none();
        let path = self.path.clone();
        let tab = self.id;
        let opts = self.graph_options(settings);
        let prev_sig = if force { 0 } else { self.refs_signature };
        jobs.spawn(tab, move |_jc| {
            let res = (|| -> Result<(RepoInfo, Option<Graph>, WorkStatus, u64)> {
                let mut repo = git::repo::open(&path)?;
                let info = git::repo::load_info(&mut repo)?;
                let sig = refs_signature(&info, &opts);
                let graph = if sig != prev_sig { Some(git::graph::load_graph(&repo, &info, &opts)?) } else { None };
                let status = git::status::load_status(&repo)?;
                Ok((info, graph, status, sig))
            })();
            Box::new(move |app: &mut FalconApp| {
                if let Some(t) = app.tab_mut(tab) {
                    if t.load_gen != gen {
                        return;
                    }
                    t.loading = false;
                    match res {
                        Ok((info, graph, status, sig)) => {
                            t.load_error = None;
                            t.info = Some(info);
                            if let Some(g) = graph {
                                t.graph = Arc::new(g);
                                t.refs_signature = sig;
                                t.update_search();
                            }
                            t.status = status;
                            t.after_reload();
                        }
                        Err(e) => t.load_error = Some(e.to_string()),
                    }
                }
            })
        });
    }

    pub fn refresh_status(&mut self, jobs: &Jobs) {
        let gen = next_id();
        self.status_gen = gen;
        let path = self.path.clone();
        let tab = self.id;
        jobs.spawn(tab, move |_| {
            let res = git::repo::open(&path).and_then(|r| git::status::load_status(&r));
            Box::new(move |app: &mut FalconApp| {
                if let Some(t) = app.tab_mut(tab) {
                    if t.status_gen != gen {
                        return;
                    }
                    if let Ok(s) = res {
                        t.status = s;
                        t.after_reload();
                    }
                }
            })
        });
    }

    /// Keeps selection / open views coherent after new data arrived.
    fn after_reload(&mut self) {
        if let Selection::Commit(oid) = &self.selection {
            if !self.graph.index.contains_key(oid) {
                self.selection = Selection::None;
            }
        }
        if self.selection == Selection::None && !self.status.is_clean() {
            self.selection = Selection::Wip;
        }
        let refresh_diff = matches!(&self.view, CenterView::Diff(d) if matches!(d.source, DiffSource::Unstaged | DiffSource::Staged));
        if refresh_diff {
            if let CenterView::Diff(d) = &mut self.view {
                // if the file moved between staged/unstaged lists, follow it
                let in_unstaged = self.status.unstaged.iter().any(|f| f.path == d.path);
                let in_staged = self.status.staged.iter().any(|f| f.path == d.path);
                if d.source == DiffSource::Unstaged && !in_unstaged && in_staged {
                    d.source = DiffSource::Staged;
                    d.staged = true;
                } else if d.source == DiffSource::Staged && !in_staged && in_unstaged {
                    d.source = DiffSource::Unstaged;
                    d.staged = false;
                }
                if !in_unstaged && !in_staged {
                    self.view = CenterView::Graph;
                    return;
                }
            }
            self.needs_diff_reload = true;
        }
        if let Some(info) = &self.info {
            if info.state != git::RepoOpState::Clean && self.commit_summary.is_empty() {
                // prefill merge message
                if let Ok(repo) = Repository::open(&self.path) {
                    if let Some(m) = git::ops::read_merge_msg(&repo) {
                        let mut lines = m.lines();
                        self.commit_summary = lines.next().unwrap_or_default().to_string();
                        self.commit_body = lines.collect::<Vec<_>>().join("\n").trim().to_string();
                    }
                }
            }
        }
    }

    pub fn update_search(&mut self) {
        let q = self.graph_ui.search.trim().to_lowercase();
        self.graph_ui.matches.clear();
        if q.is_empty() {
            return;
        }
        for (i, c) in self.graph.commits.iter().enumerate() {
            if c.summary.to_lowercase().contains(&q)
                || c.author.to_lowercase().contains(&q)
                || c.email.to_lowercase().contains(&q)
                || c.oid.to_string().starts_with(&q)
            {
                self.graph_ui.matches.push(i);
            }
        }
        if self.graph_ui.match_idx >= self.graph_ui.matches.len() {
            self.graph_ui.match_idx = 0;
        }
    }

    pub fn select_commit(&mut self, oid: Oid, jobs: &Jobs) {
        self.selection = Selection::Commit(oid);
        if !self.view.is_graph() && !matches!(self.view, CenterView::Pr(_) | CenterView::Issue(_)) {
            self.view = CenterView::Graph;
        }
        self.ensure_details(oid, jobs);
    }

    pub fn ensure_details(&mut self, oid: Oid, jobs: &Jobs) {
        if self.details.contains_key(&oid) || !self.details_pending.insert(oid) {
            return;
        }
        let path = self.path.clone();
        let tab = self.id;
        jobs.spawn(tab, move |_| {
            let res = git::repo::open(&path).and_then(|r| git::diff::commit_details(&r, oid));
            Box::new(move |app: &mut FalconApp| {
                if let Some(t) = app.tab_mut(tab) {
                    t.details_pending.remove(&oid);
                    match res {
                        Ok(d) => {
                            if t.details.len() > 200 {
                                t.details.clear();
                            }
                            t.details.insert(oid, d);
                        }
                        Err(e) => app.toasts.error(format!("Cannot load commit: {e}")),
                    }
                }
            })
        });
    }

    /// Loads the complete file list of a commit for "View all files".
    pub fn ensure_all_files(&mut self, oid: Oid, jobs: &Jobs) {
        if self.all_files.as_ref().map(|(o, _)| *o == oid).unwrap_or(false) || !self.details_pending.insert(oid_all_marker(oid)) {
            return;
        }
        let path = self.path.clone();
        let tab = self.id;
        jobs.spawn(tab, move |_| {
            let res = git::repo::open(&path).and_then(|r| git::diff::tree_files(&r, oid));
            Box::new(move |app: &mut FalconApp| {
                if let Some(t) = app.tab_mut(tab) {
                    t.details_pending.remove(&oid_all_marker(oid));
                    if let Ok(files) = res {
                        t.all_files = Some((oid, files));
                    }
                }
            })
        });
    }

    pub fn select_compare(&mut self, a: Oid, b: Oid, jobs: &Jobs) {
        self.selection = Selection::Compare(a, b);
        self.compare_files = None;
        let path = self.path.clone();
        let tab = self.id;
        jobs.spawn(tab, move |_| {
            let res = git::repo::open(&path).and_then(|r| git::diff::compare_commits(&r, a, b));
            Box::new(move |app: &mut FalconApp| {
                if let Some(t) = app.tab_mut(tab) {
                    match res {
                        Ok(f) => t.compare_files = Some((a, b, f)),
                        Err(e) => app.toasts.error(e.to_string()),
                    }
                }
            })
        });
    }

    pub fn open_diff(&mut self, source: DiffSource, file: &FileChange, staged: bool, settings: &Settings, jobs: &Jobs) {
        let keep = match &self.view {
            CenterView::Diff(d) => Some((d.mode, d.full_file)),
            _ => None,
        };
        let (mode, full_file) = keep.unwrap_or((settings.diff_mode, false));
        match self.view {
            // closing the diff goes back to the pull request / issue it was opened from
            CenterView::Pr(_) | CenterView::Issue(_) => self.return_view = Some(std::mem::replace(&mut self.view, CenterView::Graph)),
            CenterView::Diff(_) => {}
            _ => self.return_view = None,
        }
        self.view = CenterView::Diff(Box::new(DiffState {
            source,
            path: file.path.clone(),
            old_path: file.old_path.clone(),
            file: None,
            error: None,
            gen: 0,
            mode,
            full_file,
            selected: HashSet::new(),
            anchor: None,
            staged,
            split_x: [0.0; 2],
            applying: false,
            drag_select: false,
            media: None,
        }));
        self.load_diff(settings, jobs);
    }

    /// Closes a diff: back to the view it was opened from, else the graph.
    pub fn close_diff(&mut self) {
        self.view = self.return_view.take().unwrap_or(CenterView::Graph);
    }

    pub fn load_diff(&mut self, settings: &Settings, jobs: &Jobs) {
        self.needs_diff_reload = false;
        let CenterView::Diff(d) = &mut self.view else { return };
        let gen = next_id();
        d.gen = gen;
        let path = self.path.clone();
        let tab = self.id;
        let src = d.source.clone();
        let file = d.path.clone();
        let old = d.old_path.clone();
        let ctx = if d.full_file { 1_000_000 } else { settings.diff_context };
        let ignore_ws = settings.ignore_whitespace;
        jobs.spawn(tab, move |_| {
            let res = git::repo::open(&path).and_then(|r| git::diff::file_diff(&r, &src, &file, old.as_deref(), ctx, ignore_ws));
            Box::new(move |app: &mut FalconApp| {
                if let Some(t) = app.tab_mut(tab) {
                    if let CenterView::Diff(d) = &mut t.view {
                        if d.gen != gen {
                            return;
                        }
                        d.applying = false;
                        match res {
                            Ok(f) => {
                                d.file = Some(f);
                                d.error = None;
                                d.selected.clear();
                            }
                            Err(e) => d.error = Some(e.to_string()),
                        }
                    }
                }
            })
        });
    }

    // ------------------------------------------------------- generic ops

    /// Runs `f` on a worker thread with a freshly opened repository, then
    /// reports the outcome and refreshes the tab.
    pub fn op<F>(&mut self, jobs: &Jobs, label: impl Into<String>, f: F)
    where
        F: FnOnce(&mut Repository, &JobCtx) -> Result<Done> + Send + 'static,
    {
        let label = label.into();
        let path = self.path.clone();
        let tab = self.id;
        let label2 = label.clone();
        let job = jobs.spawn(tab, move |jc| {
            let res = git::repo::open(&path).and_then(|mut r| f(&mut r, jc));
            let job = jc.job;
            let apply: Apply = Box::new(move |app: &mut FalconApp| {
                app.finish_job(tab, job);
                app.handle_done(tab, &label2, res);
            });
            apply
        });
        self.busy.push(Busy { job, label, progress: String::new(), started: Instant::now() });
    }

    // ---------------------------------------------------------- staging

    pub fn stage_files(&mut self, jobs: &Jobs, paths: Vec<String>) {
        self.op(jobs, "Stage", move |r, _| {
            git::status::stage_paths(r, &paths)?;
            Ok(Done::silent())
        });
    }

    pub fn stage_all(&mut self, jobs: &Jobs) {
        self.op(jobs, "Stage all", move |r, _| {
            git::status::stage_all(r)?;
            Ok(Done::silent())
        });
    }

    pub fn unstage_files(&mut self, jobs: &Jobs, paths: Vec<String>) {
        self.op(jobs, "Unstage", move |r, _| {
            git::status::unstage_paths(r, &paths)?;
            Ok(Done::silent())
        });
    }

    pub fn unstage_all(&mut self, jobs: &Jobs) {
        self.op(jobs, "Unstage all", move |r, _| {
            git::status::unstage_all(r)?;
            Ok(Done::silent())
        });
    }

    pub fn discard_files(&mut self, jobs: &Jobs, files: Vec<FileChange>) {
        self.op(jobs, "Discard changes", move |r, _| {
            // keep a copy of the current contents so the discard can be undone
            let mut saved = Vec::new();
            if let Some(wd) = r.workdir() {
                for f in &files {
                    let p = wd.join(&f.path);
                    let blob = std::fs::read(&p).ok().and_then(|c| r.blob(&c).ok());
                    saved.push((f.path.clone(), blob));
                }
            }
            git::status::discard_paths(r, &files)?;
            Ok(Done::msg(format!("Discarded changes in {} file(s)", files.len())).with_undo(UndoAction::Discard { files: saved }))
        });
    }

    pub fn discard_all(&mut self, jobs: &Jobs) {
        let files = self.status.unstaged.clone();
        let staged: Vec<String> = self.status.staged.iter().map(|f| f.path.clone()).collect();
        self.op(jobs, "Discard all changes", move |r, _| {
            let mut saved = Vec::new();
            if let Some(wd) = r.workdir() {
                for f in files.iter().map(|f| f.path.clone()).chain(staged.iter().cloned()) {
                    let blob = std::fs::read(wd.join(&f)).ok().and_then(|c| r.blob(&c).ok());
                    saved.push((f, blob));
                }
            }
            git::status::unstage_all(r)?;
            let st = git::status::load_status(r)?;
            git::status::discard_paths(r, &st.unstaged)?;
            Ok(Done::msg("Discarded all changes").with_undo(UndoAction::Discard { files: saved }))
        });
    }

    /// Stages / unstages / discards parts of a file: each entry is a hunk with the selected
    /// line indices (`None` = the whole hunk). Applied in one job, bottom-up, so that the
    /// positions of the hunks above stay valid.
    pub fn apply_lines(&mut self, jobs: &Jobs, path: String, parts: Vec<git::diff::PatchPart>, mode: PatchMode) {
        if parts.is_empty() {
            return;
        }
        if let CenterView::Diff(d) = &mut self.view {
            if d.path == path {
                d.applying = true;
            }
        }
        let n: usize = parts.iter().map(|(h, sel)| sel.as_ref().map_or_else(|| h.lines.iter().filter(|l| matches!(l.kind, git::LineKind::Add | git::LineKind::Del)).count(), |s| s.len())).sum();
        let label = match mode {
            PatchMode::Stage => "Stage lines",
            PatchMode::Unstage => "Unstage lines",
            PatchMode::Discard => "Discard lines",
        };
        self.op(jobs, label, move |r, _| {
            let mut parts = parts;
            parts.sort_by_key(|(h, _)| std::cmp::Reverse(if mode == PatchMode::Stage { h.old_start } else { h.new_start }));
            for (hunk, sel) in &parts {
                git::diff::apply_partial(r, &path, hunk, sel.as_ref(), mode)?;
            }
            Ok(if mode == PatchMode::Discard { Done::msg(format!("Discarded {n} line(s) in {path}")) } else { Done::silent() })
        });
    }

    /// Commits the staged changes (`stage_all`: stages everything first, in the same job);
    /// with `push`, the branch is pushed once the commit is done.
    pub fn commit(&mut self, jobs: &Jobs, settings: &Settings, push: bool, stage_all: bool) {
        let mut msg = self.commit_summary.trim().to_string();
        if !self.commit_body.trim().is_empty() {
            msg.push_str("\n\n");
            msg.push_str(self.commit_body.trim());
        }
        let amend = self.amend;
        let ident = identity_of(settings, &self.path);
        let sign = settings.sign_config();
        let nothing_staged = self.status.staged.is_empty() && !stage_all;
        let label = match (amend, push) {
            (true, false) => "Amend commit",
            (true, true) => "Amend commit & push",
            (false, false) => "Commit",
            (false, true) => "Commit & push",
        };
        self.op(jobs, label, move |r, _| {
            if stage_all {
                git::status::stage_all(r)?;
            }
            if nothing_staged && !amend && r.state() == git2::RepositoryState::Clean {
                return Err(anyhow!("No staged changes to commit"));
            }
            let before = r.head().ok().and_then(|h| h.target());
            let id = ident.as_ref().map(|(a, b)| (a.as_str(), b.as_str()));
            let oid = git::ops::commit(r, &msg, amend, id, sign.as_ref())?;
            let mut d = Done::msg(format!("Committed {}", &oid.to_string()[..7]));
            if let Some(b) = before {
                d.undo = Some(UndoAction::HeadMove { label: label.to_lowercase(), before: b, after: oid, hard: false });
            }
            d.select = Some(oid);
            if push {
                d.follow_up = Some(push_after_commit_target(r));
            }
            Ok(d)
        });
        self.commit_summary.clear();
        self.commit_body.clear();
        self.amend = false;
    }

    pub fn prefill_amend(&mut self) {
        if let Ok(repo) = Repository::open(&self.path) {
            if let Some(oid) = repo.head().ok().and_then(|h| h.target()) {
                if let Ok(m) = git::ops::commit_message(&repo, oid) {
                    let mut lines = m.lines();
                    self.commit_summary = lines.next().unwrap_or_default().to_string();
                    self.commit_body = lines.collect::<Vec<_>>().join("\n").trim().to_string();
                }
            }
        }
    }

    // ---------------------------------------------------------- branches

    fn checkout_from(&self) -> CheckoutTarget {
        match (self.head_branch(), self.head_oid()) {
            (Some(b), _) if !self.info.as_ref().map(|i| i.detached).unwrap_or(false) => CheckoutTarget::Branch(b.to_string()),
            (_, Some(o)) => CheckoutTarget::Detached(o),
            _ => CheckoutTarget::Branch(String::new()),
        }
    }

    pub fn checkout_branch(&mut self, jobs: &Jobs, name: String, auto_stash: bool) {
        let from = self.checkout_from();
        let dirty = !self.status.staged.is_empty() || self.status.unstaged.iter().any(|f| f.kind != ChangeKind::Untracked);
        self.op(jobs, format!("Checkout {name}"), move |r, _| {
            let stashed = if auto_stash && dirty {
                let sig = r.signature().map(|s| s.to_owned())?;
                r.stash_save(&sig, &format!("auto-stash before checkout of {name}"), Some(git2::StashFlags::INCLUDE_UNTRACKED)).ok()
            } else {
                None
            };
            git::ops::checkout_branch(r, &name, false)?;
            if stashed.is_some() {
                git::ops::stash_apply(r, 0, true)?;
            }
            Ok(Done::msg(format!("Checked out {name}")).with_undo(UndoAction::Checkout { from, to: CheckoutTarget::Branch(name) }))
        });
    }

    pub fn checkout_remote(&mut self, jobs: &Jobs, remote_branch: String, local: Option<String>) {
        let from = self.checkout_from();
        self.op(jobs, format!("Checkout {remote_branch}"), move |r, _| {
            let (name, msg) = git::ops::checkout_remote_branch_report(r, &remote_branch, local.as_deref())?;
            Ok(Done::msg(msg).with_undo(UndoAction::Checkout { from, to: CheckoutTarget::Branch(name) }))
        });
    }

    pub fn checkout_commit(&mut self, jobs: &Jobs, oid: Oid) {
        let from = self.checkout_from();
        self.op(jobs, "Checkout commit", move |r, _| {
            git::ops::checkout_commit(r, oid, false)?;
            Ok(Done::msg(format!("Checked out {} (detached HEAD)", &oid.to_string()[..7]))
                .with_undo(UndoAction::Checkout { from, to: CheckoutTarget::Detached(oid) }))
        });
    }

    pub fn create_branch(&mut self, jobs: &Jobs, name: String, at: Oid, checkout: bool) {
        let from = self.checkout_from();
        self.op(jobs, format!("Create branch {name}"), move |r, _| {
            git::ops::create_branch(r, &name, at, checkout)?;
            let undo = if checkout {
                // undoing checkout + creation: go back then delete is handled as two steps; keep it simple
                UndoAction::Checkout { from, to: CheckoutTarget::Branch(name.clone()) }
            } else {
                UndoAction::CreateBranch { name: name.clone(), oid: at }
            };
            Ok(Done::msg(format!("Created branch {name}")).with_undo(undo))
        });
    }

    pub fn delete_branch(&mut self, jobs: &Jobs, name: String, also_remote: Option<String>, settings: &Settings) {
        let net = settings.net_config();
        self.op(jobs, format!("Delete branch {name}"), move |r, jc| {
            let oid = git::ops::delete_branch(r, &name)?;
            if let Some(remote) = also_remote {
                let p = |s: String| jc.progress(s);
                let rb = name.clone();
                git::remote::delete_remote_branch(r, &net, &remote, &rb, &p)?;
            }
            Ok(Done::msg(format!("Deleted branch {name}")).with_undo(UndoAction::DeleteBranch { name, oid }))
        });
    }

    pub fn delete_remote_branch(&mut self, jobs: &Jobs, full: String, settings: &Settings) {
        let net = settings.net_config();
        self.op(jobs, format!("Delete {full}"), move |r, jc| {
            let (remote, branch) = full.split_once('/').ok_or_else(|| anyhow!("invalid remote branch"))?;
            let p = |s: String| jc.progress(s);
            git::remote::delete_remote_branch(r, &net, remote, branch, &p)?;
            Ok(Done::msg(format!("Deleted {full}")))
        });
    }

    pub fn rename_branch(&mut self, jobs: &Jobs, old: String, new: String) {
        self.op(jobs, "Rename branch", move |r, _| {
            git::ops::rename_branch(r, &old, &new)?;
            Ok(Done::msg(format!("Renamed {old} to {new}")))
        });
    }

    pub fn set_upstream(&mut self, jobs: &Jobs, branch: String, upstream: Option<String>) {
        self.op(jobs, "Set upstream", move |r, _| {
            git::ops::set_upstream(r, &branch, upstream.as_deref())?;
            Ok(Done::msg(match upstream {
                Some(u) => format!("{branch} now tracks {u}"),
                None => format!("Removed upstream of {branch}"),
            }))
        });
    }

    pub fn fast_forward_branch(&mut self, jobs: &Jobs, branch: String, to: Oid) {
        self.op(jobs, format!("Fast-forward {branch}"), move |r, _| {
            let cur = r.find_branch(&branch, git2::BranchType::Local)?.get().target().ok_or_else(|| anyhow!("no target"))?;
            if !r.graph_descendant_of(to, cur)? {
                return Err(anyhow!("{branch} cannot be fast-forwarded (branches diverged)"));
            }
            git::ops::move_branch(r, &branch, to, "fast-forward")?;
            Ok(Done::msg(format!("Fast-forwarded {branch}")))
        });
    }

    pub fn merge(&mut self, jobs: &Jobs, settings: &Settings, rev: String, no_ff: bool, ff_only: bool) {
        let ident = identity_of(settings, &self.path);
        self.op(jobs, format!("Merge {rev}"), move |r, _| {
            let before = r.head().ok().and_then(|h| h.target());
            let id = ident.as_ref().map(|(a, b)| (a.as_str(), b.as_str()));
            let out = git::ops::merge(r, &rev, no_ff, ff_only, id)?;
            outcome_done(r, out, format!("merge {rev}"), before)
        });
    }

    pub fn rebase(&mut self, jobs: &Jobs, settings: &Settings, upstream: String) {
        let ident = identity_of(settings, &self.path);
        self.op(jobs, format!("Rebase onto {upstream}"), move |r, _| {
            let before = r.head().ok().and_then(|h| h.target());
            let id = ident.as_ref().map(|(a, b)| (a.as_str(), b.as_str()));
            let out = git::ops::rebase_onto(r, &upstream, id)?;
            outcome_done(r, out, format!("rebase onto {upstream}"), before)
        });
    }

    pub fn cherry_pick(&mut self, jobs: &Jobs, settings: &Settings, oid: Oid) {
        let ident = identity_of(settings, &self.path);
        self.op(jobs, "Cherry-pick", move |r, _| {
            let before = r.head().ok().and_then(|h| h.target());
            let id = ident.as_ref().map(|(a, b)| (a.as_str(), b.as_str()));
            let out = git::ops::cherry_pick(r, oid, id, true)?;
            outcome_done(r, out, format!("cherry-pick {}", &oid.to_string()[..7]), before)
        });
    }

    pub fn revert(&mut self, jobs: &Jobs, settings: &Settings, oid: Oid) {
        let ident = identity_of(settings, &self.path);
        self.op(jobs, "Revert", move |r, _| {
            let before = r.head().ok().and_then(|h| h.target());
            let id = ident.as_ref().map(|(a, b)| (a.as_str(), b.as_str()));
            let out = git::ops::revert(r, oid, id, true)?;
            outcome_done(r, out, format!("revert {}", &oid.to_string()[..7]), before)
        });
    }

    pub fn reset(&mut self, jobs: &Jobs, oid: Oid, mode: ResetMode) {
        self.op(jobs, format!("Reset ({mode:?})"), move |r, _| {
            let before = r.head().ok().and_then(|h| h.target());
            git::ops::reset(r, oid, mode)?;
            let mut d = Done::msg(format!("Reset to {} ({:?})", &oid.to_string()[..7], mode));
            if let Some(b) = before {
                d.undo = Some(UndoAction::HeadMove { label: format!("reset {mode:?}").to_lowercase(), before: b, after: oid, hard: mode == ResetMode::Hard });
            }
            Ok(d)
        });
    }

    pub fn abort_operation(&mut self, jobs: &Jobs) {
        self.op(jobs, "Abort", move |r, _| {
            git::ops::abort_operation(r)?;
            Ok(Done::msg("Operation aborted"))
        });
        self.commit_summary.clear();
        self.commit_body.clear();
    }

    pub fn continue_operation(&mut self, jobs: &Jobs, settings: &Settings) {
        let state = self.info.as_ref().map(|i| i.state);
        if state == Some(git::RepoOpState::Rebase) {
            let ident = identity_of(settings, &self.path);
            self.op(jobs, "Continue rebase", move |r, _| {
                let id = ident.as_ref().map(|(a, b)| (a.as_str(), b.as_str()));
                let out = git::ops::rebase_continue(r, id)?;
                outcome_done(r, out, "rebase".into(), None)
            });
        } else {
            if self.commit_summary.trim().is_empty() {
                if let Ok(repo) = Repository::open(&self.path) {
                    self.commit_summary = git::ops::read_merge_msg(&repo).unwrap_or_else(|| "Merge".into());
                }
            }
            self.commit(jobs, settings, false, false);
        }
    }

    pub fn skip_rebase(&mut self, jobs: &Jobs, settings: &Settings) {
        let ident = identity_of(settings, &self.path);
        self.op(jobs, "Skip commit", move |r, _| {
            let id = ident.as_ref().map(|(a, b)| (a.as_str(), b.as_str()));
            let out = git::ops::rebase_skip(r, id)?;
            outcome_done(r, out, "rebase".into(), None)
        });
    }

    // ---------------------------------------------------------- tags

    pub fn create_tag(&mut self, jobs: &Jobs, settings: &Settings, name: String, at: Oid, message: String, push_to: Option<String>) {
        let ident = identity_of(settings, &self.path);
        let net = settings.net_config();
        self.op(jobs, format!("Create tag {name}"), move |r, jc| {
            let id = ident.as_ref().map(|(a, b)| (a.as_str(), b.as_str()));
            git::ops::create_tag(r, &name, at, Some(&message), id)?;
            if let Some(remote) = push_to {
                let p = |s: String| jc.progress(s);
                git::remote::push_tag(r, &net, &remote, &name, false, &p)?;
            }
            Ok(Done::msg(format!("Created tag {name}")).with_undo(UndoAction::CreateTag { name, oid: at }))
        });
    }

    pub fn delete_tag(&mut self, jobs: &Jobs, settings: &Settings, name: String, remote: Option<String>) {
        let net = settings.net_config();
        self.op(jobs, format!("Delete tag {name}"), move |r, jc| {
            if let Some(remote) = remote {
                let p = |s: String| jc.progress(s);
                git::remote::push_tag(r, &net, &remote, &name, true, &p)?;
            }
            if r.find_reference(&format!("refs/tags/{name}")).is_ok() {
                git::ops::delete_tag(r, &name)?;
            }
            Ok(Done::msg(format!("Deleted tag {name}")))
        });
    }

    pub fn push_tag(&mut self, jobs: &Jobs, settings: &Settings, name: String, remote: String) {
        let net = settings.net_config();
        self.op(jobs, format!("Push tag {name}"), move |r, jc| {
            let p = |s: String| jc.progress(s);
            git::remote::push_tag(r, &net, &remote, &name, false, &p)?;
            Ok(Done::msg(format!("Pushed tag {name} to {remote}")))
        });
    }

    // ---------------------------------------------------------- stash

    pub fn stash(&mut self, jobs: &Jobs, settings: &Settings, message: String, paths: Vec<String>, keep_index: bool) {
        let ident = identity_of(settings, &self.path);
        let untracked = settings.stash_include_untracked;
        self.op(jobs, "Stash", move |r, _| {
            let id = ident.as_ref().map(|(a, b)| (a.as_str(), b.as_str()));
            let oid = git::ops::stash_save(r, &message, untracked, keep_index, &paths, id)?;
            Ok(Done::msg(format!("Stashed changes ({})", &oid.to_string()[..7])))
        });
    }

    pub fn stash_apply(&mut self, jobs: &Jobs, index: usize, pop: bool) {
        self.op(jobs, if pop { "Pop stash" } else { "Apply stash" }, move |r, _| {
            git::ops::stash_apply(r, index, pop)?;
            let conflicts = r.index()?.has_conflicts();
            Ok(Done {
                message: Some(if pop { "Stash popped".into() } else { "Stash applied".into() }),
                conflicts,
                select_wip: true,
                ..Default::default()
            })
        });
    }

    pub fn stash_drop(&mut self, jobs: &Jobs, index: usize) {
        self.op(jobs, "Drop stash", move |r, _| {
            git::ops::stash_drop(r, index)?;
            Ok(Done::msg("Stash deleted"))
        });
    }

    // ---------------------------------------------------------- network

    pub fn fetch_all(&mut self, jobs: &Jobs, settings: &Settings, silent: bool) {
        self.last_fetch = Instant::now();
        if self.info.as_ref().map(|i| i.remotes.is_empty()).unwrap_or(true) {
            if !silent {
                self.log("Nothing to fetch: no remotes", false);
            }
            return;
        }
        let mut net = settings.net_config();
        net.interactive = !silent;
        let prune = settings.prune_on_fetch;
        let label = if silent { "Auto-fetch" } else { "Fetch" };
        self.op(jobs, label, move |r, jc| {
            let p = |s: String| jc.progress(s);
            git::remote::fetch_all(r, &net, prune, &p)?;
            Ok(if silent { Done::silent() } else { Done::msg("Fetched all remotes") })
        });
    }

    pub fn fetch_remote(&mut self, jobs: &Jobs, settings: &Settings, remote: String) {
        let net = settings.net_config();
        let prune = settings.prune_on_fetch;
        self.op(jobs, format!("Fetch {remote}"), move |r, jc| {
            let p = |s: String| jc.progress(s);
            git::remote::fetch_remote(r, &remote, &net, prune, &p)?;
            Ok(Done::msg(format!("Fetched {remote}")))
        });
    }

    pub fn pull(&mut self, jobs: &Jobs, settings: &Settings, mode: PullMode) {
        let net = settings.net_config();
        let ident = identity_of(settings, &self.path);
        self.op(jobs, "Pull", move |r, jc| {
            let before = r.head().ok().and_then(|h| h.target());
            let p = |s: String| jc.progress(s);
            let id = ident.as_ref().map(|(a, b)| (a.as_str(), b.as_str()));
            let out = git::remote::pull(r, &net, mode, id, &p)?;
            outcome_done(r, out, "pull".into(), before)
        });
    }

    /// Push the current branch (asks for an upstream if needed).
    pub fn push(&mut self, jobs: &Jobs, settings: &Settings, force: bool) {
        let Some(info) = &self.info else { return };
        let Some(head) = info.head_branch_info().cloned() else {
            self.dialog = None;
            self.log("Cannot push: no branch checked out", false);
            return;
        };
        match head.upstream.clone().filter(|_| !head.upstream_gone).or_else(|| head.upstream.clone()) {
            Some(up) => {
                let (remote, rb) = up.split_once('/').map(|(a, b)| (a.to_string(), b.to_string())).unwrap_or(("origin".into(), head.name.clone()));
                self.push_to(jobs, settings, remote, head.name.clone(), rb, force, false);
            }
            None => {
                self.dialog = Some(crate::ui::dialogs::TabDialog::push_upstream(&head.name, info));
            }
        }
    }

    /// Pushes `local` (a local branch name, or any commit / revision) to `remote_branch` on `remote`.
    pub fn push_to(&mut self, jobs: &Jobs, settings: &Settings, remote: String, local: String, remote_branch: String, force: bool, set_upstream: bool) {
        let net = settings.net_config();
        self.op(jobs, if force { "Force push" } else { "Push" }, move |r, jc| {
            let p = |s: String| jc.progress(s);
            match git::remote::push(r, &net, &remote, &local, &remote_branch, force, set_upstream, &p) {
                Ok(()) => Ok(Done::msg(format!("Pushed {} to {remote}/{remote_branch}", short_rev(&local)))),
                Err(e) => {
                    let s = e.to_string();
                    if !force && (s.contains("rejected") || s.contains("non-fast-forward") || s.contains("fetch first")) {
                        Ok(Done {
                            message: None,
                            follow_up: Some(FollowUp::OfferForcePush { remote, local, remote_branch }),
                            ..Default::default()
                        })
                    } else {
                        Err(e)
                    }
                }
            }
        });
    }

    // ---------------------------------------------------------- history rewriting

    /// Commits on the first-parent line of HEAD (rewritable with an in-memory rebase).
    pub fn head_line(&self) -> HashSet<Oid> {
        let mut out = HashSet::new();
        let Some(mut cur) = self.head_oid() else { return out };
        while let Some(&row) = self.graph.index.get(&cur) {
            out.insert(cur);
            match self.graph.commits[row].parents.first() {
                Some(p) => cur = *p,
                None => break,
            }
        }
        out
    }

    /// Rewrites one commit of the current branch (reword, drop, move) without touching the
    /// working directory unless everything succeeds.
    pub fn rewrite_commit(&mut self, jobs: &Jobs, settings: &Settings, oid: Oid, kind: Rewrite) {
        let ident = identity_of(settings, &self.path);
        let label = match &kind {
            Rewrite::Reword(_) => "Edit commit message",
            Rewrite::Drop => "Drop commit",
            Rewrite::MoveDown => "Move commit down",
            Rewrite::MoveUp => "Move commit up",
        };
        self.op(jobs, label, move |r, _| {
            use git::history::RebaseAction;
            let before = r.head()?.target().ok_or_else(|| anyhow!("no HEAD"))?;
            let c = r.find_commit(oid)?;
            let parent_of = |o: Oid| -> Result<Oid> {
                r.find_commit(o)?.parent_id(0).map_err(|_| anyhow!("The first commit of the repository cannot be rewritten this way"))
            };
            let (base, mut items) = match &kind {
                Rewrite::MoveDown => {
                    let p = parent_of(oid)?;
                    let base = parent_of(p)?;
                    (base, git::history::rebase_todo(r, base)?)
                }
                _ => {
                    let base = parent_of(oid)?;
                    (base, git::history::rebase_todo(r, base)?)
                }
            };
            let idx = items.iter().position(|i| i.oid == oid).ok_or_else(|| anyhow!("Commit is not on the current branch"))?;
            match kind {
                Rewrite::Reword(msg) => {
                    items[idx].action = RebaseAction::Reword;
                    items[idx].message = msg;
                }
                Rewrite::Drop => items[idx].action = RebaseAction::Drop,
                Rewrite::MoveDown => {
                    if idx == 0 {
                        return Err(anyhow!("Nothing below this commit"));
                    }
                    items.swap(idx, idx - 1);
                }
                Rewrite::MoveUp => {
                    if idx + 1 >= items.len() {
                        return Err(anyhow!("This commit is already the newest of the branch"));
                    }
                    items.swap(idx, idx + 1);
                }
            }
            let _ = c;
            let id = ident.as_ref().map(|(a, b)| (a.as_str(), b.as_str()));
            let new = git::history::run_interactive_rebase(r, base, &items, id)?;
            let mut d = Done::msg(format!("{label}: done"));
            d.undo = Some(UndoAction::HeadMove { label: label.to_lowercase(), before, after: new, hard: true });
            Ok(d)
        });
    }

    // ---------------------------------------------------------- undo / redo

    pub fn undo(&mut self, jobs: &Jobs) {
        let Some(a) = self.undo.pop() else { return };
        let label = format!("Undo {}", a.label());
        let a2 = a.clone();
        self.redo.push(a);
        self.op(jobs, label, move |r, _| {
            apply_undo(r, &a2, true)?;
            Ok(Done::msg(format!("Undid {}", a2.label())))
        });
    }

    pub fn redo(&mut self, jobs: &Jobs) {
        let Some(a) = self.redo.pop() else { return };
        let label = format!("Redo {}", a.label());
        let a2 = a.clone();
        self.undo.push(a);
        self.op(jobs, label, move |r, _| {
            apply_undo(r, &a2, false)?;
            Ok(Done::msg(format!("Redid {}", a2.label())))
        });
    }
}

fn outcome_done(r: &Repository, out: MergeOutcome, label: String, before: Option<Oid>) -> Result<Done> {
    let after = r.head().ok().and_then(|h| h.target());
    let undo = match (before, after) {
        (Some(b), Some(a)) if a != b => Some(UndoAction::HeadMove { label: label.clone(), before: b, after: a, hard: true }),
        _ => None,
    };
    Ok(match out {
        MergeOutcome::UpToDate => Done::msg(format!("{label}: already up to date")),
        MergeOutcome::FastForward => Done { message: Some(format!("{label}: fast-forwarded")), undo, ..Default::default() },
        MergeOutcome::Merged(_) => Done { message: Some(format!("{label}: done")), undo, ..Default::default() },
        MergeOutcome::Conflicts => Done {
            message: Some(format!("{label}: conflicts detected — resolve them, then continue")),
            conflicts: true,
            select_wip: true,
            ..Default::default()
        },
    })
}

fn apply_undo(r: &mut Repository, a: &UndoAction, undo: bool) -> Result<()> {
    match a {
        UndoAction::HeadMove { before, after, hard, .. } => {
            let (expect, target) = if undo { (*after, *before) } else { (*before, *after) };
            let head = r.head()?.target();
            if head != Some(expect) {
                return Err(anyhow!("HEAD has moved since this action; cannot undo"));
            }
            let mode = if *hard { ResetMode::Hard } else { ResetMode::Soft };
            if *hard {
                let st = git::status::load_status(r)?;
                if !st.staged.is_empty() || st.unstaged.iter().any(|f| f.kind != ChangeKind::Untracked) {
                    return Err(anyhow!("You have local changes; commit or stash them before undoing"));
                }
            }
            git::ops::reset(r, target, mode)?;
        }
        UndoAction::Checkout { from, to } => {
            let t = if undo { from } else { to };
            match t {
                CheckoutTarget::Branch(b) if !b.is_empty() => git::ops::checkout_branch(r, b, false)?,
                CheckoutTarget::Detached(o) => git::ops::checkout_commit(r, *o, false)?,
                _ => return Err(anyhow!("nothing to restore")),
            }
        }
        UndoAction::CreateBranch { name, oid } => {
            if undo {
                git::ops::delete_branch(r, name)?;
            } else {
                git::ops::create_branch(r, name, *oid, false)?;
            }
        }
        UndoAction::DeleteBranch { name, oid } => {
            if undo {
                git::ops::create_branch(r, name, *oid, false)?;
            } else {
                git::ops::delete_branch(r, name)?;
            }
        }
        UndoAction::CreateTag { name, oid } => {
            if undo {
                git::ops::delete_tag(r, name)?;
            } else {
                git::ops::create_tag(r, name, *oid, None, None)?;
            }
        }
        UndoAction::Discard { files } => {
            if undo {
                let wd = r.workdir().ok_or_else(|| anyhow!("bare repository"))?.to_path_buf();
                for (path, blob) in files {
                    if let Some(b) = blob {
                        let content = r.find_blob(*b)?.content().to_vec();
                        let p = wd.join(path);
                        if let Some(parent) = p.parent() {
                            std::fs::create_dir_all(parent)?;
                        }
                        std::fs::write(p, content)?;
                    }
                }
            } else {
                let st = git::status::load_status(r)?;
                let paths: HashSet<&String> = files.iter().map(|(p, _)| p).collect();
                let changes: Vec<FileChange> = st.unstaged.into_iter().filter(|f| paths.contains(&f.path)).collect();
                git::status::discard_paths(r, &changes)?;
            }
        }
    }
    Ok(())
}

fn refs_signature(info: &RepoInfo, opts: &GraphOptions) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    info.head_oid.hash(&mut h);
    info.head_branch.hash(&mut h);
    for b in info.local.iter().chain(info.remote_branches.iter()) {
        b.full_name.hash(&mut h);
        b.oid.hash(&mut h);
    }
    for t in &info.tags {
        t.name.hash(&mut h);
        t.target.hash(&mut h);
    }
    for s in &info.stashes {
        s.oid.hash(&mut h);
    }
    opts.max_commits.hash(&mut h);
    opts.include_remote.hash(&mut h);
    opts.include_tags.hash(&mut h);
    opts.include_stashes.hash(&mut h);
    let mut hidden: Vec<_> = opts.hidden_refs.iter().collect();
    hidden.sort();
    hidden.hash(&mut h);
    let mut solo: Vec<_> = opts.solo_refs.iter().collect();
    solo.sort();
    solo.hash(&mut h);
    h.finish().max(1)
}

/// Distinct key used to track the pending "all files" job of a commit.
fn oid_all_marker(oid: Oid) -> Oid {
    let mut b = oid.as_bytes().to_vec();
    b[0] ^= 0xa5;
    b[19] ^= 0x5a;
    Oid::from_bytes(&b).unwrap_or(oid)
}

/// A full commit id shortened to 7 characters; anything else unchanged.
/// Branch checked out and its upstream (remote, branch on the remote), for "push after commit".
fn push_after_commit_target(r: &Repository) -> FollowUp {
    let branch = r.head().ok().filter(|h| h.is_branch()).and_then(|h| h.shorthand().ok().map(String::from));
    let upstream = branch.as_ref().and_then(|b| {
        let full = format!("refs/heads/{b}");
        let remote = r.branch_upstream_remote(&full).ok()?.as_str().ok()?.to_string();
        let merge = r.branch_upstream_merge(&full).ok()?.as_str().ok()?.to_string();
        let rb = merge.strip_prefix("refs/heads/").unwrap_or(&merge).to_string();
        Some((remote, rb))
    });
    FollowUp::PushAfterCommit { branch, upstream }
}

pub fn short_rev(rev: &str) -> String {
    if rev.len() == 40 && rev.chars().all(|c| c.is_ascii_hexdigit()) {
        rev[..7].to_string()
    } else {
        rev.to_string()
    }
}
