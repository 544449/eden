//! The shot pages that need the live host.

use eden_ui::game::{Resources, Tree};

use super::HudHost;

/// The faction donation page's shot page.
pub const FACTION_SHOT_PAGE: &str = "hud_faction_donate";

impl HudHost {
    /// The Game view's label shot page asked.
    pub const fn want_game_label_shot(&mut self) {
        self.game_label.want_shot();
    }

    /// The cipher window's shot page (`book::CIPHER_SHOT_PAGE`).
    pub fn open_cipher_shot(&mut self, tree: &mut Tree) {
        self.book.open_cipher_shot(tree);
    }

    /// The cipher window's shot page laid out (each frame).
    pub fn cipher_layout_shot(&mut self, tree: &mut Tree, res: &mut Resources) {
        self.book.layout_shot(tree, res);
    }

    /// The reward screen's shot page asked.
    pub const fn want_reward_screen_shot(&mut self) {
        self.reward_screen.want_shot();
    }

    /// The reward screen's shot page laid out (each frame).
    pub fn reward_screen_layout_shot(&self, tree: &mut Tree, res: &mut Resources) {
        self.reward_screen.layout_shot(tree, res);
    }

    /// The Hint window's shot page asked.
    pub const fn want_hint_shot(&mut self) {
        self.hints.want_shot();
    }

    /// Whether the Hint window's shot page is shown.
    pub const fn hints_shot(&self) -> bool {
        self.hints.is_shot()
    }

    /// The skill tome's shot page asked.
    pub const fn want_skill_tome_shot(&mut self) {
        self.skill_tome.want_shot();
    }

    /// The Signet of Capture dialog's shot page asked.
    pub const fn want_skill_capture_shot(&mut self) {
        self.skill_capture.want_shot();
    }

    /// The NPC dialog's skill option hover shot page (`npc`).
    pub fn want_skill_hover_shot(&mut self) {
        self.npc.want_skill_hover_shot();
    }

    /// The skill place dialog's shot page: an invented offer (`npc`).
    pub const fn want_skill_place_shot(&mut self) {
        self.npc.want_place_shot();
    }

    /// The faction donation page's shot page asked.
    pub const fn want_faction_shot(&mut self) {
        self.faction_shot = true;
    }

    /// The shot pages filled by `shot_names` closed (a page's end): the
    /// game label, the reward screen, the hint, the skill tome, the
    /// capture, place and NPC dialogs, the faction page.
    pub fn close_named_shots(&mut self, tree: &mut Tree) {
        self.game_label.close_shot(tree);
        self.reward_screen.close_shot(tree);
        self.book.close_shot(tree);
        self.hints.close_shot(tree);
        self.skill_tome.close_shot(tree);
        self.skill_capture.close_shot(tree);
        self.npc.close_shot(tree);
        if std::mem::take(&mut self.faction_shot) {
            self.vendor.close_shot(tree);
        }
    }
}
