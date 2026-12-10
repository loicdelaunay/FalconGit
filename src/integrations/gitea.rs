//! Gitea and Forgejo (REST API v1), self-hosted or Codeberg.
//!
//! The server address may carry a port and a sub-path (`git.corp.local:3000`,
//! `intranet.corp/gitea`) and use plain http for internal servers.

use super::http::{arr, b, enc, s, status_of, u, Http, Paging};
use super::*;
use crate::settings::Account;
use anyhow::Result;
use serde_json::{json, Value};

/// Prefixes that mark a pull request as work in progress (Gitea's defaults).
const WIP_PREFIXES: [&str; 2] = ["WIP:", "[WIP]"];

pub struct Gitea {
    http: Http,
    web: String,
}

impl Gitea {
    pub fn new(account: &Account) -> Self {
        let web = account.base_url();
        let http = Http::new(&format!("{web}/api/v1"))
            .secret(&account.token)
            .header("Authorization", &format!("token {}", account.token))
            .insecure_tls(account.insecure_tls);
        Self { http, web }
    }

    fn repo_path(r: &RepoRef) -> String {
        format!("/repos/{}/{}", enc(&r.owner), enc(&r.name))
    }

    /// Turns a 404 on a repository list into the actual reason.
    fn explain_not_found(&self, r: &RepoRef, unit: &str, e: anyhow::Error) -> anyhow::Error {
        if status_of(&e) != Some(404) {
            return e;
        }
        match self.http.get(&Self::repo_path(r)) {
            Err(e2) if status_of(&e2) == Some(404) => anyhow::anyhow!(
                "Repository {} not found on {}, or not visible with this token (check the account's access to it and the token's repository permission)",
                r.path(),
                self.web
            ),
            Ok(v) => {
                let (flag, what) = if unit == "pulls" { ("has_pull_requests", "Pull requests") } else { ("has_issues", "Issues") };
                if v[flag].as_bool() == Some(false) {
                    anyhow::anyhow!("{what} are disabled for {} on the server", s(&v["full_name"]))
                } else {
                    e
                }
            }
            Err(_) => e,
        }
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
        updated: s(&v["updated_at"]),
        owner: s(&v["owner"]["login"]),
    }
}

fn is_wip(title: &str) -> bool {
    let t = title.trim_start();
    WIP_PREFIXES.iter().any(|p| t.len() >= p.len() && t[..p.len()].eq_ignore_ascii_case(p))
}

