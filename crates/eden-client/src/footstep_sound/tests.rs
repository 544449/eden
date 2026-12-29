#![allow(clippy::unwrap_used, reason = "test fixtures")]

use super::{
    ActionContext, CONTACT_RANGED_RADIUS, CONTACT_SOURCE_FALLBACK, ContactLink, ContactSounds,
    MATERIAL_NONE, action, contact_key, contact_radius, contact_source, contact_source_of_damage,
    material_mask, pain_intrinsic,
};

/// A step's token: `foot + (class + (tile − 1)·10)·2 − 2`, class 0 as 2;
/// tile 0 and a class past ten's last tile have none; tile 12 repeats tile
/// 2's row. Fails on the feet or the tiles' stride swapped, or class 0 read as
/// class 0. Pins the table's first and last words.
#[test]
fn a_steps_token_is_indexed_by_tile_class_and_foot() {
    use super::{FOOTSTEP_TOKENS, footstep_token};
    assert_eq!(footstep_token(0, 1, 1), Some(0xd519_7425));
    assert_eq!(footstep_token(1, 1, 1), Some(0xd519_74af));
    assert_eq!(footstep_token(0, 2, 1), Some(0xd519_7636));
    assert_eq!(footstep_token(0, 0, 1), footstep_token(0, 2, 1));
    assert_eq!(footstep_token(0, 1, 2), Some(0x3634_eaa8));
    assert_eq!(footstep_token(1, 10, 12), Some(0x3634_f798));
    assert_eq!(footstep_token(0, 1, 0), None);
    assert_eq!(footstep_token(0, 1, 13), None);
    assert_eq!(FOOTSTEP_TOKENS[20..40], FOOTSTEP_TOKENS[220..240]);
}

/// The intrinsic tokens by intrinsic: the land sound first, none past the
/// fifth. Fails on the table cut short.
#[test]
fn the_intrinsic_tokens_are_by_intrinsic() {
    use super::{INTRINSIC_LAND, INTRINSIC_PAIN, IntrinsicSounds};
    let sounds = IntrinsicSounds::new();
    assert_eq!(sounds.token(INTRINSIC_LAND), Some(0x300f_0aa8));
    assert_eq!(sounds.token(INTRINSIC_PAIN[2]), Some(0x7f99_cf5d));
    assert_eq!(sounds.token(5), None);
}

/// **THE VICTIM'S CLASS FLAGS MAP TO TEN MATERIAL BITS, NONE TO 8**.
/// Fails on a flag passed through unmapped, or an empty mask (which the contact
/// sound asserts against).
#[test]
fn class_flags_map_to_material_bits() {
    assert_eq!(material_mask(0), MATERIAL_NONE);
    assert_eq!(material_mask(1), 1);
    assert_eq!(material_mask(0x8 | 0x800), 0x40 | 0x2);
    assert_eq!(material_mask(0x4000 | 0x2000 | 0x100), 0x200 | 0x10 | 0x100);
    assert_eq!(material_mask(0x2), MATERIAL_NONE, "an unmapped flag");
}

/// **A DAMAGE TYPE PICKS ITS SOURCE, ANY OTHER 3**. Fails on the type passed
/// through as the source.
#[test]
fn a_damage_type_picks_its_source() {
    let pairs = [
        (3, 9),
        (4, 0xc),
        (5, 0xd),
        (6, 8),
        (7, 10),
        (0xd, 10),
        (8, 0xe),
        (0xb, 0xb),
    ];
    for (damage, source) in pairs {
        assert_eq!(contact_source_of_damage(damage), source, "{damage}");
    }
    assert_eq!(contact_source_of_damage(0), 3);
    assert_eq!(contact_source_of_damage(9), 3);
}

/// **THE PAIN SOUND IS A ROLL UNDER TWICE THE HIT, BY SIZE**
/// (the damage effect). Fails on every hit grunting, or the size thresholds
/// swapped.
#[test]
fn pain_is_a_roll_under_twice_the_hit() {
    assert_eq!(pain_intrinsic(0.0, 0.0), None);
    assert_eq!(pain_intrinsic(-0.1, 0.3), None, "0.3 >= 0.2");
    assert_eq!(pain_intrinsic(-0.1, 0.1), Some(2));
    assert_eq!(pain_intrinsic(-0.25, 0.1), Some(3));
    assert_eq!(pain_intrinsic(-0.6, 0.9), Some(4));
    assert_eq!(pain_intrinsic(0.2, 0.0), None, "a heal: -2·d < 0 <= roll");
}

