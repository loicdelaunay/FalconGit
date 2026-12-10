//! Hosting services and issue tracker connectors (token based, no cloud relay).
//!
//! Every provider implements [`Hosting`] (Git hosting: repos, pull requests,
//! issues, forks, SSH keys) and/or [`IssueTracker`]. All calls are blocking
//! and are meant to be executed on background jobs.

pub mod http;
pub mod github;
pub mod gitlab;
pub mod bitbucket;
pub mod azure;
pub mod gitea;
pub mod jira;
pub mod trello;

use crate::settings::{Account, Provider};
use anyhow::Result;

#[derive(Clone, Debug, Default)]
pub struct RemoteRepo {
    /// owner/name (GitLab: full namespace path, Azure: project/repo)
    pub full_name: String,
    pub description: String,
    pub clone_https: String,
    pub clone_ssh: String,
    pub web_url: String,
    pub private: bool,
    pub fork: bool,
    pub default_branch: String,
    pub updated: String,
    pub owner: String,
}

#[derive(Clone, Debug, Default)]
pub struct PullRequest {
    pub number: u64,
    pub title: String,
    pub author: String,
    /// "open", "closed", "merged", "draft"...
    pub state: String,
    pub source_branch: String,
    pub target_branch: String,
    /// clone URL of the source repository when it is a fork
    pub source_clone_url: Option<String>,
    pub web_url: String,
    pub created: String,
    pub updated: String,
    pub draft: bool,
    pub body: String,
    pub comments: u32,
}

#[derive(Clone, Debug, Default)]
pub struct Comment {
    pub author: String,
    pub body: String,
    pub created: String,
}

#[derive(Clone, Debug, Default)]
pub struct Check {
    pub name: String,
    /// "success", "failure", "pending", "neutral", ...
    pub status: String,
    pub url: String,
}

#[derive(Clone, Debug, Default)]
pub struct PrDetails {
    pub pr: PullRequest,
    pub comments: Vec<Comment>,
    pub checks: Vec<Check>,
    /// (reviewer, state)
    pub reviews: Vec<(String, String)>,
    pub mergeable: Option<bool>,
    pub additions: u64,
    pub deletions: u64,
    pub changed_files: u64,
}

#[derive(Clone, Debug, Default)]
pub struct Issue {
    /// "#12", "PROJ-123", Trello card short id...
    pub key: String,
    /// numeric id / internal id used for API calls
    pub id: String,
    pub title: String,
    pub state: String,
    pub author: String,
    pub assignee: String,
    pub web_url: String,
    pub body: String,
    pub labels: Vec<String>,
    pub created: String,
    pub updated: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergeMethod {
    Merge,
    Squash,
    Rebase,
}

/// Identifies a repository on a hosting service, parsed from a remote URL.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RepoRef {
    pub host: String,
    /// owner / namespace / workspace / Bitbucket Server project key / Azure organization
    pub owner: String,
    /// Azure DevOps project (empty for other providers)
    pub project: String,
    pub name: String,
}

impl RepoRef {
    /// "owner/name" (or "org/project/name" for Azure)
    pub fn path(&self) -> String {
        if self.project.is_empty() {
            format!("{}/{}", self.owner, self.name)
        } else {
            format!("{}/{}/{}", self.owner, self.project, self.name)
        }
    }
}

pub trait Hosting: Send + Sync {
    fn current_user(&self) -> Result<String>;
    fn list_repos(&self) -> Result<Vec<RemoteRepo>>;
    fn create_repo(&self, name: &str, description: &str, private: bool) -> Result<RemoteRepo>;
    fn list_forks(&self, r: &RepoRef) -> Result<Vec<RemoteRepo>>;
    fn list_prs(&self, r: &RepoRef) -> Result<Vec<PullRequest>>;
    fn pr_details(&self, r: &RepoRef, number: u64) -> Result<PrDetails>;
    fn create_pr(&self, r: &RepoRef, title: &str, body: &str, source: &str, target: &str, draft: bool) -> Result<PullRequest>;
    fn merge_pr(&self, r: &RepoRef, number: u64, method: MergeMethod) -> Result<()>;
    fn comment_pr(&self, r: &RepoRef, number: u64, body: &str) -> Result<()>;
    fn approve_pr(&self, r: &RepoRef, number: u64) -> Result<()>;
    fn close_pr(&self, r: &RepoRef, number: u64) -> Result<()>;
    fn list_issues(&self, r: &RepoRef) -> Result<Vec<Issue>>;
    fn create_issue(&self, r: &RepoRef, title: &str, body: &str) -> Result<Issue>;
    fn comment_issue(&self, r: &RepoRef, issue_id: &str, body: &str) -> Result<()>;
    fn issue_comments(&self, r: &RepoRef, issue_id: &str) -> Result<Vec<Comment>>;
    fn add_ssh_key(&self, title: &str, public_key: &str) -> Result<()>;
    /// URL of the web page to create a pull request (fallback when API creation is not wanted)
    fn new_pr_url(&self, r: &RepoRef, source: &str, target: &str) -> String;
}

