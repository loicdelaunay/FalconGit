//! Bitbucket Cloud (REST 2.0) and Bitbucket Server / Data Center (REST 1.0).

use super::http::{arr, b, enc, iso_from_epoch_ms, qs, s, u, Http, Paging};
use super::*;
use crate::settings::Account;
use anyhow::{bail, Result};
use serde_json::{json, Value};

// ------------------------------------------------------------------ Cloud

pub struct BitbucketCloud {
    http: Http,
}

impl BitbucketCloud {
    pub fn new(account: &Account) -> Self {
        let http = Http::new("https://api.bitbucket.org/2.0");
        let http = if account.username.trim().is_empty() {
            http.bearer(&account.token)
        } else {
            http.basic(account.username.trim(), &account.token)
        };
        Self { http }
    }

    fn repo_path(r: &RepoRef) -> String {
        format!("/repositories/{}/{}", enc(&r.owner), enc(&r.name))
    }

    fn me(&self) -> Result<Value> {
        self.http.get("/user")
    }
}

fn clone_link(v: &Value, names: &[&str]) -> String {
    arr(&v["links"]["clone"])
        .iter()
        .find(|l| names.contains(&s(&l["name"]).as_str()))
        .map(|l| s(&l["href"]))
        .unwrap_or_default()
}

fn cloud_repo(v: &Value) -> RemoteRepo {
    RemoteRepo {
        full_name: s(&v["full_name"]),
        description: s(&v["description"]),
        clone_https: clone_link(v, &["https"]),
        clone_ssh: clone_link(v, &["ssh"]),
        web_url: s(&v["links"]["html"]["href"]),
        private: b(&v["is_private"]),
        fork: v.get("parent").map(|p| !p.is_null()).unwrap_or(false),
        default_branch: s(&v["mainbranch"]["name"]),
        updated: s(&v["updated_on"]),
        owner: if v["workspace"]["slug"].is_string() { s(&v["workspace"]["slug"]) } else { s(&v["owner"]["username"]) },
    }
}

fn user_name(v: &Value) -> String {
    for k in ["display_name", "nickname", "username"] {
        let x = s(&v[k]);
        if !x.is_empty() {
            return x;
        }
    }
    String::new()
}

fn pr_state(st: &str) -> String {
    match st {
        "OPEN" => "open",
        "MERGED" => "merged",
        "DECLINED" | "SUPERSEDED" => "closed",
        other => return other.to_lowercase(),
    }
    .to_string()
}

fn cloud_pr(v: &Value) -> PullRequest {
    let src_repo = s(&v["source"]["repository"]["full_name"]);
    let dst_repo = s(&v["destination"]["repository"]["full_name"]);
    let draft = b(&v["draft"]);
    let mut state = pr_state(&s(&v["state"]));
    if draft && state == "open" {
        state = "draft".into();
    }
    PullRequest {
        number: u(&v["id"]),
        title: s(&v["title"]),
        author: user_name(&v["author"]),
        state,
        source_branch: s(&v["source"]["branch"]["name"]),
        target_branch: s(&v["destination"]["branch"]["name"]),
        source_clone_url: if !src_repo.is_empty() && src_repo != dst_repo {
            Some(format!("https://bitbucket.org/{src_repo}.git"))
        } else {
            None
        },
        web_url: s(&v["links"]["html"]["href"]),
        created: s(&v["created_on"]),
        updated: s(&v["updated_on"]),
        draft,
        body: if v["description"].is_string() { s(&v["description"]) } else { s(&v["summary"]["raw"]) },
        comments: u(&v["comment_count"]) as u32,
    }
}

