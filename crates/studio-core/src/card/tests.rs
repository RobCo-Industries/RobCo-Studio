// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use studio_sys::{Entry, PackOpts, SealOpts, build_card, rimg_crc, rimg_pack};

/// The size of every test card, the size of a nightly card: FAT32.
const MIB: usize = 64;

/// A sealed `BOOT` image of `subtype`, loaded at `load`, of `version`.
fn boot(subtype: i64, load: i64, version: u32) -> Vec<u8> {
    rimg_pack(
        &[0u8; 64],
        &PackOpts {
            seal: SealOpts {
                image_version: Some(version),
                ..SealOpts::default()
            },
            magic: "BOOT",
            subtype,
            load_addr: load,
            ..PackOpts::default()
        },
    )
    .unwrap()
}

/// A sealed ROM, Deitrix, of `version`.
fn rom(version: u32) -> Vec<u8> {
    rimg_pack(
        &[0u8; 64],
        &PackOpts {
            seal: SealOpts {
                image_version: Some(version),
                title: Some("ROM"),
                ..SealOpts::default()
            },
            magic: "ROM1",
            subtype: 0,
            load_addr: 0x40_0000,
            ..PackOpts::default()
        },
    )
    .unwrap()
}

/// A sealed holotape program of `kind`, 0 or 1.
fn program(kind: i64, title: &str) -> Vec<u8> {
    rimg_pack(
        &[0u8; 32],
        &PackOpts {
            seal: SealOpts {
                title: Some(title),
                ..SealOpts::default()
            },
            magic: "ROBCO78",
            subtype: kind,
            load_addr: 0x80_0000,
            ..PackOpts::default()
        },
    )
    .unwrap()
}

/// A data item of `kind`, laid out by the spec's table and sealed with
/// the CRC of the linked library. `kind` may be any value, so a test can
/// make an item of a kind the library does not know.
fn data_item(kind: u32, title: &str, icon: bool) -> Vec<u8> {
    let payload = b"HELLO";
    let size = 0x140 + payload.len();
    let mut b = vec![0u8; size];
    b[0..4].copy_from_slice(&0xEAFF_FFFEu32.to_le_bytes());
    b[0x20..0x28].copy_from_slice(b"ROBCO78\0");
    b[0x28..0x2A].copy_from_slice(&1u16.to_le_bytes());
    b[0x2A..0x2C].copy_from_slice(&64u16.to_le_bytes());
    b[0x2C..0x30].copy_from_slice(&1u32.to_le_bytes());
    b[0x34..0x38].copy_from_slice(&(size as u32).to_le_bytes());
    b[0x38..0x3C].copy_from_slice(&(size as u32).to_le_bytes());
    b[0x40..0x44].copy_from_slice(&0x0002_0000u32.to_le_bytes());
    b[0x48..0x4C].copy_from_slice(&kind.to_le_bytes());
    b[0x60..0x60 + title.len()].copy_from_slice(title.as_bytes());
    if icon {
        b[0xA0 + 17] = 0x80;
    }
    b[0x120..0x124].copy_from_slice(&0x140u32.to_le_bytes());
    b[0x124..0x128].copy_from_slice(&(payload.len() as u32).to_le_bytes());
    b[0x140..].copy_from_slice(payload);
    let crc = rimg_crc(&b).unwrap();
    b[0x3C..0x40].copy_from_slice(&crc.to_le_bytes());
    b
}

/// `1.2.3` as an image version.
const V123: u32 = 0x01_02_03;

/// The files of a good terminal card, paths without the first `/`.
fn terminal_files() -> Vec<(String, Vec<u8>)> {
    vec![
        ("RETROS.IMG".into(), boot(5, 0x8000, 0x00_01_00)),
        ("ROBCO/MFBOOT.SYS".into(), boot(4, 0x20_0000, 0x00_02_00)),
        ("ROBCO/UOS.SYS".into(), boot(0, 0x40_0000, 0x00_03_00)),
        ("ROBCO/VERSIONS.TXT".into(), versions_txt(None).into_bytes()),
        ("UOS/HOLO/NOTE.HTP".into(), data_item(4, "Note", false)),
    ]
}

