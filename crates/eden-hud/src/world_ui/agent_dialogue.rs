//! The agent dialogue panel on the world UI (`eden_ui::game::
//! agent_dialogue`, rules `eden_client::agent_dialogue`).
//!
//! - **The wire**: `158 NotifyDialogue` (the item feed's
//!   `ItemMessage::Dialogue`) → the first window (`flag != 0`) or the second
//!   (`flag == 0`, the portrait on the right), each a queue.
//! - **Shown**: sound 175322 (the panel's), and the line into chat with the
//!   speaker's name (string `0x66b`, Eden's `95` path).
//! - **Read aloud**: the first window's shown line goes to the NPC speech
//!   (`super::npc_speech`).
//! - **The portrait**: the speaker's doll scene, viewport
//!   [`PORTRAIT_DOLLS`] + the window's index, while its item is current.
//!
//! Eden-original glue; the rules are the modules named above.

use std::time::Instant;

use eden_client::agent_dialogue::{CHAT_CHANNEL, DialogueLine, WINDOW_FIRST, WINDOW_SECOND};
use eden_client::chat::channel::CommType;
use eden_client::chat::{ChatUnits, Incoming, Sender};
use eden_client::qol::chat_redirect::{self, RedirectPrefs};
use eden_client::ui_strings::{StringKey, StringService, WireHandle};
use eden_link::game::ItemMessage;
use eden_ui::game::agent_dialogue::{DialogueEvent, DialogueWindow};
use eden_ui::game::strings::TextSlot;
use eden_ui::game::text::LabelText;
use eden_ui::game::{Notify, Resources, Tree, ViewportId};

use super::WorldUi;

/// The shot page: an invented line in the second window.
pub(crate) const SHOT_PAGE: &str = "agent_dialogue";

/// The portraits' scenes: window `i` (0 = the first) draws
/// `PORTRAIT_DOLLS + i`.
pub(crate) const PORTRAIT_DOLLS: ViewportId = ViewportId(0x2100);

/// The two windows' codes and names, by index.
const WINDOWS: [(u32, &str); 2] = [
    (WINDOW_FIRST, "NpcDialogue1"),
    (WINDOW_SECOND, "NpcDialogue2"),
];

/// One shown or queued line's strings.
#[derive(Debug)]
struct Wires {
    window: usize,
    item: u32,
    name: WireHandle,
    body: WireHandle,
    line: DialogueLine,
}

/// The two windows.
#[derive(Debug, Default)]
pub(crate) struct AgentDialogueHost {
    windows: [Option<DialogueWindow>; 2],
    pending: Vec<DialogueLine>,
    wires: Vec<Wires>,
    last_tick: Option<Instant>,
    /// The shot page is shown ([`SHOT_PAGE`]).
    shot: bool,
    /// Monologs (agent, coded text) waiting for the speaker's
    /// coded name to go to the emote channel (`chat_redirect`).
    monologs: Vec<(u32, Vec<u16>)>,
    /// Monologs (agent, coded text) waiting for the
    /// tag pass to become bubbles, the bubbles, and their clock.
    /// With a fixed life (a player's line: 3 s).
    bubble_lines: Vec<(u32, Vec<u16>, Option<f64>)>,
    bubbles: eden_ui::game::monolog::Monologs,
    bubble_epoch: Option<Instant>,
}

/// The bubbles kept waiting between two tag passes
/// (OURS bound).
const MAX_BUBBLE_LINES: usize = 32;

impl AgentDialogueHost {
    /// A close box press: `true` when it was one.
    pub(crate) fn on_notify(&mut self, tree: &mut Tree, notify: Notify) -> bool {
        let Notify::CloseClicked(frame) = notify else {
            return false;
        };
        self.windows
            .iter_mut()
            .flatten()
            .any(|w| w.close_clicked(tree, frame))
    }

    /// The shot page asked.
    pub(crate) fn want_shot(&mut self) {
        self.shot = true;
        // OURS: an invented line (literal-wrapped), the portrait right.
        let lit = |s: &str| -> Vec<u16> {
            [0x108, 0x107]
                .into_iter()
                .chain(s.encode_utf16())
                .chain([0x1])
                .collect()
        };
        self.pending.push(DialogueLine {
            agent: 0,
            name: lit("Eden Speaker"),
            line: lit(
                "Eden: an invented line. The watch post lies ahead; keep to the road and stay together.",
            ),
            flag: 0,
        });
    }