fn fixture() -> ContactSounds {
    let mut by_key = std::collections::HashMap::new();
    by_key.insert(contact_key(1, 0x2), 1001);
    by_key.insert(contact_key(1, 0x40), 1002);
    by_key.insert(contact_key(CONTACT_SOURCE_FALLBACK, 0x2), 3001);
    let mut defaults = vec![None; 15];
    defaults[9] = Some(9001);
    ContactSounds {
        by_key,
        defaults,
        pairs: vec![[0, 0]; 10],
        fallback: Some(0x3713_74d6),
        rand: crate::footprints::Rand::default(),
    }
}

/// **A HIT PLAYS ITS SOURCE'S SOUND FOR ONE OF THE VICTIM'S MATERIALS;
/// SOURCE 0 WITHOUT A MODEL SOUND PLAYS AS 3** (the contact sound).
/// Fails on the source ignored, the mask's other bits read, or source 0 silent.
#[test]
fn a_hit_plays_its_sources_sound_for_one_material() {
    let mut sounds = fixture();
    assert_eq!(sounds.sound(None, 1, 0x2), Some(1001));
    assert_eq!(sounds.sound(None, 1, 0x40), Some(1002));
    assert_eq!(sounds.sound(None, 1, 0x4), None, "no record");
    assert_eq!(sounds.sound(None, 1, 0), None, "an empty mask");
    assert_eq!(sounds.sound(None, 0, 0x2), Some(3001), "source 0 → 3");
    assert_eq!(
        sounds.sound(None, 0, 0x4),
        None,
        "source 0's own default: none"
    );
    assert_eq!(sounds.sound(None, 9, 0x4), Some(9001), "source 9's default");
    let picked = sounds.sound(None, 1, 0x2 | 0x40).unwrap();
    assert!([1001, 1002].contains(&picked));
}

/// **THE ACTION CONTEXT LINKS A HIT TO THE LAST EXECUTE STILL QUEUED**:
/// an attack execute links its attacker; a warmup in between clears it; a context
/// whose action left the queue links nothing; a later execute replaces an earlier one.
/// Fails on a hit with no attacker, one linked through a warmup, or one linked after
/// its action ran.
#[test]
fn the_action_context_links_the_last_execute_still_queued() {
    use crate::casting::notify as n;
    const A: u32 = 7;
    const B: u32 = 9;
    let mut context = ActionContext::default();
    assert_eq!(context.link(|_, _| Some(0)), None, "nothing set");
    context.notify(n::ATTACK_EXECUTE, A);
    let linked =
        context.link(|agent, act| (agent == A && act == action::ATTACK_EXECUTE).then_some(0));
    assert_eq!(
        linked,
        Some(ContactLink {
            attacker: A,
            action: action::ATTACK_EXECUTE,
            damage: 0
        })
    );
    assert_eq!(context.link(|_, _| None), None, "the action ran");
    context.notify(n::AURA_ON, B);
    assert!(
        context.link(|_, _| Some(0)).is_some(),
        "an aura moves nothing"
    );
    context.notify(n::SKILL_WARMUP, B);
    assert_eq!(context.link(|_, _| Some(0)), None, "a warmup clears");
    context.set(B, action::MISSILE_LAND);
    let land = context.link(|_, _| Some(4)).unwrap();
    assert_eq!(
        (land.attacker, land.action, land.damage),
        (B, action::MISSILE_LAND, 4)
    );
    context.notify(n::SPELL_EXECUTE, A);
    assert_eq!(
        context.link(|_, _| Some(0)).map(|l| l.action),
        Some(action::SPELL_EXECUTE)
    );
}

