//! MCP (Model Context Protocol) server.
//!
//! `FalconGit --mcp [--repo <path>] [--read-only] [--allow-destructive]`
//!
//! Speaks JSON-RPC 2.0 over stdio (one message per line) so that MCP clients
//! (Claude Desktop, Claude Code, Cursor, VS Code, ...) can inspect repositories
//! and run git actions through FalconGit's own git engine — including
//! diagnosing a stuck repository and resolving merge / rebase conflicts.

use crate::git::{self, conflict, ops, ChangeKind, RepoOpState};
use crate::settings::Settings;
use anyhow::{anyhow, bail, Context as _, Result};
use git2::{Oid, Repository};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::{BufRead, Write};

const PROTOCOLS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];
const DEFAULT_MAX_CHARS: usize = 60_000;

// ------------------------------------------------------------------ options

#[derive(Clone, Default)]
pub struct Options {
    repo: Option<String>,
    read_only: bool,
    allow_destructive: bool,
}

impl Options {
    pub fn from_args(args: &[String]) -> Self {
        let mut o = Options::default();
        let mut it = args.iter();
        while let Some(a) = it.next() {
            match a.as_str() {
                "--repo" => o.repo = it.next().cloned(),
                "--read-only" => o.read_only = true,
                "--allow-destructive" => o.allow_destructive = true,
                _ => {}
            }
        }
        if o.repo.is_none() {
            o.repo = std::env::var("FALCONGIT_REPO").ok().filter(|s| !s.trim().is_empty());
        }
        o
    }
}

/// What the MCP client is allowed to do (Preferences › MCP, plus CLI overrides).
#[derive(Clone, Copy, Debug)]
struct Policy {
    write: bool,
    network: bool,
    destructive: bool,
}

impl Policy {
    fn new(s: &Settings, o: &Options) -> Self {
        let write = s.mcp_allow_write && !o.read_only;
        Policy { write, network: write && s.mcp_allow_network, destructive: write && (s.mcp_allow_destructive || o.allow_destructive) }
    }

    fn check(&self, kind: Kind) -> Result<()> {
        match kind {
            Kind::Read => Ok(()),
            Kind::Write if !self.write => {
                bail!("FalconGit's MCP server is read-only. Enable \"Allow write actions\" in FalconGit › Preferences › MCP.")
            }
            Kind::Network if !self.network => {
                bail!("Network actions (fetch/pull/push) are disabled. Enable \"Allow fetch / pull / push\" in FalconGit › Preferences › MCP.")
            }
            Kind::Destructive if !self.destructive => bail!(
                "This action can lose work and destructive actions are disabled. Enable \"Allow destructive actions\" in FalconGit › Preferences › MCP (or start the server with --allow-destructive)."
            ),
            _ => Ok(()),
        }
    }
}

// ------------------------------------------------------------------ transport

/// Runs the server until stdin is closed.
pub fn run(args: &[String]) {
    let opts = Options::from_args(args);
    eprintln!("FalconGit {} MCP server ready (stdio)", env!("CARGO_PKG_VERSION"));
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(Value::Array(batch)) => {
                let r: Vec<Value> = batch.into_iter().filter_map(|m| handle(&opts, m)).collect();
                (!r.is_empty()).then_some(Value::Array(r))
            }
            Ok(msg) => handle(&opts, msg),
            Err(e) => Some(rpc_error(Value::Null, -32700, &format!("Parse error: {e}"))),
        };
        if let Some(r) = reply {
            let mut out = stdout.lock();
            let _ = writeln!(out, "{r}");
            let _ = out.flush();
        }
    }
}

fn rpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

fn rpc_ok(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

/// Handles one JSON-RPC message; returns the response (None for notifications).
pub fn handle(opts: &Options, msg: Value) -> Option<Value> {
    let id = msg.get("id").cloned();
    let method = msg.get("method").and_then(|m| m.as_str()).unwrap_or_default().to_string();
    let params = msg.get("params").cloned().unwrap_or(Value::Null);
    // notifications and responses to our (non-existent) requests
    let id = id?;
    if method.is_empty() {
        return None;
    }
    Some(match method.as_str() {
        "initialize" => {
            let asked = params.get("protocolVersion").and_then(|v| v.as_str()).unwrap_or(PROTOCOLS[0]);
            let version = if PROTOCOLS.contains(&asked) { asked } else { PROTOCOLS[0] };
            rpc_ok(
                id,
                json!({
                    "protocolVersion": version,
                    "capabilities": { "tools": { "listChanged": false }, "prompts": { "listChanged": false } },
                    "serverInfo": { "name": "falcongit", "title": "FalconGit", "version": env!("CARGO_PKG_VERSION") },
                    "instructions": INSTRUCTIONS,
                }),
            )
        }
        "ping" => rpc_ok(id, json!({})),
        "tools/list" => {
            let list: Vec<Value> = tools().iter().map(|t| t.describe()).collect();
            rpc_ok(id, json!({ "tools": list }))
        }
        "tools/call" => {
            let name = params.get("name").and_then(|v| v.as_str()).unwrap_or_default();
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            if !tools().iter().any(|t| t.name == name) {
                return Some(rpc_error(id, -32602, &format!("Unknown tool: {name}")));
            }
            let (text, is_error) = match call_tool(opts, name, &args) {
                Ok(t) => (t, false),
                Err(e) => (format!("Error: {e:#}"), true),
            };
            rpc_ok(id, json!({ "content": [{ "type": "text", "text": text }], "isError": is_error }))
        }
        "prompts/list" => rpc_ok(id, json!({ "prompts": prompts() })),
        "prompts/get" => {
            let name = params.get("name").and_then(|v| v.as_str()).unwrap_or_default();
            match prompt_get(name, params.get("arguments")) {
                Some(p) => rpc_ok(id, p),
                None => rpc_error(id, -32602, &format!("Unknown prompt: {name}")),
            }
        }
        "resources/list" => rpc_ok(id, json!({ "resources": [] })),
        "resources/templates/list" => rpc_ok(id, json!({ "resourceTemplates": [] })),
        _ => rpc_error(id, -32601, &format!("Method not found: {method}")),
    })
}

const INSTRUCTIONS: &str = "FalconGit exposes git repositories through its native git engine. \
Start with `repo_status` or `suggest_actions` to understand the repository state. \
Every tool accepts an optional `repo` path; by default the repository given with --repo, the current \
directory, or the repository open in FalconGit is used (see `list_repositories`). \
To resolve conflicts: call `get_conflicts`, then `resolve_conflict` for each file (strategy ours/theirs/union, or \
`content` with the merged text), then `continue_operation` (or `abort_operation`). \
Write, network and destructive actions can be disabled by the user in FalconGit › Preferences › MCP.";

// ------------------------------------------------------------------ tools

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Read,
    Write,
    Network,
    Destructive,
}

struct Tool {
    name: &'static str,
    title: &'static str,
    kind: Kind,
    description: &'static str,
    props: Value,
    required: &'static [&'static str],
}

impl Tool {
    fn describe(&self) -> Value {
        let mut props = self.props.as_object().cloned().unwrap_or_default();
        props.insert(
            "repo".into(),
            json!({ "type": "string", "description": "Path of the repository (default: --repo, the current directory, or the repository open in FalconGit)" }),
        );
        json!({
            "name": self.name,
            "title": self.title,
            "description": self.description,
            "inputSchema": { "type": "object", "properties": props, "required": self.required },
            "annotations": {
                "title": self.title,
                "readOnlyHint": self.kind == Kind::Read,
                "destructiveHint": matches!(self.kind, Kind::Destructive) || matches!(self.name, "abort_operation" | "reset" | "push"),
                "idempotentHint": self.kind == Kind::Read,
                "openWorldHint": self.kind == Kind::Network || self.name == "delete_branch",
            }
        })
    }
}

fn s(desc: &str) -> Value {
    json!({ "type": "string", "description": desc })
}
fn b(desc: &str) -> Value {
    json!({ "type": "boolean", "description": desc })
}
fn n(desc: &str) -> Value {
    json!({ "type": "integer", "description": desc, "minimum": 0 })
}
fn paths(desc: &str) -> Value {
    json!({ "type": "array", "items": { "type": "string" }, "description": desc })
}