/// The files of a good Pip-Boy card.
fn pipboy_files() -> Vec<(String, Vec<u8>)> {
    vec![
        ("PIPOS.IMG".into(), boot(6, 0x8000, 0x00_05_00)),
        ("PIPBOY/ROM1.ROM".into(), rom(V123)),
        (
            "PIPBOY/VERSIONS.TXT".into(),
            versions_txt(None).into_bytes(),
        ),
        ("PIPBOY/HOLO/GAME.HTP".into(), program(0, "Game")),
        ("PIPBOY/HOLO/SONG.HTP".into(), data_item(3, "Song", true)),
    ]
}

/// A card of `files`. The folders of each path are made first.
fn card(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut dirs: Vec<String> = Vec::new();
    for (path, _) in files {
        let parts: Vec<&str> = path.split('/').collect();
        for n in 1..parts.len() {
            let d = parts[..n].join("/");
            if !dirs.contains(&d) {
                dirs.push(d);
            }
        }
    }
    let mut entries: Vec<Entry<'_>> = dirs
        .iter()
        .map(|d| Entry {
            path: d,
            data: None,
        })
        .collect();
    entries.extend(files.iter().map(|(p, d)| Entry {
        path: p,
        data: Some(d),
    }));
    build_card(MIB, &entries).unwrap()
}

/// `files` with `path` replaced by `data`, or removed when `data` is `None`.
fn with(
    mut files: Vec<(String, Vec<u8>)>,
    path: &str,
    data: Option<Vec<u8>>,
) -> Vec<(String, Vec<u8>)> {
    files.retain(|(p, _)| p != path);
    if let Some(d) = data {
        files.push((path.into(), d));
    }
    files
}

const COMMITS: [&str; 6] = [
    "1111111111111111111111111111111111111111",
    "2222222222222222222222222222222222222222",
    "3333333333333333333333333333333333333333",
    "4444444444444444444444444444444444444444",
    "5555555555555555555555555555555555555555",
    "6666666666666666666666666666666666666666",
];

/// A version table of a night, as the nightly plan writes it. `wrong`
/// names one repository whose commit cell is wrong.
fn versions_txt(wrong: Option<&str>) -> String {
    let mut s = String::from(
        "# Night\n\n| Repository | Ref | Commit | Library | Pip-OS | Behind main | Image tag | Note |\n|---|---|---|---|---|---|---|---|\n",
    );
    for (r, c) in crate::suite::REPOSITORIES.iter().zip(COMMITS) {
        let short = if Some(*r) == wrong {
            "abcdefabcdef"
        } else {
            &c[..12]
        };
        s.push_str(&format!("| {r} | `main` | {short} | | | 0 | | |\n"));
    }
    s
}

/// The one verdict of `check` on `subject`.
fn find<'a>(r: &'a Report, check: Check, subject: &str) -> &'a Verdict {
    let all: Vec<&Verdict> = r
        .verdicts
        .iter()
        .filter(|v| v.check == check && v.subject == subject)
        .collect();
    assert_eq!(all.len(), 1, "{check} {subject:?} in {:#?}", r.verdicts);
    all[0]
}

fn run(img: &[u8]) -> Report {
    check(img)
}

#[test]
fn names_are_the_words_of_the_spec() {
    let names: Vec<&str> = Check::ALL.iter().map(|c| c.name()).collect();
    assert_eq!(
        names,
        [
            "layout", "chain", "image", "item", "firmware", "manifest", "version", "commits",
            "sums"
        ]
    );
    assert_eq!(State::Held.to_string(), "held");
    assert_eq!(State::Failed.to_string(), "failed");
    assert_eq!(State::NotRun.to_string(), "not run");
    assert_eq!(Chain::Terminal.to_string(), "terminal");
    assert_eq!(Chain::Pipboy.to_string(), "pipboy");
}

