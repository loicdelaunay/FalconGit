//! Jira Cloud / Server / Data Center (REST api/2).

use super::http::{arr, enc, qs, s, status_of, Http};
use super::*;
use crate::settings::Account;
use anyhow::Result;
use serde_json::{json, Value};

const FIELDS: &str = "summary,status,reporter,assignee,description,labels,created,updated";

pub struct Jira {
    http: Http,
    base: String,
}

impl Jira {
    pub fn new(account: &Account) -> Self {
        let raw = account.host.trim();
        let scheme = if raw.starts_with("http://") { "http" } else { "https" };
        let base = format!("{scheme}://{}", account.effective_host());
        let http = Http::new(&format!("{base}/rest/api/2")).insecure_tls(account.insecure_tls);
        let http = if account.username.trim().is_empty() {
            http.bearer(&account.token)
        } else {
            http.basic(account.username.trim(), &account.token)
        };
        Self { http, base }
    }

    fn issue(&self, v: &Value) -> Issue {
        let f = &v["fields"];
        let key = s(&v["key"]);
        Issue {
            web_url: format!("{}/browse/{key}", self.base),
            key,
            id: s(&v["id"]),
            title: s(&f["summary"]),
            state: s(&f["status"]["name"]),
            author: s(&f["reporter"]["displayName"]),
            assignee: s(&f["assignee"]["displayName"]),
            body: description(&f["description"]),
            labels: arr(&f["labels"]).iter().map(s).collect(),
            created: s(&f["created"]),
            updated: s(&f["updated"]),
        }
    }
}

/// api/2 returns wiki text; tolerate Atlassian Document Format objects too.
fn description(v: &Value) -> String {
    match v {
        Value::String(x) => x.clone(),
        Value::Object(_) => {
            let mut out = String::new();
            adf_text(v, &mut out);
            out.trim().to_string()
        }
        _ => String::new(),
    }
}

fn adf_text(v: &Value, out: &mut String) {
    if let Some(t) = v["text"].as_str() {
        out.push_str(t);
    }
    for c in arr(&v["content"]) {
        adf_text(c, out);
    }
    if matches!(v["type"].as_str(), Some("paragraph") | Some("heading") | Some("listItem")) {
        out.push('\n');
    }
}

impl IssueTracker for Jira {
    fn current_user(&self) -> Result<String> {
        let v = self.http.get("/myself")?;
        Ok(if v["displayName"].is_string() { s(&v["displayName"]) } else { s(&v["name"]) })
    }

    fn list_projects(&self) -> Result<Vec<(String, String)>> {
        let v = self.http.get("/project")?;
        Ok(arr(&v).iter().map(|p| (s(&p["key"]), format!("{} — {}", s(&p["key"]), s(&p["name"])))).collect())
    }

    fn list_issues(&self, project: &str) -> Result<Vec<Issue>> {
        let jql = if project.trim().is_empty() {
            "assignee = currentUser() AND statusCategory != Done ORDER BY updated DESC".to_string()
        } else {
            format!("project = \"{}\" AND statusCategory != Done ORDER BY updated DESC", project.replace('"', "\\\""))
        };
        let query = qs(&[("jql", &jql), ("maxResults", "100"), ("fields", FIELDS)]);
        let v = match self.http.get(&format!("/search?{query}")) {
            Ok(v) => v,
            // Jira Cloud retired /search in favour of /search/jql
            Err(e) if matches!(status_of(&e), Some(410) | Some(404)) => self.http.get(&format!("/search/jql?{query}"))?,
            Err(e) => return Err(e),
        };
        Ok(arr(&v["issues"]).iter().map(|i| self.issue(i)).collect())
    }

    fn issue_comments(&self, issue_id: &str) -> Result<Vec<Comment>> {
        let v = self.http.get(&format!("/issue/{}/comment?maxResults=200", enc(issue_id)))?;
        Ok(arr(&v["comments"])
            .iter()
            .map(|c| Comment { author: s(&c["author"]["displayName"]), body: description(&c["body"]), created: s(&c["created"]) })
            .collect())
    }

    fn comment_issue(&self, issue_id: &str, body: &str) -> Result<()> {
        self.http.post(&format!("/issue/{}/comment", enc(issue_id)), &json!({ "body": body }))?;
        Ok(())
    }

    fn create_issue(&self, project: &str, title: &str, body: &str) -> Result<Issue> {
        let v = self.http.post(
            "/issue",
            &json!({ "fields": {
                "project": { "key": project },
                "summary": title,
                "description": body,
                "issuetype": { "name": "Task" },
            }}),
        )?;
        let key = s(&v["key"]);
        // fetch the full issue for a complete record; fall back to the creation response
        match self.http.get(&format!("/issue/{}?fields={FIELDS}", enc(&key))) {
            Ok(full) => Ok(self.issue(&full)),
            Err(_) => Ok(Issue {
                web_url: format!("{}/browse/{key}", self.base),
                key,
                id: s(&v["id"]),
                title: title.to_string(),
                body: body.to_string(),
                ..Default::default()
            }),
        }
    }
}
