//! Azure DevOps Services (REST 7.1). `Account.username` is the organization.

use super::http::{arr, b, enc, qs, s, strip_html, u, Http, Paging};
use super::*;
use crate::settings::Account;
use anyhow::{bail, Result};
use serde_json::{json, Value};

const API: &str = "api-version=7.1";
const API_COMMENTS: &str = "api-version=7.1-preview.4";

pub struct Azure {
    http: Http,
    org: String,
}

impl Azure {
    pub fn new(account: &Account) -> Self {
        let http = Http::new("https://dev.azure.com").basic("", &account.token);
        Self { http, org: account.username.trim().trim_matches('/').to_string() }
    }

    fn org_of<'a>(&'a self, r: &'a RepoRef) -> &'a str {
        if r.owner.is_empty() {
            &self.org
        } else {
            &r.owner
        }
    }

    fn require_org(&self) -> Result<&str> {
        if self.org.is_empty() {
            bail!("Set the Azure DevOps organization name in the account settings");
        }
        Ok(&self.org)
    }

    /// `/{org}/{project}/_apis/git/repositories/{repo}`
    fn repo_api(&self, r: &RepoRef) -> String {
        format!("/{}/{}/_apis/git/repositories/{}", enc(self.org_of(r)), enc(&r.project), enc(&r.name))
    }

    fn web_base(&self, r: &RepoRef) -> String {
        format!("https://dev.azure.com/{}/{}", enc(self.org_of(r)), enc(&r.project))
    }

    fn connection(&self, org: &str) -> Result<Value> {
        self.http.get(&format!("/{}/_apis/connectionData", enc(org)))
    }

    fn pr(&self, r: &RepoRef, v: &Value) -> PullRequest {
        let draft = b(&v["isDraft"]);
        let state = match s(&v["status"]).as_str() {
            "active" if draft => "draft".to_string(),
            "active" => "open".to_string(),
            "completed" => "merged".to_string(),
            "abandoned" => "closed".to_string(),
            other => other.to_string(),
        };
        let id = u(&v["pullRequestId"]);
        let fork = s(&v["forkSource"]["repository"]["remoteUrl"]);
        PullRequest {
            number: id,
            title: s(&v["title"]),
            author: s(&v["createdBy"]["displayName"]),
            state,
            source_branch: strip_ref(&s(&v["sourceRefName"])),
            target_branch: strip_ref(&s(&v["targetRefName"])),
            source_clone_url: if fork.is_empty() { None } else { Some(fork) },
            web_url: format!("{}/_git/{}/pullrequest/{id}", self.web_base(r), enc(&r.name)),
            created: s(&v["creationDate"]),
            updated: s(&v["closedDate"]),
            draft,
            body: s(&v["description"]),
            comments: 0,
        }
    }

    fn work_item(&self, org: &str, project: &str, v: &Value) -> Issue {
        let f = &v["fields"];
        let id = u(&v["id"]);
        let mut labels: Vec<String> = s(&f["System.Tags"]).split(';').map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect();
        let kind = s(&f["System.WorkItemType"]);
        if !kind.is_empty() {
            labels.insert(0, kind);
        }
        let project = if project.is_empty() { s(&f["System.TeamProject"]) } else { project.to_string() };
        Issue {
            key: format!("#{id}"),
            id: id.to_string(),
            title: s(&f["System.Title"]),
            state: s(&f["System.State"]),
            author: identity(&f["System.CreatedBy"]),
            assignee: identity(&f["System.AssignedTo"]),
            web_url: format!("https://dev.azure.com/{}/{}/_workitems/edit/{id}", enc(org), enc(&project)),
            body: strip_html(&s(&f["System.Description"])),
            labels,
            created: s(&f["System.CreatedDate"]),
            updated: s(&f["System.ChangedDate"]),
        }
    }
}

fn strip_ref(r: &str) -> String {
    r.strip_prefix("refs/heads/").unwrap_or(r).to_string()
}

