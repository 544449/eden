//! What the link sends about skills: the learned set, the copies, the bars and the attributes.

use eden_client::skillbar::SkillId;
use eden_link::game::SkillMessage;

use super::{MOCK_AGENT, NO_PLAYER, SkillsHost};

impl SkillsHost {
    /// The player's learned skills as the link sent
    /// them (`219`, `220`, `222`; `None` before the link's, never the
    /// mock's), for GWToolbox's Completion window.
    pub fn player_learned(&self) -> Option<Vec<u32>> {
        let linked = self
            .posse
            .first()
            .filter(|p| self.linked.contains(p))
            .and_then(|p| self.sheets.get(p));
        match linked {
            Some(sheet) => Some(sheet.learned.iter().map(|s| s.0).collect()),
            None => self
                .learned
                .as_ref()
                .map(|l| l.iter().map(|s| s.0).collect()),
        }
    }

    /// The player's unlocked professions
    /// (the unlocked professions, bit `i` = profession `i`) once the link sent
    /// the sheet; `None` before (`ChangeSecondaryForTome` reads it).
    pub fn player_unlocked_professions(&self) -> Option<u32> {
        let player = self.posse.first().copied().unwrap_or(MOCK_AGENT);
        self.linked
            .contains(&player)
            .then(|| self.sheets.get(&player).map(|s| s.unlocked))
            .flatten()
    }

    /// GWToolbox's `limit_signets_of_capture`.
    pub const fn set_limit_signets(&mut self, on: bool) {
        self.limit_signets = on;
    }

    /// The link's skill messages: `219`'s learned set (the player's);
    /// `217` / `218` for a sheet's agent onto its bar.
    pub fn pump(&mut self, messages: &[SkillMessage]) {
        // The join's `219` lands on the world UI's first frame, before the
        // party names the player: until then the posse is empty and everything
        // waits for the player's sheet ([`Self::adopt_learned`]).
        let player = self.posse.first().copied().unwrap_or(NO_PLAYER);
        for m in messages {
            match m {
                SkillMessage::CharacterLearned(bits) => {
                    let skills: Vec<SkillId> = bits.skills().map(|s| SkillId(s.0)).collect();
                    self.learned = Some(skills);
                    self.adopt_learned();
                }
                // `220` / `222`: one learned skill added or dropped after `219`'s set.
                // `220`'s copies and `221 InventoryCount`: the list's rows per copy, the
                // cap applied as GWToolbox rewrites the message.
                SkillMessage::InventoryCount { skill, count } => {
                    let skill = SkillId(skill.0);
                    let count =
                        eden_client::skills_window::limit_count(skill, *count, self.limit_signets);
                    match self.sheets.get_mut(&player) {
                        Some(sheet) => sheet.set_copies(skill, count),
                        None => {
                            self.copies.insert(skill, count);
                        }
                    }
                }
                SkillMessage::InventoryAdd { skill, .. }
                | SkillMessage::InventoryRemove { skill } => {
                    let add = matches!(m, SkillMessage::InventoryAdd { .. });
                    if let SkillMessage::InventoryAdd { skill, copies } = m {
                        let skill = SkillId(skill.0);
                        let count = eden_client::skills_window::limit_count(
                            skill,
                            *copies,
                            self.limit_signets,
                        );
                        match self.sheets.get_mut(&player) {
                            Some(sheet) => sheet.set_copies(skill, count),
                            None => {
                                self.copies.insert(skill, count);
                            }
                        }
                    }
                    let skill = SkillId(skill.0);
                    if let Some(sheet) = self.sheets.get_mut(&player) {
                        if add {
                            sheet.learned.insert(skill);
                        } else {
                            sheet.learned.remove(&skill);
                        }
                    } else if let Some(learned) = self.learned.as_mut() {
                        learned.retain(|&s| s != skill);
                        if add {
                            learned.push(skill);
                        }
                    }
                }
                SkillMessage::HotKeys(bar) => {
                    let kept = self.bars.entry(bar.agent.0).or_default();
                    for (slot, &skill) in kept.0.iter_mut().zip(&bar.skills) {
                        *slot = SkillId(skill);
                    }
                    for (slot, &copy) in kept.1.iter_mut().zip(&bar.copies) {
                        *slot = copy;
                    }
                    let (skills, copies) = *kept;
                    if let Some(sheet) = self.sheets.get_mut(&bar.agent.0) {
                        sheet.bar = skills;
                        sheet.bar_copies = copies;
                    }
                }
                SkillMessage::HotKey {
                    agent,
                    hot_key,
                    key,
                } => {
                    // A bar no `218` named yet stays unknown (the mock's).
                    let at = usize::from(*hot_key);
                    if let Some((skills, copies)) = self.bars.get_mut(&agent.0)
                        && let (Some(slot), Some(copy)) = (skills.get_mut(at), copies.get_mut(at))
                    {
                        *slot = SkillId(key.skill.0);
                        *copy = key.copy;
                    }
                    if let Some(sheet) = self.sheets.get_mut(&agent.0)
                        && let (Some(slot), Some(copy)) =
                            (sheet.bar.get_mut(at), sheet.bar_copies.get_mut(at))
                    {
                        *slot = SkillId(key.skill.0);
                        *copy = key.copy;
                    }
                }
                _ => {}
            }
        }
        self.adopt_learned();
        self.dirty = true;
    }