fn cloud_issue(v: &Value) -> Issue {
    let mut labels = Vec::new();
    for k in ["kind", "priority"] {
        let x = s(&v[k]);
        if !x.is_empty() {
            labels.push(x);
        }
    }
    let comp = s(&v["component"]["name"]);
    if !comp.is_empty() {
        labels.push(comp);
    }
    Issue {
        key: format!("#{}", u(&v["id"])),
        id: u(&v["id"]).to_string(),
        title: s(&v["title"]),
        state: s(&v["state"]),
        author: user_name(&v["reporter"]),
        assignee: user_name(&v["assignee"]),
        web_url: s(&v["links"]["html"]["href"]),
        body: s(&v["content"]["raw"]),
        labels,
        created: s(&v["created_on"]),
        updated: s(&v["updated_on"]),
    }
}

fn cloud_comments(items: &[Value]) -> Vec<Comment> {
    items
        .iter()
        .filter(|c| !b(&c["deleted"]))
        .map(|c| {
            let mut body = s(&c["content"]["raw"]);
            let path = s(&c["inline"]["path"]);
            if !path.is_empty() {
                body = format!("[{path}] {body}");
            }
            Comment { author: user_name(&c["user"]), body, created: s(&c["created_on"]) }
        })
        .collect()
}

fn build_state(st: &str) -> String {
    match st {
        "SUCCESSFUL" => "success",
        "FAILED" => "failure",
        "STOPPED" | "CANCELLED" => "neutral",
        _ => "pending",
    }
    .to_string()
}

impl Hosting for BitbucketCloud {
    fn current_user(&self) -> Result<String> {
        let v = self.me()?;
        Ok(user_name(&v))
    }

    fn list_repos(&self) -> Result<Vec<RemoteRepo>> {
        let items = self.http.get_paged("/repositories?role=member&pagelen=100&sort=-updated_on", Paging::Bitbucket, 1000)?;
        Ok(items.iter().map(cloud_repo).collect())
    }

    fn create_repo(&self, name: &str, description: &str, private: bool) -> Result<RemoteRepo> {
        let workspace = match self.http.get("/workspaces?role=owner&pagelen=10") {
            Ok(v) => arr(&v["values"]).first().map(|w| s(&w["slug"])).unwrap_or_default(),
            Err(_) => String::new(),
        };
        let workspace = if workspace.is_empty() { s(&self.me()?["username"]) } else { workspace };
        if workspace.is_empty() {
            bail!("Could not determine a Bitbucket workspace to create the repository in");
        }
        let slug: String = name
            .trim()
            .to_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' { c } else { '-' })
            .collect();
        let v = self.http.post(
            &format!("/repositories/{}/{}", enc(&workspace), enc(&slug)),
            &json!({ "scm": "git", "is_private": private, "description": description, "name": name }),
        )?;
        Ok(cloud_repo(&v))
    }

    fn list_forks(&self, r: &RepoRef) -> Result<Vec<RemoteRepo>> {
        let items = self.http.get_paged(&format!("{}/forks?pagelen=100", Self::repo_path(r)), Paging::Bitbucket, 300)?;
        Ok(items.iter().map(cloud_repo).collect())
    }

    fn list_prs(&self, r: &RepoRef) -> Result<Vec<PullRequest>> {
        let items = self.http.get_paged(&format!("{}/pullrequests?state=OPEN&pagelen=50", Self::repo_path(r)), Paging::Bitbucket, 300)?;
        Ok(items.iter().map(cloud_pr).collect())
    }

