//! Persistent user settings (JSON in the platform config directory).

use crate::git::remote::{HostCredential, NetConfig};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ThemeChoice {
    #[default]
    Dark,
    Light,
    System,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum DiffMode {
    #[default]
    Hunk,
    Inline,
    Split,
}

/// How two versions of an image (or video frame) are shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum MediaCompare {
    #[default]
    SideBySide,
    Swipe,
    Onion,
    Difference,
}

/// Background behind images (shows through transparent pixels).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum MediaBackdrop {
    #[default]
    Checker,
    Dark,
    Light,
}

/// Glyph outline grid-fitting.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Hinting {
    /// smooth, unhinted outlines (closest to macOS)
    Off,
    /// vertical snapping only, keeps the font's proportions
    Light,
    /// default egui hinting
    #[default]
    Normal,
    /// also snaps horizontally: crispest stems on low-DPI screens
    Full,
}

/// How glyph coverage is turned into opacity (perceived text weight / contrast).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum TextContrast {
    /// best default for the current theme
    #[default]
    Auto,
    /// thin, raw coverage
    Thin,
    /// heavier, sharper edges
    Bold,
    /// custom gamma (see `RenderSettings::text_gamma`)
    Custom,
}

/// Who rasterises the glyphs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum TextEngine {
    /// egui's own rasteriser (all platforms)
    #[default]
    Egui,
    /// Windows: DirectWrite, GDI-style (whole-pixel sizes and advances, full grid fitting)
    DirectWriteSharp,
    /// Windows: DirectWrite, natural (symmetric) rendering like modern Windows apps
    DirectWriteNatural,
}

