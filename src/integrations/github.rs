//! GitHub / GitHub Enterprise Server (REST v3).

use super::http::{arr, b, enc, s, u, Http, Paging};
use super::*;
use crate::settings::{Account, Provider};
use anyhow::Result;
use serde_json::{json, Value};

pub struct GitHub {
    http: Http,
    web: String,
}

impl GitHub {
    pub fn new(account: &Account) -> Self {
        let host = account.effective_host();
        let host = if host.is_empty() { "github.com".to_string() } else { host };
        let (api, web) = if account.provider == Provider::GitHub || host == "github.com" || host == "api.github.com" {
            ("https://api.github.com".to_string(), "https://github.com".to_string())
        } else {
            let web = account.base_url();
            (format!("{web}/api/v3"), web)
        };
        let http = Http::new(&api)
            .insecure_tls(account.insecure_tls)
            .bearer(&account.token)
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28");
        Self { http, web }
    }

    fn repo_path(r: &RepoRef) -> String {
        format!("/repos/{}/{}", enc(&r.owner), enc(&r.name))
    }
}

fn repo(v: &Value) -> RemoteRepo {
    RemoteRepo {
        full_name: s(&v["full_name"]),
        description: s(&v["description"]),
        clone_https: s(&v["clone_url"]),
        clone_ssh: s(&v["ssh_url"]),
        web_url: s(&v["html_url"]),
        private: b(&v["private"]),
        fork: b(&v["fork"]),
        default_branch: s(&v["default_branch"]),
        updated: if v["pushed_at"].is_string() { s(&v["pushed_at"]) } else { s(&v["updated_at"]) },
        owner: s(&v["owner"]["login"]),
    }
}

fn pr(v: &Value) -> PullRequest {
    let draft = b(&v["draft"]);
    let state = if !v["merged_at"].is_null() && v["merged_at"].is_string() {
        "merged".to_string()
    } else if draft && s(&v["state"]) == "open" {
        "draft".to_string()
    } else {
        s(&v["state"])
    };
    let head_repo = s(&v["head"]["repo"]["full_name"]);
    let base_repo = s(&v["base"]["repo"]["full_name"]);
    let source_clone_url = if !head_repo.is_empty() && head_repo != base_repo {
        Some(s(&v["head"]["repo"]["clone_url"]))
    } else {
        None
    };
    PullRequest {
        number: u(&v["number"]),
        title: s(&v["title"]),
        author: s(&v["user"]["login"]),
        state,
        source_branch: s(&v["head"]["ref"]),
        target_branch: s(&v["base"]["ref"]),
        source_clone_url,
        web_url: s(&v["html_url"]),
        created: s(&v["created_at"]),
        updated: s(&v["updated_at"]),
        draft,
        body: s(&v["body"]),
        comments: (u(&v["comments"]) + u(&v["review_comments"])) as u32,
    }
}

fn issue(v: &Value) -> Issue {
    Issue {
        key: format!("#{}", u(&v["number"])),
        id: u(&v["number"]).to_string(),
        title: s(&v["title"]),
        state: s(&v["state"]),
        author: s(&v["user"]["login"]),
        assignee: s(&v["assignee"]["login"]),
        web_url: s(&v["html_url"]),
        body: s(&v["body"]),
        labels: arr(&v["labels"]).iter().map(|l| s(&l["name"])).collect(),
        created: s(&v["created_at"]),
        updated: s(&v["updated_at"]),
    }
}

fn comment(v: &Value) -> Comment {
    Comment { author: s(&v["user"]["login"]), body: s(&v["body"]), created: s(&v["created_at"]) }
}

impl Hosting for GitHub {
    fn current_user(&self) -> Result<String> {
        let v = self.http.get("/user")?;
        Ok(s(&v["login"]))
    }

    fn list_repos(&self) -> Result<Vec<RemoteRepo>> {
        let items = self.http.get_paged(
            "/user/repos?per_page=100&sort=updated&affiliation=owner,collaborator,organization_member",
            Paging::LinkHeader,
            1000,
        )?;
        Ok(items.iter().map(repo).collect())
    }

    fn create_repo(&self, name: &str, description: &str, private: bool) -> Result<RemoteRepo> {
        let v = self.http.post("/user/repos", &json!({ "name": name, "description": description, "private": private }))?;
        Ok(repo(&v))
    }

    fn list_forks(&self, r: &RepoRef) -> Result<Vec<RemoteRepo>> {
        let items = self.http.get_paged(&format!("{}/forks?per_page=100&sort=newest", Self::repo_path(r)), Paging::LinkHeader, 300)?;
        Ok(items.iter().map(repo).collect())
    }

    fn list_prs(&self, r: &RepoRef) -> Result<Vec<PullRequest>> {
        let items = self.http.get_paged(&format!("{}/pulls?state=open&per_page=100", Self::repo_path(r)), Paging::LinkHeader, 300)?;
        Ok(items.iter().map(pr).collect())
    }

