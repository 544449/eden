//! `BuildId` and the key blob from one executable into a `LinkConfig`.
//! The retail test is `#[ignore]`: set `EDEN_GAME_EXE_DIR` to the directory
//! holding the retail executables. No network anywhere.

#![allow(
    clippy::arithmetic_side_effects,
    reason = "virtual addresses over a fixed synthetic PE geometry"
)]

use std::path::Path;

use eden_account::crypto::{CLIENT_KEY_BLOB_LEN, DH_VALUE_LEN, DhParams, PrivateExponent};
use eden_account::msg::{ComputerName, Guid, MachineId, UserName};
use eden_exedata::pe::PeImage;
use eden_exedata::synthetic::{IMAGE_BASE, PeBuilder, SCN_CODE_EXEC_READ, SCN_INIT_READ};

use super::{
    ExeInputsError, ExeLinkInputs, HostNameError, LinkConfig, LinkConfigError, LiveSources,
    live_link_config_with,
};
use crate::servers::CustomKey;

#[test]
fn a_missing_executable_is_a_read_error() {
    let missing = Path::new(env!("CARGO_MANIFEST_DIR")).join("no-such-gw.exe");
    assert!(matches!(
        ExeLinkInputs::from_exe(&missing),
        Err(ExeInputsError::Read(_))
    ));
}

#[test]
fn a_file_that_is_not_a_pe_is_refused_before_any_search() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    assert!(matches!(
        ExeLinkInputs::from_exe(&manifest),
        Err(ExeInputsError::Pe(_))
    ));
}

// --- an offline image: the two functions and the blob, nothing else ----------
//
// A minimal PE32 (one `.text`, one `.rdata`) from `eden-exedata`'s one
// builder (`synthetic`, feature `test-support`). The code bytes
// are the client's, spelled out because pinning them is the point.

const TEXT_RVA: u32 = 0x1000;
const RDATA_RVA: u32 = 0x2000;
/// A build number far past any real client's, inside
/// `idiom::build_id`'s credible range `0x8000..=0xFFFF`.
const SYNTHETIC_BUILD: u32 = 0xF00D;
/// The blob's body byte: `0xAB` renders as `171` or `ab`, never elsewhere here.
const BLOB_FILL: u8 = 0xAB;

/// `BuildId`: `CC ; B8 id ; C3 ; CC`, a function returning a constant
/// (`idiom::build_id`'s shape).
fn build_id_fn(build: u32) -> Vec<u8> {
    let mut out = vec![0xCC, 0xB8];
    out.extend_from_slice(&build.to_le_bytes());
    out.extend_from_slice(&[0xC3, 0xCC]);
    out
}

/// The client key accessor returning `blob_va`.
fn get_client_key(blob_va: u32) -> Vec<u8> {
    let mut out = vec![
        0x55, 0x8B, 0xEC, 0x8B, 0x45, 0x08, 0xC7, 0x00, 0x88, 0, 0, 0, 0xB8,
    ];
    out.extend_from_slice(&blob_va.to_le_bytes());
    out.extend_from_slice(&[0x5D, 0xC3, 0xCC]);
    out
}

/// A version-1 blob: `{1, g = 4, BLOB_FILL...}`.
fn blob() -> Vec<u8> {
    let mut out = 1u32.to_le_bytes().to_vec();
    out.extend_from_slice(&4u32.to_le_bytes());
    out.resize(CLIENT_KEY_BLOB_LEN, BLOB_FILL);
    out
}

/// A PE32 whose `.text` holds `code` and whose `.rdata` holds `rdata`.
fn pe(code: &[u8], rdata: &[u8]) -> Vec<u8> {
    PeBuilder::new()
        .section(*b".text\0\0\0", TEXT_RVA, SCN_CODE_EXEC_READ, code.to_vec())
        .section(*b".rdata\0\0", RDATA_RVA, SCN_INIT_READ, rdata.to_vec())
        .build()
}

/// Offline: the pair comes out of one synthetic image, and no rendering of it
/// — nor of the `LinkConfig` it builds — carries a blob byte.
#[test]
fn an_offline_image_yields_the_pair_and_no_rendering_carries_a_blob_byte() {
    let mut code = vec![0xCC; 16];
    code.extend_from_slice(&build_id_fn(SYNTHETIC_BUILD));
    code.extend_from_slice(&get_client_key(IMAGE_BASE + RDATA_RVA));
    let bytes = pe(&code, &blob());
    let image = PeImage::parse(&bytes).unwrap();

    let inputs = ExeLinkInputs::from_image(&image).expect("both functions, one blob");
    assert_eq!(inputs.build_id(), SYNTHETIC_BUILD);
    for rendered in [format!("{inputs:?}"), format!("{inputs:#?}")] {
        let lower = rendered.to_lowercase();
        assert!(
            !lower.contains("171") && !lower.contains("ab,") && !lower.contains("0xab"),
            "{rendered}"
        );
        assert!(rendered.contains("136"), "{rendered}");
    }

    let config = LinkConfig::from_exe_inputs(
        inputs,
        PrivateExponent::new([7; DH_VALUE_LEN]),
        UserName::new("Wyatt".to_owned()),
        ComputerName::new("Wyatt-PC".to_owned()),
        MachineId::new(Guid::new([0xCD; Guid::LEN])),
        0,
        0,
    );
    assert_eq!(config.build_id, SYNTHETIC_BUILD);
    assert_eq!(config.key_blob.as_slice(), blob().as_slice());
    let rendered = format!("{config:?} {config:#?}").to_lowercase();
    assert!(
        !rendered.contains("171") && !rendered.contains("ab,"),
        "{rendered}"
    );
}