    fn pr_details(&self, r: &RepoRef, number: u64) -> Result<PrDetails> {
        let base = format!("{}/pullrequests/{number}", Self::repo_path(r));
        let v = self.http.get(&base)?;
        let comments = cloud_comments(&self.http.get_paged(&format!("{base}/comments?pagelen=100"), Paging::Bitbucket, 500)?);
        let mut reviews = Vec::new();
        for p in arr(&v["participants"]) {
            let role = s(&p["role"]);
            let approved = b(&p["approved"]);
            let state = s(&p["state"]);
            if role != "REVIEWER" && !approved && state.is_empty() {
                continue;
            }
            let st = if approved {
                "approved".to_string()
            } else if !state.is_empty() {
                state.to_lowercase()
            } else {
                "pending".to_string()
            };
            reviews.push((user_name(&p["user"]), st));
        }
        let mut checks = Vec::new();
        if let Ok(items) = self.http.get_paged(&format!("{base}/statuses?pagelen=100"), Paging::Bitbucket, 100) {
            for c in &items {
                let name = if s(&c["name"]).is_empty() { s(&c["key"]) } else { s(&c["name"]) };
                checks.push(Check { name, status: build_state(&s(&c["state"])), url: s(&c["url"]) });
            }
        }
        let (mut additions, mut deletions, mut files) = (0, 0, 0);
        if let Ok(items) = self.http.get_paged(&format!("{base}/diffstat?pagelen=500"), Paging::Bitbucket, 5000) {
            for d in &items {
                additions += u(&d["lines_added"]);
                deletions += u(&d["lines_removed"]);
                files += 1;
            }
        }
        Ok(PrDetails {
            pr: cloud_pr(&v),
            comments,
            checks,
            reviews,
            mergeable: None,
            additions,
            deletions,
            changed_files: files,
        })
    }

    fn create_pr(&self, r: &RepoRef, title: &str, body: &str, source: &str, target: &str, draft: bool) -> Result<PullRequest> {
        let v = self.http.post(
            &format!("{}/pullrequests", Self::repo_path(r)),
            &json!({
                "title": title,
                "description": body,
                "source": { "branch": { "name": source } },
                "destination": { "branch": { "name": target } },
                "draft": draft,
            }),
        )?;
        Ok(cloud_pr(&v))
    }

    fn merge_pr(&self, r: &RepoRef, number: u64, method: MergeMethod) -> Result<()> {
        let strategy = match method {
            MergeMethod::Merge => "merge_commit",
            MergeMethod::Squash => "squash",
            MergeMethod::Rebase => "rebase_merge",
        };
        self.http.post(&format!("{}/pullrequests/{number}/merge", Self::repo_path(r)), &json!({ "merge_strategy": strategy }))?;
        Ok(())
    }

    fn comment_pr(&self, r: &RepoRef, number: u64, body: &str) -> Result<()> {
        self.http.post(&format!("{}/pullrequests/{number}/comments", Self::repo_path(r)), &json!({ "content": { "raw": body } }))?;
        Ok(())
    }

    fn approve_pr(&self, r: &RepoRef, number: u64) -> Result<()> {
        self.http.post_empty(&format!("{}/pullrequests/{number}/approve", Self::repo_path(r)))?;
        Ok(())
    }

    fn close_pr(&self, r: &RepoRef, number: u64) -> Result<()> {
        self.http.post_empty(&format!("{}/pullrequests/{number}/decline", Self::repo_path(r)))?;
        Ok(())
    }

    fn list_issues(&self, r: &RepoRef) -> Result<Vec<Issue>> {
        let q = qs(&[("q", "state=\"new\" OR state=\"open\""), ("pagelen", "50"), ("sort", "-updated_on")]);
        let items = self.http.get_paged(&format!("{}/issues?{q}", Self::repo_path(r)), Paging::Bitbucket, 300)?;
        Ok(items.iter().map(cloud_issue).collect())
    }

    fn create_issue(&self, r: &RepoRef, title: &str, body: &str) -> Result<Issue> {
        let v = self.http.post(&format!("{}/issues", Self::repo_path(r)), &json!({ "title": title, "content": { "raw": body } }))?;
        Ok(cloud_issue(&v))
    }

    fn comment_issue(&self, r: &RepoRef, issue_id: &str, body: &str) -> Result<()> {
        let id = issue_id.trim_start_matches('#');
        self.http.post(&format!("{}/issues/{id}/comments", Self::repo_path(r)), &json!({ "content": { "raw": body } }))?;
        Ok(())
    }