    fn pr_details(&self, r: &RepoRef, number: u64) -> Result<PrDetails> {
        let base = Self::repo_path(r);
        let v = self.http.get(&format!("{base}/pulls/{number}"))?;
        let mut comments: Vec<Comment> = self
            .http
            .get_paged(&format!("{base}/issues/{number}/comments?per_page=100"), Paging::LinkHeader, 500)?
            .iter()
            .map(comment)
            .collect();
        if let Ok(review_comments) = self.http.get_paged(&format!("{base}/pulls/{number}/comments?per_page=100"), Paging::LinkHeader, 500) {
            for c in &review_comments {
                let mut cm = comment(c);
                let path = s(&c["path"]);
                if !path.is_empty() {
                    cm.body = format!("[{path}] {}", cm.body);
                }
                comments.push(cm);
            }
        }
        let mut reviews = Vec::new();
        if let Ok(rv) = self.http.get_paged(&format!("{base}/pulls/{number}/reviews?per_page=100"), Paging::LinkHeader, 300) {
            for x in &rv {
                let body = s(&x["body"]);
                if !body.is_empty() {
                    comments.push(Comment { author: s(&x["user"]["login"]), body, created: s(&x["submitted_at"]) });
                }
                let who = s(&x["user"]["login"]);
                let state = s(&x["state"]).to_lowercase();
                if state == "commented" {
                    continue;
                }
                // keep the latest state per reviewer
                reviews.retain(|(w, _): &(String, String)| w != &who);
                reviews.push((who, state));
            }
        }
        comments.sort_by(|a, b| a.created.cmp(&b.created));
        let mut checks = Vec::new();
        let sha = s(&v["head"]["sha"]);
        if !sha.is_empty() {
            if let Ok(cr) = self.http.get(&format!("{base}/commits/{sha}/check-runs?per_page=100")) {
                for c in arr(&cr["check_runs"]) {
                    let status = if s(&c["status"]) == "completed" { s(&c["conclusion"]) } else { "pending".to_string() };
                    checks.push(Check { name: s(&c["name"]), status, url: s(&c["html_url"]) });
                }
            }
            if let Ok(st) = self.http.get(&format!("{base}/commits/{sha}/status")) {
                for c in arr(&st["statuses"]) {
                    let state = s(&c["state"]);
                    let status = if state == "error" { "failure".to_string() } else { state };
                    checks.push(Check { name: s(&c["context"]), status, url: s(&c["target_url"]) });
                }
            }
        }
        Ok(PrDetails {
            pr: pr(&v),
            comments,
            checks,
            reviews,
            mergeable: v["mergeable"].as_bool(),
            additions: u(&v["additions"]),
            deletions: u(&v["deletions"]),
            changed_files: u(&v["changed_files"]),
        })
    }

    fn create_pr(&self, r: &RepoRef, title: &str, body: &str, source: &str, target: &str, draft: bool) -> Result<PullRequest> {
        let v = self.http.post(
            &format!("{}/pulls", Self::repo_path(r)),
            &json!({ "title": title, "body": body, "head": source, "base": target, "draft": draft }),
        )?;
        Ok(pr(&v))
    }

    fn merge_pr(&self, r: &RepoRef, number: u64, method: MergeMethod) -> Result<()> {
        let m = match method {
            MergeMethod::Merge => "merge",
            MergeMethod::Squash => "squash",
            MergeMethod::Rebase => "rebase",
        };
        self.http.put(&format!("{}/pulls/{number}/merge", Self::repo_path(r)), &json!({ "merge_method": m }))?;
        Ok(())
    }

    fn comment_pr(&self, r: &RepoRef, number: u64, body: &str) -> Result<()> {
        self.http.post(&format!("{}/issues/{number}/comments", Self::repo_path(r)), &json!({ "body": body }))?;
        Ok(())
    }

    fn approve_pr(&self, r: &RepoRef, number: u64) -> Result<()> {
        self.http.post(&format!("{}/pulls/{number}/reviews", Self::repo_path(r)), &json!({ "event": "APPROVE" }))?;
        Ok(())
    }

    fn close_pr(&self, r: &RepoRef, number: u64) -> Result<()> {
        self.http.patch(&format!("{}/pulls/{number}", Self::repo_path(r)), &json!({ "state": "closed" }))?;
        Ok(())
    }

    fn list_issues(&self, r: &RepoRef) -> Result<Vec<Issue>> {
        let items = self.http.get_paged(&format!("{}/issues?state=open&per_page=100", Self::repo_path(r)), Paging::LinkHeader, 300)?;
        Ok(items.iter().filter(|v| v.get("pull_request").is_none()).map(issue).collect())
    }

    fn create_issue(&self, r: &RepoRef, title: &str, body: &str) -> Result<Issue> {
        let v = self.http.post(&format!("{}/issues", Self::repo_path(r)), &json!({ "title": title, "body": body }))?;
        Ok(issue(&v))
    }

    fn comment_issue(&self, r: &RepoRef, issue_id: &str, body: &str) -> Result<()> {
        let id = issue_id.trim_start_matches('#');
        self.http.post(&format!("{}/issues/{id}/comments", Self::repo_path(r)), &json!({ "body": body }))?;
        Ok(())
    }

    fn issue_comments(&self, r: &RepoRef, issue_id: &str) -> Result<Vec<Comment>> {
        let id = issue_id.trim_start_matches('#');
        let items = self.http.get_paged(&format!("{}/issues/{id}/comments?per_page=100", Self::repo_path(r)), Paging::LinkHeader, 500)?;
        Ok(items.iter().map(comment).collect())
    }

    fn add_ssh_key(&self, title: &str, public_key: &str) -> Result<()> {
        self.http.post("/user/keys", &json!({ "title": title, "key": public_key.trim() }))?;
        Ok(())
    }

    fn new_pr_url(&self, r: &RepoRef, source: &str, target: &str) -> String {
        format!("{}/{}/{}/compare/{}...{}?expand=1", self.web, r.owner, r.name, target, source)
    }
}