impl TextEngine {
    pub fn is_native(self) -> bool {
        cfg!(windows) && self != TextEngine::Egui
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum GpuPreference {
    /// let the system / driver decide
    #[default]
    Auto,
    /// the discrete / most powerful GPU
    HighPerformance,
    /// the integrated / most efficient GPU
    PowerSaving,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum HwAccel {
    #[default]
    Preferred,
    Required,
    Off,
}

/// Font and rendering options (Preferences → Fonts & rendering).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct RenderSettings {
    /// interface font family; empty = built-in Google Sans Flex
    pub ui_font: String,
    /// code font family (diffs, blame, editor, terminal); empty = built-in Hack
    pub mono_font: String,
    /// use the medium weight for normal interface text
    pub ui_medium: bool,
    /// Windows: render text with DirectWrite instead of egui
    pub text_engine: TextEngine,
    pub hinting: Hinting,
    /// render glyphs at fractional pixel positions (even spacing, softer text)
    pub subpixel_positioning: bool,
    pub contrast: TextContrast,
    /// gamma used with `TextContrast::Custom` (< 1 = bolder, > 1 = thinner)
    pub text_gamma: f32,
    /// snap text to whole pixels
    pub snap_text: bool,
    /// anti-alias the edges of shapes (feathering)
    pub antialiasing: bool,
    /// width of the anti-aliased edge, in physical pixels
    pub aa_width: f32,
    /// snap lines and rectangles to the pixel grid (crisper 1 px borders)
    pub snap_shapes: bool,
    /// GPU multisampling (0, 2, 4, 8) - applied at next start
    pub msaa: u16,
    /// wait for the screen refresh before presenting - applied at next start
    pub vsync: bool,
    /// dithering against colour banding - applied at next start
    pub dithering: bool,
    /// GPU acceleration - applied at next start
    pub hw_accel: HwAccel,
    /// graphics card to render with - applied at next start
    pub gpu: GpuPreference,
}

impl Default for RenderSettings {
    fn default() -> Self {
        Self {
            ui_font: String::new(),
            mono_font: String::new(),
            ui_medium: false,
            text_engine: TextEngine::Egui,
            hinting: Hinting::Normal,
            subpixel_positioning: false,
            contrast: TextContrast::Auto,
            text_gamma: 0.8,
            snap_text: true,
            antialiasing: true,
            aa_width: 1.0,
            snap_shapes: true,
            msaa: 0,
            vsync: true,
            dithering: true,
            hw_accel: HwAccel::Preferred,
            gpu: GpuPreference::Auto,
        }
    }
}

impl RenderSettings {
    /// Options that need a restart (window / GPU context creation).
    pub fn startup_key(&self) -> (u16, bool, bool, HwAccel, GpuPreference) {
        (self.msaa, self.vsync, self.dithering, self.hw_accel, self.gpu)
    }
    /// Options that need the fonts to be reinstalled.
    pub fn fonts_key(&self) -> (String, String, bool, Hinting, TextEngine) {
        (self.ui_font.clone(), self.mono_font.clone(), self.ui_medium, self.hinting, self.text_engine)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum DateStyle {
    #[default]
    Relative,
    Absolute,
    Iso,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct Profile {
    pub name: String,
    pub author_name: String,
    pub author_email: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SshSettings {
    pub use_agent: bool,
    pub private_key: String,
    pub public_key: String,
}

impl Default for SshSettings {
    fn default() -> Self {
        Self { use_agent: true, private_key: String::new(), public_key: String::new() }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct SigningSettings {
    pub enabled: bool,
    /// "openpgp" or "ssh"
    pub format: String,
    pub program: String,
    pub key: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Hash)]
pub enum Provider {
    GitHub,
    GitHubEnterprise,
    GitLab,
    GitLabSelfHosted,
    Bitbucket,
    BitbucketServer,
    AzureDevOps,
    Jira,
    Trello,
    /// Gitea and Forgejo (self-hosted or Codeberg)
    Gitea,
}

impl Provider {
    pub const ALL: [Provider; 10] = [
        Provider::GitHub,
        Provider::GitHubEnterprise,
        Provider::GitLab,
        Provider::GitLabSelfHosted,
        Provider::Bitbucket,
        Provider::BitbucketServer,
        Provider::Gitea,
        Provider::AzureDevOps,
        Provider::Jira,
        Provider::Trello,
    ];
    pub fn label(&self) -> &'static str {
        match self {
            Provider::GitHub => "GitHub",
            Provider::GitHubEnterprise => "GitHub Enterprise",
            Provider::GitLab => "GitLab",
            Provider::GitLabSelfHosted => "GitLab Self-Managed",
            Provider::Bitbucket => "Bitbucket",
            Provider::BitbucketServer => "Bitbucket Server / Data Center",
            Provider::AzureDevOps => "Azure DevOps",
            Provider::Jira => "Jira",
            Provider::Trello => "Trello",
            Provider::Gitea => "Gitea / Forgejo",
        }
    }
    pub fn needs_host(&self) -> bool {
        matches!(
            self,
            Provider::GitHubEnterprise | Provider::GitLabSelfHosted | Provider::BitbucketServer | Provider::Jira | Provider::Gitea
        )
    }
    pub fn default_host(&self) -> &'static str {
        match self {
            Provider::GitHub => "github.com",
            Provider::GitLab => "gitlab.com",
            Provider::Bitbucket => "bitbucket.org",
            Provider::AzureDevOps => "dev.azure.com",
            Provider::Trello => "trello.com",
            _ => "",
        }
    }
    pub fn is_issue_tracker_only(&self) -> bool {
        matches!(self, Provider::Jira | Provider::Trello)
    }
    pub fn token_help(&self) -> &'static str {
        match self {
            Provider::GitHub | Provider::GitHubEnterprise => {
                "Personal access token (classic) with scopes: repo, read:org, admin:public_key, workflow"
            }
            Provider::GitLab | Provider::GitLabSelfHosted => "Personal access token with scopes: api, read_user, write_repository",
            Provider::Bitbucket => "Username + App password / API token (Repositories, Pull requests, Issues, Account: read/write)",
            Provider::BitbucketServer => "HTTP access token (project/repository read & write)",
            Provider::AzureDevOps => "Organization name + Personal access token (Code: read & write, Work items: read & write)",
            Provider::Jira => "Jira Cloud: e-mail + API token. Jira Server/DC: leave e-mail empty and use a personal access token",
            Provider::Trello => "API key (in 'Username') + token",
            Provider::Gitea => {
                "Access token (Settings > Applications) with read & write on repository, issue and user. \
                 Host: server address, with its port or sub-path if any (http:// for a server without HTTPS)"
            }
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Account {
    pub provider: Provider,
    /// host or base URL (e.g. github.mycorp.com, https://jira.mycorp.com)
    pub host: String,
    /// username / e-mail / organization depending on the provider
    pub username: String,
    pub token: String,
    /// display name returned by the provider after connecting
    pub display_name: String,
    /// accept any TLS certificate for this server (self-signed, authority not installed)
    pub insecure_tls: bool,
}

impl Default for Account {
    fn default() -> Self {
        Self {
            provider: Provider::GitHub,
            host: String::new(),
            username: String::new(),
            token: String::new(),
            display_name: String::new(),
            insecure_tls: false,
        }
    }
}

impl Account {
    pub fn effective_host(&self) -> String {
        if self.host.trim().is_empty() {
            self.provider.default_host().to_string()
        } else {
            self.host
                .trim()
                .trim_start_matches("https://")
                .trim_start_matches("http://")
                .trim_end_matches('/')
                .to_string()
        }
    }

    /// Server address with its scheme: https unless the host was entered with http://.
    pub fn base_url(&self) -> String {
        let scheme = if self.host.trim().starts_with("http://") { "http" } else { "https" };
        format!("{scheme}://{}", self.effective_host())
    }

    /// Host name alone (no port, no sub-path), as found in remote URLs.
    pub fn host_name(&self) -> String {
        let h = self.effective_host();
        let h = h.split('/').next().unwrap_or_default();
        h.split(':').next().unwrap_or_default().to_lowercase()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct RepoSettings {
    pub hidden_refs: Vec<String>,
    pub solo_refs: Vec<String>,
    pub profile: Option<usize>,
    pub issue_account: Option<usize>,
    pub jira_project: String,
    pub trello_board: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ColumnSettings {
    pub refs_width: f32,
    pub graph_width: f32,
    pub author_width: f32,
    pub date_width: f32,
    pub sha_width: f32,
    pub show_refs: bool,
    pub show_graph: bool,
    pub show_author: bool,
    pub show_date: bool,
    pub show_sha: bool,
}

impl Default for ColumnSettings {
    fn default() -> Self {
        Self {
            refs_width: 190.0,
            graph_width: 160.0,
            author_width: 130.0,
            date_width: 120.0,
            sha_width: 70.0,
            show_refs: true,
            show_graph: true,
            show_author: true,
            show_date: true,
            show_sha: false,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub theme: ThemeChoice,
    pub zoom: f32,
    pub recent_repos: Vec<String>,
    pub open_tabs: Vec<String>,
    pub active_tab: usize,
    pub default_clone_dir: String,
    pub auto_fetch_minutes: u32,
    pub prune_on_fetch: bool,
    pub max_commits: usize,
    pub show_remote_branches: bool,
    pub show_tags: bool,
    pub show_stashes: bool,
    pub date_style: DateStyle,
    pub diff_mode: DiffMode,
    pub diff_context: u32,
    pub tab_size: usize,
    pub word_wrap: bool,
    pub show_avatars: bool,
    /// download author pictures from Gravatar / GitHub
    pub gravatar: bool,
    pub profiles: Vec<Profile>,
    pub active_profile: usize,
    pub ssh: SshSettings,
    pub use_system_git: bool,
    pub signing: SigningSettings,
    pub external_editor: String,
    pub external_diff: String,
    pub external_merge: String,
    pub terminal_command: String,
    pub columns: ColumnSettings,
    pub accounts: Vec<Account>,
    pub saved_credentials: Vec<SavedCredential>,
    pub per_repo: HashMap<String, RepoSettings>,
    pub sidebar_open: bool,
    pub sidebar_collapsed: bool,
    /// file lists shown as a tree (commit details and staging area)
    pub file_tree_view: bool,
    /// hide whitespace / line-ending / mode-only changes (file lists) and ignore whitespace in diffs
    pub ignore_whitespace: bool,
    /// split diff: scrolling one side horizontally scrolls the other one too
    pub split_scroll_linked: bool,
    /// push the branch right after a commit (toggle in the commit panel)
    pub push_after_commit: bool,
    /// image / video comparison: view, background, changed areas outlined, tolerance (0-255)
    pub media_compare: MediaCompare,
    pub media_backdrop: MediaBackdrop,
    pub media_highlight: bool,
    pub media_tolerance: u8,
    /// ffmpeg used to compare videos (empty: found on the PATH)
    pub ffmpeg_path: String,
    pub render: RenderSettings,
    pub view_all_files: bool,
    pub detail_open: bool,
    pub commit_summary_limit: usize,
    pub confirm_dangerous: bool,
    pub stash_include_untracked: bool,
    pub auto_stash_on_checkout: bool,
    pub watch_filesystem: bool,
    pub terminal_shell: String,
    pub check_updates: bool,
    pub skipped_version: String,
    /// FalconGit wrote the Windows per-app GPU preference of its executable
    pub gpu_pref_written: bool,
    /// GitHub token used to read releases of a private repository
    pub update_token: String,
    /// MCP server (`FalconGit --mcp`): allow commits, branches, merges...
    pub mcp_allow_write: bool,
    /// MCP server: allow fetch / pull / push
    pub mcp_allow_network: bool,
    /// MCP server: allow discard, hard reset, force push, deletions
    pub mcp_allow_destructive: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct SavedCredential {
    pub host: String,
    pub username: String,
    pub password: String,
}

impl Default for Settings {
    fn default() -> Self {
        let clone_dir = crate::git::remote::home_dir().join("Documents").join("GitHub");
        Self {
            theme: ThemeChoice::Dark,
            zoom: 1.0,
            recent_repos: Vec::new(),
            open_tabs: Vec::new(),
            active_tab: 0,
            default_clone_dir: clone_dir.to_string_lossy().replace('\\', "/"),
            auto_fetch_minutes: 1,
            prune_on_fetch: false,
            max_commits: 20_000,
            show_remote_branches: true,
            show_tags: true,
            show_stashes: true,
            date_style: DateStyle::Relative,
            diff_mode: DiffMode::Hunk,
            diff_context: 3,
            tab_size: 4,
            word_wrap: false,
            show_avatars: true,
            gravatar: true,
            profiles: vec![Profile { name: "Default".into(), ..Default::default() }],
            active_profile: 0,
            ssh: SshSettings::default(),
            use_system_git: false,
            signing: SigningSettings { format: "openpgp".into(), ..Default::default() },
            external_editor: String::new(),
            external_diff: String::new(),
            external_merge: String::new(),
            terminal_command: String::new(),
            columns: ColumnSettings::default(),
            accounts: Vec::new(),
            saved_credentials: Vec::new(),
            per_repo: HashMap::new(),
            sidebar_open: true,
            sidebar_collapsed: false,
            file_tree_view: true,
            ignore_whitespace: false,
            split_scroll_linked: true,
            media_compare: MediaCompare::SideBySide,
            media_backdrop: MediaBackdrop::Checker,
            media_highlight: true,
            media_tolerance: 8,
            ffmpeg_path: String::new(),
            push_after_commit: false,
            render: RenderSettings::default(),
            view_all_files: false,
            detail_open: true,
            commit_summary_limit: 72,
            confirm_dangerous: true,
            stash_include_untracked: true,
            auto_stash_on_checkout: false,
            watch_filesystem: true,
            terminal_shell: String::new(),
            check_updates: true,
            skipped_version: String::new(),
            gpu_pref_written: false,
            update_token: String::new(),
            mcp_allow_write: true,
            mcp_allow_network: true,
            mcp_allow_destructive: false,
        }
    }
}

pub fn config_dir() -> PathBuf {
    directories::ProjectDirs::from("dev", "FalconGit", "FalconGit")
        .map(|d| d.config_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from(".falcongit"))
}

/// What could not be read from the settings file, to tell the user at start.
pub static LOAD_WARNING: parking_lot::Mutex<Option<String>> = parking_lot::Mutex::new(None);

/// Reads the settings, keeping everything readable: a value unknown to this version (written
/// by a newer one) only resets its own entry, not the accounts, tabs and the rest. The second
/// value lists the entries lost (empty: the whole file), None when all was read.
fn parse_settings(s: &str) -> (Settings, Option<Vec<String>>) {
    use serde_json::Value;
    if let Ok(st) = serde_json::from_str(s) {
        return (st, None);
    }
    let Ok(Value::Object(all)) = serde_json::from_str::<Value>(s) else { return (Settings::default(), Some(Vec::new())) };
    let reads = |key: &str, v: Value| serde_json::from_value::<Settings>(Value::Object([(key.to_string(), v)].into_iter().collect())).is_ok();
    let mut good = serde_json::Map::new();
    let mut lost = Vec::new();
    for (key, v) in all {
        if reads(&key, v.clone()) {
            good.insert(key, v);
            continue;
        }
        lost.push(key.clone());
        // a list (accounts, profiles...) only loses its unreadable items
        if let Value::Array(items) = v {
            let items: Vec<Value> = items.into_iter().filter(|i| reads(&key, Value::Array(vec![i.clone()]))).collect();
            good.insert(key, Value::Array(items));
        }
    }
    (serde_json::from_value(Value::Object(good)).unwrap_or_default(), Some(lost))
}

fn settings_path() -> PathBuf {
    config_dir().join("settings.json")
}

impl Settings {
    pub fn load() -> Self {
        let p = settings_path();
        match std::fs::read_to_string(&p) {
            Ok(s) => {
                let (mut st, lost) = parse_settings(&s);
                if let Some(lost) = lost {
                    // never overwrite what could not be read: the next save would erase it
                    let copy = p.with_file_name("settings.unreadable.json");
                    let kept = std::fs::copy(&p, &copy).is_ok();
                    let what = if lost.is_empty() { "settings.json could not be read: default settings are used.".to_string() } else { format!("Some settings could not be read and were reset: {}.", lost.join(", ")) };
                    let note = if kept { format!("{what} The original file is kept as {}", copy.display()) } else { what };
                    *LOAD_WARNING.lock() = Some(note);
                }
                crate::secrets::decrypt_settings(&mut st);
                if st.profiles.is_empty() {
                    st.profiles.push(Profile { name: "Default".into(), ..Default::default() });
                }
                st.zoom = st.zoom.clamp(0.5, 3.0);
                st.render.aa_width = st.render.aa_width.clamp(0.25, 3.0);
                st.render.text_gamma = st.render.text_gamma.clamp(0.2, 3.0);
                if ![0, 2, 4, 8].contains(&st.render.msaa) {
                    st.render.msaa = 0;
                }
                st
            }
            Err(_) => Settings::default(),
        }
    }

    pub fn save(&self) {
        let dir = config_dir();
        let _ = std::fs::create_dir_all(&dir);
        let mut copy = self.clone();
        crate::secrets::encrypt_settings(&mut copy);
        if let Ok(s) = serde_json::to_string_pretty(&copy) {
            let p = settings_path();
            let tmp = p.with_extension("json.tmp");
            if std::fs::write(&tmp, s).is_ok() {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
                }
                let _ = std::fs::rename(&tmp, &p);
            }
        }
    }

    pub fn add_recent(&mut self, path: &str) {
        self.recent_repos.retain(|p| p != path);
        self.recent_repos.insert(0, path.to_string());
        self.recent_repos.truncate(30);
    }

    pub fn repo(&mut self, path: &str) -> &mut RepoSettings {
        self.per_repo.entry(path.to_string()).or_default()
    }

    pub fn identity_for(&self, path: &str) -> Option<(String, String)> {
        let idx = self.per_repo.get(path).and_then(|r| r.profile).unwrap_or(self.active_profile);
        let p = self.profiles.get(idx)?;
        if p.author_name.trim().is_empty() || p.author_email.trim().is_empty() {
            None
        } else {
            Some((p.author_name.clone(), p.author_email.clone()))
        }
    }

    pub fn net_config(&self) -> NetConfig {
        let mut credentials = Vec::new();
        for c in &self.saved_credentials {
            credentials.push(HostCredential { host: c.host.clone(), username: c.username.clone(), secret: c.password.clone() });
        }
        for a in &self.accounts {
            if a.token.is_empty() {
                continue;
            }
            let host = a.host_name();
            let username = match a.provider {
                Provider::GitHub | Provider::GitHubEnterprise => "x-access-token".to_string(),
                Provider::GitLab | Provider::GitLabSelfHosted => "oauth2".to_string(),
                Provider::Bitbucket => {
                    if a.username.is_empty() { "x-token-auth".to_string() } else { a.username.clone() }
                }
                Provider::BitbucketServer => a.username.clone(),
                Provider::AzureDevOps => "pat".to_string(),
                // Gitea ignores the user name when the password is an access token
                Provider::Gitea => {
                    if a.display_name.is_empty() { "oauth2".to_string() } else { a.display_name.clone() }
                }
                _ => continue,
            };
            credentials.push(HostCredential { host: host.clone(), username, secret: a.token.clone() });
            if a.provider == Provider::AzureDevOps {
                credentials.push(HostCredential { host: "ssh.dev.azure.com".into(), username: "pat".into(), secret: a.token.clone() });
            }
        }
        NetConfig {
            ssh_private_key: self.ssh.private_key.clone(),
            ssh_public_key: self.ssh.public_key.clone(),
            use_agent: self.ssh.use_agent,
            use_system_git: self.use_system_git,
            credentials,
            interactive: true,
            insecure_hosts: self.accounts.iter().filter(|a| a.insecure_tls).map(|a| a.host_name()).collect(),
        }
    }

    /// Token used by the updater: dedicated token, else the github.com integration token.
    pub fn update_token(&self) -> Option<String> {
        if !self.update_token.trim().is_empty() {
            return Some(self.update_token.trim().to_string());
        }
        self.accounts
            .iter()
            .find(|a| a.provider == Provider::GitHub && !a.token.is_empty())
            .map(|a| a.token.clone())
    }

    pub fn sign_config(&self) -> Option<crate::git::ops::SignConfig> {
        if !self.signing.enabled {
            return None;
        }
        Some(crate::git::ops::SignConfig {
            format: if self.signing.format.is_empty() { "openpgp".into() } else { self.signing.format.clone() },
            program: self.signing.program.clone(),
            key: self.signing.key.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unreadable_values_do_not_reset_everything() {
        let mut st = Settings { open_tabs: vec!["/a".into(), "/b".into()], ..Default::default() };
        st.accounts.push(Account { provider: Provider::GitHub, token: "t1".into(), ..Default::default() });
        st.accounts.push(Account { provider: Provider::Gitea, token: "t2".into(), ..Default::default() });
        let good = serde_json::to_string(&st).unwrap();
        let (back, lost) = parse_settings(&good);
        assert!(back == st && lost.is_none());

        // a provider and a mode written by a newer version
        let newer = good.replace("\"Gitea\"", "\"SomethingNew\"").replace("\"SideBySide\"", "\"Hologram\"");
        assert_ne!(newer, good);
        let (back, lost) = parse_settings(&newer);
        assert_eq!(back.open_tabs, st.open_tabs);
        assert_eq!(back.accounts.len(), 1);
        assert_eq!(back.accounts[0].token, "t1");
        let mut lost = lost.unwrap();
        lost.sort();
        assert_eq!(lost, ["accounts", "media_compare"]);

        // truncated file: defaults, and the loss is reported
        let (back, lost) = parse_settings(&good[..good.len() / 2]);
        assert!(back == Settings::default());
        assert_eq!(lost, Some(Vec::new()));
    }
}
