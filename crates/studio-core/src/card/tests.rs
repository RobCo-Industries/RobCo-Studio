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

/// Sets the CRC of a test image after a change, with the library's CRC.
fn reseal(img: &mut [u8]) {
    let crc = rimg_crc(img).unwrap();
    img[0x3C..0x40].copy_from_slice(&crc.to_le_bytes());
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
    b[0x40..0x44].copy_from_slice(&0x0001_0000u32.to_le_bytes());
    b[0x48..0x4C].copy_from_slice(&kind.to_le_bytes());
    b[0x60..0x60 + title.len()].copy_from_slice(title.as_bytes());
    if icon {
        b[0xA0 + 17] = 0x80;
    }
    b[0x120..0x124].copy_from_slice(&0x140u32.to_le_bytes());
    b[0x124..0x128].copy_from_slice(&(payload.len() as u32).to_le_bytes());
    b[0x140..].copy_from_slice(payload);
    reseal(&mut b);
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

/// The versions of the good manifest, by repository.
const VERSIONS: [&str; 6] = ["0.9.0", "0.1.0", "0.2.0", "0.3.0", "0.5.0", "1.2.3"];

/// The good manifest, with the version of `repo` changed to `version`.
fn manifest_with(repo: &str, version: &str) -> String {
    let repos: Vec<String> = crate::suite::REPOSITORIES
        .iter()
        .zip(VERSIONS.iter().zip(COMMITS))
        .map(|(r, (v, c))| {
            let v = if *r == repo { version } else { v };
            format!("\"{r}\": {{\"version\": \"{v}\", \"commit\": \"{c}\"}}")
        })
        .collect();
    format!(
        "{{\"suite\": \"suite-2026.12\", \"repositories\": {{{}}}}}",
        repos.join(", ")
    )
}

/// The good manifest.
fn manifest_json() -> String {
    manifest_with("", "")
}

/// A version table of a night, as a nightly run writes it. `wrong`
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
    check(img, None, None)
}

/// The path the tests give a manifest.
const MANIFEST: &str = "suite.json";

