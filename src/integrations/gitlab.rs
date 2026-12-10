//! GitLab.com and GitLab Self-Managed (REST v4).

use super::http::{arr, b, enc, qs, s, u, Http, Paging};
use super::*;
use crate::settings::Account;
use anyhow::{bail, Result};
use serde_json::{json, Value};

pub struct GitLab {
    http: Http,
    web: String,
}

impl GitLab {
    pub fn new(account: &Account) -> Self {
        let web = if account.effective_host().is_empty() { "https://gitlab.com".to_string() } else { account.base_url() };
        let http = Http::new(&format!("{web}/api/v4"))
            .insecure_tls(account.insecure_tls)
            .secret(&account.token)
            .header("PRIVATE-TOKEN", &account.token);
        Self { http, web }
    }

    fn project(r: &RepoRef) -> String {
        format!("/projects/{}", enc(&format!("{}/{}", r.owner, r.name)))
    }
}

fn repo(v: &Value) -> RemoteRepo {
    RemoteRepo {
        full_name: s(&v["path_with_namespace"]),
        description: s(&v["description"]),
        clone_https: s(&v["http_url_to_repo"]),
        clone_ssh: s(&v["ssh_url_to_repo"]),
        web_url: s(&v["web_url"]),
        private: v["visibility"].as_str().map(|x| x != "public").unwrap_or(false),
        fork: v.get("forked_from_project").map(|f| !f.is_null()).unwrap_or(false),
        default_branch: s(&v["default_branch"]),
        updated: s(&v["last_activity_at"]),
        owner: s(&v["namespace"]["full_path"]),
    }
}

fn mr(v: &Value) -> PullRequest {
    let draft = b(&v["draft"]) || b(&v["work_in_progress"]);
    let state = match s(&v["state"]).as_str() {
        "opened" | "reopened" if draft => "draft".to_string(),
        "opened" | "reopened" => "open".to_string(),
        "locked" => "open".to_string(),
        other => other.to_string(),
    };
    PullRequest {
        number: u(&v["iid"]),
        title: s(&v["title"]),
        author: s(&v["author"]["username"]),
        state,
        source_branch: s(&v["source_branch"]),
        target_branch: s(&v["target_branch"]),
        source_clone_url: None,
        web_url: s(&v["web_url"]),
        created: s(&v["created_at"]),
        updated: s(&v["updated_at"]),
        draft,
        body: s(&v["description"]),
        comments: u(&v["user_notes_count"]) as u32,
    }
}

fn issue(v: &Value) -> Issue {
    Issue {
        key: format!("#{}", u(&v["iid"])),
        id: u(&v["iid"]).to_string(),
        title: s(&v["title"]),
        state: match s(&v["state"]).as_str() {
            "opened" => "open".to_string(),
            other => other.to_string(),
        },
        author: s(&v["author"]["username"]),
        assignee: s(&v["assignee"]["username"]),
        web_url: s(&v["web_url"]),
        body: s(&v["description"]),
        labels: arr(&v["labels"]).iter().map(|l| if l.is_string() { s(l) } else { s(&l["name"]) }).collect(),
        created: s(&v["created_at"]),
        updated: s(&v["updated_at"]),
    }
}

fn notes(items: &[Value]) -> Vec<Comment> {
    items
        .iter()
        .filter(|n| !b(&n["system"]))
        .map(|n| Comment { author: s(&n["author"]["username"]), body: s(&n["body"]), created: s(&n["created_at"]) })
        .collect()
}

fn pipeline_status(st: &str) -> String {
    match st {
        "success" => "success",
        "failed" => "failure",
        "canceled" | "skipped" => "neutral",
        "manual" => "action_required",
        _ => "pending",
    }
    .to_string()
}

impl Hosting for GitLab {
    fn current_user(&self) -> Result<String> {
        let v = self.http.get("/user")?;
        Ok(s(&v["username"]))
    }