    /// The kept `219` set and `220` / `221` copies onto the player's sheet
    /// once the posse names the player and the sheet exists (a `58` can
    /// make it first, on the same frame as the `219`). The set becomes the
    /// link's: the mock's re-make no longer touches it.
    pub(super) fn adopt_learned(&mut self) {
        let Some(&player) = self.posse.first() else {
            return;
        };
        let Some(sheet) = self.sheets.get_mut(&player) else {
            return;
        };
        if let Some(learned) = self.learned.take() {
            sheet.set_learned(learned);
            self.linked.insert(player);
            self.dirty = true;
        }
        for (skill, count) in std::mem::take(&mut self.copies) {
            sheet.set_copies(skill, count);
        }
    }

    /// `56`–`59` onto the agent's sheet: the server's attribute list and ranks
    /// replace the mock's, so the window shows and changes only the attributes
    /// the character has.
    pub fn pump_attrib(&mut self, attrib: &eden_link::game::CharacterMisc) {
        use eden_link::game::CharacterMisc as M;
        match *attrib {
            // `54` takes the oldest pending change back out of the
            // sheet (`CharacterSheet::attrib_ack`).
            M::AttribAck { agent, sequence } => {
                let acked = self
                    .sheets
                    .get_mut(&agent)
                    .is_some_and(|s| s.attrib_ack(sequence));
                if acked {
                    self.dirty = true;
                } else {
                    tracing::warn!(agent, sequence, "StoC 54 for no pending change, ignored");
                }
                return;
            }
            // `248`: the agent's pending changes and sequences are freed.
            M::UnreportAgent { agent } => {
                if let Some(sheet) = self.sheets.get_mut(&agent) {
                    sheet.attrib_unreport();
                }
                return;
            }
            _ => {}
        }
        let agent = match attrib {
            M::Attribs { agent, .. }
            | M::AttribUpdate { agent, .. }
            | M::AttribPoints { agent, .. }
            | M::AttribInit { agent, .. } => *agent,
            _ => return,
        };
        let sheet = self.sheet_for(agent);
        match attrib {
            // `55 AttribInit {agent, avail, total}`.
            M::AttribInit { values, .. } => {
                sheet.serve_init(u32::from(values[0]), u32::from(values[1]));
            }
            // The server's attributes message: three runs of `len / 3`: ids, ranks, ranks
            // in effect.
            M::Attribs { words, .. } => {
                let n = words.len().checked_div(3).unwrap_or(0);
                let (ids, rest) = words.split_at(n);
                let (ranks, effective) = rest.split_at(n);
                sheet.serve_attribs(ids, ranks, effective.get(..n).unwrap_or_default());
            }
            M::AttribUpdate {
                attribute, values, ..
            } => sheet.serve_attrib(*attribute, u32::from(values[0]), u32::from(values[1])),
            M::AttribPoints { points, total, .. } => sheet.serve_points(u32::from(*points), *total),
            _ => return,
        }
        self.dirty = true;
    }

    /// `214`'s inventory half on the player's sheet
    /// (`CharacterSheet::capture_complete`), or on the learned set and
    /// counts kept until the sheet exists.
    pub fn capture_complete(&mut self, target: SkillId, source: SkillId) {
        if target == source {
            return;
        }
        let player = self.posse.first().copied().unwrap_or(MOCK_AGENT);
        if let Some(sheet) = self.sheets.get_mut(&player) {
            sheet.capture_complete(target, source);
        } else {
            let learned = self.learned.get_or_insert_with(Vec::new);
            if !learned.contains(&target) {
                learned.push(target);
            }
            match self.copies.get(&source).copied() {
                Some(n) if n >= 2 => {
                    self.copies.insert(source, n.saturating_sub(1));
                }
                _ => {
                    self.copies.remove(&source);
                    learned.retain(|&s| s != source);
                }
            }
        }
        self.dirty = true;
    }

    /// (tests): `agent` in the posse with a
    /// sheet showing `bar`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn test_bar(&mut self, agent: u32, bar: [u32; 8]) {
        if !self.posse.contains(&agent) {
            self.posse.push(agent);
        }
        self.bars.remove(&agent);
        let sheet = self.sheet_for(agent);
        for (slot, s) in sheet.bar.iter_mut().zip(bar) {
            *slot = SkillId(s);
        }
    }
}