    /// Whether the shot page is shown.
    pub(crate) const fn is_shot(&self) -> bool {
        self.shot
    }

    /// The shot page closed.
    pub(crate) fn close_shot(&mut self, tree: &mut Tree) {
        if !self.shot {
            return;
        }
        self.shot = false;
        for w in self.windows.iter_mut().filter_map(Option::take) {
            tree.remove(w.window);
        }
        self.pending.clear();
    }

    /// The windows' layout, by their landed texts (the measured pass).
    pub(crate) fn layout(&self, tree: &mut Tree, res: &mut Resources) {
        for w in self.windows.iter().flatten() {
            w.layout(tree, res);
        }
    }

    /// The portraits this frame: each window's current speaker.
    pub(crate) fn dolls(&self) -> Vec<(ViewportId, u32)> {
        self.windows
            .iter()
            .enumerate()
            .filter_map(|(i, w)| {
                let (_, agent) = w.as_ref()?.current()?;
                let at = PORTRAIT_DOLLS.0.saturating_add(u32::try_from(i).ok()?);
                Some((ViewportId(at), agent))
            })
            .collect()
    }
}

impl WorldUi {
    /// `ChatSettings`' three redirect switches.
    pub(in crate::world_ui) fn chat_redirects(&self) -> RedirectPrefs {
        eden_client::qol::QolPrefs::from_prefs(self.options.prefs()).redirects
    }

    /// One item message: `158` or `165`.
    pub(in crate::world_ui) fn agent_dialogue_item(&mut self, m: &ItemMessage) {
        let redirects = self.chat_redirects();
        // "Show NPC speech bubbles in emote channel": a
        // non-player's monolog of 3 units or more (its name is the world's,
        // `agent_monolog_lines`).
        if let ItemMessage::Monolog { agent, text } = m {
            // The bubble, unless GWToolbox's "Hide all friendly speech bubbles"
            // blocks a living non-enemy's (`ChatSettings.cpp` 369-380).
            let hide_friendly = self.options.prefs().get(eden_client::options::PrefId::Eden(
                eden_client::options::EdenPref::ChatHideFriendlyBubbles,
            )) != 0;
            let friendly = self.agent_types.get(agent).is_some_and(|t| {
                t.living && t.ty.relation != Some(eden_client::agent_text::filter::Relation::Enemy)
            });
            if (!hide_friendly || !friendly) && !self.pcons_hides_bubble(&text.0) {
                let lines = &mut self.agent_dialogue.bubble_lines;
                if lines.len() >= MAX_BUBBLE_LINES {
                    lines.remove(0);
                }
                lines.push((*agent, text.0.clone(), None));
                // The bubble's speech (`OnAgentSpeechBubble_UICallback`).
                if let Some(wire) = eden_client::agent_text::names::wire_name(&text.0) {
                    let speech = &mut self.speech.bubbles_in;
                    if speech.len() >= MAX_BUBBLE_LINES {
                        speech.remove(0);
                    }
                    speech.push((*agent, wire));
                }
            }
            let player = self.party_host.player_of(*agent).is_some();
            if chat_redirect::monolog_as_emote(player, &text.0, redirects.npc_bubbles_as_chat) {
                self.agent_dialogue.monologs.push((*agent, text.0.clone()));
            }
        }
        if let ItemMessage::Dialogue {
            agent,
            name,
            flag,
            line,
        } = m
        {
            tracing::info!(agent, flag, "StoC 158 dialogue");
            // "Redirect NPC dialog to emote channel": no panel,
            // the line on the emote channel with its sender.
            if redirects.npc_dialog_to_emote {
                self.chat.push_incoming(Incoming {
                    channel: CommType::Emote as u8,
                    sender: Sender::Agent {
                        name: ChatUnits::from_wire(name.0.clone()),
                    },
                    text: ChatUnits::from_wire(line.0.clone()),
                });
                return;
            }
            self.agent_dialogue.pending.push(DialogueLine {
                agent: *agent,
                name: name.0.clone(),
                line: line.0.clone(),
                flag: *flag,
            });
        }
    }