fn tools() -> Vec<Tool> {
    use Kind::*;
    vec![
        // ---------------------------------------------------- read
        Tool { name: "list_repositories", title: "List repositories", kind: Read,
            description: "Repositories open in FalconGit (tabs, the active one first) and recently opened ones.",
            props: json!({}), required: &[] },
        Tool { name: "repo_status", title: "Repository status", kind: Read,
            description: "Current branch, upstream and ahead/behind counts, operation in progress (merge, rebase, cherry-pick, revert), conflicted / staged / unstaged files and stashes.",
            props: json!({}), required: &[] },
        Tool { name: "suggest_actions", title: "Diagnose and suggest actions", kind: Read,
            description: "Diagnoses the repository (conflicts, interrupted merge/rebase, detached HEAD, diverged or outdated branch, unpushed commits, uncommitted changes, gone upstreams, missing identity...) and proposes the next git actions, each with the FalconGit tool and arguments to call.",
            props: json!({}), required: &[] },
        Tool { name: "log", title: "Commit history", kind: Read,
            description: "Commit history (newest first) with short SHA, date, author, refs and summary.",
            props: json!({ "rev": s("Start revision (branch, tag, SHA). Default HEAD"), "all": b("Include all branches, tags and remotes"),
                "path": s("Only commits touching this file"), "limit": n("Max commits (default 30, max 500)"), "skip": n("Commits to skip (paging)") }),
            required: &[] },
        Tool { name: "show_commit", title: "Show commit", kind: Read,
            description: "Full message, author/committer, parents and changed files of a commit; optionally its patch.",
            props: json!({ "rev": s("Commit (SHA, branch, HEAD~2...)"), "patch": b("Include the unified diff"), "max_chars": n("Truncate the patch (default 60000)") }),
            required: &["rev"] },
        Tool { name: "diff", title: "Diff", kind: Read,
            description: "Unified diff of the working tree (unstaged), the index (staged), a commit, or between two revisions.",
            props: json!({ "target": { "type": "string", "enum": ["unstaged", "staged", "commit", "range"], "description": "What to diff (default unstaged)" },
                "rev": s("Commit for target=commit"), "from": s("Base revision for target=range"), "to": s("Target revision for target=range (default HEAD)"),
                "path": s("Limit to a file or directory"), "context": n("Context lines (default 3)"), "max_chars": n("Truncate output (default 60000)") }),
            required: &[] },
        Tool { name: "list_branches", title: "List branches", kind: Read,
            description: "Local branches (with upstream, ahead/behind, gone upstreams) and remote-tracking branches.",
            props: json!({ "remote": b("Include remote-tracking branches (default true)") }), required: &[] },
        Tool { name: "list_tags", title: "List tags", kind: Read, description: "Tags with their target commit.", props: json!({}), required: &[] },
        Tool { name: "list_stashes", title: "List stashes", kind: Read, description: "Stash entries (index, message, SHA).", props: json!({}), required: &[] },
        Tool { name: "list_remotes", title: "List remotes", kind: Read, description: "Remotes with fetch/push URLs.", props: json!({}), required: &[] },
        Tool { name: "read_file", title: "Read file", kind: Read,
            description: "Content of a file in the working tree, or at a revision.",
            props: json!({ "path": s("File path relative to the repository root"), "rev": s("Revision (default: working tree)"), "max_chars": n("Truncate (default 60000)") }),
            required: &["path"] },
        Tool { name: "blame", title: "Blame", kind: Read,
            description: "Who last changed each line of a file.",
            props: json!({ "path": s("File path"), "rev": s("Revision (default HEAD)"), "start_line": n("First line (1-based)"), "end_line": n("Last line") }),
            required: &["path"] },
        Tool { name: "file_history", title: "File history", kind: Read,
            description: "Commits that changed a file (follows renames).",
            props: json!({ "path": s("File path"), "limit": n("Max commits (default 50)") }), required: &["path"] },
        Tool { name: "search_commits", title: "Search commits", kind: Read,
            description: "Searches messages, authors, e-mails and SHAs across all refs.",
            props: json!({ "query": s("Text to search"), "limit": n("Max results (default 30)") }), required: &["query"] },
        Tool { name: "reflog", title: "Reflog", kind: Read,
            description: "Recent HEAD movements — useful to recover lost commits or undo a reset/rebase.",
            props: json!({ "limit": n("Max entries (default 30)"), "ref": s("Reference (default HEAD)") }), required: &[] },
        Tool { name: "get_conflicts", title: "Get conflicts", kind: Read,
            description: "Conflicted files of the current merge/rebase/cherry-pick/revert. With `path`: every conflict block of that file (ours / base / theirs) and the full file with markers, so a resolution can be proposed.",
            props: json!({ "path": s("A conflicted file to detail"), "max_chars": n("Truncate the file content (default 60000)") }), required: &[] },
        // ---------------------------------------------------- write
        Tool { name: "stage", title: "Stage files", kind: Write,
            description: "Adds files to the index (git add).", props: json!({ "paths": paths("Files to stage"), "all": b("Stage every change") }), required: &[] },
        Tool { name: "unstage", title: "Unstage files", kind: Write,
            description: "Removes files from the index (keeps working tree changes).", props: json!({ "paths": paths("Files to unstage"), "all": b("Unstage everything") }), required: &[] },
        Tool { name: "commit", title: "Commit", kind: Write,
            description: "Creates a commit from the index (uses the FalconGit profile identity and signing settings).",
            props: json!({ "message": s("Commit message (summary, blank line, body)"), "amend": b("Amend the last commit"), "stage_all": b("Stage all changes first") }),
            required: &["message"] },
        Tool { name: "checkout", title: "Checkout", kind: Write,
            description: "Switches to a local branch, a remote branch (creating the local tracking branch) or a commit (detached HEAD).",
            props: json!({ "target": s("Branch, remote branch (origin/x) or commit"), "force": b("Discard local changes that conflict (destructive)") }),
            required: &["target"] },
        Tool { name: "create_branch", title: "Create branch", kind: Write,
            description: "Creates a branch.", props: json!({ "name": s("Branch name"), "at": s("Start point (default HEAD)"), "checkout": b("Switch to it (default true)") }),
            required: &["name"] },
        Tool { name: "rename_branch", title: "Rename branch", kind: Write,
            description: "Renames a local branch.", props: json!({ "old": s("Current name"), "new": s("New name") }), required: &["old", "new"] },
        Tool { name: "set_upstream", title: "Set upstream", kind: Write,
            description: "Sets (or removes) the upstream of a local branch.",
            props: json!({ "branch": s("Local branch (default current)"), "upstream": s("Remote branch like origin/main; empty to unset") }), required: &[] },
        Tool { name: "merge", title: "Merge", kind: Write,
            description: "Merges a branch/commit into the current branch. Reports conflicts if any.",
            props: json!({ "rev": s("Branch or commit to merge"), "no_ff": b("Always create a merge commit"), "ff_only": b("Fail unless fast-forward") }),
            required: &["rev"] },
        Tool { name: "rebase", title: "Rebase", kind: Write,
            description: "Rebases the current branch onto another branch/commit. Reports conflicts if any.",
            props: json!({ "onto": s("Branch or commit to rebase onto") }), required: &["onto"] },
        Tool { name: "cherry_pick", title: "Cherry-pick", kind: Write,
            description: "Applies a commit on top of the current branch.", props: json!({ "rev": s("Commit"), "commit": b("Commit immediately (default true)") }), required: &["rev"] },
        Tool { name: "revert", title: "Revert", kind: Write,
            description: "Creates a commit that undoes a commit.", props: json!({ "rev": s("Commit"), "commit": b("Commit immediately (default true)") }), required: &["rev"] },
        Tool { name: "reset", title: "Reset", kind: Write,
            description: "Moves the current branch to a commit. soft keeps index+changes, mixed keeps changes, hard discards everything (destructive).",
            props: json!({ "rev": s("Target commit"), "mode": { "type": "string", "enum": ["soft", "mixed", "hard"], "description": "Default mixed" } }),
            required: &["rev"] },
        Tool { name: "stash_save", title: "Stash changes", kind: Write,
            description: "Stashes working tree changes.", props: json!({ "message": s("Stash message"), "include_untracked": b("Include untracked files (default true)"), "keep_index": b("Keep staged changes") }),
            required: &[] },
        Tool { name: "stash_apply", title: "Apply stash", kind: Write,
            description: "Applies (or pops) a stash.", props: json!({ "index": n("Stash index (default 0)"), "pop": b("Drop the stash after applying") }), required: &[] },
        Tool { name: "create_tag", title: "Create tag", kind: Write,
            description: "Creates a lightweight or annotated tag.", props: json!({ "name": s("Tag name"), "rev": s("Commit (default HEAD)"), "message": s("Message (annotated tag)") }),
            required: &["name"] },
        Tool { name: "resolve_conflict", title: "Resolve conflict", kind: Write,
            description: "Resolves a conflicted file and marks it resolved: strategy `ours`, `theirs`, `union` (ours then theirs for every block), `delete`, or `content` with the full merged file text.",
            props: json!({ "path": s("Conflicted file"), "strategy": { "type": "string", "enum": ["ours", "theirs", "union", "content", "delete"] }, "content": s("Merged file content (strategy=content)") }),
            required: &["path", "strategy"] },
        Tool { name: "continue_operation", title: "Continue operation", kind: Write,
            description: "Continues the merge / rebase / cherry-pick / revert in progress once all conflicts are resolved (commits with the prepared message unless `message` is given).",
            props: json!({ "message": s("Commit message override") }), required: &[] },
        Tool { name: "abort_operation", title: "Abort operation", kind: Write,
            description: "Aborts the merge / rebase / cherry-pick / revert in progress and restores the previous state.", props: json!({}), required: &[] },
        Tool { name: "skip_rebase_commit", title: "Skip rebase commit", kind: Write,
            description: "Skips the commit that conflicts during a rebase and continues.", props: json!({}), required: &[] },
        // ---------------------------------------------------- destructive
        Tool { name: "discard", title: "Discard changes", kind: Destructive,
            description: "Discards working tree changes of files (or all) — cannot be undone.", props: json!({ "paths": paths("Files"), "all": b("Discard every change") }), required: &[] },
        Tool { name: "delete_branch", title: "Delete branch", kind: Destructive,
            description: "Deletes a local branch, or a branch on a remote (`remote: true`, name like origin/feature).",
            props: json!({ "name": s("Branch"), "remote": b("Delete on the remote") }), required: &["name"] },
        Tool { name: "delete_tag", title: "Delete tag", kind: Destructive, description: "Deletes a local tag.", props: json!({ "name": s("Tag") }), required: &["name"] },
        Tool { name: "stash_drop", title: "Drop stash", kind: Destructive, description: "Deletes a stash entry.", props: json!({ "index": n("Stash index") }), required: &["index"] },
        // ---------------------------------------------------- network
        Tool { name: "fetch", title: "Fetch", kind: Network,
            description: "Fetches a remote (or all remotes) using FalconGit's credentials.", props: json!({ "remote": s("Remote (default all)"), "prune": b("Prune deleted branches") }), required: &[] },
        Tool { name: "pull", title: "Pull", kind: Network,
            description: "Fetches and integrates the upstream of the current branch.",
            props: json!({ "mode": { "type": "string", "enum": ["merge", "ff-only", "rebase"], "description": "Default merge (fast-forward when possible)" } }), required: &[] },
        Tool { name: "push", title: "Push", kind: Network,
            description: "Pushes a branch (default current) to its upstream or to `remote`. `force` uses --force (destructive).",
            props: json!({ "remote": s("Remote (default upstream remote or origin)"), "branch": s("Local branch (default current)"), "remote_branch": s("Remote branch name (default same / upstream)"),
                "set_upstream": b("Set upstream (default true when none)"), "force": b("Force push"), "tag": s("Push a single tag instead of a branch") }),
            required: &[] },
    ]
}