fn identity(v: &Value) -> String {
    match v {
        Value::String(x) => x.split('<').next().unwrap_or_default().trim().to_string(),
        Value::Object(_) => s(&v["displayName"]),
        _ => String::new(),
    }
}

fn repo(v: &Value) -> RemoteRepo {
    let project = s(&v["project"]["name"]);
    RemoteRepo {
        full_name: format!("{}/{}", project, s(&v["name"])),
        description: String::new(),
        clone_https: s(&v["remoteUrl"]),
        clone_ssh: s(&v["sshUrl"]),
        web_url: s(&v["webUrl"]),
        private: s(&v["project"]["visibility"]) != "public",
        fork: b(&v["isFork"]),
        default_branch: strip_ref(&s(&v["defaultBranch"])),
        updated: s(&v["project"]["lastUpdateTime"]),
        owner: project,
    }
}

impl Hosting for Azure {
    fn current_user(&self) -> Result<String> {
        let org = self.require_org()?;
        let v = self.connection(org)?;
        let name = s(&v["authenticatedUser"]["providerDisplayName"]);
        if name.is_empty() {
            bail!("Azure DevOps did not accept the token for organization '{org}'");
        }
        Ok(name)
    }

    fn list_repos(&self) -> Result<Vec<RemoteRepo>> {
        let org = self.require_org()?;
        let items = self.http.get_paged(&format!("/{}/_apis/git/repositories?{API}", enc(org)), Paging::Azure, 5000)?;
        Ok(items.iter().filter(|r| !b(&r["isDisabled"])).map(repo).collect())
    }

    fn create_repo(&self, name: &str, _description: &str, _private: bool) -> Result<RemoteRepo> {
        let org = self.require_org()?;
        let projects = self.http.get(&format!("/{}/_apis/projects?{API}&$top=1", enc(org)))?;
        let Some(p) = arr(&projects["value"]).first() else {
            bail!("No Azure DevOps project found in organization '{org}' — create a project first");
        };
        let pid = s(&p["id"]);
        let v = self.http.post(
            &format!("/{}/{}/_apis/git/repositories?{API}", enc(org), enc(&pid)),
            &json!({ "name": name, "project": { "id": pid } }),
        )?;
        Ok(repo(&v))
    }

    fn list_forks(&self, r: &RepoRef) -> Result<Vec<RemoteRepo>> {
        let v = self.http.get(&format!("/{}/_apis/git/repositories?{API}&includeParent=true", enc(self.org_of(r))))?;
        Ok(arr(&v["value"])
            .iter()
            .filter(|x| b(&x["isFork"]))
            .filter(|x| {
                let parent = s(&x["parentRepository"]["name"]);
                if parent.is_empty() {
                    s(&x["name"]).eq_ignore_ascii_case(&r.name) && s(&x["project"]["name"]) != r.project
                } else {
                    parent.eq_ignore_ascii_case(&r.name)
                }
            })
            .map(repo)
            .collect())
    }

    fn list_prs(&self, r: &RepoRef) -> Result<Vec<PullRequest>> {
        let v = self.http.get(&format!("{}/pullrequests?searchCriteria.status=active&$top=200&{API}", self.repo_api(r)))?;
        Ok(arr(&v["value"]).iter().map(|p| self.pr(r, p)).collect())
    }