    fn issue_comments(&self, r: &RepoRef, issue_id: &str) -> Result<Vec<Comment>> {
        let id = issue_id.trim_start_matches('#');
        let items = self.http.get_paged(&format!("{}/issues/{id}/comments?pagelen=100", Self::repo_path(r)), Paging::Bitbucket, 500)?;
        Ok(cloud_comments(&items).into_iter().filter(|c| !c.body.is_empty()).collect())
    }

    fn add_ssh_key(&self, title: &str, public_key: &str) -> Result<()> {
        let me = self.me()?;
        let id = if me["uuid"].is_string() { s(&me["uuid"]) } else { s(&me["account_id"]) };
        if id.is_empty() {
            bail!("Could not determine the Bitbucket account");
        }
        self.http.post(&format!("/users/{}/ssh-keys", enc(&id)), &json!({ "key": public_key.trim(), "label": title }))?;
        Ok(())
    }

    fn new_pr_url(&self, r: &RepoRef, source: &str, target: &str) -> String {
        format!(
            "https://bitbucket.org/{}/{}/pull-requests/new?{}",
            r.owner,
            r.name,
            qs(&[("source", source), ("dest", target)])
        )
    }
}

// ----------------------------------------------------------------- Server

pub struct BitbucketServer {
    http: Http,
    web: String,
}

impl BitbucketServer {
    pub fn new(account: &Account) -> Self {
        let host = account.effective_host();
        let scheme = if account.host.trim().starts_with("http://") { "http" } else { "https" };
        let web = format!("{scheme}://{host}");
        let http = Http::new(&format!("{web}/rest/api/1.0")).insecure_tls(account.insecure_tls).bearer(&account.token);
        Self { http, web }
    }

    fn repo_path(r: &RepoRef) -> String {
        format!("/projects/{}/repos/{}", enc(&r.owner), enc(&r.name))
    }

    /// Username of the token owner (Bitbucket Server returns it in `X-AUSERNAME`).
    fn username(&self) -> Result<String> {
        let r = self.http.get_full("/projects?limit=1")?;
        match r.header("x-ausername") {
            Some(u) if !u.is_empty() => Ok(u.to_string()),
            _ => bail!("Could not determine the Bitbucket Server user (is the token valid?)"),
        }
    }

    fn pr_version(&self, r: &RepoRef, number: u64) -> Result<u64> {
        let v = self.http.get(&format!("{}/pull-requests/{number}", Self::repo_path(r)))?;
        Ok(u(&v["version"]))
    }
}

fn server_clone(v: &Value, name: &str) -> String {
    arr(&v["links"]["clone"]).iter().find(|l| s(&l["name"]) == name).map(|l| s(&l["href"])).unwrap_or_default()
}

fn server_repo(v: &Value) -> RemoteRepo {
    let key = s(&v["project"]["key"]);
    RemoteRepo {
        full_name: format!("{}/{}", key, s(&v["slug"])),
        description: s(&v["description"]),
        clone_https: server_clone(v, "http"),
        clone_ssh: server_clone(v, "ssh"),
        web_url: arr(&v["links"]["self"]).first().map(|l| s(&l["href"])).unwrap_or_default(),
        private: !b(&v["public"]),
        fork: v.get("origin").map(|o| !o.is_null()).unwrap_or(false),
        default_branch: String::new(),
        updated: String::new(),
        owner: key,
    }
}

fn server_user(v: &Value) -> String {
    if v["displayName"].is_string() {
        s(&v["displayName"])
    } else {
        s(&v["name"])
    }
}

