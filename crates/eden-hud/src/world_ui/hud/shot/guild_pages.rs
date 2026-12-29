//! The guild services' pages: priest, emblemer, registrar, account name.

use eden_client::ui_forms::UiForms;
use eden_client::ui_strings::StringKey;
use eden_ui::game::Tree;

use super::{HudShot, Opened, name};

/// Its design (**invented**: the shot card's cape, background 2, pattern 5,
/// emblem 40); the world UI's shot dresses the doll in it.
pub(crate) const EMBLEMER_DESIGN: eden_client::tabard::GuildTabard =
    eden_client::tabard::GuildTabard {
        background_colour: 0x3a,
        pattern_colour: 0x8f,
        emblem_colour: 0xc5,
        background: 2,
        pattern: 5,
        emblem: 40,
        dye: 0,
    };

/// The guild lord's page (**invented** masks): services 1 … 14 offered, 1
/// and 4 owned, 3 chosen; 60 000 gold (3 costs 50 000: Add enabled).
const GUILD_OFFERED: u32 = 0x7ffe;

const GUILD_OWNED: u32 = 0b1_0010;

const GUILD_CHOSEN: u8 = 3;

const GUILD_GOLD: u32 = 60_000;

/// The priest page's Balthazar balance (**invented**).
const PRIEST_BALANCE: u32 = 2_500;

/// … and its rows.
const PRIEST_ROWS: usize = 8;

impl HudShot {
    /// The guild lord's Add Service page ([`GUILD_OFFERED`] …), the NPC's
    /// name a profession's.
    pub(super) fn guild_services(&mut self, tree: &mut Tree, forms: Option<&UiForms>) {
        use eden_client::vendor::guild_service::{self as gs, AddServicePage};
        use eden_ui::game::vendor::guild_service::{
            GuildServiceView, GuildServiceWindow, ServiceView,
        };
        let mut page = AddServicePage::new(GUILD_OFFERED, GUILD_OWNED);
        page.select(GUILD_CHOSEN);
        let services = page.services();
        let view = GuildServiceView {
            title: name(5),
            rows: services
                .iter()
                .map(|&s| ServiceView {
                    name: StringKey::Id(gs::name(s).unwrap_or(0)),
                    cell: gs::icon_cell(s),
                    cost: gs::cost(s).unwrap_or(0),
                    owned: page.owns(s),
                })
                .collect(),
            selected: services.iter().position(|&s| s == GUILD_CHOSEN),
            description: gs::description(GUILD_CHOSEN).map(StringKey::Id),
            add_enabled: page.add_enabled(GUILD_GOLD),
        };
        let w = GuildServiceWindow::open(tree, forms, &view);
        self.opened.push(Opened::GuildService(w));
    }