    fn pr_details(&self, r: &RepoRef, number: u64) -> Result<PrDetails> {
        let base = format!("{}/pullrequests/{number}", self.repo_api(r));
        let v = self.http.get(&format!("{base}?{API}"))?;
        let mut comments = Vec::new();
        if let Ok(t) = self.http.get(&format!("{base}/threads?{API}")) {
            for th in arr(&t["value"]) {
                if b(&th["isDeleted"]) {
                    continue;
                }
                let path = s(&th["threadContext"]["filePath"]);
                for c in arr(&th["comments"]) {
                    if s(&c["commentType"]) != "text" || b(&c["isDeleted"]) {
                        continue;
                    }
                    let mut body = s(&c["content"]);
                    if !path.is_empty() {
                        body = format!("[{path}] {body}");
                    }
                    comments.push(Comment { author: s(&c["author"]["displayName"]), body, created: s(&c["publishedDate"]) });
                }
            }
        }
        comments.sort_by(|a, b| a.created.cmp(&b.created));
        let reviews = arr(&v["reviewers"])
            .iter()
            .map(|x| {
                let vote = x["vote"].as_i64().unwrap_or(0);
                let st = match vote {
                    10 => "approved",
                    5 => "approved with suggestions",
                    -5 => "waiting for author",
                    -10 => "rejected",
                    _ => "no vote",
                };
                (s(&x["displayName"]), st.to_string())
            })
            .collect();
        let mut checks = Vec::new();
        if let Ok(st) = self.http.get(&format!("{base}/statuses?{API}")) {
            for c in arr(&st["value"]) {
                let genre = s(&c["context"]["genre"]);
                let name = s(&c["context"]["name"]);
                let name = if genre.is_empty() { name } else { format!("{genre}/{name}") };
                let status = match s(&c["state"]).as_str() {
                    "succeeded" => "success",
                    "failed" | "error" => "failure",
                    "notApplicable" => "neutral",
                    _ => "pending",
                };
                checks.push(Check { name, status: status.to_string(), url: s(&c["targetUrl"]) });
            }
        }
        let mergeable = match s(&v["mergeStatus"]).as_str() {
            "succeeded" => Some(true),
            "conflicts" | "failure" | "rejectedByPolicy" => Some(false),
            _ => None,
        };
        Ok(PrDetails { pr: self.pr(r, &v), comments, checks, reviews, mergeable, additions: 0, deletions: 0, changed_files: 0 })
    }

    fn create_pr(&self, r: &RepoRef, title: &str, body: &str, source: &str, target: &str, draft: bool) -> Result<PullRequest> {
        let v = self.http.post(
            &format!("{}/pullrequests?{API}", self.repo_api(r)),
            &json!({
                "sourceRefName": format!("refs/heads/{source}"),
                "targetRefName": format!("refs/heads/{target}"),
                "title": title,
                "description": body,
                "isDraft": draft,
            }),
        )?;
        Ok(self.pr(r, &v))
    }

    fn merge_pr(&self, r: &RepoRef, number: u64, method: MergeMethod) -> Result<()> {
        let base = format!("{}/pullrequests/{number}", self.repo_api(r));
        let v = self.http.get(&format!("{base}?{API}"))?;
        let commit = s(&v["lastMergeSourceCommit"]["commitId"]);
        if commit.is_empty() {
            bail!("Azure DevOps has not computed the merge yet — try again in a moment");
        }
        let strategy = match method {
            MergeMethod::Merge => "noFastForward",
            MergeMethod::Squash => "squash",
            MergeMethod::Rebase => "rebase",
        };
        self.http.patch(
            &format!("{base}?{API}"),
            &json!({
                "status": "completed",
                "lastMergeSourceCommit": { "commitId": commit },
                "completionOptions": { "mergeStrategy": strategy },
            }),
        )?;
        Ok(())
    }

    fn comment_pr(&self, r: &RepoRef, number: u64, body: &str) -> Result<()> {
        self.http.post(
            &format!("{}/pullrequests/{number}/threads?{API}", self.repo_api(r)),
            &json!({ "comments": [{ "parentCommentId": 0, "content": body, "commentType": 1 }], "status": 1 }),
        )?;
        Ok(())
    }

    fn approve_pr(&self, r: &RepoRef, number: u64) -> Result<()> {
        let me = self.connection(self.org_of(r))?;
        let id = s(&me["authenticatedUser"]["id"]);
        if id.is_empty() {
            bail!("Could not determine the current Azure DevOps user");
        }
        self.http.put(&format!("{}/pullrequests/{number}/reviewers/{}?{API}", self.repo_api(r), enc(&id)), &json!({ "vote": 10 }))?;
        Ok(())
    }

    fn close_pr(&self, r: &RepoRef, number: u64) -> Result<()> {
        self.http.patch(&format!("{}/pullrequests/{number}?{API}", self.repo_api(r)), &json!({ "status": "abandoned" }))?;
        Ok(())
    }