pub trait IssueTracker: Send + Sync {
    fn current_user(&self) -> Result<String>;
    /// projects (Jira) or boards (Trello): (id, display name)
    fn list_projects(&self) -> Result<Vec<(String, String)>>;
    fn list_issues(&self, project: &str) -> Result<Vec<Issue>>;
    fn issue_comments(&self, issue_id: &str) -> Result<Vec<Comment>>;
    fn comment_issue(&self, issue_id: &str, body: &str) -> Result<()>;
    fn create_issue(&self, project: &str, title: &str, body: &str) -> Result<Issue>;
}

pub fn hosting(account: &Account) -> Option<Box<dyn Hosting>> {
    match account.provider {
        Provider::GitHub | Provider::GitHubEnterprise => Some(Box::new(github::GitHub::new(account))),
        Provider::GitLab | Provider::GitLabSelfHosted => Some(Box::new(gitlab::GitLab::new(account))),
        Provider::Bitbucket => Some(Box::new(bitbucket::BitbucketCloud::new(account))),
        Provider::BitbucketServer => Some(Box::new(bitbucket::BitbucketServer::new(account))),
        Provider::AzureDevOps => Some(Box::new(azure::Azure::new(account))),
        Provider::Gitea => Some(Box::new(gitea::Gitea::new(account))),
        Provider::Jira | Provider::Trello => None,
    }
}

pub fn tracker(account: &Account) -> Option<Box<dyn IssueTracker>> {
    match account.provider {
        Provider::Jira => Some(Box::new(jira::Jira::new(account))),
        Provider::Trello => Some(Box::new(trello::Trello::new(account))),
        _ => None,
    }
}

/// Parses a git remote URL (https or ssh / scp-like) into host and path segments.
pub fn parse_remote_url(url: &str) -> Option<(String, Vec<String>)> {
    let url = url.trim();
    let (host, path) = if let Ok(u) = url::Url::parse(url) {
        let host = u.host_str()?.to_string();
        (host, u.path().to_string())
    } else {
        // scp-like: git@host:path
        let rest = url.split_once('@').map(|x| x.1).unwrap_or(url);
        let (h, p) = rest.split_once(':')?;
        (h.to_string(), p.to_string())
    };
    let path = path.trim_matches('/').trim_end_matches(".git").to_string();
    let segs: Vec<String> = path.split('/').filter(|s| !s.is_empty()).map(|s| s.to_string()).collect();
    if segs.is_empty() {
        return None;
    }
    Some((host, segs))
}