    /// The Priest of Balthazar's skill page (**invented** lists over the
    /// exe's table): the first Monk skills, two of them the account's, the
    /// first elite selected at [`PRIEST_BALANCE`] faction (short of its
    /// 3000: the red cost, Buy off); the NPC's name a profession's. `free`:
    /// the account has a free unlock of each kind (the free text, gold, Buy
    /// on).
    #[allow(
        clippy::too_many_lines,
        reason = "one invented page: the list, the card, the cost"
    )]
    pub(super) fn priest_skills(&mut self, tree: &mut Tree, forms: Option<&UiForms>, free: bool) {
        use eden_client::skillbar::SkillId;
        use eden_client::skillbar::data::SkillRows;
        use eden_client::vendor::unlock_skill::{self as us, SkillList, UnlockSkillPage};
        use eden_ui::game::skills_window::SkillView;
        use eden_ui::game::vendor::unlock_skill::{
            CostView, GroupRows, RowView, UnlockSkillView, UnlockSkillWindow,
        };
        /// The Monk (profession 3).
        const MONK: u8 = 3;
        let Some(table) = self.skills() else {
            eden_base::report::ui_demo_report(&format_args!(
                "hud shot: no skill table for the priest page"
            ));
            return;
        };
        let monk: Vec<u32> = (1..u32::try_from(table.len()).unwrap_or(0))
            .filter(|&id| {
                table
                    .row(SkillId(id))
                    .is_some_and(|r| r.profession == MONK && r.name != 0)
            })
            .take(PRIEST_ROWS)
            .collect();
        let mut page = UnlockSkillPage::new(Some(MONK));
        page.on_list(
            &SkillList {
                transaction: us::SERVICE,
                a: monk.iter().take(2).copied().collect(),
                b: monk.iter().skip(2).copied().collect(),
            },
            &table,
        );
        let elite = page
            .entries()
            .iter()
            .find(|e| e.flags == 0 && table.row(SkillId(e.skill)).is_some_and(|r| r.is_elite()));
        if let Some(skill) = elite.or_else(|| page.entries().last()).map(|e| e.skill) {
            page.select(skill);
        }
        // `hud_priest_skills_free`: one free skill and one free elite unlock
        // (features 2 and 3, `a − b` = 1 each).
        let mut features = us::FeatureTable::default();
        if free {
            features.set(2, 1, 0);
            features.set(3, 1, 0);
        }
        let none = |u| features.uses(u);
        let view = UnlockSkillView {
            title: name(MONK),
            balance: StringKey::numbered(us::text::BALANCE, &[PRIEST_BALANCE])
                .unwrap_or(StringKey::Id(us::text::BLANK)),
            profession: page.profession(),
            list_title: eden_client::profession_string_id(MONK)
                .and_then(|n| StringKey::nested(us::text::LIST_HEADER, &[n]))
                .unwrap_or(StringKey::Id(us::text::BLANK)),
            // By attribute; the two A rows read "(Unlocked)".
            groups: us::attribute_groups(page.entries(), Some(&table))
                .into_iter()
                .map(|(g, entries)| GroupRows {
                    key: g.code,
                    heading: StringKey::nested_numbered(
                        eden_client::skills_window::text::GROUP_HEADING,
                        &[g.name.id()],
                        u32::try_from(entries.len()).unwrap_or(u32::MAX),
                    )
                    .unwrap_or(StringKey::Id(g.name.id())),
                    open: true,
                    rows: entries
                        .into_iter()
                        .map(|e| RowView {
                            skill: SkillView {
                                skill: SkillId(e.skill),
                                row: table.row(SkillId(e.skill)).unwrap_or_default(),
                                energy: table.energy_cost(SkillId(e.skill)).unwrap_or(0),
                                icon: table.icon_file(SkillId(e.skill), false, false),
                                locked: false,
                            },
                            selected: page.selected() == Some(e.skill),
                            status: us::row_status(e.flags).map(StringKey::Id),
                        })
                        .collect(),
                })
                .collect(),
            cost: page.selection(&table).map(|s| {
                let (is_free, affordable) =
                    us::can_afford(s.cost_type, s.cost, PRIEST_BALANCE, none);
                let free_text = is_free
                    .then(|| us::free_text(s.cost_type, none))
                    .flatten()
                    .and_then(|(t, n)| StringKey::nested_numbered(t, &[n], 1));
                CostView {
                    text: free_text
                        .or_else(|| {
                            us::cost_text(s.cost_type)
                                .and_then(|t| StringKey::numbered(t, &[s.cost]))
                        })
                        .unwrap_or(StringKey::Id(us::text::BLANK)),
                    affordable,
                }
            }),
            buy_enabled: page.buy_enabled(&table, PRIEST_BALANCE, none),
            // The skill card on the selection.
            card: page
                .selected()
                .map(|skill| eden_ui::game::skills_window::card::CardView {
                    skill: SkillView {
                        skill: SkillId(skill),
                        row: table.row(SkillId(skill)).unwrap_or_default(),
                        energy: table.energy_cost(SkillId(skill)).unwrap_or(0),
                        icon: table.icon_file(SkillId(skill), false, false),
                        locked: false,
                    },
                    tag: page
                        .entries()
                        .iter()
                        .find(|e| e.skill == skill)
                        .and_then(|e| us::card_tag(e.flags))
                        .map(StringKey::Id),
                    description: StringKey::Description(eden_client::skill::DescriptionKey {
                        skill: eden_client::skill::SkillId(skill),
                        kind: eden_client::skill::DescriptionKind::Range,
                        ctx: eden_client::skill::DescribeContext::default(),
                    }),
                }),
            // The Priest's three services, in the client's order.
            tabs: [us::UNLOCK_HERO, us::UNLOCK_ITEM, us::SERVICE]
                .iter()
                .filter_map(|&s| us::tab_caption(s))
                .collect(),
            active_tab: 2,
            item: None,
            hero: None,
            sort_method: eden_client::skills_window::grouping::sort::ATTRIBUTE,
            view_mode: eden_ui::game::skills_window::ViewMode::List,
        };
        let w = UnlockSkillWindow::open(tree, forms, &view);
        self.opened.push(Opened::UnlockSkill(w));
    }

    /// The guild emblemer's tabard designer ([`EMBLEMER_DESIGN`]), price
    /// 1,000, Accept on, the emblem strip scrolled to 40, the colour picker on
    /// the emblem's colour (`0xc5`); the NPC's name a profession's.
    pub(super) fn emblemer(&mut self, tree: &mut Tree, forms: Option<&UiForms>) {
        use eden_client::vendor::guild_tabard::ColourPicker;
        use eden_ui::game::vendor::guild_tabard::{TabardView, TabardWindow};
        let design = EMBLEMER_DESIGN;
        let mut colour = ColourPicker::default();
        colour.read(&design);
        let view = TabardView {
            title: name(4),
            full: true,
            design,
            price: 1_000,
            accept_enabled: true,
            emblem: Some(40),
            colour,
        };
        let w = TabardWindow::open(tree, forms, &view);
        w.scroll_to_emblem(tree);
        self.opened.push(Opened::Tabard(w));
    }

    /// The Guild Registrar's page at a price of 100, a synthetic name typed and
    /// a tag with a digit marked bad, Accept off; the NPC's name a
    /// profession's.
    pub(super) fn registrar(&mut self, tree: &mut Tree, forms: Option<&UiForms>) {
        use eden_ui::game::vendor::guild_register::{GuildRegisterView, GuildRegisterWindow};
        let view = GuildRegisterView {
            title: name(4),
            price: 100,
            accept_enabled: false,
        };
        let w = GuildRegisterWindow::open(tree, forms, &view);
        for (field, text) in [(w.name_field(), "Order Of Tests"), (w.tag_field(), "OO1")] {
            tree.set_key_focus(Some(field));
            for c in text.chars() {
                let _ = tree.text(c);
            }
        }
        tree.set_key_focus(None);
        self.opened.push(Opened::Registrar(w));
    }

    /// The account-name page over three **invented** characters, the
    /// account named as the second (so Accept Name is off), the NPC's
    /// name a profession's; with `confirm`, the third chosen, Accept Name
    /// clicked and part of its name typed (the confirm's Accept off).
    pub(super) fn acct_name(&mut self, tree: &mut Tree, confirm: bool) {
        use eden_client::CharacterName;
        use eden_client::pregame::{CharacterCard, PregameCharacters};
        use eden_client::vendor::acct_name as rules;
        use eden_ui::game::vendor::acct_name::{AcctNameView, AcctNameWindow};
        let mut roster = PregameCharacters::from_login(0, 0, Vec::new());
        for name in ["Synthetic Charlie", "Synthetic Alpha", "Synthetic Bravo"] {
            roster.push(CharacterCard {
                name: CharacterName::new(name.to_owned()),
                error: 0,
                last_outpost: 449,
                campaign: 1,
                level: 20,
                is_pvp: false,
                helm_shown: true,
                has_guild: false,
                primary_profession: 1,
                secondary_profession: 0,
                appearance_word: 0,
                worn: Vec::new(),
                dye: Vec::new(),
                beta_modes: eden_client::qol::beta_modes::BetaModes::NONE,
            });
        }
        let roster = std::sync::Arc::new(roster);
        let account: Vec<u16> = "Synthetic Alpha".encode_utf16().collect();
        let order = rules::sorted(roster.characters());
        let chosen = rules::initial(roster.characters(), &order, Some(&account));
        let view = AcctNameView {
            title: name(5),
            // The account's own row; with the confirm open, off as well.
            accept_enabled: false,
        };
        let mut w = AcctNameWindow::open(tree, &view, roster, &order, chosen);
        if confirm {
            // The last row: Charlie.
            if let Some(&row) = w.rows().last() {
                let _ = w.notify(tree, eden_ui::game::Notify::Activated(row));
            }
            w.open_confirm(tree);
            if let Some(d) = w.confirm().copied() {
                tree.set_key_focus(Some(d.edit));
                for c in "Synthetic Cha".chars() {
                    let _ = tree.text(c);
                }
            }
            w.sync_confirm(tree);
        }
        self.opened.push(Opened::AcctName(w));
    }
}
