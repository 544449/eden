use super::*;

/// "Log NPC Dialogs" prints a decoded string as GWToolbox's `Update`
/// does: its units (`"0x%X "` each), then its text, both filtered by
/// [`DIALOG_NAME`]; Pause adds nothing; the switch starts off.
/// Fails when the units are printed without `0x` or upper case, the text line
/// is dropped or Pause is not read.
#[test]
fn a_decoded_npc_dialog_prints_its_units_then_its_text() {
    let mut logger = PacketLogger::default();
    assert!(!logger.npc_dialogs);
    let units = [0x108, 0x107, 0x48, 0x69, 0x1];
    assert_eq!(dialog_hex(&units), "0x108 0x107 0x48 0x69 0x1 ");
    assert!(logger.log_dialog(&units, "Hi"));
    let lines: Vec<&str> = logger.lines().iter().map(|l| l.text.as_str()).collect();
    assert_eq!(lines, ["0x108 0x107 0x48 0x69 0x1 ", "Hi"]);
    assert!(logger.lines().iter().all(|l| !l.out));
    assert_eq!(logger.shown("NPC").count(), 2);
    assert_eq!(logger.shown("agent").count(), 0);
    logger.paused = true;
    assert!(!logger.log_dialog(&units, "Hi"));
    assert_eq!(logger.lines().len(), 2);
}