    fn list_repos(&self) -> Result<Vec<RemoteRepo>> {
        let items = self.http.get_paged("/projects?membership=true&per_page=100&order_by=last_activity_at&archived=false", Paging::LinkHeader, 1000)?;
        Ok(items.iter().map(repo).collect())
    }

    fn create_repo(&self, name: &str, description: &str, private: bool) -> Result<RemoteRepo> {
        let v = self.http.post(
            "/projects",
            &json!({ "name": name, "description": description, "visibility": if private { "private" } else { "public" } }),
        )?;
        Ok(repo(&v))
    }

    fn list_forks(&self, r: &RepoRef) -> Result<Vec<RemoteRepo>> {
        let items = self.http.get_paged(&format!("{}/forks?per_page=100", Self::project(r)), Paging::LinkHeader, 300)?;
        Ok(items.iter().map(repo).collect())
    }

    fn list_prs(&self, r: &RepoRef) -> Result<Vec<PullRequest>> {
        let items = self.http.get_paged(&format!("{}/merge_requests?state=opened&per_page=100", Self::project(r)), Paging::LinkHeader, 300)?;
        Ok(items.iter().map(mr).collect())
    }

    fn pr_details(&self, r: &RepoRef, number: u64) -> Result<PrDetails> {
        let base = format!("{}/merge_requests/{number}", Self::project(r));
        let v = self.http.get(&base)?;
        let comments = notes(&self.http.get_paged(&format!("{base}/notes?sort=asc&order_by=created_at&per_page=100"), Paging::LinkHeader, 500)?);
        let mut reviews = Vec::new();
        if let Ok(a) = self.http.get(&format!("{base}/approvals")) {
            for x in arr(&a["approved_by"]) {
                reviews.push((s(&x["user"]["username"]), "approved".to_string()));
            }
        }
        for x in arr(&v["reviewers"]) {
            let who = s(&x["username"]);
            if !reviews.iter().any(|(w, _)| *w == who) {
                reviews.push((who, "pending".to_string()));
            }
        }
        let mut checks = Vec::new();
        if let Ok(p) = self.http.get(&format!("{base}/pipelines?per_page=5")) {
            if let Some(first) = arr(&p).first() {
                let pid = u(&first["id"]);
                let mut added = false;
                if let Ok(jobs) = self.http.get(&format!("{}/pipelines/{pid}/jobs?per_page=100", Self::project(r))) {
                    for j in arr(&jobs) {
                        checks.push(Check { name: s(&j["name"]), status: pipeline_status(&s(&j["status"])), url: s(&j["web_url"]) });
                        added = true;
                    }
                }
                if !added {
                    checks.push(Check { name: format!("pipeline #{pid}"), status: pipeline_status(&s(&first["status"])), url: s(&first["web_url"]) });
                }
            }
        }
        let detailed = s(&v["detailed_merge_status"]);
        let mergeable = if !detailed.is_empty() {
            match detailed.as_str() {
                "mergeable" => Some(true),
                "checking" | "unchecked" | "preparing" => None,
                _ => Some(false),
            }
        } else {
            match s(&v["merge_status"]).as_str() {
                "can_be_merged" => Some(true),
                "cannot_be_merged" => Some(false),
                _ => None,
            }
        };
        Ok(PrDetails {
            pr: mr(&v),
            comments,
            checks,
            reviews,
            mergeable,
            additions: 0,
            deletions: 0,
            changed_files: s(&v["changes_count"]).trim_end_matches('+').parse().unwrap_or(0),
        })
    }

    fn create_pr(&self, r: &RepoRef, title: &str, body: &str, source: &str, target: &str, draft: bool) -> Result<PullRequest> {
        let title = if draft && !title.starts_with("Draft:") { format!("Draft: {title}") } else { title.to_string() };
        let v = self.http.post(
            &format!("{}/merge_requests", Self::project(r)),
            &json!({ "source_branch": source, "target_branch": target, "title": title, "description": body }),
        )?;
        Ok(mr(&v))
    }