fn run_m(img: &[u8], manifest: &str) -> Report {
    check(
        img,
        Some(Named {
            name: MANIFEST,
            bytes: manifest.as_bytes(),
        }),
        None,
    )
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

/// `img` with the sector count of its first MBR entry set to `count`.
fn with_count(img: &[u8], count: u32) -> Vec<u8> {
    let mut img = img.to_vec();
    img[0x1CA..0x1CE].copy_from_slice(&count.to_le_bytes());
    img
}

/// The total sector count the FAT32 volume of `img` states: the 32-bit
/// field at `0x20` of the first sector of the partition.
fn volume_sectors(img: &[u8]) -> u32 {
    let at = 2048 * 512 + 0x20;
    u32::from_le_bytes([img[at], img[at + 1], img[at + 2], img[at + 3]])
}

#[test]
fn a_partition_smaller_than_its_volume_fails_layout() {
    let good = card(&terminal_files());
    let total = volume_sectors(&good);
    assert!(total > 1);
    for count in [1, total - 1] {
        let r = run(&with_count(&good, count));
        let v = find(&r, Check::Layout, "");
        assert_eq!(v.state, State::Failed, "count {count}");
        // A count of 1 already fails the mount; one sector short mounts.
        let want = if count == 1 {
            "does not mount"
        } else {
            "smaller than"
        };
        assert!(v.detail.contains(want), "{}", v.detail);
        assert_eq!(find(&r, Check::Chain, "").state, State::NotRun);
        assert_eq!(find(&r, Check::Firmware, "").state, State::NotRun);
    }
}

#[test]
fn a_partition_as_large_as_its_volume_holds_layout() {
    let good = card(&terminal_files());
    let r = run(&with_count(&good, volume_sectors(&good)));
    assert_eq!(find(&r, Check::Layout, "").state, State::Held);
}

#[test]
fn a_fat32_volume_with_no_total_sector_count_fails_layout() {
    let mut img = card(&terminal_files());
    let at = 2048 * 512 + 0x20;
    img[at..at + 4].fill(0);
    let v = find(&run(&img), Check::Layout, "").clone();
    assert_eq!(v.state, State::Failed);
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

/// The `(subject, state)` of every verdict of `check`.
fn lines(r: &Report, check: Check) -> Vec<(String, State)> {
    r.verdicts
        .iter()
        .filter(|v| v.check == check)
        .map(|v| (v.subject.clone(), v.state))
        .collect()
}

fn held(subjects: &[&str]) -> Vec<(String, State)> {
    subjects
        .iter()
        .map(|s| (s.to_string(), State::Held))
        .collect()
}

#[test]
fn a_good_terminal_card_holds_every_image_and_item() {
    let r = run(&card(&terminal_files()));
    assert_eq!(
        lines(&r, Check::Image),
        held(&[
            "/RETROS.IMG",
            "/ROBCO/MFBOOT.SYS",
            "/ROBCO/UOS.SYS",
            "/UOS/HOLO/NOTE.HTP"
        ])
    );
    assert_eq!(lines(&r, Check::Item), held(&["/UOS/HOLO/NOTE.HTP"]));
    let v = find(&r, Check::Item, "/UOS/HOLO/NOTE.HTP");
    assert_eq!(v.detail, "kind text, title \"Note\", no icon");
}

#[test]
fn a_good_pipboy_card_holds_every_image_and_item() {
    let r = run(&card(&pipboy_files()));
    assert_eq!(
        lines(&r, Check::Image),
        held(&[
            "/PIPOS.IMG",
            "/PIPBOY/ROM1.ROM",
            "/PIPBOY/HOLO/GAME.HTP",
            "/PIPBOY/HOLO/SONG.HTP"
        ])
    );
    assert_eq!(
        find(&r, Check::Item, "/PIPBOY/HOLO/GAME.HTP").detail,
        "kind game, title \"Game\", no icon"
    );
    assert_eq!(
        find(&r, Check::Item, "/PIPBOY/HOLO/SONG.HTP").detail,
        "kind audio, title \"Song\", icon"
    );
}

#[test]
fn every_optional_terminal_image_is_checked_when_present() {
    let files = with(
        with(
            with(
                terminal_files(),
                "ROBCO/MFBOOT.BAK",
                Some(boot(4, 0x20_0000, 0x00_02_00)),
            ),
            "ROBCO/MAINT.SYS",
            Some(boot(2, 0x40_0000, 0x00_02_00)),
        ),
        "ROBCO/DIAG.SYS",
        Some(boot(3, 0x40_0000, 0x00_02_00)),
    );
    let r = run(&card(&files));
    assert_eq!(
        lines(&r, Check::Image),
        held(&[
            "/RETROS.IMG",
            "/ROBCO/MFBOOT.SYS",
            "/ROBCO/MFBOOT.BAK",
            "/ROBCO/MAINT.SYS",
            "/ROBCO/DIAG.SYS",
            "/ROBCO/UOS.SYS",
            "/UOS/HOLO/NOTE.HTP"
        ])
    );
}

#[test]
fn a_file_the_table_does_not_know_is_no_fault() {
    let files = with(
        terminal_files(),
        "ROBCO/BOOT.CFG",
        Some(b"[boot]\n".to_vec()),
    );
    let files = with(files, "UOS/HOLO/README.TXT", Some(b"hi".to_vec()));
    let r = run(&card(&files));
    assert!(r.verdicts.iter().all(|v| v.state == State::Held), "{r:#?}");
}

/// Runs a terminal card with one file changed and returns the `image`
/// verdict of `subject`, after checking that every other check reports.
fn image_fault(path: &str, data: Option<Vec<u8>>, subject: &str) -> Verdict {
    let r = run(&card(&with(terminal_files(), path, data)));
    for c in [Check::Layout, Check::Chain, Check::Item, Check::Firmware] {
        assert!(r.verdicts.iter().any(|v| v.check == c), "{c} is missing");
    }
    let v = find(&r, Check::Image, subject).clone();
    assert_eq!(v.state, State::Failed, "{v:?}");
    v
}

#[test]
fn a_required_image_the_card_lacks_fails() {
    let v = image_fault("ROBCO/UOS.SYS", None, "/ROBCO/UOS.SYS");
    assert!(v.detail.starts_with("nofile"), "{}", v.detail);
}

#[test]
fn an_image_in_the_wrong_slot_fails_bounds() {
    let uos = boot(0, 0x40_0000, 0x00_03_00);
    let v = image_fault("ROBCO/MFBOOT.SYS", Some(uos), "/ROBCO/MFBOOT.SYS");
    assert!(v.detail.starts_with("bounds"), "{}", v.detail);
}

#[test]
fn an_image_of_the_wrong_subtype_in_the_same_slot_fails_bounds() {
    let maint = boot(2, 0x40_0000, 0x00_03_00);
    let v = image_fault("ROBCO/UOS.SYS", Some(maint), "/ROBCO/UOS.SYS");
    assert_eq!(v.detail, "bounds: the subtype is 2, the row wants 0");
}

#[test]
fn an_image_of_the_wrong_magic_fails_magic() {
    let v = image_fault("RETROS.IMG", Some(rom(V123)), "/RETROS.IMG");
    assert_eq!(v.detail, "magic");
}

#[test]
fn an_image_with_a_bad_header_version_fails_version() {
    let mut img = boot(5, 0x8000, 0x00_01_00);
    img[0x28] = 2;
    let v = image_fault("RETROS.IMG", Some(img), "/RETROS.IMG");
    assert_eq!(v.detail, "version");
}

#[test]
fn an_image_of_another_size_than_its_entry_fails_size() {
    let mut img = boot(5, 0x8000, 0x00_01_00);
    img.push(0);
    let v = image_fault("RETROS.IMG", Some(img), "/RETROS.IMG");
    assert_eq!(v.detail, "size");
}

#[test]
fn an_image_of_another_abi_major_fails_abi() {
    let mut img = boot(5, 0x8000, 0x00_01_00);
    img[0x42] = 2;
    reseal(&mut img);
    let v = image_fault("RETROS.IMG", Some(img), "/RETROS.IMG");
    assert_eq!(v.detail, "abi");
}

#[test]
fn an_image_with_a_wrong_crc_fails_crc() {
    let mut img = boot(5, 0x8000, 0x00_01_00);
    let last = img.len() - 1;
    img[last] ^= 0xFF;
    let v = image_fault("RETROS.IMG", Some(img), "/RETROS.IMG");
    assert_eq!(v.detail, "crc");
}

#[test]
fn an_optional_image_that_is_present_and_broken_fails() {
    let mut img = boot(4, 0x20_0000, 0x00_02_00);
    let last = img.len() - 1;
    img[last] ^= 0xFF;
    let v = image_fault("ROBCO/MFBOOT.BAK", Some(img), "/ROBCO/MFBOOT.BAK");
    assert_eq!(v.detail, "crc");
}

#[test]
fn a_label_in_the_pipboy_folder_fails_bounds_and_its_item_is_not_run() {
    let files = with(
        pipboy_files(),
        "PIPBOY/HOLO/TAPE.HTP",
        Some(data_item(5, "Tape", false)),
    );
    let r = run(&card(&files));
    let v = find(&r, Check::Image, "/PIPBOY/HOLO/TAPE.HTP");
    assert_eq!(v.state, State::Failed);
    assert_eq!(v.detail, "bounds: kind 5 is not allowed in /PIPBOY/HOLO");
    let i = find(&r, Check::Item, "/PIPBOY/HOLO/TAPE.HTP");
    assert_eq!(i.state, State::NotRun);
    assert_eq!(
        find(&r, Check::Item, "/PIPBOY/HOLO/SONG.HTP").state,
        State::Held
    );
}

#[test]
fn a_kind_other_than_text_in_the_terminal_folder_fails_bounds() {
    for kind in [0u32, 1, 2, 3, 5] {
        let item = if kind < 2 {
            program(i64::from(kind), "P")
        } else {
            data_item(kind, "D", false)
        };
        let v = image_fault("UOS/HOLO/NOTE.HTP", Some(item), "/UOS/HOLO/NOTE.HTP");
        assert_eq!(
            v.detail,
            format!("bounds: kind {kind} is not allowed in /UOS/HOLO")
        );
    }
}

#[test]
fn a_broken_item_fails_its_step_before_its_kind() {
    let mut item = data_item(5, "Tape", false);
    item[0x20] = b'X';
    let v = image_fault("UOS/HOLO/NOTE.HTP", Some(item), "/UOS/HOLO/NOTE.HTP");
    assert_eq!(v.detail, "magic");
}

#[test]
fn an_item_of_an_unknown_kind_holds_and_is_named_by_its_number() {
    for (files, folder) in [
        (pipboy_files(), "PIPBOY/HOLO"),
        (terminal_files(), "UOS/HOLO"),
    ] {
        let path = format!("{folder}/NEW.HTP");
        let r = run(&card(&with(files, &path, Some(data_item(7, "New", true)))));
        let subject = format!("/{path}");
        let v = find(&r, Check::Image, &subject);
        assert_eq!(v.state, State::Held, "{v:?}");
        let i = find(&r, Check::Item, &subject);
        assert_eq!(i.state, State::Held);
        assert_eq!(i.detail, "kind 7, title \"New\", icon");
    }
}

#[test]
fn an_unknown_kind_still_runs_steps_1_to_3() {
    let mut item = data_item(7, "New", false);
    item.push(0);
    let v = image_fault("UOS/HOLO/NOTE.HTP", Some(item), "/UOS/HOLO/NOTE.HTP");
    assert_eq!(v.detail, "size");
}

#[test]
fn items_come_sorted_by_the_bytes_of_their_names() {
    let files = with(
        with(
            pipboy_files(),
            "PIPBOY/HOLO/B.HTP",
            Some(data_item(4, "B", false)),
        ),
        "PIPBOY/HOLO/A_.HTP",
        Some(data_item(4, "A", false)),
    );
    let r = run(&card(&files));
    let subjects: Vec<String> = lines(&r, Check::Item).into_iter().map(|l| l.0).collect();
    assert_eq!(
        subjects,
        [
            "/PIPBOY/HOLO/A_.HTP",
            "/PIPBOY/HOLO/B.HTP",
            "/PIPBOY/HOLO/GAME.HTP",
            "/PIPBOY/HOLO/SONG.HTP"
        ]
    );
}

/// A good terminal card with `extra` files added, paths without the
/// first `/`.
fn terminal_with(extra: Vec<(&str, Vec<u8>)>) -> Report {
    let mut files = terminal_files();
    for (path, data) in extra {
        files = with(files, path, Some(data));
    }
    run(&card(&files))
}

/// The subjects of the lines of `check`, in order.
fn subjects(r: &Report, check: Check) -> Vec<String> {
    lines(r, check).into_iter().map(|l| l.0).collect()
}

#[test]
fn a_tape_folder_with_a_label_and_two_texts_holds_after_the_loose_files() {
    let r = terminal_with(vec![
        (
            "UOS/HOLO/LOGS/TAPE.HTP",
            data_item(5, "Overseer logs", false),
        ),
        ("UOS/HOLO/LOGS/DAY2.HTP", data_item(4, "Day two", false)),
        ("UOS/HOLO/LOGS/DAY1.HTP", data_item(4, "Day one", false)),
    ]);
    let tape = [
        "/UOS/HOLO/NOTE.HTP",
        "/UOS/HOLO/LOGS/DAY1.HTP",
        "/UOS/HOLO/LOGS/DAY2.HTP",
        "/UOS/HOLO/LOGS/TAPE.HTP",
    ];
    let mut images = vec!["/RETROS.IMG", "/ROBCO/MFBOOT.SYS", "/ROBCO/UOS.SYS"];
    images.extend(tape);
    assert_eq!(lines(&r, Check::Image), held(&images));
    assert_eq!(lines(&r, Check::Item), held(&tape));
    assert_eq!(
        find(&r, Check::Item, "/UOS/HOLO/LOGS/TAPE.HTP").detail,
        "kind label, title \"Overseer logs\", no icon"
    );
    assert_eq!(
        find(&r, Check::Item, "/UOS/HOLO/LOGS/DAY1.HTP").detail,
        "kind text, title \"Day one\", no icon"
    );
}

#[test]
fn a_program_audio_or_data_kind_in_a_tape_folder_fails_bounds() {
    for kind in [0u32, 1, 2, 3] {
        let item = if kind < 2 {
            program(i64::from(kind), "P")
        } else {
            data_item(kind, "D", false)
        };
        let r = terminal_with(vec![("UOS/HOLO/LOGS/DAY1.HTP", item)]);
        let v = find(&r, Check::Image, "/UOS/HOLO/LOGS/DAY1.HTP");
        assert_eq!(v.state, State::Failed);
        assert_eq!(
            v.detail,
            format!("bounds: kind {kind} is not allowed in /UOS/HOLO/LOGS")
        );
        let i = find(&r, Check::Item, "/UOS/HOLO/LOGS/DAY1.HTP");
        assert_eq!(i.state, State::NotRun);
    }
}

#[test]
fn a_label_in_a_tape_folder_holds_only_as_tape_htp() {
    let r = terminal_with(vec![("UOS/HOLO/LOGS/COVER.HTP", data_item(5, "L", false))]);
    let v = find(&r, Check::Image, "/UOS/HOLO/LOGS/COVER.HTP");
    assert_eq!(v.state, State::Failed);
    assert_eq!(v.detail, "bounds: kind 5 is not allowed in /UOS/HOLO/LOGS");
    let r = terminal_with(vec![("UOS/HOLO/LOGS/tape.htp", data_item(5, "L", false))]);
    assert_eq!(
        find(&r, Check::Image, "/UOS/HOLO/LOGS/tape.htp").state,
        State::Held
    );
    assert_eq!(
        find(&r, Check::Item, "/UOS/HOLO/LOGS/tape.htp").state,
        State::Held
    );
}

#[test]
fn a_text_named_tape_htp_in_a_tape_folder_holds() {
    let r = terminal_with(vec![("UOS/HOLO/LOGS/TAPE.HTP", data_item(4, "T", false))]);
    let i = find(&r, Check::Item, "/UOS/HOLO/LOGS/TAPE.HTP");
    assert_eq!(i.state, State::Held);
    assert_eq!(i.detail, "kind text, title \"T\", no icon");
}

#[test]
fn an_unknown_kind_in_a_tape_folder_passes_steps_1_to_3() {
    let r = terminal_with(vec![("UOS/HOLO/LOGS/NEW.HTP", data_item(9, "New", false))]);
    let v = find(&r, Check::Image, "/UOS/HOLO/LOGS/NEW.HTP");
    assert_eq!(v.state, State::Held);
    assert_eq!(v.detail, "kind 9 is unknown: steps 1 to 3 alone");
    assert_eq!(
        find(&r, Check::Item, "/UOS/HOLO/LOGS/NEW.HTP").detail,
        "kind 9, title \"New\", no icon"
    );
}

#[test]
fn a_file_two_folders_down_gets_no_line() {
    let r = terminal_with(vec![
        ("UOS/HOLO/LOGS/DAY1.HTP", data_item(4, "Day one", false)),
        ("UOS/HOLO/LOGS/OLD/DAY0.HTP", data_item(0, "Bad", false)),
    ]);
    assert_eq!(
        subjects(&r, Check::Image)[3..],
        ["/UOS/HOLO/NOTE.HTP", "/UOS/HOLO/LOGS/DAY1.HTP"]
    );
    assert!(r.verdicts.iter().all(|v| v.state == State::Held), "{r:#?}");
}

#[test]
fn a_folder_whose_name_breaks_the_rule_gets_no_lines() {
    for dir in ["LOGS.D", "NINECHARS", "LO$S"] {
        let path = format!("UOS/HOLO/{dir}/DAY1.HTP");
        let r = terminal_with(vec![(&path, data_item(0, "Bad", false))]);
        assert_eq!(
            subjects(&r, Check::Item),
            ["/UOS/HOLO/NOTE.HTP"],
            "folder {dir}"
        );
        assert!(r.verdicts.iter().all(|v| v.state == State::Held), "{r:#?}");
    }
}

#[test]
fn a_folder_that_starts_with_no_letter_or_digit_gets_no_lines() {
    for dir in ["-", "-A", "_X"] {
        let path = format!("UOS/HOLO/{dir}/DAY1.HTP");
        let r = terminal_with(vec![(&path, data_item(0, "Bad", false))]);
        assert_eq!(
            subjects(&r, Check::Item),
            ["/UOS/HOLO/NOTE.HTP"],
            "folder {dir}"
        );
        assert!(r.verdicts.iter().all(|v| v.state == State::Held), "{r:#?}");
    }
}

#[test]
fn a_folder_that_starts_with_a_letter_or_digit_is_a_tape_folder() {
    let r = terminal_with(vec![
        ("UOS/HOLO/A-/DAY1.HTP", data_item(4, "a", false)),
        ("UOS/HOLO/9_X/DAY1.HTP", data_item(4, "b", false)),
    ]);
    assert_eq!(
        subjects(&r, Check::Item),
        [
            "/UOS/HOLO/NOTE.HTP",
            "/UOS/HOLO/9_X/DAY1.HTP",
            "/UOS/HOLO/A-/DAY1.HTP"
        ]
    );
    assert!(r.verdicts.iter().all(|v| v.state == State::Held), "{r:#?}");
}

#[test]
fn a_file_that_is_no_htp_in_a_tape_folder_is_no_fault() {
    let r = terminal_with(vec![("UOS/HOLO/LOGS/README.TXT", b"hi".to_vec())]);
    assert_eq!(subjects(&r, Check::Item), ["/UOS/HOLO/NOTE.HTP"]);
    assert!(r.verdicts.iter().all(|v| v.state == State::Held), "{r:#?}");
}

#[test]
fn tape_folders_in_any_case_come_by_the_bytes_of_their_names() {
    let r = terminal_with(vec![
        ("UOS/HOLO/logs/DAY1.HTP", data_item(4, "a", false)),
        ("UOS/HOLO/a-b/DAY1.HTP", data_item(4, "b", false)),
        ("UOS/HOLO/ZED/DAY1.HTP", data_item(4, "c", false)),
    ]);
    assert_eq!(
        subjects(&r, Check::Item),
        [
            "/UOS/HOLO/NOTE.HTP",
            "/UOS/HOLO/ZED/DAY1.HTP",
            "/UOS/HOLO/a-b/DAY1.HTP",
            "/UOS/HOLO/logs/DAY1.HTP"
        ]
    );
    assert!(r.verdicts.iter().all(|v| v.state == State::Held), "{r:#?}");
}

#[test]
fn two_tape_folders_and_two_loose_files_come_in_the_full_order() {
    let r = terminal_with(vec![
        ("UOS/HOLO/B/TWO.HTP", data_item(4, "2", false)),
        ("UOS/HOLO/B/ONE.HTP", data_item(4, "1", false)),
        ("UOS/HOLO/A/TAPE.HTP", data_item(5, "A", false)),
        ("UOS/HOLO/A/ONE.HTP", data_item(4, "1", false)),
        ("UOS/HOLO/ALPHA.HTP", data_item(4, "Alpha", false)),
    ]);
    let want = [
        "/UOS/HOLO/ALPHA.HTP",
        "/UOS/HOLO/NOTE.HTP",
        "/UOS/HOLO/A/ONE.HTP",
        "/UOS/HOLO/A/TAPE.HTP",
        "/UOS/HOLO/B/ONE.HTP",
        "/UOS/HOLO/B/TWO.HTP",
    ];
    assert_eq!(lines(&r, Check::Item), held(&want));
    assert_eq!(subjects(&r, Check::Image)[3..], want);
}

#[test]
fn a_folder_inside_the_pipboy_folder_is_not_read() {
    let files = with(
        pipboy_files(),
        "PIPBOY/HOLO/LOGS/DAY1.HTP",
        Some(data_item(5, "Bad", false)),
    );
    let r = run(&card(&files));
    assert_eq!(
        subjects(&r, Check::Item),
        ["/PIPBOY/HOLO/GAME.HTP", "/PIPBOY/HOLO/SONG.HTP"]
    );
    assert!(r.verdicts.iter().all(|v| v.state == State::Held), "{r:#?}");
}

#[test]
fn a_damaged_item_in_a_tape_folder_fails_its_image_line() {
    let mut item = data_item(4, "Day one", false);
    let last = item.len() - 1;
    item[last] ^= 0xFF;
    let r = terminal_with(vec![("UOS/HOLO/LOGS/DAY1.HTP", item)]);
    let v = find(&r, Check::Image, "/UOS/HOLO/LOGS/DAY1.HTP");
    assert_eq!(v.state, State::Failed);
    assert_eq!(v.detail, "crc");
    assert_eq!(
        find(&r, Check::Item, "/UOS/HOLO/LOGS/DAY1.HTP").state,
        State::NotRun
    );
}

#[test]
fn without_a_chain_image_and_item_give_one_line_not_run() {
    let files = with(terminal_files(), "RETROS.IMG", None);
    let r = run(&card(&files));
    assert_eq!(lines(&r, Check::Image), [(String::new(), State::NotRun)]);
    assert_eq!(lines(&r, Check::Item), [(String::new(), State::NotRun)]);
}

#[test]
fn each_fault_of_a_data_item_fails_its_step() {
    let cases: [(&str, Breaker); 5] = [
        ("bounds", |b| b[0x124..0x128].fill(0)),
        ("bounds", |b| b[0x30] = 1),
        ("abi", |b| b[0x42] = 2),
        ("crc", |b| {
            let last = b.len() - 1;
            b[last] ^= 0xFF;
        }),
        ("size", |b| {
            b.truncate(0x130);
            b[0x34..0x38].copy_from_slice(&0x130u32.to_le_bytes());
            b[0x38..0x3C].copy_from_slice(&0x130u32.to_le_bytes());
        }),
    ];
    for (want, break_it) in cases {
        let mut item = data_item(4, "Note", false);
        break_it(&mut item);
        if want != "crc" {
            reseal(&mut item);
        }
        let v = image_fault("UOS/HOLO/NOTE.HTP", Some(item), "/UOS/HOLO/NOTE.HTP");
        assert_eq!(v.detail, want);
    }
}

#[test]
fn a_good_card_holds_firmware() {
    let r = run(&card(&pipboy_files()));
    assert_eq!(lines(&r, Check::Firmware), held(&[""]));
}

#[test]
fn a_firmware_file_in_any_folder_and_case_fails_firmware() {
    for path in ["bootcode.bin", "START.ELF", "PIPBOY/HOLO/Fixup.Dat"] {
        let files = with(pipboy_files(), path, Some(b"fw".to_vec()));
        let r = run(&card(&files));
        let v = find(&r, Check::Firmware, "");
        assert_eq!(v.state, State::Failed, "{path}");
        assert!(v.detail.contains(&format!("/{path}")), "{}", v.detail);
        assert_eq!(find(&r, Check::Chain, "").state, State::Held);
    }
}

/// Gives the file whose 8.3 name is `from` the 8.3 name `to`, so its long
/// name stays and its short name changes. A FAT directory entry is 32
/// bytes. In the short entry, bytes 0 to 10 hold the 8.3 name, space
/// padded, with no dot. The long-name entries of a file come just before
/// its short entry: byte 11 of each is the attribute 0x0F, and byte 13 is
/// the checksum of the 11 bytes of the short name. The checksum rule of FAT
/// long names: for each byte, rotate the sum right by one bit, then add the
/// byte, all in 8 bits.
fn rename_short(img: &mut [u8], from: &[u8; 11], to: &[u8; 11]) {
    let at = img
        .windows(11)
        .position(|w| w == from)
        .expect("the short entry is on the card");
    assert_eq!(at % 32, 0, "a directory entry starts on 32 bytes");
    img[at..at + 11].copy_from_slice(to);
    let sum = to.iter().fold(0u8, |s, &b| {
        ((s & 1) << 7).wrapping_add(s >> 1).wrapping_add(b)
    });
    let mut lfn = at;
    while lfn >= 32 && img[lfn - 32 + 11] == 0x0F {
        lfn -= 32;
        img[lfn + 13] = sum;
    }
    assert!(lfn < at, "the file has long-name entries");
}

#[test]
fn a_file_whose_short_name_is_firmware_fails_firmware() {
    let files = with(
        pipboy_files(),
        "Harmless long name.txt",
        Some(b"fw".to_vec()),
    );
    let mut img = card(&files);
    rename_short(&mut img, b"HARMLE~1TXT", b"START   ELF");
    let list = studio_sys::card_entries(&mut img).unwrap();
    let e = list
        .iter()
        .find(|e| e.path == "Harmless long name.txt")
        .expect("the long name is still listed");
    assert_eq!(e.short_name, "START.ELF");
    let r = run(&img);
    let v = find(&r, Check::Firmware, "");
    assert_eq!(v.state, State::Failed);
    assert!(
        v.detail
            .contains("/Harmless long name.txt by its short name START.ELF"),
        "{}",
        v.detail
    );
}

#[test]
fn a_firmware_folder_is_no_firmware_file() {
    let files = with(pipboy_files(), "START.ELF/X.TXT", Some(b"x".to_vec()));
    let r = run(&card(&files));
    assert_eq!(find(&r, Check::Firmware, "").state, State::Held);
}

#[test]
fn without_a_layout_firmware_is_not_run() {
    let r = run(b"no card");
    assert_eq!(find(&r, Check::Firmware, "").state, State::NotRun);
}

#[test]
fn without_a_manifest_no_manifest_version_or_commits_line_comes() {
    let r = run(&card(&terminal_files()));
    for c in [Check::Manifest, Check::Version, Check::Commits] {
        assert!(lines(&r, c).is_empty(), "{c}");
    }
}

#[test]
fn a_good_card_with_its_manifest_holds_every_version() {
    let r = run_m(&card(&terminal_files()), &manifest_json());
    assert_eq!(lines(&r, Check::Manifest), held(&[MANIFEST]));
    assert_eq!(
        lines(&r, Check::Version),
        held(&["/RETROS.IMG", "/ROBCO/MFBOOT.SYS", "/ROBCO/UOS.SYS"])
    );
    let r = run_m(&card(&pipboy_files()), &manifest_json());
    assert_eq!(
        lines(&r, Check::Version),
        held(&["/PIPOS.IMG", "/PIPBOY/ROM1.ROM"])
    );
}

#[test]
fn a_refused_manifest_fails_and_blocks_version() {
    let shape = manifest_json().replace("suite-2026.12", "nope");
    for (text, want) in [
        ("{", "not JSON"),
        ("{\"suite\": 1, \"suite\": 2}", "a key given twice: suite"),
        (shape.as_str(), "1 broken rule"),
    ] {
        let r = run_m(&card(&terminal_files()), text);
        let v = find(&r, Check::Manifest, MANIFEST);
        assert_eq!(v.state, State::Failed);
        assert!(v.detail.contains(want), "{want}: {}", v.detail);
        assert!(!v.detail.contains('\n'), "{}", v.detail);
        assert_eq!(
            lines(&r, Check::Version),
            [
                ("/RETROS.IMG".to_string(), State::NotRun),
                ("/ROBCO/MFBOOT.SYS".to_string(), State::NotRun),
                ("/ROBCO/UOS.SYS".to_string(), State::NotRun),
            ]
        );
        assert_eq!(find(&r, Check::Image, "/RETROS.IMG").state, State::Held);
    }
}

#[test]
fn a_version_that_differs_for_one_image_fails_that_image() {
    let r = run_m(
        &card(&terminal_files()),
        &manifest_with("MFBootAgent", "0.2.1"),
    );
    let v = find(&r, Check::Version, "/ROBCO/MFBOOT.SYS");
    assert_eq!(v.state, State::Failed);
    assert_eq!(
        v.detail,
        "the image seals 0.2.0, the manifest names MFBootAgent 0.2.1"
    );
    assert_eq!(find(&r, Check::Version, "/RETROS.IMG").state, State::Held);
    assert_eq!(
        find(&r, Check::Version, "/ROBCO/UOS.SYS").state,
        State::Held
    );
}

#[test]
fn every_image_of_mfbootagent_must_seal_its_version() {
    let files = with(
        terminal_files(),
        "ROBCO/DIAG.SYS",
        Some(boot(3, 0x40_0000, 0x00_02_01)),
    );
    let r = run_m(&card(&files), &manifest_json());
    assert_eq!(
        find(&r, Check::Version, "/ROBCO/DIAG.SYS").state,
        State::Failed
    );
}

#[test]
fn a_failed_image_blocks_its_version_alone() {
    let r = run_m(
        &card(&with(terminal_files(), "ROBCO/UOS.SYS", None)),
        &manifest_json(),
    );
    assert_eq!(
        find(&r, Check::Version, "/ROBCO/UOS.SYS").state,
        State::NotRun
    );
    assert_eq!(find(&r, Check::Version, "/RETROS.IMG").state, State::Held);
}

#[test]
fn without_a_chain_version_gives_one_line_not_run() {
    let r = run_m(
        &card(&with(terminal_files(), "RETROS.IMG", None)),
        &manifest_json(),
    );
    assert_eq!(lines(&r, Check::Version), [(String::new(), State::NotRun)]);
    assert_eq!(find(&r, Check::Manifest, MANIFEST).state, State::Held);
}

#[test]
fn a_manifest_is_judged_also_when_the_card_is_no_card() {
    let r = run_m(b"no card", "{");
    assert_eq!(find(&r, Check::Manifest, MANIFEST).state, State::Failed);
    assert_eq!(lines(&r, Check::Version), [(String::new(), State::NotRun)]);
}

#[test]
fn a_good_card_holds_commits() {
    let r = run_m(&card(&terminal_files()), &manifest_json());
    assert_eq!(lines(&r, Check::Commits), held(&["/ROBCO/VERSIONS.TXT"]));
    let r = run_m(&card(&pipboy_files()), &manifest_json());
    assert_eq!(lines(&r, Check::Commits), held(&["/PIPBOY/VERSIONS.TXT"]));
}

/// The `commits` verdict of a terminal card whose table is `table`.
fn commits_of(table: Option<String>) -> Verdict {
    let files = with(
        terminal_files(),
        "ROBCO/VERSIONS.TXT",
        table.map(String::into_bytes),
    );
    let r = run_m(&card(&files), &manifest_json());
    find(&r, Check::Commits, "/ROBCO/VERSIONS.TXT").clone()
}

#[test]
fn a_table_with_one_wrong_commit_fails_commits() {
    let v = commits_of(Some(versions_txt(Some("UOS"))));
    assert_eq!(v.state, State::Failed);
    assert_eq!(
        v.detail,
        "UOS: the night built \"abcdefabcdef\", the manifest names 444444444444"
    );
}

#[test]
fn a_card_without_its_table_fails_commits() {
    let v = commits_of(None);
    assert_eq!(v.state, State::Failed);
    assert!(v.detail.contains("lacks"), "{}", v.detail);
}

#[test]
fn a_table_with_a_note_a_missing_row_or_a_row_twice_fails_commits() {
    let good = versions_txt(None);
    let note = good.replace(
        "| UOS | `main` | 444444444444 | | | 0 | | |",
        "| UOS | `main` | 444444444444 | | | 0 | | pin differs |",
    );
    let v = commits_of(Some(note));
    assert_eq!(
        v.detail,
        "UOS: the night notes a pin that differs: pin differs"
    );
    let missing: String = good
        .lines()
        .filter(|l| !l.starts_with("| Deitrix"))
        .map(|l| format!("{l}\n"))
        .collect();
    assert_eq!(
        commits_of(Some(missing)).detail,
        "Deitrix: no row in VERSIONS.txt"
    );
    let twice = format!("{good}| Pip-OS | `main` | 555555555555 | | | 0 | | |\n");
    assert_eq!(
        commits_of(Some(twice)).detail,
        "Pip-OS: 2 rows in VERSIONS.txt, one is expected"
    );
}

#[test]
fn a_refused_manifest_blocks_commits() {
    let r = run_m(&card(&terminal_files()), "[]");
    assert_eq!(
        lines(&r, Check::Commits),
        [("/ROBCO/VERSIONS.TXT".to_string(), State::NotRun)]
    );
}

#[test]
fn without_a_chain_commits_gives_one_line_not_run() {
    let r = run_m(
        &card(&with(terminal_files(), "RETROS.IMG", None)),
        &manifest_json(),
    );
    assert_eq!(lines(&r, Check::Commits), [(String::new(), State::NotRun)]);
}

/// The name the tests give a card file.
const CARD: &str = "robco-pipboy.img";

fn run_s(img: &[u8], sums: &str) -> Report {
    check(
        img,
        None,
        Some(Named {
            name: CARD,
            bytes: sums.as_bytes(),
        }),
    )
}

/// The SHA-256 of `bytes` in lower case hex.
fn sha(bytes: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[test]
fn a_sums_line_with_the_right_sum_holds_sums() {
    let img = card(&pipboy_files());
    let other = "0".repeat(64);
    let sums = format!("{other}  VERSIONS.txt\n{}  {CARD}\n", sha(&img));
    let r = run_s(&img, &sums);
    assert_eq!(lines(&r, Check::Sums), held(&[CARD]));
    assert_eq!(r.verdicts.last().unwrap().check, Check::Sums);
    assert!(lines(&r, Check::Manifest).is_empty());
}

#[test]
fn a_sums_text_with_no_line_for_the_card_fails_sums() {
    let img = card(&pipboy_files());
    let sums = format!("{}  robco-terminal.img\n", sha(&img));
    let v = find(&run_s(&img, &sums), Check::Sums, CARD).clone();
    assert_eq!(v.state, State::Failed);
    assert_eq!(v.detail, "the sums file has 0 lines for robco-pipboy.img");
}

#[test]
fn a_sums_text_with_two_lines_for_the_card_fails_sums() {
    let img = card(&pipboy_files());
    let line = format!("{}  {CARD}\n", sha(&img));
    let v = find(&run_s(&img, &line.repeat(2)), Check::Sums, CARD).clone();
    assert_eq!(v.state, State::Failed);
    assert_eq!(v.detail, "the sums file has 2 lines for robco-pipboy.img");
}

#[test]
fn a_wrong_sum_fails_sums() {
    let img = card(&pipboy_files());
    let wrong = "a".repeat(64);
    let v = find(
        &run_s(&img, &format!("{wrong}  {CARD}\n")),
        Check::Sums,
        CARD,
    )
    .clone();
    assert_eq!(v.state, State::Failed);
    assert!(
        v.detail
            .starts_with(&format!("the card has SHA-256 {}", sha(&img))),
        "{}",
        v.detail
    );
}

#[test]
fn sums_run_also_when_the_card_is_no_card() {
    let img = b"no card".to_vec();
    let r = run_s(&img, &format!("{}  {CARD}\n", sha(&img)));
    assert_eq!(find(&r, Check::Sums, CARD).state, State::Held);
    assert_eq!(find(&r, Check::Layout, "").state, State::Failed);
}

#[test]
fn every_check_holds_on_good_cards_in_the_order_of_the_table() {
    for (files, chain) in [
        (terminal_files(), Chain::Terminal),
        (pipboy_files(), Chain::Pipboy),
    ] {
        let img = card(&files);
        let before = img.clone();
        let sums = format!("{}  {CARD}\n", sha(&img));
        let m = manifest_json();
        let r = check(
            &img,
            Some(Named {
                name: MANIFEST,
                bytes: m.as_bytes(),
            }),
            Some(Named {
                name: CARD,
                bytes: sums.as_bytes(),
            }),
        );
        assert!(img == before, "check changed the card");
        assert_eq!(r.chain, Some(chain));
        assert_eq!(r.count(State::Held), r.verdicts.len(), "{r:#?}");
        let order: Vec<usize> = r
            .verdicts
            .iter()
            .map(|v| Check::ALL.iter().position(|c| *c == v.check).unwrap())
            .collect();
        assert!(order.is_sorted(), "{order:?}");
        let mut seen: Vec<Check> = r.verdicts.iter().map(|v| v.check).collect();
        seen.dedup();
        assert_eq!(seen, Check::ALL);
    }
}

/// An audio item whose 64 title bytes are `title`, sealed so that its
/// header and its CRC hold.
fn item_with_title(title: &[u8; 64]) -> Vec<u8> {
    let mut b = data_item(3, "", false);
    b[0x60..0xA0].copy_from_slice(title);
    reseal(&mut b);
    b
}

/// The `image` and `item` verdicts of an item with `title` on a good
/// Pip-Boy card.
fn title_verdicts(title: &[u8; 64]) -> (Verdict, Verdict) {
    let path = "PIPBOY/HOLO/SONG.HTP";
    let r = run(&card(&with(
        pipboy_files(),
        path,
        Some(item_with_title(title)),
    )));
    let subject = format!("/{path}");
    (
        find(&r, Check::Image, &subject).clone(),
        find(&r, Check::Item, &subject).clone(),
    )
}

/// 64 title bytes: `text`, then NUL padding.
fn padded(text: &[u8]) -> [u8; 64] {
    let mut t = [0u8; 64];
    t[..text.len()].copy_from_slice(text);
    t
}

#[test]
fn a_title_with_a_byte_that_is_not_ascii_fails_item() {
    let (image, item) = title_verdicts(&padded(b"So\x80ng"));
    assert_eq!(image.state, State::Held);
    assert_eq!(item.state, State::Failed);
    assert_eq!(
        item.detail,
        "the META title holds byte 0x80 at 2, which is not ASCII"
    );
}

#[test]
fn a_title_with_bytes_after_its_nul_fails_item() {
    let mut t = padded(b"Song");
    t[10] = b'x';
    let (image, item) = title_verdicts(&t);
    assert_eq!(image.state, State::Held);
    assert_eq!(item.state, State::Failed);
    assert_eq!(
        item.detail,
        "the META title holds byte 0x78 at 10, after its NUL padding began"
    );
}

#[test]
fn a_title_of_64_bytes_with_no_nul_holds_item() {
    let (_, item) = title_verdicts(&[b'A'; 64]);
    assert_eq!(item.state, State::Held);
    assert_eq!(
        item.detail,
        format!("kind audio, title \"{}\", no icon", "A".repeat(64))
    );
}

#[test]
fn an_empty_title_holds_item() {
    let (_, item) = title_verdicts(&[0u8; 64]);
    assert_eq!(item.state, State::Held);
    assert_eq!(item.detail, "kind audio, title \"\", no icon");
}

#[test]
fn each_item_line_names_its_own_kind_title_and_icon() {
    let files = with(
        with(
            pipboy_files(),
            "PIPBOY/HOLO/A.HTP",
            Some(data_item(4, "Alpha", true)),
        ),
        "PIPBOY/HOLO/B.HTP",
        Some(program(1, "Beta")),
    );
    let r = run(&card(&files));
    assert_eq!(
        find(&r, Check::Item, "/PIPBOY/HOLO/A.HTP").detail,
        "kind text, title \"Alpha\", icon"
    );
    assert_eq!(
        find(&r, Check::Item, "/PIPBOY/HOLO/B.HTP").detail,
        "kind utility, title \"Beta\", no icon"
    );
}