/// No `BuildId` is an error, never a build id of `0` paired with a blob.
#[test]
fn an_image_without_build_id_is_refused_not_zeroed() {
    let mut code = vec![0xCC; 16];
    code.extend_from_slice(&get_client_key(IMAGE_BASE + RDATA_RVA));
    let bytes = pe(&code, &blob());
    let image = PeImage::parse(&bytes).unwrap();
    assert!(matches!(
        ExeLinkInputs::from_image(&image),
        Err(ExeInputsError::NoBuildId)
    ));
}

/// `live_link_config_with` over a synthetic executable in the temp directory:
/// the pair from the file, the names as given, and one machine id across two
/// assemblies (the record is written once). A custom key replaces the blob
/// and nothing else. No network.
#[test]
fn live_sources_assemble_a_config_with_a_stable_machine_id() {
    let mut code = vec![0xCC; 16];
    code.extend_from_slice(&build_id_fn(SYNTHETIC_BUILD));
    code.extend_from_slice(&get_client_key(IMAGE_BASE + RDATA_RVA));
    let dir = std::env::temp_dir().join(format!("eden-live-sources-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let exe = dir.join("Gw.exe");
    std::fs::write(&exe, pe(&code, &blob())).unwrap();
    let sources = LiveSources {
        exe,
        system_guid_record: dir.join("system-guid.dat"),
        user_name: "eden-test".to_owned(),
        computer_name: "EDEN-TEST".to_owned(),
    };
    assert_eq!(format!("{sources:?}"), "LiveSources { .. }");

    let first = live_link_config_with(&sources, None).expect("every input has a source");
    assert_eq!(first.build_id, SYNTHETIC_BUILD);
    assert_eq!(first.key_blob.as_slice(), blob().as_slice());
    assert_eq!(first.user_name.as_str_on_wire(), "eden-test");
    assert_eq!(first.computer_name.as_str_on_wire(), "EDEN-TEST");
    assert_eq!((first.motd_crc, first.language), (0, 0));
    // A group of its own: the modulus as the synthetic blob's, the server's
    // public value below it.
    let mut custom = [BLOB_FILL; CLIENT_KEY_BLOB_LEN];
    custom[..8].copy_from_slice(&[1, 0, 0, 0, 4, 0, 0, 0]);
    custom[8 + DH_VALUE_LEN..].fill(0x35);
    let key = CustomKey::from_blob(custom).expect("a valid group");
    let second = live_link_config_with(&sources, Some(&key)).expect("again");
    assert_eq!(second.key_blob, custom);
    assert_eq!(second.build_id, SYNTHETIC_BUILD);
    assert_eq!(
        first.machine_id.as_guid_on_wire(),
        second.machine_id.as_guid_on_wire()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Names retail could not send are refused, before the executable's inputs
/// are spent and without the name in the text.
#[test]
fn host_names_retail_cannot_send_are_refused() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let sources = |user: &str, computer: &str| LiveSources {
        exe: manifest.join("no-such-gw.exe"),
        system_guid_record: manifest.join("no-such-record"),
        user_name: user.to_owned(),
        computer_name: computer.to_owned(),
    };
    // The executable is read first: a missing one is that refusal.
    assert!(matches!(
        live_link_config_with(&sources("u", "PC"), None),
        Err(LinkConfigError::Executable(_))
    ));
    for computer in ["", "lower-pc", "SIXTEEN-CHARS-PC", "NÄME"] {
        assert_eq!(
            super::computer_name(computer).err(),
            Some(HostNameError::ComputerName)
        );
    }
    for user in [String::new(), "a".repeat(32)] {
        assert_eq!(super::user_name(&user).err(), Some(HostNameError::UserName));
    }
    assert!(super::computer_name("EDEN-TEST1").is_ok());
    assert!(super::user_name(&"a".repeat(31)).is_ok());
    let text = HostNameError::ComputerName.to_string();
    assert!(!text.contains("lower-pc"), "{text}");
}

/// The retail executables (`crate::retail_exes`, oldest build first; an older
/// build without the key blob is passed over): build id and blob come from
/// the same file, the blob is a valid DH group for `eden-account`, and nothing
/// of it reaches `Debug`. At least one executable supplies them.
#[test]
#[ignore = "needs the retail executables; set EDEN_GAME_EXE_DIR"]
fn a_retail_executable_supplies_its_own_build_id_and_key_blob() {
    let Some(exes) = crate::retail_exes::executables() else {
        return;
    };
    let mut supplied = 0;
    for retail in &exes {
        let exe = &retail.path;
        let file = exe.display();
        let inputs = match ExeLinkInputs::from_exe(exe) {
            Ok(inputs) => inputs,
            Err(e) if supplied == 0 => {
                println!("{file} (build {}): an older build, {e}", retail.build);
                continue;
            }
            Err(e) => panic!("{file}: {e}"),
        };
        supplied += 1;
        let build = retail.build;
        assert_ne!(build, 0, "{file}: a build id");
        assert_eq!(inputs.build_id(), build, "{file}");
        let rendered = format!("{inputs:?}");
        assert!(
            rendered.contains("key_blob_len: 136") && !rendered.contains(", 0,"),
            "{rendered}"
        );

        let config = LinkConfig::from_exe_inputs(
            inputs,
            PrivateExponent::new([7; DH_VALUE_LEN]),
            UserName::new("Wyatt".to_owned()),
            ComputerName::new("Wyatt-PC".to_owned()),
            MachineId::new(Guid::new([0xCD; Guid::LEN])),
            0,
            0,
        );
        assert_eq!(config.build_id, build);
        DhParams::from_client_key_blob(&config.key_blob)
            .unwrap_or_else(|e| panic!("{file}: the blob is not a DH group: {e}"));
    }
    assert!(
        supplied > 0,
        "no executable supplies a build id and key blob"
    );
}