fn server_pr(v: &Value) -> PullRequest {
    let from = &v["fromRef"]["repository"];
    let to = &v["toRef"]["repository"];
    let same = s(&from["slug"]) == s(&to["slug"]) && s(&from["project"]["key"]) == s(&to["project"]["key"]);
    let draft = b(&v["draft"]);
    let mut state = pr_state(&s(&v["state"]));
    if draft && state == "open" {
        state = "draft".into();
    }
    PullRequest {
        number: u(&v["id"]),
        title: s(&v["title"]),
        author: server_user(&v["author"]["user"]),
        state,
        source_branch: s(&v["fromRef"]["displayId"]),
        target_branch: s(&v["toRef"]["displayId"]),
        source_clone_url: if same { None } else { Some(server_clone(from, "http")).filter(|x| !x.is_empty()) },
        web_url: arr(&v["links"]["self"]).first().map(|l| s(&l["href"])).unwrap_or_default(),
        created: iso_from_epoch_ms(&v["createdDate"]),
        updated: iso_from_epoch_ms(&v["updatedDate"]),
        draft,
        body: s(&v["description"]),
        comments: u(&v["properties"]["commentCount"]) as u32,
    }
}

fn collect_comment_tree(c: &Value, out: &mut Vec<Comment>) {
    out.push(Comment { author: server_user(&c["author"]), body: s(&c["text"]), created: iso_from_epoch_ms(&c["createdDate"]) });
    for reply in arr(&c["comments"]) {
        collect_comment_tree(reply, out);
    }
}

impl Hosting for BitbucketServer {
    fn current_user(&self) -> Result<String> {
        let name = self.username()?;
        match self.http.get(&format!("/users/{}", enc(&name))) {
            Ok(v) => Ok(server_user(&v)),
            Err(_) => Ok(name),
        }
    }

    fn list_repos(&self) -> Result<Vec<RemoteRepo>> {
        let items = self.http.get_paged("/repos?limit=100&permission=REPO_READ", Paging::BitbucketServer, 1000)?;
        Ok(items.iter().map(server_repo).collect())
    }

    fn create_repo(&self, name: &str, description: &str, private: bool) -> Result<RemoteRepo> {
        let user = self.username()?;
        let v = self.http.post(
            &format!("/projects/~{}/repos", enc(&user)),
            &json!({ "name": name, "scmId": "git", "public": !private, "description": description }),
        )?;
        Ok(server_repo(&v))
    }

    fn list_forks(&self, r: &RepoRef) -> Result<Vec<RemoteRepo>> {
        let items = self.http.get_paged(&format!("{}/forks?limit=100", Self::repo_path(r)), Paging::BitbucketServer, 300)?;
        Ok(items.iter().map(server_repo).collect())
    }

    fn list_prs(&self, r: &RepoRef) -> Result<Vec<PullRequest>> {
        let items = self.http.get_paged(&format!("{}/pull-requests?state=OPEN&limit=100", Self::repo_path(r)), Paging::BitbucketServer, 300)?;
        Ok(items.iter().map(server_pr).collect())
    }

    fn pr_details(&self, r: &RepoRef, number: u64) -> Result<PrDetails> {
        let base = format!("{}/pull-requests/{number}", Self::repo_path(r));
        let v = self.http.get(&base)?;
        let mut comments = Vec::new();
        if let Ok(acts) = self.http.get_paged(&format!("{base}/activities?limit=100"), Paging::BitbucketServer, 500) {
            for a in &acts {
                if s(&a["action"]) == "COMMENTED" && a["comment"].is_object() {
                    collect_comment_tree(&a["comment"], &mut comments);
                }
            }
        }
        comments.sort_by(|a, b| a.created.cmp(&b.created));
        comments.dedup_by(|a, b| a.created == b.created && a.body == b.body && a.author == b.author);
        let reviews = arr(&v["reviewers"])
            .iter()
            .map(|x| (server_user(&x["user"]), s(&x["status"]).to_lowercase().replace('_', " ")))
            .collect();
        let mut checks = Vec::new();
        let sha = s(&v["fromRef"]["latestCommit"]);
        if !sha.is_empty() {
            if let Ok(st) = self.http.get(&format!("{}/rest/build-status/1.0/commits/{sha}", self.web)) {
                for c in arr(&st["values"]) {
                    let name = if s(&c["name"]).is_empty() { s(&c["key"]) } else { s(&c["name"]) };
                    checks.push(Check { name, status: build_state(&s(&c["state"])), url: s(&c["url"]) });
                }
            }
        }
        let mergeable = self.http.get(&format!("{base}/merge")).ok().and_then(|m| m["canMerge"].as_bool());
        Ok(PrDetails { pr: server_pr(&v), comments, checks, reviews, mergeable, additions: 0, deletions: 0, changed_files: 0 })
    }