#[test]
fn a_good_terminal_card_holds_layout_and_chain() {
    let r = run(&card(&terminal_files()));
    assert_eq!(r.chain, Some(Chain::Terminal));
    assert_eq!(find(&r, Check::Layout, "").state, State::Held);
    assert_eq!(find(&r, Check::Chain, "").state, State::Held);
}

#[test]
fn a_good_pipboy_card_holds_layout_and_chain() {
    let r = run(&card(&pipboy_files()));
    assert_eq!(r.chain, Some(Chain::Pipboy));
    assert_eq!(find(&r, Check::Chain, "").state, State::Held);
}

#[test]
fn bytes_that_are_no_card_fail_layout_and_block_the_chain() {
    let r = run(b"no card at all");
    assert_eq!(r.chain, None);
    let v = find(&r, Check::Layout, "");
    assert_eq!(v.state, State::Failed);
    assert!(v.detail.contains("shorter than one sector"), "{}", v.detail);
    assert_eq!(find(&r, Check::Chain, "").state, State::NotRun);
}

/// A change that breaks a card.
type Breaker = fn(&mut Vec<u8>);

#[test]
fn each_fault_of_the_mbr_fails_layout() {
    let good = card(&terminal_files());
    let cases: [(&str, Breaker); 6] = [
        ("55 AA", |c| c[511] = 0),
        ("type 0x0B", |c| c[0x1C2] = 0x0B),
        ("not 2048", |c| c[0x1C6] = 0x01),
        ("no sectors", |c| c[0x1CA..0x1CE].fill(0)),
        ("passes the end", |c| c.truncate(c.len() - 512)),
        ("other than the first", |c| c[0x1CE + 4] = 0x0C),
    ];
    for (want, break_it) in cases {
        let mut img = good.clone();
        break_it(&mut img);
        let r = run(&img);
        let v = find(&r, Check::Layout, "");
        assert_eq!(v.state, State::Failed, "{want}");
        assert!(v.detail.contains(want), "{want}: {}", v.detail);
        assert_eq!(find(&r, Check::Chain, "").state, State::NotRun);
    }
}

#[test]
fn a_fat16_volume_fails_layout() {
    let mut img = build_card(16, &[]).unwrap();
    // Make the MBR say FAT32 with LBA, as a released card does.
    img[0x1C2] = 0x0C;
    let v = run(&img).verdicts[0].clone();
    assert_eq!(v.check, Check::Layout);
    assert_eq!(v.state, State::Failed);
    assert!(v.detail.contains("FAT16"), "{}", v.detail);
}

#[test]
fn a_partition_with_no_volume_fails_layout() {
    let mut img = card(&terminal_files());
    // Wipe the boot sector of the volume.
    let at = 2048 * 512;
    img[at..at + 512].fill(0);
    let v = find(&run(&img), Check::Layout, "").clone();
    assert_eq!(v.state, State::Failed);
    assert!(v.detail.contains("does not mount"), "{}", v.detail);
}

#[test]
fn a_card_with_both_first_stages_fails_chain() {
    let files = with(
        terminal_files(),
        "PIPOS.IMG",
        Some(boot(6, 0x8000, 0x00_05_00)),
    );
    let r = run(&card(&files));
    assert_eq!(r.chain, None);
    let v = find(&r, Check::Chain, "");
    assert_eq!(v.state, State::Failed);
    assert!(v.detail.contains("both"), "{}", v.detail);
}

#[test]
fn a_card_with_neither_first_stage_fails_chain() {
    let files = with(terminal_files(), "RETROS.IMG", None);
    let r = run(&card(&files));
    assert_eq!(r.chain, None);
    let v = find(&r, Check::Chain, "");
    assert_eq!(v.state, State::Failed);
    assert!(v.detail.contains("neither"), "{}", v.detail);
}

#[test]
fn the_card_bytes_do_not_change() {
    let img = card(&terminal_files());
    let before = img.clone();
    let _ = run(&img);
    assert!(img == before, "check changed the card");
}