pub(crate) fn pr(v: &Value) -> PullRequest {
    let title = s(&v["title"]);
    let draft = b(&v["draft"]) || is_wip(&title);
    let state = if b(&v["merged"]) || v["merged_at"].is_string() {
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
        title,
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
        comments: u(&v["comments"]) as u32,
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

/// Review state as shown in the pull request view (`None`: not a verdict).
pub(crate) fn review_state(v: &Value) -> Option<String> {
    if b(&v["dismissed"]) {
        return Some("dismissed".into());
    }
    match s(&v["state"]).as_str() {
        "APPROVED" => Some("approved".into()),
        "REQUEST_CHANGES" => Some("changes requested".into()),
        "REQUEST_REVIEW" => Some("review requested".into()),
        _ => None,
    }
}

/// Commit status of Gitea Actions or an external CI, in the common vocabulary.
pub(crate) fn check(v: &Value) -> Check {
    // "status" on recent servers, "state" on older ones
    let raw = if v["status"].is_string() { s(&v["status"]) } else { s(&v["state"]) };
    let status = match raw.as_str() {
        "error" | "failure" => "failure",
        "warning" => "neutral",
        "success" => "success",
        _ => "pending",
    };
    Check { name: s(&v["context"]), status: status.into(), url: s(&v["target_url"]) }
}

impl Hosting for Gitea {
    fn current_user(&self) -> Result<String> {
        let v = self.http.get("/user")?;
        Ok(s(&v["login"]))
    }

    fn list_repos(&self) -> Result<Vec<RemoteRepo>> {
        // repositories the user owns, collaborates on or reaches through an organization
        let items = self.http.get_paged("/user/repos?limit=50", Paging::LinkHeader, 1000)?;
        let mut repos: Vec<RemoteRepo> = items.iter().map(repo).collect();
        repos.sort_by(|a, b| b.updated.cmp(&a.updated));
        Ok(repos)
    }

    fn create_repo(&self, name: &str, description: &str, private: bool) -> Result<RemoteRepo> {
        let v = self.http.post("/user/repos", &json!({ "name": name, "description": description, "private": private }))?;
        Ok(repo(&v))
    }

    fn list_forks(&self, r: &RepoRef) -> Result<Vec<RemoteRepo>> {
        let items = self.http.get_paged(&format!("{}/forks?limit=50", Self::repo_path(r)), Paging::LinkHeader, 300)?;
        Ok(items.iter().map(repo).collect())
    }

    fn list_prs(&self, r: &RepoRef) -> Result<Vec<PullRequest>> {
        let items = self
            .http
            .get_paged(&format!("{}/pulls?state=open&sort=recentupdate&limit=50", Self::repo_path(r)), Paging::LinkHeader, 300)
            .map_err(|e| self.explain_not_found(r, "pulls", e))?;
        Ok(items.iter().map(pr).collect())
    }

    fn pr_details(&self, r: &RepoRef, number: u64) -> Result<PrDetails> {
        let base = Self::repo_path(r);
        let v = self.http.get(&format!("{base}/pulls/{number}"))?;
        let mut comments: Vec<Comment> = self
            .http
            .get_paged(&format!("{base}/issues/{number}/comments?limit=50"), Paging::LinkHeader, 500)?
            .iter()
            .map(comment)
            .collect();
        let mut reviews: Vec<(String, String)> = Vec::new();
        if let Ok(rv) = self.http.get_paged(&format!("{base}/pulls/{number}/reviews?limit=50"), Paging::LinkHeader, 300) {
            for x in &rv {
                let who = s(&x["user"]["login"]);
                let body = s(&x["body"]);
                if !body.is_empty() {
                    comments.push(Comment { author: who.clone(), body, created: s(&x["submitted_at"]) });
                }
                // comments on lines of the diff
                if u(&x["comments_count"]) > 0 {
                    if let Ok(lc) = self.http.get(&format!("{base}/pulls/{number}/reviews/{}/comments", u(&x["id"]))) {
                        for c in arr(&lc) {
                            let mut cm = comment(c);
                            let path = s(&c["path"]);
                            if !path.is_empty() {
                                cm.body = format!("[{path}] {}", cm.body);
                            }
                            comments.push(cm);
                        }
                    }
                }
                if let Some(state) = review_state(x) {
                    // keep the latest state per reviewer
                    reviews.retain(|(w, _)| w != &who);
                    reviews.push((who, state));
                }
            }
        }
        comments.sort_by(|a, b| a.created.cmp(&b.created));
        let mut checks = Vec::new();
        let sha = s(&v["head"]["sha"]);
        if !sha.is_empty() {
            if let Ok(st) = self.http.get(&format!("{base}/commits/{}/status", enc(&sha))) {
                checks.extend(arr(&st["statuses"]).iter().map(check));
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
        // Gitea marks drafts with a title prefix
        let title = if draft && !is_wip(title) { format!("WIP: {title}") } else { title.to_string() };
        let v = self.http.post(
            &format!("{}/pulls", Self::repo_path(r)),
            &json!({ "title": title, "body": body, "head": source, "base": target }),
        )?;
        Ok(pr(&v))
    }

    fn merge_pr(&self, r: &RepoRef, number: u64, method: MergeMethod) -> Result<()> {
        let m = match method {
            MergeMethod::Merge => "merge",
            MergeMethod::Squash => "squash",
            MergeMethod::Rebase => "rebase",
        };
        self.http.post(&format!("{}/pulls/{number}/merge", Self::repo_path(r)), &json!({ "Do": m }))?;
        Ok(())
    }

    fn comment_pr(&self, r: &RepoRef, number: u64, body: &str) -> Result<()> {
        self.http.post(&format!("{}/issues/{number}/comments", Self::repo_path(r)), &json!({ "body": body }))?;
        Ok(())
    }

    fn approve_pr(&self, r: &RepoRef, number: u64) -> Result<()> {
        self.http.post(&format!("{}/pulls/{number}/reviews", Self::repo_path(r)), &json!({ "event": "APPROVED", "body": "" }))?;
        Ok(())
    }

    fn close_pr(&self, r: &RepoRef, number: u64) -> Result<()> {
        self.http.patch(&format!("{}/pulls/{number}", Self::repo_path(r)), &json!({ "state": "closed" }))?;
        Ok(())
    }

    fn list_issues(&self, r: &RepoRef) -> Result<Vec<Issue>> {
        let items = self
            .http
            .get_paged(&format!("{}/issues?state=open&type=issues&limit=50", Self::repo_path(r)), Paging::LinkHeader, 300)
            .map_err(|e| self.explain_not_found(r, "issues", e))?;
        Ok(items.iter().filter(|v| v["pull_request"].is_null()).map(issue).collect())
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
        let items = self.http.get_paged(&format!("{}/issues/{id}/comments?limit=50", Self::repo_path(r)), Paging::LinkHeader, 500)?;
        Ok(items.iter().map(comment).collect())
    }

    fn add_ssh_key(&self, title: &str, public_key: &str) -> Result<()> {
        self.http.post("/user/keys", &json!({ "title": title, "key": public_key.trim() }))?;
        Ok(())
    }

    fn new_pr_url(&self, r: &RepoRef, source: &str, target: &str) -> String {
        format!("{}/{}/{}/compare/{}...{}", self.web, r.owner, r.name, target, source)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pull_request_fields() {
        let v = json!({
            "number": 7, "title": "WIP: new parser", "state": "open", "merged": false, "merged_at": null,
            "user": { "login": "ana" }, "comments": 3, "html_url": "http://git.corp:3000/team/app/pulls/7",
            "head": { "ref": "parser", "repo": { "full_name": "ana/app", "clone_url": "http://git.corp:3000/ana/app.git" } },
            "base": { "ref": "main", "repo": { "full_name": "team/app" } }
        });
        let p = pr(&v);
        assert_eq!(p.number, 7);
        assert!(p.draft);
        assert_eq!(p.state, "draft");
        assert_eq!((p.source_branch.as_str(), p.target_branch.as_str()), ("parser", "main"));
        assert_eq!(p.source_clone_url.as_deref(), Some("http://git.corp:3000/ana/app.git"));
        let merged = pr(&json!({ "number": 8, "title": "Fix", "state": "closed", "merged": true, "head": {}, "base": {} }));
        assert_eq!(merged.state, "merged");
        assert!(!merged.draft);
    }

    #[test]
    fn reviews_and_checks() {
        assert_eq!(review_state(&json!({ "state": "APPROVED" })).as_deref(), Some("approved"));
        assert_eq!(review_state(&json!({ "state": "REQUEST_CHANGES" })).as_deref(), Some("changes requested"));
        assert_eq!(review_state(&json!({ "state": "COMMENT" })), None);
        assert_eq!(review_state(&json!({ "state": "APPROVED", "dismissed": true })).as_deref(), Some("dismissed"));
        assert_eq!(check(&json!({ "context": "ci / build", "status": "error" })).status, "failure");
        assert_eq!(check(&json!({ "context": "ci", "state": "success" })).status, "success");
        assert_eq!(check(&json!({ "context": "ci", "status": "running" })).status, "pending");
    }

    #[test]
    fn server_address() {
        let a = Account { provider: crate::settings::Provider::Gitea, host: "http://git.corp.local:3000/".into(), ..Default::default() };
        assert_eq!(a.base_url(), "http://git.corp.local:3000");
        assert_eq!(a.host_name(), "git.corp.local");
        let g = Gitea::new(&a);
        assert_eq!(g.http.base(), "http://git.corp.local:3000/api/v1");
        let r = RepoRef { host: "git.corp.local".into(), owner: "team".into(), project: String::new(), name: "app".into() };
        assert_eq!(g.new_pr_url(&r, "feat", "main"), "http://git.corp.local:3000/team/app/compare/main...feat");
        let b = Account { provider: crate::settings::Provider::Gitea, host: "intranet.corp/gitea".into(), ..Default::default() };
        assert_eq!(Gitea::new(&b).http.base(), "https://intranet.corp/gitea/api/v1");
    }
}