// ------------------------------------------------------------------ dispatch

struct Cx {
    settings: Settings,
    policy: Policy,
    path: String,
}

impl Cx {
    fn repo(&self) -> Result<Repository> {
        Repository::open(&self.path).with_context(|| format!("Cannot open repository {}", self.path))
    }
    fn identity(&self) -> Option<(String, String)> {
        self.settings.identity_for(&self.path)
    }
    fn net(&self) -> git::remote::NetConfig {
        let mut n = self.settings.net_config();
        n.interactive = false;
        n
    }
}

fn resolve_repo(opts: &Options, args: &Value, settings: &Settings) -> Result<String> {
    let explicit = args.get("repo").and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty()).map(|s| s.to_string());
    if let Some(p) = explicit.or_else(|| opts.repo.clone()) {
        return git::repo::discover(&p).with_context(|| format!("{p} is not a git repository"));
    }
    if let Ok(cwd) = std::env::current_dir() {
        if let Ok(p) = git::repo::discover(&cwd.to_string_lossy()) {
            return Ok(p);
        }
    }
    let active = settings.open_tabs.get(settings.active_tab).or(settings.open_tabs.first()).or(settings.recent_repos.first());
    match active {
        Some(p) => git::repo::discover(p),
        None => bail!("No repository: pass `repo`, start the server with --repo <path>, or open a repository in FalconGit"),
    }
}

fn call_tool(opts: &Options, name: &str, args: &Value) -> Result<String> {
    let settings = Settings::load();
    let policy = Policy::new(&settings, opts);
    let tool = tools().into_iter().find(|t| t.name == name).ok_or_else(|| anyhow!("unknown tool"))?;
    policy.check(tool.kind)?;
    if name == "list_repositories" {
        return list_repositories(&settings, opts);
    }
    let path = resolve_repo(opts, args, &settings)?;
    let cx = Cx { settings, policy, path };
    let a = Args(args);
    match name {
        "repo_status" => repo_status(&cx),
        "suggest_actions" => suggest_actions(&cx),
        "log" => log(&cx, &a),
        "show_commit" => show_commit(&cx, &a),
        "diff" => diff(&cx, &a),
        "list_branches" => list_branches(&cx, &a),
        "list_tags" => list_tags(&cx),
        "list_stashes" => list_stashes(&cx),
        "list_remotes" => list_remotes(&cx),
        "read_file" => read_file(&cx, &a),
        "blame" => blame(&cx, &a),
        "file_history" => file_history(&cx, &a),
        "search_commits" => search_commits(&cx, &a),
        "reflog" => reflog(&cx, &a),
        "get_conflicts" => get_conflicts(&cx, &a),
        "stage" => stage(&cx, &a, true),
        "unstage" => stage(&cx, &a, false),
        "commit" => commit(&cx, &a),
        "checkout" => checkout(&cx, &a),
        "create_branch" => create_branch(&cx, &a),
        "rename_branch" => {
            ops::rename_branch(&cx.repo()?, &a.req("old")?, &a.req("new")?)?;
            Ok(format!("Renamed {} to {}", a.req("old")?, a.req("new")?))
        }
        "set_upstream" => set_upstream(&cx, &a),
        "merge" => merge(&cx, &a),
        "rebase" => rebase(&cx, &a),
        "cherry_pick" => pick(&cx, &a, true),
        "revert" => pick(&cx, &a, false),
        "reset" => reset(&cx, &a),
        "stash_save" => stash_save(&cx, &a),
        "stash_apply" => {
            let idx = a.usize("index").unwrap_or(0);
            let pop = a.bool("pop").unwrap_or(false);
            ops::stash_apply(&mut cx.repo()?, idx, pop)?;
            Ok(format!("{} stash@{{{idx}}}\n\n{}", if pop { "Popped" } else { "Applied" }, short_status(&cx)?))
        }
        "create_tag" => {
            let repo = cx.repo()?;
            let at = rev_oid(&repo, a.str("rev").as_deref().unwrap_or("HEAD"))?;
            let id = cx.identity();
            let msg = a.str("message").filter(|m| !m.trim().is_empty());
            ops::create_tag(&repo, &a.req("name")?, at, msg.as_deref(), id.as_ref().map(|(n, e)| (n.as_str(), e.as_str())))?;
            Ok(format!("Tag {} created at {}", a.req("name")?, short(at)))
        }
        "resolve_conflict" => resolve_conflict(&cx, &a),
        "continue_operation" => continue_operation(&cx, &a),
        "abort_operation" => {
            let repo = cx.repo()?;
            let state = state_of(&repo);
            if state == RepoOpState::Clean {
                bail!("No merge, rebase, cherry-pick or revert in progress");
            }
            ops::abort_operation(&repo)?;
            Ok(format!("{} aborted.\n\n{}", state.label().trim_end_matches(" in progress"), short_status(&cx)?))
        }
        "skip_rebase_commit" => {
            let repo = cx.repo()?;
            let id = cx.identity();
            let out = ops::rebase_skip(&repo, id.as_ref().map(|(n, e)| (n.as_str(), e.as_str())))?;
            Ok(outcome_text(&cx, out, "Rebase"))
        }
        "discard" => discard(&cx, &a),
        "delete_branch" => delete_branch(&cx, &a),
        "delete_tag" => {
            ops::delete_tag(&cx.repo()?, &a.req("name")?)?;
            Ok(format!("Tag {} deleted", a.req("name")?))
        }
        "stash_drop" => {
            let idx = a.usize("index").ok_or_else(|| anyhow!("missing `index`"))?;
            ops::stash_drop(&mut cx.repo()?, idx)?;
            Ok(format!("Dropped stash@{{{idx}}}"))
        }
        "fetch" => fetch(&cx, &a),
        "pull" => pull(&cx, &a),
        "push" => push(&cx, &a),
        _ => bail!("unknown tool {name}"),
    }
}

/// Typed access to tool arguments.
struct Args<'a>(&'a Value);

impl Args<'_> {
    fn str(&self, k: &str) -> Option<String> {
        self.0.get(k).and_then(|v| v.as_str()).map(|s| s.to_string())
    }
    fn req(&self, k: &str) -> Result<String> {
        self.str(k).filter(|s| !s.trim().is_empty()).ok_or_else(|| anyhow!("missing argument `{k}`"))
    }
    fn bool(&self, k: &str) -> Option<bool> {
        self.0.get(k).and_then(|v| v.as_bool().or_else(|| v.as_str().map(|s| s == "true")))
    }
    fn usize(&self, k: &str) -> Option<usize> {
        self.0.get(k).and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok()))).map(|v| v as usize)
    }
    fn list(&self, k: &str) -> Vec<String> {
        match self.0.get(k) {
            Some(Value::Array(a)) => a.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect(),
            Some(Value::String(s)) if !s.is_empty() => vec![s.clone()],
            _ => vec![],
        }
    }
}

// ------------------------------------------------------------------ helpers

fn short(oid: Oid) -> String {
    oid.to_string()[..7].to_string()
}

fn rev_oid(repo: &Repository, rev: &str) -> Result<Oid> {
    let obj = repo.revparse_single(rev).with_context(|| format!("Unknown revision `{rev}`"))?;
    Ok(obj.peel_to_commit().with_context(|| format!("`{rev}` is not a commit"))?.id())
}

fn date(ts: i64) -> String {
    use chrono::TimeZone;
    match chrono::Local.timestamp_opt(ts, 0) {
        chrono::LocalResult::Single(t) => t.format("%Y-%m-%d %H:%M").to_string(),
        _ => String::new(),
    }
}

fn truncate(mut text: String, max: usize) -> String {
    if text.len() > max {
        let mut cut = max;
        while !text.is_char_boundary(cut) {
            cut -= 1;
        }
        text.truncate(cut);
        let _ = write!(text, "\n… [truncated at {max} characters — narrow with `path` or raise `max_chars`]");
    }
    text
}

fn state_of(repo: &Repository) -> RepoOpState {
    match repo.state() {
        git2::RepositoryState::Clean => RepoOpState::Clean,
        git2::RepositoryState::Merge => RepoOpState::Merge,
        git2::RepositoryState::Revert | git2::RepositoryState::RevertSequence => RepoOpState::Revert,
        git2::RepositoryState::CherryPick | git2::RepositoryState::CherryPickSequence => RepoOpState::CherryPick,
        git2::RepositoryState::Bisect => RepoOpState::Bisect,
        git2::RepositoryState::ApplyMailbox | git2::RepositoryState::ApplyMailboxOrRebase => RepoOpState::ApplyMailbox,
        _ => RepoOpState::Rebase,
    }
}

fn info(cx: &Cx) -> Result<git::RepoInfo> {
    let mut repo = cx.repo()?;
    git::repo::load_info(&mut repo)
}

/// SHA -> decorations ("HEAD -> main", "origin/main", "tag: v1").
fn decorations(repo: &Repository) -> HashMap<Oid, Vec<String>> {
    let mut map: HashMap<Oid, Vec<String>> = HashMap::new();
    let head = repo.head().ok().filter(|_| !repo.head_detached().unwrap_or(false)).and_then(|h| h.shorthand().ok().map(|s| s.to_string()));
    if let Ok(refs) = repo.references() {
        for r in refs.flatten() {
            let Ok(name) = r.name() else { continue };
            let name = name.to_string();
            let Ok(target) = r.peel_to_commit().map(|c| c.id()) else { continue };
            let label = if let Some(b) = name.strip_prefix("refs/heads/") {
                if head.as_deref() == Some(b) {
                    format!("HEAD -> {b}")
                } else {
                    b.to_string()
                }
            } else if let Some(b) = name.strip_prefix("refs/remotes/") {
                if b.ends_with("/HEAD") {
                    continue;
                }
                b.to_string()
            } else if let Some(t) = name.strip_prefix("refs/tags/") {
                format!("tag: {t}")
            } else {
                continue;
            };
            map.entry(target).or_default().push(label);
        }
    }
    if repo.head_detached().unwrap_or(false) {
        if let Some(o) = repo.head().ok().and_then(|h| h.target()) {
            map.entry(o).or_default().insert(0, "HEAD (detached)".into());
        }
    }
    map
}