    fn create_pr(&self, r: &RepoRef, title: &str, body: &str, source: &str, target: &str, draft: bool) -> Result<PullRequest> {
        let repo = json!({ "slug": r.name, "project": { "key": r.owner } });
        let v = self.http.post(
            &format!("{}/pull-requests", Self::repo_path(r)),
            &json!({
                "title": title,
                "description": body,
                "state": "OPEN",
                "open": true,
                "closed": false,
                "draft": draft,
                "fromRef": { "id": format!("refs/heads/{source}"), "repository": repo },
                "toRef": { "id": format!("refs/heads/{target}"), "repository": repo },
            }),
        )?;
        Ok(server_pr(&v))
    }

    fn merge_pr(&self, r: &RepoRef, number: u64, method: MergeMethod) -> Result<()> {
        let version = self.pr_version(r, number)?;
        let strategy = match method {
            MergeMethod::Merge => "no-ff",
            MergeMethod::Squash => "squash",
            MergeMethod::Rebase => "rebase-no-ff",
        };
        self.http.post(
            &format!("{}/pull-requests/{number}/merge?version={version}", Self::repo_path(r)),
            &json!({ "strategyId": strategy }),
        )?;
        Ok(())
    }

    fn comment_pr(&self, r: &RepoRef, number: u64, body: &str) -> Result<()> {
        self.http.post(&format!("{}/pull-requests/{number}/comments", Self::repo_path(r)), &json!({ "text": body }))?;
        Ok(())
    }

    fn approve_pr(&self, r: &RepoRef, number: u64) -> Result<()> {
        let user = self.username()?;
        self.http.put(
            &format!("{}/pull-requests/{number}/participants/{}", Self::repo_path(r), enc(&user)),
            &json!({ "user": { "name": user }, "approved": true, "status": "APPROVED" }),
        )?;
        Ok(())
    }

    fn close_pr(&self, r: &RepoRef, number: u64) -> Result<()> {
        let version = self.pr_version(r, number)?;
        self.http.post(&format!("{}/pull-requests/{number}/decline?version={version}", Self::repo_path(r)), &json!({}))?;
        Ok(())
    }

    fn list_issues(&self, _r: &RepoRef) -> Result<Vec<Issue>> {
        bail!("Issues are not supported by Bitbucket Server (connect Jira instead)")
    }

    fn create_issue(&self, _r: &RepoRef, _title: &str, _body: &str) -> Result<Issue> {
        bail!("Issues are not supported by Bitbucket Server (connect Jira instead)")
    }

    fn comment_issue(&self, _r: &RepoRef, _issue_id: &str, _body: &str) -> Result<()> {
        bail!("Issues are not supported by Bitbucket Server (connect Jira instead)")
    }

    fn issue_comments(&self, _r: &RepoRef, _issue_id: &str) -> Result<Vec<Comment>> {
        bail!("Issues are not supported by Bitbucket Server (connect Jira instead)")
    }

    fn add_ssh_key(&self, title: &str, public_key: &str) -> Result<()> {
        self.http.post(&format!("{}/rest/ssh/1.0/keys", self.web), &json!({ "text": public_key.trim(), "label": title }))?;
        Ok(())
    }

    fn new_pr_url(&self, r: &RepoRef, source: &str, target: &str) -> String {
        format!(
            "{}/projects/{}/repos/{}/pull-requests?create&{}",
            self.web,
            r.owner,
            r.name,
            qs(&[("sourceBranch", &format!("refs/heads/{source}")), ("targetBranch", &format!("refs/heads/{target}"))])
        )
    }
}