/// **THE DAMAGE EFFECT'S SOURCE BY ACTION, AND THE CONTACT HIT'S
/// RADIUS**: a
/// missile's landing plays its damage type's source, a spell's execute
/// none, anything else the weapon's; the radius is 2000 only for a local
/// bow, wand or staff. Fails on the weapon's source on a landing, a sound on a
/// spell, or a ranged radius for a melee wield or a foreign attacker.
#[test]
fn the_linked_action_picks_the_contact_source() {
    use crate::agent_model::wield::{WIELD_BOW, WIELD_T, WIELD_WEAPON};
    let link = |act: u32, damage: u32| ContactLink {
        attacker: 1,
        action: act,
        damage,
    };
    assert_eq!(contact_source(&link(action::ATTACK_EXECUTE, 0), 7), Some(7));
    assert_eq!(
        contact_source(&link(action::MISSILE_EXECUTE, 0), 1),
        Some(1)
    );
    assert_eq!(contact_source(&link(action::MISSILE_LAND, 5), 1), Some(0xd));
    assert_eq!(contact_source(&link(action::MISSILE_LAND, 1), 1), Some(3));
    assert_eq!(contact_source(&link(action::SPELL_EXECUTE, 0), 7), None);
    assert_eq!(contact_radius(true, WIELD_BOW), CONTACT_RANGED_RADIUS);
    assert_eq!(contact_radius(true, WIELD_T), 0.0);
    assert_eq!(contact_radius(true, WIELD_WEAPON), 0.0);
    assert_eq!(contact_radius(false, WIELD_BOW), 0.0);
}

/// **THE CONTACT SOUND SETS A HIT'S SCRIPT VARIABLES ONLY WHEN TRUE, AND
/// THE CONTACT HIT PICKS BLOW 2 FOR A CRITICAL** (`(flags & 1) << 1`). Fails on
/// a zero written for a plain hit, or blow 1 for a critical.
#[test]
fn a_hits_variables_and_blow_follow_critical_and_dead() {
    use super::{CONTACT_VAR_CRITICAL, CONTACT_VAR_DEAD, contact_blow, contact_vars};
    assert_eq!(contact_vars(false, false).len(), 0);
    assert_eq!(contact_vars(true, false), [(CONTACT_VAR_CRITICAL, 1)]);
    assert_eq!(contact_vars(false, true), [(CONTACT_VAR_DEAD, 1)]);
    assert_eq!(
        contact_vars(true, true),
        [(CONTACT_VAR_CRITICAL, 1), (CONTACT_VAR_DEAD, 1)]
    );
    assert_eq!((contact_blow(false), contact_blow(true)), (0, 2));
}

/// The contact sound tables and the blow models read out of the game
/// executable (`EDEN_GAME_EXE`, or the one beside `EDEN_GAME_DAT`).
///
/// ```text
/// EDEN_GAME_DAT=<archive> cargo test -p eden-client --lib -- --ignored retail_contact_sounds
/// ```
#[test]
#[ignore = "requires the real Gw.exe"]
fn retail_contact_sounds() {
    let Some(exe) = std::env::var_os("EDEN_GAME_EXE")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("EDEN_GAME_DAT")
                .map(|d| std::path::PathBuf::from(d).with_file_name("Gw.exe"))
        })
    else {
        crate::retail_dat::skip("EDEN_GAME_DAT is unset");
        return;
    };
    let sounds = ContactSounds::read(&exe).unwrap();
    super::read_contact_blow_files(&exe).unwrap();
    assert!(!sounds.is_empty());
}

/// The miss sound's file is `\x3e45\x0104` = file id
/// 0x3e45 - 0xff00ff + 0x104 * 0xff00, its flags and its three variables
/// (the high bit position of the mask: 8 → 3, 0x200 → 9).
#[test]
fn the_miss_sound_is_the_clients() {
    use super::{MISS_SOUND, miss_play_flags, miss_vars};
    assert_eq!(
        MISS_SOUND,
        crate::agent_model::cast::dat_name([0x3e45, 0x0104])
    );
    assert_eq!((miss_play_flags(false), miss_play_flags(true)), (1, 0x2001));
    assert_eq!(
        miss_vars(5, 2, 8),
        [(0x590b_a63d, 5), (0x590b_c47e, 2), (0x590b_c668, 3)]
    );
    assert_eq!(miss_vars(0, 0, 0x208)[2], (0x590b_c668, 9));
}