fn kind_word(k: ChangeKind) -> &'static str {
    match k {
        ChangeKind::Added => "added",
        ChangeKind::Modified => "modified",
        ChangeKind::Deleted => "deleted",
        ChangeKind::Renamed => "renamed",
        ChangeKind::Typechange => "typechange",
        ChangeKind::Untracked => "untracked",
        ChangeKind::Conflicted => "conflicted",
        ChangeKind::Copied => "copied",
        ChangeKind::Unchanged => "unchanged",
    }
}

fn file_line(f: &git::FileChange) -> String {
    let mut s = format!("  {:<10} {}", kind_word(f.kind), f.path);
    if let Some(o) = &f.old_path {
        let _ = write!(s, " (from {o})");
    }
    if f.additions + f.deletions > 0 {
        let _ = write!(s, "  +{} -{}", f.additions, f.deletions);
    }
    if let Some(n) = f.noise {
        let _ = write!(s, "  [no real change: {}]", n.label());
    }
    s
}

fn short_status(cx: &Cx) -> Result<String> {
    let repo = cx.repo()?;
    let st = git::status::load_status(&repo)?;
    let head = ops::head_info(&repo).map(|(n, o)| format!("{n} @ {}", short(o))).unwrap_or_else(|| "(no commit)".into());
    let state = state_of(&repo);
    let mut out = format!("HEAD: {head}");
    if state != RepoOpState::Clean {
        let _ = write!(out, "\nState: {}", state.label());
    }
    let _ = write!(out, "\nConflicted: {}  Staged: {}  Unstaged: {}", st.conflicted.len(), st.staged.len(), st.unstaged.len());
    Ok(out)
}

fn outcome_text(cx: &Cx, out: ops::MergeOutcome, what: &str) -> String {
    let head = match out {
        ops::MergeOutcome::UpToDate => "Already up to date.".to_string(),
        ops::MergeOutcome::FastForward => format!("{what}: fast-forwarded."),
        ops::MergeOutcome::Merged(oid) => format!("{what} completed ({}).", short(oid)),
        ops::MergeOutcome::Conflicts => format!(
            "{what} stopped with CONFLICTS. Use `get_conflicts` to inspect them, `resolve_conflict` for each file, then `continue_operation` (or `abort_operation`)."
        ),
    };
    format!("{head}\n\n{}", short_status(cx).unwrap_or_default())
}

// ------------------------------------------------------------------ read tools

fn list_repositories(settings: &Settings, opts: &Options) -> Result<String> {
    let mut out = String::new();
    if let Some(r) = &opts.repo {
        let _ = writeln!(out, "Default repository (--repo): {r}");
    }
    if let Ok(cwd) = std::env::current_dir() {
        if let Ok(p) = git::repo::discover(&cwd.to_string_lossy()) {
            let _ = writeln!(out, "Current directory repository: {p}");
        }
    }
    let _ = writeln!(out, "Open in FalconGit:");
    if settings.open_tabs.is_empty() {
        let _ = writeln!(out, "  (none)");
    }
    for (i, t) in settings.open_tabs.iter().enumerate() {
        let _ = writeln!(out, "  {}{}", t, if i == settings.active_tab { "   (active tab)" } else { "" });
    }
    let _ = writeln!(out, "Recent:");
    for r in settings.recent_repos.iter().filter(|r| !settings.open_tabs.contains(r)).take(15) {
        let _ = writeln!(out, "  {r}");
    }
    Ok(out)
}

fn repo_status(cx: &Cx) -> Result<String> {
    let repo = cx.repo()?;
    let info = info(cx)?;
    let st = git::status::load_status(&repo)?;
    let mut out = format!("Repository: {}\n", cx.path);
    if info.unborn {
        let _ = writeln!(out, "Branch: {} (no commits yet)", info.head_branch.clone().unwrap_or_default());
    } else if info.detached {
        let _ = writeln!(out, "HEAD: detached at {}", info.head_oid.map(short).unwrap_or_default());
    } else if let Some(b) = info.head_branch_info() {
        let _ = write!(out, "Branch: {} @ {}", b.name, b.oid.map(short).unwrap_or_default());
        match (&b.upstream, b.upstream_gone) {
            (Some(u), true) => {
                let _ = write!(out, "  (upstream {u} is gone)");
            }
            (Some(u), false) => {
                let _ = write!(out, "  → {u} (ahead {}, behind {})", b.ahead, b.behind);
            }
            (None, _) => {
                let _ = write!(out, "  (no upstream)");
            }
        }
        out.push('\n');
    }
    if let Some(o) = info.head_oid {
        if let Ok(c) = repo.find_commit(o) {
            let _ = writeln!(out, "Last commit: {} {} — {}", short(o), c.summary().ok().flatten().unwrap_or_default(), c.author().name().unwrap_or_default());
        }
    }
    if info.state != RepoOpState::Clean {
        let _ = writeln!(out, "State: {}", info.state.label());
        let heads = ops::merge_heads(&repo);
        if !heads.is_empty() {
            let _ = writeln!(out, "  merging: {}", heads.iter().map(|o| short(*o)).collect::<Vec<_>>().join(", "));
        }
    }
    let section = |out: &mut String, title: &str, files: &[git::FileChange]| {
        let _ = writeln!(out, "{title} ({}):", files.len());
        for f in files.iter().take(300) {
            let _ = writeln!(out, "{}", file_line(f));
        }
        if files.len() > 300 {
            let _ = writeln!(out, "  … {} more", files.len() - 300);
        }
    };
    if !st.conflicted.is_empty() {
        section(&mut out, "Conflicted", &st.conflicted);
    }
    section(&mut out, "Staged", &st.staged);
    section(&mut out, "Unstaged", &st.unstaged);
    if !info.stashes.is_empty() {
        let _ = writeln!(out, "Stashes: {}", info.stashes.len());
    }
    if !info.has_identity && cx.identity().is_none() {
        let _ = writeln!(out, "Warning: no git identity (user.name / user.email) configured.");
    }
    Ok(out)
}

struct Suggestion {
    why: String,
    action: String,
}

fn suggest_actions(cx: &Cx) -> Result<String> {
    let repo = cx.repo()?;
    let info = info(cx)?;
    let st = git::status::load_status(&repo)?;
    let mut sug: Vec<Suggestion> = Vec::new();
    let mut push = |why: String, action: String| sug.push(Suggestion { why, action });

    // interrupted operations come first
    if info.state != RepoOpState::Clean {
        let what = info.state.label();
        if !st.conflicted.is_empty() {
            let files: Vec<&str> = st.conflicted.iter().map(|f| f.path.as_str()).collect();
            push(
                format!("{what} with {} conflicted file(s): {}", files.len(), files.join(", ")),
                format!(
                    "For each file: `get_conflicts` {{\"path\": \"{}\"}} to read the blocks, then `resolve_conflict` with strategy ours / theirs / union, or content = the merged text.",
                    files[0]
                ),
            );
            push(format!("Give up the {}", what.to_lowercase()), "`abort_operation` restores the state before the operation.".into());
            if info.state == RepoOpState::Rebase {
                push("Drop the commit that conflicts".into(), "`skip_rebase_commit`".into());
            }
        } else {
            push(format!("{what}: all conflicts are resolved"), "`continue_operation` to finish it (or `abort_operation`).".into());
        }
    } else if !st.conflicted.is_empty() {
        push("Files are marked as conflicted".into(), "`get_conflicts` then `resolve_conflict` for each file.".into());
    }

    if info.unborn {
        push("The repository has no commit yet".into(), "`stage` {\"all\": true} then `commit` {\"message\": \"Initial commit\"}".into());
    }
    if info.detached && !info.unborn {
        let at = info.head_oid.map(short).unwrap_or_default();
        push(
            format!("HEAD is detached at {at}: new commits would not belong to any branch"),
            format!("`create_branch` {{\"name\": \"my-branch\", \"at\": \"{at}\"}} to keep the work, or `checkout` a branch."),
        );
    }
    if let Some(b) = info.head_branch_info() {
        match (&b.upstream, b.upstream_gone) {
            (Some(u), true) => push(
                format!("The upstream {u} of {} was deleted on the remote", b.name),
                format!("`push` {{\"set_upstream\": true}} to publish it again, or `set_upstream` {{\"branch\": \"{}\", \"upstream\": \"\"}}.", b.name),
            ),
            (Some(u), false) => {
                if b.ahead > 0 && b.behind > 0 {
                    push(
                        format!("{} and {u} have diverged ({} local, {} remote commit(s))", b.name, b.ahead, b.behind),
                        "`pull` {\"mode\": \"rebase\"} to replay local commits on top (linear history) or `pull` {\"mode\": \"merge\"}; then `push`.".into(),
                    );
                } else if b.behind > 0 {
                    push(format!("{} is {} commit(s) behind {u}", b.name, b.behind), "`pull` {\"mode\": \"ff-only\"}".into());
                } else if b.ahead > 0 {
                    push(format!("{} has {} commit(s) not pushed to {u}", b.name, b.ahead), "`push`".into());
                }
            }
            (None, _) if !info.remotes.is_empty() => push(
                format!("{} is not published (no upstream)", b.name),
                format!("`push` {{\"remote\": \"{}\", \"set_upstream\": true}}", info.remotes.first().map(|r| r.name.as_str()).unwrap_or("origin")),
            ),
            _ => {}
        }
    }
    if info.state == RepoOpState::Clean {
        if !st.staged.is_empty() {
            push(format!("{} staged file(s) ready to commit", st.staged.len()), "`diff` {\"target\": \"staged\"} to review, then `commit` {\"message\": \"…\"}".into());
        }
        if !st.unstaged.is_empty() {
            push(
                format!("{} file(s) with unstaged changes", st.unstaged.len()),
                "`diff` to review; `stage` the files to keep, `stash_save` to set them aside, or `discard` (destructive).".into(),
            );
        }
    }
    let gone: Vec<&str> = info.local.iter().filter(|b| b.upstream_gone && !b.is_head).map(|b| b.name.as_str()).collect();
    if !gone.is_empty() {
        push(format!("Local branches whose upstream was deleted: {}", gone.join(", ")), "`delete_branch` for the merged ones (destructive).".into());
    }
    if !info.stashes.is_empty() && info.state == RepoOpState::Clean {
        push(format!("{} stash(es) kept", info.stashes.len()), "`list_stashes`, then `stash_apply` {\"index\": 0, \"pop\": true} or `stash_drop`.".into());
    }
    if !info.has_identity && cx.identity().is_none() {
        push(
            "No author identity configured: commits will fail".into(),
            "Set name/e-mail in FalconGit › Preferences › Profiles (or git config user.name / user.email).".into(),
        );
    }

    let mut out = format!("{}\n\n", repo_status(cx)?);
    if sug.is_empty() {
        out.push_str("Everything looks clean: nothing to do.");
    } else {
        out.push_str("Suggested actions:\n");
        for (i, s) in sug.iter().enumerate() {
            let _ = writeln!(out, "{}. {}\n   → {}", i + 1, s.why, s.action);
        }
    }
    let p = cx.policy;
    if !p.write || !p.network || !p.destructive {
        let _ = write!(
            out,
            "\nPermissions: write {}, network {}, destructive {} (FalconGit › Preferences › MCP).",
            if p.write { "on" } else { "off" },
            if p.network { "on" } else { "off" },
            if p.destructive { "on" } else { "off" }
        );
    }
    Ok(out)
}