    fn merge_pr(&self, r: &RepoRef, number: u64, method: MergeMethod) -> Result<()> {
        let base = format!("{}/merge_requests/{number}", Self::project(r));
        match method {
            MergeMethod::Merge => {
                self.http.put(&format!("{base}/merge"), &json!({}))?;
            }
            MergeMethod::Squash => {
                self.http.put(&format!("{base}/merge"), &json!({ "squash": true }))?;
            }
            MergeMethod::Rebase => {
                self.http.put_empty(&format!("{base}/rebase"))?;
                // rebase is asynchronous: wait for it to finish
                let mut done = false;
                for _ in 0..60 {
                    std::thread::sleep(std::time::Duration::from_millis(1000));
                    let v = self.http.get(&format!("{base}?include_rebase_in_progress=true"))?;
                    if !b(&v["rebase_in_progress"]) {
                        let err = s(&v["merge_error"]);
                        if !err.is_empty() {
                            bail!("Rebase failed: {err}");
                        }
                        done = true;
                        break;
                    }
                }
                if !done {
                    bail!("Timed out waiting for GitLab to rebase the merge request");
                }
                self.http.put(&format!("{base}/merge"), &json!({}))?;
            }
        }
        Ok(())
    }

    fn comment_pr(&self, r: &RepoRef, number: u64, body: &str) -> Result<()> {
        self.http.post(&format!("{}/merge_requests/{number}/notes", Self::project(r)), &json!({ "body": body }))?;
        Ok(())
    }

    fn approve_pr(&self, r: &RepoRef, number: u64) -> Result<()> {
        self.http.post_empty(&format!("{}/merge_requests/{number}/approve", Self::project(r)))?;
        Ok(())
    }

    fn close_pr(&self, r: &RepoRef, number: u64) -> Result<()> {
        self.http.put(&format!("{}/merge_requests/{number}", Self::project(r)), &json!({ "state_event": "close" }))?;
        Ok(())
    }

    fn list_issues(&self, r: &RepoRef) -> Result<Vec<Issue>> {
        let items = self.http.get_paged(&format!("{}/issues?state=opened&per_page=100", Self::project(r)), Paging::LinkHeader, 300)?;
        Ok(items.iter().map(issue).collect())
    }

    fn create_issue(&self, r: &RepoRef, title: &str, body: &str) -> Result<Issue> {
        let v = self.http.post(&format!("{}/issues", Self::project(r)), &json!({ "title": title, "description": body }))?;
        Ok(issue(&v))
    }

    fn comment_issue(&self, r: &RepoRef, issue_id: &str, body: &str) -> Result<()> {
        let id = issue_id.trim_start_matches('#');
        self.http.post(&format!("{}/issues/{id}/notes", Self::project(r)), &json!({ "body": body }))?;
        Ok(())
    }

    fn issue_comments(&self, r: &RepoRef, issue_id: &str) -> Result<Vec<Comment>> {
        let id = issue_id.trim_start_matches('#');
        let items = self.http.get_paged(&format!("{}/issues/{id}/notes?sort=asc&order_by=created_at&per_page=100", Self::project(r)), Paging::LinkHeader, 500)?;
        Ok(notes(&items))
    }

    fn add_ssh_key(&self, title: &str, public_key: &str) -> Result<()> {
        self.http.post("/user/keys", &json!({ "title": title, "key": public_key.trim() }))?;
        Ok(())
    }

    fn new_pr_url(&self, r: &RepoRef, source: &str, target: &str) -> String {
        format!(
            "{}/{}/{}/-/merge_requests/new?{}",
            self.web,
            r.owner,
            r.name,
            qs(&[("merge_request[source_branch]", source), ("merge_request[target_branch]", target)])
        )
    }
}