    fn list_issues(&self, r: &RepoRef) -> Result<Vec<Issue>> {
        let org = self.org_of(r).to_string();
        let wiql = "Select [System.Id] From WorkItems Where [System.TeamProject] = @project \
                    AND [System.State] <> 'Closed' AND [System.State] <> 'Done' AND [System.State] <> 'Removed' \
                    Order By [System.ChangedDate] Desc";
        let res = self.http.post(
            &format!("/{}/{}/_apis/wit/wiql?{API}&$top=200", enc(&org), enc(&r.project)),
            &json!({ "query": wiql }),
        )?;
        let ids: Vec<u64> = arr(&res["workItems"]).iter().map(|w| u(&w["id"])).filter(|i| *i > 0).take(200).collect();
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let fields = [
            "System.Id",
            "System.Title",
            "System.State",
            "System.CreatedBy",
            "System.AssignedTo",
            "System.CreatedDate",
            "System.ChangedDate",
            "System.Description",
            "System.Tags",
            "System.WorkItemType",
            "System.TeamProject",
        ];
        let v = self.http.post(&format!("/{}/_apis/wit/workitemsbatch?{API}", enc(&org)), &json!({ "ids": ids, "fields": fields }))?;
        Ok(arr(&v["value"]).iter().map(|w| self.work_item(&org, &r.project, w)).collect())
    }

    fn create_issue(&self, r: &RepoRef, title: &str, body: &str) -> Result<Issue> {
        let org = self.org_of(r).to_string();
        let patch = json!([
            { "op": "add", "path": "/fields/System.Title", "value": title },
            { "op": "add", "path": "/fields/System.Description", "value": body.replace('\n', "<br>") },
        ]);
        let mut last_err = None;
        for kind in ["Issue", "Task", "Bug"] {
            let path = format!("/{}/{}/_apis/wit/workitems/${kind}?{API}", enc(&org), enc(&r.project));
            match self.http.send_typed("POST", &path, &patch, "application/json-patch+json") {
                Ok(v) => return Ok(self.work_item(&org, &r.project, &v)),
                Err(e) => last_err = Some(e),
            }
        }
        Err(last_err.unwrap_or_else(|| anyhow::anyhow!("Could not create work item")))
    }

    fn comment_issue(&self, r: &RepoRef, issue_id: &str, body: &str) -> Result<()> {
        let id = issue_id.trim_start_matches('#');
        self.http.post(
            &format!("/{}/{}/_apis/wit/workItems/{id}/comments?{API_COMMENTS}", enc(self.org_of(r)), enc(&r.project)),
            &json!({ "text": body }),
        )?;
        Ok(())
    }

    fn issue_comments(&self, r: &RepoRef, issue_id: &str) -> Result<Vec<Comment>> {
        let id = issue_id.trim_start_matches('#');
        let v = self.http.get(&format!("/{}/{}/_apis/wit/workItems/{id}/comments?{API_COMMENTS}", enc(self.org_of(r)), enc(&r.project)))?;
        let mut out: Vec<Comment> = arr(&v["comments"])
            .iter()
            .map(|c| Comment { author: s(&c["createdBy"]["displayName"]), body: strip_html(&s(&c["text"])), created: s(&c["createdDate"]) })
            .collect();
        out.sort_by(|a, b| a.created.cmp(&b.created));
        Ok(out)
    }

    fn add_ssh_key(&self, _title: &str, _public_key: &str) -> Result<()> {
        bail!(
            "Azure DevOps has no public API to add SSH keys. Add it manually: User settings > SSH public keys \
             (https://dev.azure.com/{}/_usersSettings/keys)",
            if self.org.is_empty() { "<organization>" } else { &self.org }
        )
    }

    fn new_pr_url(&self, r: &RepoRef, source: &str, target: &str) -> String {
        format!(
            "{}/_git/{}/pullrequestcreate?{}",
            self.web_base(r),
            enc(&r.name),
            qs(&[("sourceRef", source), ("targetRef", target)])
        )
    }
}