fn log(cx: &Cx, a: &Args) -> Result<String> {
    let repo = cx.repo()?;
    let limit = a.usize("limit").unwrap_or(30).clamp(1, 500);
    let skip = a.usize("skip").unwrap_or(0);
    let deco = decorations(&repo);
    let mut out = String::new();
    let mut line = |oid: Oid| {
        if let Ok(c) = repo.find_commit(oid) {
            let refs = deco.get(&oid).map(|r| format!(" ({})", r.join(", "))).unwrap_or_default();
            let _ = writeln!(
                out,
                "{} {} {:<18}{} {}",
                short(oid),
                date(c.time().seconds()),
                c.author().name().unwrap_or_default(),
                refs,
                c.summary().ok().flatten().unwrap_or_default()
            );
        }
    };
    if let Some(path) = a.str("path").filter(|p| !p.is_empty()) {
        for e in git::history::file_history(&repo, &path, skip + limit)?.into_iter().skip(skip) {
            line(e.oid);
        }
    } else {
        let mut walk = repo.revwalk()?;
        walk.set_sorting(git2::Sort::TOPOLOGICAL | git2::Sort::TIME)?;
        if a.bool("all").unwrap_or(false) {
            walk.push_glob("refs/heads")?;
            let _ = walk.push_glob("refs/remotes");
            let _ = walk.push_glob("refs/tags");
            let _ = walk.push_head();
        } else {
            walk.push(rev_oid(&repo, a.str("rev").as_deref().unwrap_or("HEAD"))?)?;
        }
        for oid in walk.skip(skip).take(limit) {
            line(oid?);
        }
    }
    if out.is_empty() {
        out = "No commits.".into();
    }
    Ok(out)
}

fn diff_opts(path: Option<&str>, context: u32) -> git2::DiffOptions {
    let mut o = git2::DiffOptions::new();
    o.context_lines(context).include_untracked(true).recurse_untracked_dirs(true).show_untracked_content(true);
    if let Some(p) = path {
        o.pathspec(p);
    }
    o
}

fn patch_text(diff: &git2::Diff, max: usize) -> Result<String> {
    let mut text = String::new();
    diff.print(git2::DiffFormat::Patch, |_, _, l| {
        match l.origin() {
            '+' | '-' | ' ' => text.push(l.origin()),
            _ => {}
        }
        text.push_str(&String::from_utf8_lossy(l.content()));
        text.len() <= max + 1024
    })
    .ok();
    Ok(truncate(text, max))
}

fn show_commit(cx: &Cx, a: &Args) -> Result<String> {
    let repo = cx.repo()?;
    let oid = rev_oid(&repo, &a.req("rev")?)?;
    let d = git::diff::commit_details(&repo, oid)?;
    let deco = decorations(&repo);
    let mut out = format!("commit {}", d.oid);
    if let Some(r) = deco.get(&oid) {
        let _ = write!(out, " ({})", r.join(", "));
    }
    let _ = writeln!(out);
    if d.parents.len() > 1 {
        let _ = writeln!(out, "Merge: {}", d.parents.iter().map(|p| short(*p)).collect::<Vec<_>>().join(" "));
    } else if let Some(p) = d.parents.first() {
        let _ = writeln!(out, "Parent: {}", short(*p));
    }
    let _ = writeln!(out, "Author: {} <{}>  {}", d.author, d.author_email, date(d.author_time));
    if d.committer != d.author || d.committer_email != d.author_email {
        let _ = writeln!(out, "Committer: {} <{}>  {}", d.committer, d.committer_email, date(d.committer_time));
    }
    let _ = writeln!(out, "\n    {}", d.summary);
    if !d.body.trim().is_empty() {
        for l in d.body.lines() {
            let _ = writeln!(out, "    {l}");
        }
    }
    let _ = writeln!(out, "\nFiles ({}):", d.files.len());
    for f in &d.files {
        let _ = writeln!(out, "{}", file_line(f));
    }
    if a.bool("patch").unwrap_or(false) {
        let c = repo.find_commit(oid)?;
        let parent_tree = c.parent(0).ok().and_then(|p| p.tree().ok());
        let mut o = diff_opts(None, cx.settings.diff_context);
        let diff = repo.diff_tree_to_tree(parent_tree.as_ref(), Some(&c.tree()?), Some(&mut o))?;
        let _ = writeln!(out, "\n{}", patch_text(&diff, a.usize("max_chars").unwrap_or(DEFAULT_MAX_CHARS))?);
    }
    Ok(out)
}

fn diff(cx: &Cx, a: &Args) -> Result<String> {
    let repo = cx.repo()?;
    let path = a.str("path").filter(|p| !p.is_empty());
    let ctx = a.usize("context").map(|c| c as u32).unwrap_or(cx.settings.diff_context);
    let mut o = diff_opts(path.as_deref(), ctx);
    let target = a.str("target").unwrap_or_else(|| "unstaged".into());
    let diff = match target.as_str() {
        "unstaged" => repo.diff_index_to_workdir(None, Some(&mut o))?,
        "staged" => {
            let head = repo.head().ok().and_then(|h| h.peel_to_tree().ok());
            repo.diff_tree_to_index(head.as_ref(), None, Some(&mut o))?
        }
        "commit" => {
            let c = repo.find_commit(rev_oid(&repo, &a.req("rev")?)?)?;
            let parent_tree = c.parent(0).ok().and_then(|p| p.tree().ok());
            repo.diff_tree_to_tree(parent_tree.as_ref(), Some(&c.tree()?), Some(&mut o))?
        }
        "range" => {
            let from = repo.find_commit(rev_oid(&repo, &a.req("from")?)?)?;
            let to = repo.find_commit(rev_oid(&repo, a.str("to").as_deref().unwrap_or("HEAD"))?)?;
            repo.diff_tree_to_tree(Some(&from.tree()?), Some(&to.tree()?), Some(&mut o))?
        }
        other => bail!("unknown target `{other}` (unstaged, staged, commit, range)"),
    };
    let text = patch_text(&diff, a.usize("max_chars").unwrap_or(DEFAULT_MAX_CHARS))?;
    Ok(if text.trim().is_empty() { format!("No {target} changes.") } else { text })
}

fn list_branches(cx: &Cx, a: &Args) -> Result<String> {
    let info = info(cx)?;
    let mut out = String::from("Local branches:\n");
    for b in &info.local {
        let _ = write!(out, "{} {} {}", if b.is_head { "*" } else { " " }, b.name, b.oid.map(short).unwrap_or_default());
        match (&b.upstream, b.upstream_gone) {
            (Some(u), true) => {
                let _ = write!(out, "  [{u}: gone]");
            }
            (Some(u), false) => {
                let _ = write!(out, "  [{u}: ahead {}, behind {}]", b.ahead, b.behind);
            }
            _ => {}
        }
        out.push('\n');
    }
    if a.bool("remote").unwrap_or(true) && !info.remote_branches.is_empty() {
        out.push_str("Remote branches:\n");
        for b in &info.remote_branches {
            let _ = writeln!(out, "  {} {}", b.name, b.oid.map(short).unwrap_or_default());
        }
    }
    Ok(out)
}

fn list_tags(cx: &Cx) -> Result<String> {
    let info = info(cx)?;
    if info.tags.is_empty() {
        return Ok("No tags.".into());
    }
    Ok(info
        .tags
        .iter()
        .map(|t| format!("{} {}{}", t.name, short(t.target), t.message.as_ref().map(|m| format!("  — {}", m.lines().next().unwrap_or_default())).unwrap_or_default()))
        .collect::<Vec<_>>()
        .join("\n"))
}

fn list_stashes(cx: &Cx) -> Result<String> {
    let info = info(cx)?;
    if info.stashes.is_empty() {
        return Ok("No stashes.".into());
    }
    Ok(info.stashes.iter().map(|s| format!("stash@{{{}}} {} {}", s.index, short(s.oid), s.message)).collect::<Vec<_>>().join("\n"))
}