/// Finds the account matching a remote URL and builds the [`RepoRef`].
pub fn match_remote(accounts: &[Account], url: &str) -> Option<(usize, RepoRef)> {
    let (host, segs) = parse_remote_url(url)?;
    let host_l = host.to_lowercase();
    for (i, a) in accounts.iter().enumerate() {
        if a.provider.is_issue_tracker_only() {
            continue;
        }
        // host alone: the account may give a port or a sub-path, remote URLs another port (SSH)
        let ah_host = a.host_name();
        let matches = match a.provider {
            Provider::AzureDevOps => {
                host_l == "dev.azure.com" || host_l == "ssh.dev.azure.com" || host_l.ends_with(".visualstudio.com")
            }
            Provider::GitHub => host_l == "github.com" || host_l == "ssh.github.com",
            Provider::GitLab => host_l == "gitlab.com",
            Provider::Bitbucket => host_l == "bitbucket.org",
            _ => host_l == ah_host,
        };
        if !matches {
            continue;
        }
        let r = match a.provider {
            Provider::AzureDevOps => {
                // https://dev.azure.com/{org}/{project}/_git/{repo}
                // git@ssh.dev.azure.com:v3/{org}/{project}/{repo}
                // https://{org}.visualstudio.com/{project}/_git/{repo}
                let s: Vec<&str> = segs.iter().map(|s| s.as_str()).filter(|s| *s != "_git" && *s != "v3").collect();
                if host_l.ends_with(".visualstudio.com") {
                    let org = host_l.trim_end_matches(".visualstudio.com").to_string();
                    if s.len() < 2 {
                        continue;
                    }
                    RepoRef { host: host.clone(), owner: org, project: s[s.len() - 2].to_string(), name: s[s.len() - 1].to_string() }
                } else {
                    if s.len() < 3 {
                        continue;
                    }
                    RepoRef { host: host.clone(), owner: s[0].to_string(), project: s[1].to_string(), name: s[s.len() - 1].to_string() }
                }
            }
            Provider::BitbucketServer => {
                // https://host/scm/{project}/{repo}.git  or ssh://git@host:7999/{project}/{repo}.git
                let s: Vec<&str> = segs.iter().map(|s| s.as_str()).filter(|s| *s != "scm").collect();
                if s.len() < 2 {
                    continue;
                }
                RepoRef { host: host.clone(), owner: s[s.len() - 2].to_string(), project: String::new(), name: s[s.len() - 1].to_string() }
            }
            Provider::GitLab | Provider::GitLabSelfHosted => {
                if segs.len() < 2 {
                    continue;
                }
                RepoRef {
                    host: host.clone(),
                    owner: segs[..segs.len() - 1].join("/"),
                    project: String::new(),
                    name: segs[segs.len() - 1].clone(),
                }
            }
            // last two segments: also skips the sub-path of a server installed under one (Gitea...)
            _ => {
                if segs.len() < 2 {
                    continue;
                }
                RepoRef { host: host.clone(), owner: segs[segs.len() - 2].clone(), project: String::new(), name: segs[segs.len() - 1].clone() }
            }
        };
        return Some((i, r));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acc(p: Provider, host: &str) -> Account {
        Account { provider: p, host: host.into(), ..Default::default() }
    }

    #[test]
    fn parse_urls() {
        let accounts = vec![acc(Provider::GitHub, ""), acc(Provider::AzureDevOps, ""), acc(Provider::GitLabSelfHosted, "git.corp.io")];
        let (i, r) = match_remote(&accounts, "git@github.com:rust-lang/rust.git").unwrap();
        assert_eq!(i, 0);
        assert_eq!(r.path(), "rust-lang/rust");
        let (_, r) = match_remote(&accounts, "https://github.com/a/b").unwrap();
        assert_eq!(r.path(), "a/b");
        let (i, r) = match_remote(&accounts, "https://dev.azure.com/org/proj/_git/repo").unwrap();
        assert_eq!(i, 1);
        assert_eq!(r.path(), "org/proj/repo");
        let (_, r) = match_remote(&accounts, "git@ssh.dev.azure.com:v3/org/proj/repo").unwrap();
        assert_eq!(r.path(), "org/proj/repo");
        let (i, r) = match_remote(&accounts, "https://git.corp.io/group/sub/repo.git").unwrap();
        assert_eq!(i, 2);
        assert_eq!(r.owner, "group/sub");
    }

    #[test]
    fn gitea_remotes() {
        let accounts = vec![acc(Provider::GitHub, ""), acc(Provider::Gitea, "http://git.corp.local:3000"), acc(Provider::Gitea, "https://intranet.corp/gitea")];
        // https with the web port, ssh on another port, scp-like
        for url in ["http://git.corp.local:3000/team/app.git", "ssh://git@git.corp.local:2222/team/app.git", "git@git.corp.local:team/app.git"] {
            let (i, r) = match_remote(&accounts, url).unwrap();
            assert_eq!(i, 1, "{url}");
            assert_eq!(r.path(), "team/app", "{url}");
        }
        // server under a sub-path
        let (i, r) = match_remote(&accounts, "https://intranet.corp/gitea/team/app.git").unwrap();
        assert_eq!(i, 2);
        assert_eq!(r.path(), "team/app");
        assert!(match_remote(&accounts, "https://other.corp/team/app.git").is_none());
    }
}
