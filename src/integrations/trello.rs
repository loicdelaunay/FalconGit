//! Trello (REST v1). `Account.username` = API key, `Account.token` = token.

use super::http::{arr, enc, iso_from_epoch_secs, qs, s, Http};
use super::*;
use crate::settings::Account;
use anyhow::{bail, Result};
use serde_json::Value;
use std::collections::HashMap;

pub struct Trello {
    http: Http,
}

impl Trello {
    pub fn new(account: &Account) -> Self {
        let key = account.username.trim().to_string();
        let http = Http::new("https://api.trello.com/1")
            .secret(&key)
            .secret(&account.token)
            .query_param("key", &key)
            .query_param("token", &account.token);
        Self { http }
    }

    fn lists(&self, board: &str) -> Result<Vec<(String, String)>> {
        let v = self.http.get(&format!("/boards/{}/lists?filter=open&fields=name", enc(board)))?;
        Ok(arr(&v).iter().map(|l| (s(&l["id"]), s(&l["name"]))).collect())
    }
}

/// Trello object ids start with an 8 hex digit creation timestamp.
fn created_from_id(id: &str) -> String {
    id.get(..8).and_then(|h| i64::from_str_radix(h, 16).ok()).map(iso_from_epoch_secs).unwrap_or_default()
}

fn card(v: &Value, lists: &HashMap<String, String>, members: &HashMap<String, String>) -> Issue {
    let id = s(&v["id"]);
    let url = if v["shortUrl"].is_string() { s(&v["shortUrl"]) } else { s(&v["url"]) };
    Issue {
        key: format!("#{}", s(&v["idShort"])),
        created: created_from_id(&id),
        id,
        title: s(&v["name"]),
        state: lists.get(&s(&v["idList"])).cloned().unwrap_or_default(),
        author: String::new(),
        assignee: arr(&v["idMembers"]).iter().filter_map(|m| members.get(&s(m)).cloned()).collect::<Vec<_>>().join(", "),
        web_url: url,
        body: s(&v["desc"]),
        labels: arr(&v["labels"])
            .iter()
            .map(|l| if s(&l["name"]).is_empty() { s(&l["color"]) } else { s(&l["name"]) })
            .filter(|l| !l.is_empty())
            .collect(),
        updated: s(&v["dateLastActivity"]),
    }
}

impl IssueTracker for Trello {
    fn current_user(&self) -> Result<String> {
        let v = self.http.get("/members/me?fields=fullName,username")?;
        Ok(if s(&v["fullName"]).is_empty() { s(&v["username"]) } else { s(&v["fullName"]) })
    }

    fn list_projects(&self) -> Result<Vec<(String, String)>> {
        let v = self.http.get("/members/me/boards?filter=open&fields=name")?;
        Ok(arr(&v).iter().map(|b| (s(&b["id"]), s(&b["name"]))).collect())
    }

    fn list_issues(&self, project: &str) -> Result<Vec<Issue>> {
        if project.trim().is_empty() {
            bail!("Select a Trello board first");
        }
        let lists: HashMap<String, String> = self.lists(project)?.into_iter().collect();
        let members: HashMap<String, String> = self
            .http
            .get(&format!("/boards/{}/members?fields=fullName,username", enc(project)))
            .map(|v| {
                arr(&v)
                    .iter()
                    .map(|m| (s(&m["id"]), if s(&m["fullName"]).is_empty() { s(&m["username"]) } else { s(&m["fullName"]) }))
                    .collect()
            })
            .unwrap_or_default();
        let v = self.http.get(&format!(
            "/boards/{}/cards?filter=open&fields=name,idShort,shortUrl,url,desc,labels,idList,dateLastActivity,idMembers",
            enc(project)
        ))?;
        let mut cards: Vec<Issue> = arr(&v).iter().map(|c| card(c, &lists, &members)).collect();
        cards.sort_by(|a, b| b.updated.cmp(&a.updated));
        Ok(cards)
    }

    fn issue_comments(&self, issue_id: &str) -> Result<Vec<Comment>> {
        let v = self.http.get(&format!("/cards/{}/actions?filter=commentCard&limit=200", enc(issue_id)))?;
        let mut out: Vec<Comment> = arr(&v)
            .iter()
            .map(|a| Comment { author: s(&a["memberCreator"]["fullName"]), body: s(&a["data"]["text"]), created: s(&a["date"]) })
            .collect();
        out.sort_by(|a, b| a.created.cmp(&b.created));
        Ok(out)
    }

    fn comment_issue(&self, issue_id: &str, body: &str) -> Result<()> {
        self.http.post_empty(&format!("/cards/{}/actions/comments?{}", enc(issue_id), qs(&[("text", body)])))?;
        Ok(())
    }

    fn create_issue(&self, project: &str, title: &str, body: &str) -> Result<Issue> {
        let lists = self.lists(project)?;
        let Some((list_id, _)) = lists.first() else {
            bail!("The Trello board has no open list to add the card to");
        };
        let v = self.http.post_empty(&format!("/cards?{}", qs(&[("idList", list_id), ("name", title), ("desc", body)])))?;
        let lists_map: HashMap<String, String> = lists.into_iter().collect();
        Ok(card(&v, &lists_map, &HashMap::new()))
    }
}