fn list_remotes(cx: &Cx) -> Result<String> {
    let info = info(cx)?;
    if info.remotes.is_empty() {
        return Ok("No remotes.".into());
    }
    Ok(info
        .remotes
        .iter()
        .map(|r| format!("{}  {}{}", r.name, r.url, r.push_url.as_ref().map(|p| format!("  (push: {p})")).unwrap_or_default()))
        .collect::<Vec<_>>()
        .join("\n"))
}

fn read_file(cx: &Cx, a: &Args) -> Result<String> {
    let repo = cx.repo()?;
    let path = a.req("path")?;
    let bytes = match a.str("rev").filter(|r| !r.is_empty()) {
        Some(rev) => git::diff::file_at(&repo, Some(rev_oid(&repo, &rev)?), &path)?,
        None => {
            let wd = repo.workdir().ok_or_else(|| anyhow!("bare repository: pass `rev`"))?;
            let full = wd.join(&path);
            if !full.starts_with(wd) || path.contains("..") {
                bail!("path must stay inside the repository");
            }
            std::fs::read(&full).with_context(|| format!("cannot read {path}"))?
        }
    };
    if bytes.iter().take(8000).any(|b| *b == 0) {
        return Ok(format!("{path}: binary file ({} bytes)", bytes.len()));
    }
    Ok(truncate(String::from_utf8_lossy(&bytes).to_string(), a.usize("max_chars").unwrap_or(DEFAULT_MAX_CHARS)))
}

fn blame(cx: &Cx, a: &Args) -> Result<String> {
    let repo = cx.repo()?;
    let at = match a.str("rev").filter(|r| !r.is_empty()) {
        Some(r) => Some(rev_oid(&repo, &r)?),
        None => None,
    };
    let lines = git::history::blame(&repo, &a.req("path")?, at)?;
    let start = a.usize("start_line").unwrap_or(1).max(1);
    let end = a.usize("end_line").unwrap_or(start + 399);
    let mut out = String::new();
    for l in lines.iter().filter(|l| l.line_no >= start && l.line_no <= end) {
        let who = if l.oid.is_zero() { "(uncommitted)".to_string() } else { format!("{} {:<14.14} {}", short(l.oid), l.author, date(l.time).get(..10).unwrap_or_default()) };
        let _ = writeln!(out, "{who} {:>5}| {}", l.line_no, l.content.trim_end_matches('\n'));
    }
    Ok(truncate(out, DEFAULT_MAX_CHARS))
}

fn file_history(cx: &Cx, a: &Args) -> Result<String> {
    let repo = cx.repo()?;
    let path = a.req("path")?;
    let entries = git::history::file_history(&repo, &path, a.usize("limit").unwrap_or(50).clamp(1, 1000))?;
    if entries.is_empty() {
        return Ok(format!("No history for {path}."));
    }
    Ok(entries
        .iter()
        .map(|e| format!("{} {} {:<18} {}{}", short(e.oid), date(e.time), e.author, e.summary, if e.path != path { format!("  [{}]", e.path) } else { String::new() }))
        .collect::<Vec<_>>()
        .join("\n"))
}

fn search_commits(cx: &Cx, a: &Args) -> Result<String> {
    let repo = cx.repo()?;
    let hits = git::history::search_commits(&repo, &a.req("query")?, a.usize("limit").unwrap_or(30).clamp(1, 500))?;
    if hits.is_empty() {
        return Ok("No matching commit.".into());
    }
    let mut out = String::new();
    for oid in hits {
        if let Ok(c) = repo.find_commit(oid) {
            let _ = writeln!(out, "{} {} {:<18} {}", short(oid), date(c.time().seconds()), c.author().name().unwrap_or_default(), c.summary().ok().flatten().unwrap_or_default());
        }
    }
    Ok(out)
}

fn reflog(cx: &Cx, a: &Args) -> Result<String> {
    let repo = cx.repo()?;
    let r = a.str("ref").filter(|s| !s.is_empty()).unwrap_or_else(|| "HEAD".into());
    let entries = git::repo::reflog(&repo, &r, a.usize("limit").unwrap_or(30).clamp(1, 500))?;
    Ok(entries
        .iter()
        .enumerate()
        .map(|(i, e)| format!("{r}@{{{i}}} {} {} {}", short(e.new), date(e.time), e.message))
        .collect::<Vec<_>>()
        .join("\n"))
}

fn get_conflicts(cx: &Cx, a: &Args) -> Result<String> {
    let repo = cx.repo()?;
    let st = git::status::load_status(&repo)?;
    let state = state_of(&repo);
    if st.conflicted.is_empty() {
        return Ok(format!("No conflicted files.{}", if state != RepoOpState::Clean { format!(" {} — call `continue_operation`.", state.label()) } else { String::new() }));
    }
    let Some(path) = a.str("path").filter(|p| !p.is_empty()) else {
        let mut out = format!("{} — {} conflicted file(s):\n", state.label(), st.conflicted.len());
        for f in &st.conflicted {
            let blocks = std::fs::read_to_string(repo.workdir().map(|w| w.join(&f.path)).unwrap_or_default())
                .map(|t| conflict::parse(&t).iter().filter(|s| matches!(s, conflict::Segment::Conflict { .. })).count())
                .unwrap_or(0);
            let _ = writeln!(out, "  {}  ({} conflict block(s))", f.path, blocks);
        }
        out.push_str("\nCall `get_conflicts` with `path` to see the blocks of a file.");
        return Ok(out);
    };
    let sides = ops::conflict_sides(&repo, &path)?;
    if sides.binary {
        return Ok(format!("{path} is a binary file: resolve with strategy `ours` or `theirs`."));
    }
    let wd = repo.workdir().ok_or_else(|| anyhow!("bare repository"))?;
    let text = std::fs::read_to_string(wd.join(&path)).unwrap_or_default();
    let segments = if conflict::has_markers(&text) {
        conflict::parse(&text)
    } else {
        conflict::from_sides(sides.base.as_deref().unwrap_or(""), sides.ours.as_deref().unwrap_or(""), sides.theirs.as_deref().unwrap_or(""))
    };
    let mut out = format!("{path} — {}\n", state.label());
    if sides.ours.is_none() {
        out.push_str("Deleted on our side (HEAD), modified on theirs.\n");
    } else if sides.theirs.is_none() {
        out.push_str("Modified on our side (HEAD), deleted on theirs.\n");
    }
    let mut line_no = 1usize;
    let mut k = 0;
    for seg in &segments {
        match seg {
            conflict::Segment::Common(l) => line_no += l.len(),
            conflict::Segment::Conflict { ours, base, theirs, ours_label, theirs_label } => {
                k += 1;
                let _ = writeln!(out, "\n=== Conflict {k} (around line {line_no}) ===");
                let _ = writeln!(out, "--- ours ({ours_label}):\n{}", ours.concat().trim_end());
                if !base.is_empty() {
                    let _ = writeln!(out, "--- base:\n{}", base.concat().trim_end());
                }
                let _ = writeln!(out, "--- theirs ({theirs_label}):\n{}", theirs.concat().trim_end());
                line_no += 1;
            }
        }
    }
    let _ = writeln!(
        out,
        "\n=== Full file with markers ===\n{}\n\nResolve with `resolve_conflict` {{\"path\": \"{path}\", \"strategy\": \"ours|theirs|union\"}} or strategy \"content\" with the complete merged file.",
        truncate(text, a.usize("max_chars").unwrap_or(DEFAULT_MAX_CHARS))
    );
    Ok(out)
}

// ------------------------------------------------------------------ write tools

fn stage(cx: &Cx, a: &Args, stage: bool) -> Result<String> {
    let repo = cx.repo()?;
    let paths = a.list("paths");
    let all = a.bool("all").unwrap_or(false);
    match (stage, all) {
        (true, true) => git::status::stage_all(&repo)?,
        (false, true) => git::status::unstage_all(&repo)?,
        (_, false) if paths.is_empty() => bail!("pass `paths` or `all: true`"),
        (true, false) => git::status::stage_paths(&repo, &paths)?,
        (false, false) => git::status::unstage_paths(&repo, &paths)?,
    }
    short_status(cx)
}

fn commit(cx: &Cx, a: &Args) -> Result<String> {
    let repo = cx.repo()?;
    if a.bool("stage_all").unwrap_or(false) {
        git::status::stage_all(&repo)?;
    }
    let amend = a.bool("amend").unwrap_or(false);
    if !amend && state_of(&repo) == RepoOpState::Clean {
        let st = git::status::load_status(&repo)?;
        if st.staged.is_empty() && repo.head().is_ok() {
            bail!("Nothing staged to commit: use `stage` (or `stage_all: true`).");
        }
    }
    let id = cx.identity();
    let oid = ops::commit(&repo, &a.req("message")?, amend, id.as_ref().map(|(n, e)| (n.as_str(), e.as_str())), cx.settings.sign_config().as_ref())?;
    Ok(format!("{} {}\n\n{}", if amend { "Amended" } else { "Committed" }, short(oid), short_status(cx)?))
}

fn checkout(cx: &Cx, a: &Args) -> Result<String> {
    let repo = cx.repo()?;
    let target = a.req("target")?;
    let force = a.bool("force").unwrap_or(false);
    if force {
        cx.policy.check(Kind::Destructive)?;
    }
    if ops::branch_exists(&repo, &target) {
        ops::checkout_branch(&repo, &target, force)?;
        return Ok(format!("Switched to {target}\n\n{}", short_status(cx)?));
    }
    if repo.find_branch(&target, git2::BranchType::Remote).is_ok() {
        let local = ops::checkout_remote_branch(&repo, &target, None)?;
        return Ok(format!("Switched to new branch {local} tracking {target}\n\n{}", short_status(cx)?));
    }
    let oid = rev_oid(&repo, &target)?;
    ops::checkout_commit(&repo, oid, force)?;
    Ok(format!("HEAD is now detached at {} (use `create_branch` to keep new work)\n\n{}", short(oid), short_status(cx)?))
}