    /// The tag pass's bubbles: the waiting monologs
    /// shown, each bubble placed on its agent's name tag (its top centre;
    /// an agent without a shown tag hides its bubble, assumed), faded, and gone
    /// after its reading time and fade.
    pub(in crate::world_ui) fn bubbles_frame(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        service: &mut StringService,
        agents: &[super::TagAgent],
    ) {
        let present: std::collections::BTreeSet<u32> = agents.iter().map(|a| a.id).collect();
        self.npc_speech_bubbles(res, service, agents);
        self.player_bubble_lines();
        let lines = std::mem::take(&mut self.agent_dialogue.bubble_lines);
        {
            let mut sinks = eden_feeds::chat_feed::Sinks {
                service: &mut *service,
                strings: res.strings(),
            };
            let host = &mut self.agent_dialogue;
            for (agent, units, life) in lines {
                if let Some(text) = eden_client::agent_text::names::wire_name(&units) {
                    host.bubbles.show_for(tree, &mut sinks, agent, text, life);
                }
            }
            let away: Vec<u32> = host
                .bubbles
                .agents()
                .filter(|a| !present.contains(a))
                .collect();
            for agent in away {
                host.bubbles.hide(tree, &mut sinks, agent);
            }
        }
        let anchors: std::collections::BTreeMap<u32, [eden_ui::game::Unit; 2]> = self
            .agent_dialogue
            .bubbles
            .agents()
            .filter_map(|agent| {
                let frame = self.names.frame(agent).filter(|&f| tree.visible(f))?;
                let r = tree.rect(frame)?;
                Some((agent, [r.x + r.w * 0.5, r.y]))
            })
            .collect();
        let epoch = *self
            .agent_dialogue
            .bubble_epoch
            .get_or_insert_with(Instant::now);
        let now = epoch.elapsed().as_secs_f64();
        let gone = self.agent_dialogue.bubbles.place(tree, res, &anchors, now);
        if !gone.is_empty() {
            let mut sinks = eden_feeds::chat_feed::Sinks {
                service,
                strings: res.strings(),
            };
            for agent in gone {
                self.agent_dialogue.bubbles.hide(tree, &mut sinks, agent);
            }
        }
    }

    /// The chat's player lines since the last
    /// frame that raise a bubble over their player's agent
    /// (`chat_redirect::player_bubble`), for
    /// [`chat_redirect::PLAYER_BUBBLE_MS`].
    pub(in crate::world_ui) fn player_bubble_lines(&mut self) {
        let map = self.name_context.map;
        let flags = self.party_host.mission_flags();
        let hide = self.options.pref(eden_client::options::PrefId::Eden(
            eden_client::options::EdenPref::ChatHidePlayerBubbles,
        )) != 0;
        let life = f64::from(chat_redirect::PLAYER_BUBBLE_MS) / 1000.0;
        for (slot, channel, units) in self.chat.take_bubble_taps() {
            if !chat_redirect::player_bubble(channel, map, flags, hide) {
                continue;
            }
            let Some(agent) = self.party_host.agent_of(u32::from(slot)) else {
                continue;
            };
            if self.pcons_hides_bubble(&units) {
                continue;
            }
            let lines = &mut self.agent_dialogue.bubble_lines;
            if lines.len() >= MAX_BUBBLE_LINES {
                lines.remove(0);
            }
            lines.push((agent, units, Some(life)));
        }
    }

    /// GWToolbox's "Suppress lunar and drunk text" and
    /// "Suppress air of superiority text" over a bubble's coded text
    /// (`eden_client::pcons::suppress`).
    fn pcons_hides_bubble(&self, text: &[u16]) -> bool {
        use eden_client::options::{EdenPref, PrefId};
        let on = |p| self.options.pref(PrefId::Eden(p)) != 0;
        eden_client::pcons::suppress::hides_bubble(
            text,
            on(EdenPref::PconsHideDrunkText),
            on(EdenPref::PconsHideAirText),
        )
    }

    /// The waiting monologs to the emote channel, each with its
    /// speaker's coded name (`GetAgentEncName`; none known: no name).
    pub fn agent_monolog_lines(&mut self, world: &eden_session::session_world::SessionWorld) {
        for (agent, text) in std::mem::take(&mut self.agent_dialogue.monologs) {
            let name = world.coded_name(agent);
            self.chat
                .push_incoming(chat_redirect::monolog_line(name.as_ref(), text));
        }
    }

