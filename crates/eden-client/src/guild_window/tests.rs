mod date_tests {
    /// Day 0 is 1900-01-01; 46 000 days later is 2025-12-11. Fails when the
    /// count starts at 1970.
    #[test]
    fn small_dates_count_from_1900() {
        assert_eq!(super::super::small_date(0), (1900, 1, 1));
        // Day 46 000 (`0xb3b0`), 600 minutes into it (`0x258 << 16`).
        assert_eq!(super::super::small_date(0x0258_b3b0), (2025, 12, 11));
    }
}

mod elapsed_tests {
    use super::super::{Transaction, elapsed, invite_spec};
    use crate::elapsed_time::{MINUTE, MONTH, SECOND, WEEK, YEAR};

    /// A new invitation's chat line and its row's second line carry the
    /// inviter, the guild and the date. Catches a kind without a line and
    /// names in the wrong place.
    #[test]
    fn an_invitation_names_its_sender_its_guild_and_its_day() {
        use super::super::{Arg, coded, invitation_line, invited_by};
        let (guild, who) = (&[0x47u16, 0x48][..], &[0x57u16][..]);
        let both = [(7, Arg::Literal(who)), (8, Arg::Literal(guild))];
        assert_eq!(
            invitation_line(0, guild, who),
            coded(0x8097, &[(7, Arg::Literal(guild))])
        );
        assert_eq!(invitation_line(1, guild, who), coded(0x734, &both));
        assert_eq!(invitation_line(2, guild, who), coded(0x8098, &both));
        assert_eq!(invitation_line(3, guild, who), None);
        assert!(invited_by(who, 46_306).is_some());
        assert_ne!(invited_by(who, 46_306), invited_by(who, 46_307));
    }

    /// Who may ask a guild into the alliance, and the line that says why not:
    /// the leading guild's leader, from guild level 20, in a faction. The box
    /// shows with the inviting line only. Catches a box shown to someone the
    /// server refuses, or the wrong reason.
    #[test]
    fn the_alliance_invite_box_shows_with_its_own_line_only() {
        for (leads, level, faction, help) in [
            (false, 40, 0, 0x818c),
            (true, 19, 0, 0x818d),
            (true, 20, super::super::NO_FACTION, 0x818a),
            (true, 20, 0, 0x202),
        ] {
            assert_eq!(super::super::ally_help(leads, level, faction), help);
            assert_eq!(
                super::super::ally_invite(leads, level, faction),
                help == 0x202
            );
        }
        assert_eq!(super::super::ally_joined(0, false), None);
        assert!(super::super::ally_joined(46_306, false).is_some());
        assert_ne!(
            super::super::ally_joined(46_306, true),
            super::super::ally_joined(46_306, false)
        );
        let plain = super::super::coded(0x1f8, &[]);
        assert_eq!(
            (super::super::ally_header(3, 1), plain.is_some()),
            (plain, true)
        );
        assert_ne!(
            super::super::ally_header(2, 2),
            super::super::ally_header(2, 1)
        );
    }

    /// The month is the client's 2 629 744 s: one second short is four
    /// weeks; a year is 31 556 926 s.
    #[test]
    fn a_month_is_the_clients_rounded_length() {
        assert_eq!(elapsed(2_629_744), (MONTH, 1));
        assert_eq!(elapsed(2_629_743), (WEEK, 4));
        assert_eq!(elapsed(31_556_926), (YEAR, 1));
        assert_eq!(elapsed(59), (SECOND, 59));
        assert_eq!(elapsed(3_599), (MINUTE, 59));
    }

    /// The alliance page's buttons for a chosen guild: the hall by its level,
    /// the own guild's row, the leader's kick and rescind. Catches a rule
    /// dropped or turned round.
    #[test]
    fn the_alliance_buttons_follow_the_chosen_guild() {
        use super::super::{AllyFacts, ally_button as b, ally_buttons};
        let ally = AllyFacts {
            own: false,
            chosen: true,
            invited: false,
            leader: false,
            level: 0x28,
            leads: false,
            my_rank: 5,
            in_hall: false,
            can_travel: true,
            idle: true,
        };
        let own = AllyFacts { own: true, ..ally };
        for (facts, wanted) in [
            (ally, vec![(b::VISIT_HALL, true)]),
            (
                AllyFacts {
                    level: 0x27,
                    ..ally
                },
                vec![(b::VISIT_HALL, false)],
            ),
            (
                AllyFacts {
                    idle: false,
                    ..ally
                },
                vec![(b::VISIT_HALL, false)],
            ),
            (
                AllyFacts {
                    chosen: false,
                    ..ally
                },
                vec![(b::VISIT_HALL, false)],
            ),
            (
                AllyFacts {
                    can_travel: false,
                    ..ally
                },
                vec![],
            ),
            (
                AllyFacts {
                    in_hall: true,
                    ..ally
                },
                vec![(b::VISIT_HALL, true)],
            ),
            (
                AllyFacts {
                    leads: true,
                    ..ally
                },
                vec![(b::VISIT_HALL, true), (b::KICK, true)],
            ),
            (
                AllyFacts {
                    leads: true,
                    invited: true,
                    ..ally
                },
                vec![(b::VISIT_HALL, false), (b::RESCIND, true)],
            ),
            (own, vec![(b::VISIT_HALL, true), (b::LEAVE, true)]),
            (AllyFacts { my_rank: 4, ..own }, vec![(b::VISIT_HALL, true)]),
            (
                AllyFacts {
                    leader: true,
                    leads: true,
                    in_hall: true,
                    ..own
                },
                vec![(b::LEAVE_HALL, true), (b::LEAVE, false)],
            ),
        ] {
            assert_eq!(ally_buttons(facts), wanted, "{facts:?}");
        }
    }

    /// A guest invite costs 100 gold, opens a 20-unit edit and sends
    /// transaction 9; a guild invite costs 1 000.
    #[test]
    fn the_invite_rows_follow_the_invite_type() {
        let guest = invite_spec(1).expect("guest");
        assert_eq!((guest.gold, guest.max_chars), (100, 20));
        assert_eq!(guest.transaction, Transaction::InviteGuest);
        assert_eq!(invite_spec(0).map(|s| s.gold), Some(1_000));
        assert_eq!(invite_spec(3), None);
    }
}