fn create_branch(cx: &Cx, a: &Args) -> Result<String> {
    let repo = cx.repo()?;
    let name = a.req("name")?;
    let at = rev_oid(&repo, a.str("at").filter(|s| !s.is_empty()).as_deref().unwrap_or("HEAD"))?;
    let checkout = a.bool("checkout").unwrap_or(true);
    ops::create_branch(&repo, &name, at, checkout)?;
    Ok(format!("Branch {name} created at {}{}", short(at), if checkout { " and checked out" } else { "" }))
}

fn set_upstream(cx: &Cx, a: &Args) -> Result<String> {
    let repo = cx.repo()?;
    let branch = match a.str("branch").filter(|s| !s.is_empty()) {
        Some(b) => b,
        None => ops::head_info(&repo).map(|(n, _)| n).ok_or_else(|| anyhow!("no current branch"))?,
    };
    let up = a.str("upstream").filter(|s| !s.trim().is_empty());
    ops::set_upstream(&repo, &branch, up.as_deref())?;
    Ok(match up {
        Some(u) => format!("{branch} now tracks {u}"),
        None => format!("Upstream of {branch} removed"),
    })
}

fn merge(cx: &Cx, a: &Args) -> Result<String> {
    let repo = cx.repo()?;
    let rev = a.req("rev")?;
    let id = cx.identity();
    let out = ops::merge(&repo, &rev, a.bool("no_ff").unwrap_or(false), a.bool("ff_only").unwrap_or(false), id.as_ref().map(|(n, e)| (n.as_str(), e.as_str())))?;
    Ok(outcome_text(cx, out, &format!("Merge of {rev}")))
}

fn rebase(cx: &Cx, a: &Args) -> Result<String> {
    let repo = cx.repo()?;
    let onto = a.req("onto")?;
    let id = cx.identity();
    let out = ops::rebase_onto(&repo, &onto, id.as_ref().map(|(n, e)| (n.as_str(), e.as_str())))?;
    Ok(outcome_text(cx, out, &format!("Rebase onto {onto}")))
}

fn pick(cx: &Cx, a: &Args, cherry: bool) -> Result<String> {
    let repo = cx.repo()?;
    let oid = rev_oid(&repo, &a.req("rev")?)?;
    let id = cx.identity();
    let id = id.as_ref().map(|(n, e)| (n.as_str(), e.as_str()));
    let commit_now = a.bool("commit").unwrap_or(true);
    let out = if cherry { ops::cherry_pick(&repo, oid, id, commit_now)? } else { ops::revert(&repo, oid, id, commit_now)? };
    Ok(outcome_text(cx, out, &format!("{} of {}", if cherry { "Cherry-pick" } else { "Revert" }, short(oid))))
}

fn reset(cx: &Cx, a: &Args) -> Result<String> {
    let repo = cx.repo()?;
    let oid = rev_oid(&repo, &a.req("rev")?)?;
    let mode = match a.str("mode").as_deref().unwrap_or("mixed") {
        "soft" => ops::ResetMode::Soft,
        "mixed" => ops::ResetMode::Mixed,
        "hard" => {
            cx.policy.check(Kind::Destructive)?;
            ops::ResetMode::Hard
        }
        m => bail!("unknown mode `{m}` (soft, mixed, hard)"),
    };
    let before = repo.head().ok().and_then(|h| h.target());
    ops::reset(&repo, oid, mode)?;
    Ok(format!(
        "Reset to {}{}\n\n{}",
        short(oid),
        before.map(|b| format!(" (previous HEAD {} — recoverable with `reset` {{\"rev\": \"{}\"}})", short(b), b)).unwrap_or_default(),
        short_status(cx)?
    ))
}

fn stash_save(cx: &Cx, a: &Args) -> Result<String> {
    let mut repo = cx.repo()?;
    let id = cx.identity();
    let msg = a.str("message").unwrap_or_default();
    let oid = ops::stash_save(
        &mut repo,
        &msg,
        a.bool("include_untracked").unwrap_or(true),
        a.bool("keep_index").unwrap_or(false),
        &[],
        id.as_ref().map(|(n, e)| (n.as_str(), e.as_str())),
    )?;
    Ok(format!("Stashed as {}\n\n{}", short(oid), short_status(cx)?))
}

fn resolve_conflict(cx: &Cx, a: &Args) -> Result<String> {
    let repo = cx.repo()?;
    let path = a.req("path")?;
    let strategy = a.req("strategy")?;
    match strategy.as_str() {
        "ours" => ops::resolve_take_side(&repo, &path, true)?,
        "theirs" => ops::resolve_take_side(&repo, &path, false)?,
        "delete" => ops::resolve_conflict(&repo, &path, None)?,
        "union" => {
            let wd = repo.workdir().ok_or_else(|| anyhow!("bare repository"))?;
            let text = std::fs::read_to_string(wd.join(&path)).unwrap_or_default();
            let segments = if conflict::has_markers(&text) {
                conflict::parse(&text)
            } else {
                let sides = ops::conflict_sides(&repo, &path)?;
                conflict::from_sides(sides.base.as_deref().unwrap_or(""), sides.ours.as_deref().unwrap_or(""), sides.theirs.as_deref().unwrap_or(""))
            };
            let n = segments.iter().filter(|s| matches!(s, conflict::Segment::Conflict { .. })).count();
            let merged = conflict::render(&segments, &vec![conflict::Choice::OursThenTheirs; n]);
            ops::resolve_conflict(&repo, &path, Some(&merged))?;
        }
        "content" => {
            let content = a.str("content").ok_or_else(|| anyhow!("strategy `content` needs `content` (the full merged file)"))?;
            if conflict::has_markers(&content) {
                bail!("`content` still contains conflict markers (<<<<<<< / >>>>>>>)");
            }
            ops::resolve_conflict(&repo, &path, Some(&content))?;
        }
        s => bail!("unknown strategy `{s}` (ours, theirs, union, content, delete)"),
    }
    let st = git::status::load_status(&repo)?;
    let next = if st.conflicted.is_empty() {
        "All conflicts resolved: call `continue_operation` to finish.".to_string()
    } else {
        format!("Remaining conflicts: {}", st.conflicted.iter().map(|f| f.path.as_str()).collect::<Vec<_>>().join(", "))
    };
    Ok(format!("{path} resolved ({strategy}).\n{next}"))
}

fn continue_operation(cx: &Cx, a: &Args) -> Result<String> {
    let repo = cx.repo()?;
    let state = state_of(&repo);
    let id = cx.identity();
    let idr = id.as_ref().map(|(n, e)| (n.as_str(), e.as_str()));
    if repo.index()?.has_conflicts() {
        bail!("Some files are still conflicted: resolve them first (`get_conflicts`).");
    }
    match state {
        RepoOpState::Clean => bail!("No operation in progress"),
        RepoOpState::Rebase => {
            let out = ops::rebase_continue(&repo, idr)?;
            Ok(outcome_text(cx, out, "Rebase"))
        }
        RepoOpState::Merge | RepoOpState::CherryPick | RepoOpState::Revert => {
            let msg = a.str("message").filter(|m| !m.trim().is_empty()).or_else(|| ops::read_merge_msg(&repo)).unwrap_or_else(|| "Merge".into());
            let oid = ops::commit(&repo, &msg, false, idr, cx.settings.sign_config().as_ref())?;
            Ok(format!("{} completed: {}\n\n{}", state.label().trim_end_matches(" in progress"), short(oid), short_status(cx)?))
        }
        other => bail!("{} cannot be continued from FalconGit", other.label()),
    }
}

fn discard(cx: &Cx, a: &Args) -> Result<String> {
    let repo = cx.repo()?;
    let st = git::status::load_status(&repo)?;
    let all = a.bool("all").unwrap_or(false);
    let paths = a.list("paths");
    if !all && paths.is_empty() {
        bail!("pass `paths` or `all: true`");
    }
    let changes: Vec<git::FileChange> = st.unstaged.iter().filter(|f| all || paths.contains(&f.path)).cloned().collect();
    if changes.is_empty() {
        bail!("No matching unstaged change");
    }
    git::status::discard_paths(&repo, &changes)?;
    Ok(format!("Discarded {} file(s)\n\n{}", changes.len(), short_status(cx)?))
}

fn delete_branch(cx: &Cx, a: &Args) -> Result<String> {
    let repo = cx.repo()?;
    let name = a.req("name")?;
    if a.bool("remote").unwrap_or(false) {
        cx.policy.check(Kind::Network)?;
        let (remote, branch) = name.split_once('/').ok_or_else(|| anyhow!("remote branch must look like origin/branch"))?;
        git::remote::delete_remote_branch(&repo, &cx.net(), remote, branch, &|_| {})?;
        return Ok(format!("Deleted {name} on {remote}"));
    }
    let oid = ops::delete_branch(&repo, &name)?;
    Ok(format!("Deleted branch {name} (was {}; recreate with `create_branch` {{\"name\": \"{name}\", \"at\": \"{oid}\"}})", short(oid)))
}

fn fetch(cx: &Cx, a: &Args) -> Result<String> {
    let repo = cx.repo()?;
    let prune = a.bool("prune").unwrap_or(cx.settings.prune_on_fetch);
    match a.str("remote").filter(|r| !r.is_empty()) {
        Some(r) => git::remote::fetch_remote(&repo, &r, &cx.net(), prune, &|_| {})?,
        None => git::remote::fetch_all(&repo, &cx.net(), prune, &|_| {})?,
    }
    Ok(format!("Fetched.\n\n{}", repo_status(cx)?.lines().take(3).collect::<Vec<_>>().join("\n")))
}

