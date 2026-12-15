pub mod blame_view;
pub mod detail;
pub mod dialogs;
pub mod diff_view;
pub mod editor;
pub mod graph_view;
pub mod integrations_ui;
pub mod media_view;
pub mod menus;
pub mod merge_tool;
pub mod palette;
pub mod prefs;
pub mod rebase_view;
pub mod shell;
pub mod sidebar;
pub mod terminal;
pub mod toolbar;
pub mod update_ui;
pub mod welcome;
pub mod widgets;

use crate::app::{Action, Toasts};
use crate::jobs::Jobs;
use crate::settings::Settings;
use crate::theme::Palette;

/// Everything a view needs besides its own tab.
pub struct Ctx<'a> {
    pub settings: &'a mut Settings,
    pub jobs: &'a Jobs,
    pub toasts: &'a mut Toasts,
    pub actions: &'a mut Vec<Action>,
    pub pal: Palette,
    pub git_cli: bool,
    pub integ: &'a mut integrations_ui::GlobalIntegrations,
    /// a global modal (palette, preferences, auth prompt) is open
    pub modal_open: bool,
}