    /// "Redirect NPC dialog to emote channel" over the chat feed:
    /// a `95` line (an agent's) on Group or Allies goes to Emote
    /// (`kWriteToChatLogWithSender`).
    pub(in crate::world_ui) fn redirect_npc_lines(
        &self,
        messages: &mut [eden_feeds::chat_feed::ChatFeedItem],
    ) {
        let on = self.chat_redirects().npc_dialog_to_emote;
        for m in messages {
            if let eden_feeds::chat_feed::ChatFeedItem::Message(m) = m
                && matches!(m.sender, eden_link::game::ChatSender::Agent { .. })
            {
                m.channel.0 = chat_redirect::npc_line_channel(m.channel.0, on);
            }
        }
    }

    /// Each frame: the asked lines, the timers, the layout; a shown line
    /// goes to chat.
    pub fn agent_dialogue_frame(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        service: &mut StringService,
    ) {
        let host = &mut self.agent_dialogue;
        let now = Instant::now();
        let dt = host
            .last_tick
            .replace(now)
            .map_or(0.0, |t| now.duration_since(t).as_secs_f32());
        for line in std::mem::take(&mut host.pending) {
            let wire = |units: &[u16]| eden_client::agent_text::names::wire_name(units);
            let (Some(name), Some(body)) = (wire(&line.name), wire(&line.line)) else {
                tracing::info!(
                    agent = line.agent,
                    "StoC 158 dialogue: a string that does not validate"
                );
                continue;
            };
            let index = usize::from(line.window() == WINDOW_SECOND);
            let (Some(&(code, label)), Some(slot)) =
                (WINDOWS.get(index), host.windows.get_mut(index))
            else {
                continue;
            };
            let w = slot.get_or_insert_with(|| DialogueWindow::open(tree, code, label));
            let name = service.submit_wire(name);
            let body = service.submit_wire(body);
            let doll = u32::try_from(index)
                .ok()
                .map(|i| ViewportId(PORTRAIT_DOLLS.0.saturating_add(i)));
            let item = w.add(
                tree,
                line.agent,
                line.portrait_right(),
                LabelText::Client(TextSlot::new(StringKey::Wire(name))),
                LabelText::Client(TextSlot::new(StringKey::Wire(body))),
                doll,
            );
            host.wires.push(Wires {
                window: index,
                item,
                name,
                body,
                line,
            });
        }
        let mut chat = Vec::new();
        let step = if host.shot { 0.0 } else { dt };
        for (index, slot) in host.windows.iter_mut().enumerate() {
            let Some(w) = slot.as_mut() else {
                continue;
            };
            for e in w.advance(tree, res, step) {
                match e {
                    DialogueEvent::Shown { id, .. } => {
                        if let Some(x) = host
                            .wires
                            .iter()
                            .find(|x| x.window == index && x.item == id)
                        {
                            chat.push((index, x.line.clone()));
                        }
                    }
                    DialogueEvent::Gone(id) => host.wires.retain(|x| {
                        let gone = x.window == index && x.item == id;
                        if gone {
                            service.release(x.name);
                            service.release(x.body);
                        }
                        !gone
                    }),
                }
            }
            w.layout(tree, res);
            if host.shot {
                for (_, f) in w.frames() {
                    tree.set_opacity(f, 1.0);
                }
            }
        }
        // The shown lines into the chat.
        for (index, line) in chat {
            // The first window's line shown: read aloud (`kDialogueMessageUpdated`).
            if index == 0
                && let Some(body) = eden_client::agent_text::names::wire_name(&line.line)
            {
                self.speech.dialogue_in.push((line.agent, body));
            }
            self.chat.push_incoming(Incoming {
                channel: CHAT_CHANNEL,
                sender: Sender::Agent {
                    name: ChatUnits::from_wire(line.name),
                },
                text: ChatUnits::from_wire(line.line),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use eden_client::ui_strings::StringService;
    use eden_link::game::ItemMessage;
    use eden_link::guild::EncodedText;
    use eden_ui::game::{ScaleInputs, Tree, UiScale, UiScaleLevel};

    use crate::world_ui::WorldUi;

    /// A `158` opens its window (`flag 0`: the second) with one item, its
    /// speaker the portrait's subject; a second queues behind it.
    /// Fails when `flag 0` is routed to the first window.
    #[test]
    fn a_dialogue_line_opens_its_window_and_queues() {
        let mut res = eden_ui::game::test_support::stepped_resources();
        let mut tree = Tree::new(UiScale::new(
            ScaleInputs::desktop(UiScaleLevel::Normal),
            &res.heights(0),
            [1280, 800],
        ));
        let mut service = StringService::unavailable();
        let mut ui = WorldUi::default();
        let line = |agent| ItemMessage::Dialogue {
            agent,
            name: EncodedText(vec![0x108, 0x107, 0x41, 0x1]),
            flag: 0,
            line: EncodedText(vec![0x108, 0x107, 0x42, 0x1]),
        };
        ui.agent_dialogue_item(&line(7));
        ui.agent_dialogue_item(&line(8));
        ui.agent_dialogue_frame(&mut tree, &mut res, &mut service);
        let host = &ui.agent_dialogue;
        assert!(host.windows[0].is_none());
        let w = host.windows[1].as_ref().expect("NpcDialogue2");
        assert_eq!(w.frames().len(), 2);
        assert_eq!(w.agents().first().map(|a| a.1), Some(7));
    }

    /// "Redirect NPC dialog to emote channel" takes `158` off the
    /// panel and onto the chat; a `95` agent line on Group or Allies moves to
    /// Emote; "Show NPC speech bubbles in emote channel"
    /// queues a non-player's monolog of 3 units or more for its line.
    /// Fails when the dialogue redirect or the monolog switch is not read. (The
    /// `95` retarget's rule is `chat_redirect`'s test; `ChatMessage` is
    /// non-exhaustive, so this test cannot build one.)
    #[test]
    fn npc_dialogue_and_monologs_go_to_the_emote_channel_when_asked() {
        use eden_client::options::{EdenPref, PrefId};
        let mut ui = WorldUi::default();
        let dialogue = ItemMessage::Dialogue {
            agent: 7,
            name: EncodedText(vec![0x108, 0x107, 0x41, 0x1]),
            flag: 0,
            line: EncodedText(vec![0x108, 0x107, 0x42, 0x1]),
        };
        let monolog = ItemMessage::Monolog {
            agent: 9,
            text: EncodedText(vec![0x108, 0x107, 0x43, 0x1]),
        };
        ui.agent_dialogue_item(&dialogue);
        ui.agent_dialogue_item(&monolog);
        assert_eq!(ui.agent_dialogue.pending.len(), 1, "off: the panel");
        assert!(ui.agent_dialogue.monologs.is_empty(), "off: no line");
        ui.options
            .set_pref(PrefId::Eden(EdenPref::NpcDialogToEmote), 1);
        ui.options
            .set_pref(PrefId::Eden(EdenPref::NpcBubblesAsChat), 1);
        let queued = ui.chat.queued();
        ui.agent_dialogue_item(&dialogue);
        ui.agent_dialogue_item(&monolog);
        assert_eq!(ui.agent_dialogue.pending.len(), 1, "on: no new panel line");
        assert_eq!(ui.chat.queued(), queued + 1, "on: the emote line");
        assert_eq!(ui.agent_dialogue.monologs.len(), 1);
    }

    /// With "Suppress lunar and drunk text" a drunk line's
    /// monolog makes no bubble; another line still does. Fails when the switch
    /// is not read in `agent_dialogue_item`.
    #[test]
    fn a_drunk_monolog_makes_no_bubble_when_suppressed() {
        use eden_client::options::{EdenPref, PrefId};
        let mut ui = WorldUi::default();
        let drunk = ItemMessage::Monolog {
            agent: 9,
            text: EncodedText(eden_client::pcons::suppress::DRUNK[0].to_vec()),
        };
        let other = ItemMessage::Monolog {
            agent: 9,
            text: EncodedText(vec![0x108, 0x107, 0x43, 0x1]),
        };
        ui.agent_dialogue_item(&drunk);
        assert_eq!(ui.agent_dialogue.bubble_lines.len(), 1, "off: shown");
        ui.options
            .set_pref(PrefId::Eden(EdenPref::PconsHideDrunkText), 1);
        ui.agent_dialogue_item(&drunk);
        assert_eq!(ui.agent_dialogue.bubble_lines.len(), 1, "on: hidden");
        ui.agent_dialogue_item(&other);
        assert_eq!(ui.agent_dialogue.bubble_lines.len(), 2, "another line");
    }

    /// A monolog becomes a bubble; with "Hide all
    /// friendly speech bubbles" a living non-enemy's does not, an enemy's
    /// still does. Fails when the switch is not read.
    #[test]
    fn a_monolog_becomes_a_bubble_unless_a_friendly_one_is_hidden() {
        use eden_client::agent_text::filter::{CharType, Relation};
        use eden_client::options::{EdenPref, PrefId};
        let mut ui = WorldUi::default();
        let typed = |relation| eden_base::world_types::AgentType {
            ty: CharType {
                relation: Some(relation),
                ..CharType::default()
            },
            party_size: 0,
            consider: 0,
            team: None,
            word: 0,
            health: 1.0,
            living: true,
            object: None,
            identifier: 0,
            profession: 0,
            boss: false,
            weapon: false,
            combat: false,
            enc_name: 0,
        };
        ui.agent_types.insert(9, typed(Relation::Ally));
        ui.agent_types.insert(10, typed(Relation::Enemy));
        let monolog = |agent| ItemMessage::Monolog {
            agent,
            text: EncodedText(vec![0x108, 0x107, 0x43, 0x1]),
        };
        ui.agent_dialogue_item(&monolog(9));
        assert_eq!(ui.agent_dialogue.bubble_lines.len(), 1, "off: a bubble");
        ui.options
            .set_pref(PrefId::Eden(EdenPref::ChatHideFriendlyBubbles), 1);
        ui.agent_dialogue_item(&monolog(9));
        assert_eq!(
            ui.agent_dialogue.bubble_lines.len(),
            1,
            "a friendly one hidden"
        );
        ui.agent_dialogue_item(&monolog(10));
        assert_eq!(ui.agent_dialogue.bubble_lines.len(), 2, "an enemy's shown");
    }

    /// A player's line on All (`StoC 97`) queues a
    /// 3 s bubble over the player's agent; a Guild line does not, nor a
    /// player with no agent. Fails when `player_bubble_lines` is not called.
    #[test]
    fn a_player_line_on_all_queues_a_three_second_bubble() {
        use eden_client::chat::CommType;
        use eden_client::options::{EdenPref, PrefId};
        use eden_network::game::chat::ChatAccumulator;
        use eden_network::game::typed::{ChatText, CommChannel, GameMessage};
        let line = |player: u16, channel: CommType| {
            let mut acc = ChatAccumulator::default();
            let _ = acc.push(&GameMessage::ChatChunk(ChatText(vec![
                0x108, 0x107, 0x48, 0x69, 0x1,
            ])));
            acc.push(&GameMessage::ChatFinalizePlayer {
                player,
                channel: CommChannel(channel as u8),
            })
            .expect("a finalize completes the message")
        };
        let res = eden_ui::game::test_support::resources();
        let mut tree = eden_ui::game::Tree::new(eden_ui::game::UiScale::new(
            eden_ui::game::ScaleInputs::desktop(eden_ui::game::UiScaleLevel::Normal),
            &res.heights(0),
            [1280, 800],
        ));
        let mut ui = WorldUi::default();
        ui.party_host.pump(
            &mut tree,
            vec![eden_feeds::party_feed::PartyFeedItem::PlayerAgent {
                player: 4,
                agent: 40,
            }],
        );
        ui.chat.push([
            eden_feeds::chat_feed::ChatFeedItem::Message(line(4, CommType::All)),
            eden_feeds::chat_feed::ChatFeedItem::Message(line(4, CommType::Guild)),
            eden_feeds::chat_feed::ChatFeedItem::Message(line(5, CommType::All)),
        ]);
        ui.player_bubble_lines();
        let lines = &ui.agent_dialogue.bubble_lines;
        assert_eq!(lines.len(), 1, "All only, and only a player with an agent");
        assert_eq!(lines[0].0, 40);
        assert_eq!(lines[0].2, Some(3.0));
        // GWToolbox's "Hide player chat speech bubbles".
        ui.agent_dialogue.bubble_lines.clear();
        ui.options
            .set_pref(PrefId::Eden(EdenPref::ChatHidePlayerBubbles), 1);
        ui.chat
            .push([eden_feeds::chat_feed::ChatFeedItem::Message(line(
                4,
                CommType::All,
            ))]);
        ui.player_bubble_lines();
        assert!(ui.agent_dialogue.bubble_lines.is_empty(), "hidden");
    }
}