fn pull(cx: &Cx, a: &Args) -> Result<String> {
    let repo = cx.repo()?;
    let mode = match a.str("mode").as_deref().unwrap_or("merge") {
        "merge" => git::remote::PullMode::Merge,
        "ff-only" | "ff_only" => git::remote::PullMode::FastForwardOnly,
        "rebase" => git::remote::PullMode::Rebase,
        m => bail!("unknown mode `{m}` (merge, ff-only, rebase)"),
    };
    let id = cx.identity();
    let out = git::remote::pull(&repo, &cx.net(), mode, id.as_ref().map(|(n, e)| (n.as_str(), e.as_str())), &|_| {})?;
    Ok(outcome_text(cx, out, "Pull"))
}

fn push(cx: &Cx, a: &Args) -> Result<String> {
    let repo = cx.repo()?;
    let info = info(cx)?;
    let force = a.bool("force").unwrap_or(false);
    if force {
        cx.policy.check(Kind::Destructive)?;
    }
    if let Some(tag) = a.str("tag").filter(|t| !t.is_empty()) {
        let remote = a.str("remote").filter(|r| !r.is_empty()).unwrap_or_else(|| "origin".into());
        git::remote::push_tag(&repo, &cx.net(), &remote, &tag, false, &|_| {})?;
        return Ok(format!("Pushed tag {tag} to {remote}"));
    }
    let branch = match a.str("branch").filter(|s| !s.is_empty()) {
        Some(b) => b,
        None => info.head_branch.clone().filter(|_| !info.detached).ok_or_else(|| anyhow!("HEAD is detached: pass `branch`"))?,
    };
    let bi = info.local.iter().find(|b| b.name == branch).ok_or_else(|| anyhow!("unknown local branch {branch}"))?;
    let upstream = bi.upstream.as_ref().and_then(|u| u.split_once('/')).map(|(r, b)| (r.to_string(), b.to_string()));
    let remote = a
        .str("remote")
        .filter(|r| !r.is_empty())
        .or_else(|| upstream.as_ref().map(|u| u.0.clone()))
        .or_else(|| info.remotes.iter().find(|r| r.name == "origin").or(info.remotes.first()).map(|r| r.name.clone()))
        .ok_or_else(|| anyhow!("no remote configured"))?;
    let remote_branch = a
        .str("remote_branch")
        .filter(|r| !r.is_empty())
        .or_else(|| upstream.as_ref().filter(|u| u.0 == remote).map(|u| u.1.clone()))
        .unwrap_or_else(|| branch.clone());
    let set_up = a.bool("set_upstream").unwrap_or(bi.upstream.is_none() || bi.upstream_gone);
    git::remote::push(&repo, &cx.net(), &remote, &branch, &remote_branch, force, set_up, &|_| {})?;
    Ok(format!("Pushed {branch} to {remote}/{remote_branch}{}{}", if force { " (forced)" } else { "" }, if set_up { ", upstream set" } else { "" }))
}

// ------------------------------------------------------------------ prompts

fn prompts() -> Value {
    json!([
        { "name": "fix_repository", "title": "Fix my repository",
          "description": "Diagnose the repository and walk through the actions needed to get it back to a clean, synced state.",
          "arguments": [{ "name": "repo", "description": "Repository path", "required": false }] },
        { "name": "resolve_conflicts", "title": "Resolve conflicts",
          "description": "Resolve every conflict of the current merge / rebase / cherry-pick, explaining each choice, then continue the operation.",
          "arguments": [{ "name": "repo", "description": "Repository path", "required": false }] },
        { "name": "write_commit_message", "title": "Write a commit message",
          "description": "Review the staged changes and commit them with a clear message.",
          "arguments": [{ "name": "repo", "description": "Repository path", "required": false }] }
    ])
}

fn prompt_get(name: &str, args: Option<&Value>) -> Option<Value> {
    let repo = args.and_then(|a| a.get("repo")).and_then(|v| v.as_str()).map(|r| format!(" (repo: {r})")).unwrap_or_default();
    let text = match name {
        "fix_repository" => format!(
            "Use the FalconGit tools{repo}. Call `suggest_actions` first, explain the situation in plain words, then propose the actions in order. \
             Ask me before any destructive action (discard, reset --hard, force push, deleting branches). After each action, check `repo_status` again."
        ),
        "resolve_conflicts" => format!(
            "Use the FalconGit tools{repo}. Call `get_conflicts` to list the conflicted files, then `get_conflicts` with `path` for each one. \
             For every block, understand what both sides intended (use `show_commit` / `log` if needed) and produce a merged version that keeps both intents. \
             Apply it with `resolve_conflict` (strategy `content` with the full merged file, or ours/theirs/union when one side clearly wins). \
             Summarize each decision, then call `continue_operation` and report the result."
        ),
        "write_commit_message" => format!(
            "Use the FalconGit tools{repo}. Call `diff` with target `staged` (if nothing is staged, show me `repo_status` and ask what to stage). \
             Write a concise commit message (imperative summary under 72 characters, blank line, body explaining why), show it to me, then call `commit`."
        ),
        _ => return None,
    };
    Some(json!({ "description": name, "messages": [{ "role": "user", "content": { "type": "text", "text": text } }] }))
}

// ------------------------------------------------------------------ client config helpers (used by Preferences)

/// One line per tool for the Preferences page.
pub fn tool_summary() -> Vec<String> {
    tools()
        .iter()
        .map(|t| {
            let tag = match t.kind {
                Kind::Read => "read",
                Kind::Write => "write",
                Kind::Network => "network",
                Kind::Destructive => "destructive",
            };
            format!("{}  [{tag}] — {}", t.name, t.description)
        })
        .collect()
}

/// Path of the running executable, for MCP client configuration snippets.
pub fn exe_path() -> String {
    std::env::current_exe().map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|_| "FalconGit".into())
}

pub fn claude_desktop_config() -> String {
    let cfg = json!({ "mcpServers": { "falcongit": { "command": exe_path(), "args": ["--mcp"] } } });
    serde_json::to_string_pretty(&cfg).unwrap_or_default()
}

pub fn claude_code_command() -> String {
    format!("claude mcp add falcongit -- \"{}\" --mcp", exe_path())
}

// ------------------------------------------------------------------ tests

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn sh(dir: &Path, args: &[&str]) {
        let ok = std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_AUTHOR_NAME", "T")
            .env("GIT_AUTHOR_EMAIL", "t@e.x")
            .env("GIT_COMMITTER_NAME", "T")
            .env("GIT_COMMITTER_EMAIL", "t@e.x")
            .output()
            .unwrap()
            .status
            .success();
        assert!(ok, "git {args:?}");
    }

    fn call(opts: &Options, name: &str, args: Value) -> (String, bool) {
        let r = handle(opts, json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": name, "arguments": args } })).unwrap();
        let res = &r["result"];
        (res["content"][0]["text"].as_str().unwrap_or_default().to_string(), res["isError"].as_bool().unwrap_or(true))
    }

    #[test]
    fn protocol_basics() {
        let o = Options::default();
        let r = handle(&o, json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-03-26" } })).unwrap();
        assert_eq!(r["result"]["protocolVersion"], "2025-03-26");
        assert!(handle(&o, json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).is_none());
        let r = handle(&o, json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" })).unwrap();
        let tools = r["result"]["tools"].as_array().unwrap();
        assert!(tools.len() > 30);
        assert!(tools.iter().all(|t| t["inputSchema"]["properties"]["repo"].is_object()));
        let r = handle(&o, json!({ "jsonrpc": "2.0", "id": 3, "method": "nope" })).unwrap();
        assert_eq!(r["error"]["code"], -32601);
    }

    #[test]
    fn conflict_flow() {
        let tmp = std::env::temp_dir().join(format!("falcongit-mcp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        // isolated settings: writes allowed, destructive off
        std::env::set_var("XDG_CONFIG_HOME", tmp.join("cfg"));
        sh(&tmp, &["init", "-q", "-b", "main"]);
        std::fs::write(tmp.join("a.txt"), "one\ntwo\nthree\n").unwrap();
        sh(&tmp, &["add", "."]);
        sh(&tmp, &["commit", "-qm", "base"]);
        sh(&tmp, &["checkout", "-qb", "feature"]);
        std::fs::write(tmp.join("a.txt"), "one\nTWO feature\nthree\n").unwrap();
        sh(&tmp, &["commit", "-qam", "feature"]);
        sh(&tmp, &["checkout", "-q", "main"]);
        std::fs::write(tmp.join("a.txt"), "one\ntwo main\nthree\n").unwrap();
        sh(&tmp, &["commit", "-qam", "main change"]);

        let o = Options { repo: Some(tmp.to_string_lossy().to_string()), ..Default::default() };
        let (t, err) = call(&o, "merge", json!({ "rev": "feature" }));
        assert!(!err, "{t}");
        assert!(t.contains("CONFLICTS"), "{t}");
        let (t, _) = call(&o, "suggest_actions", json!({}));
        assert!(t.contains("conflicted file") && t.contains("a.txt"), "{t}");
        let (t, _) = call(&o, "get_conflicts", json!({ "path": "a.txt" }));
        assert!(t.contains("TWO feature") && t.contains("two main"), "{t}");
        let (t, err) = call(&o, "continue_operation", json!({}));
        assert!(err, "{t}");
        let (t, err) = call(&o, "resolve_conflict", json!({ "path": "a.txt", "strategy": "content", "content": "one\ntwo main + TWO feature\nthree\n" }));
        assert!(!err && t.contains("continue_operation"), "{t}");
        let (t, err) = call(&o, "continue_operation", json!({}));
        assert!(!err, "{t}");
        assert_eq!(std::fs::read_to_string(tmp.join("a.txt")).unwrap(), "one\ntwo main + TWO feature\nthree\n");
        let (t, _) = call(&o, "log", json!({ "limit": 5 }));
        assert!(t.contains("Merge") && t.contains("HEAD -> main"), "{t}");
        // destructive actions are refused by default
        let (t, err) = call(&o, "reset", json!({ "rev": "HEAD~1", "mode": "hard" }));
        assert!(err && t.contains("destructive"), "{t}");
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
