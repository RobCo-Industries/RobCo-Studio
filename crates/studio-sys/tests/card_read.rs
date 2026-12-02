// SPDX-License-Identifier: GPL-3.0-or-later

//! Cards read through a read only mount: `card_file` and `card_entries`
//! give back what `build_card` wrote, and the image keeps every byte.

use studio_sys::{
    CardEntry, Entry, Error, build_card, card_entries, card_entries_within, card_file, read_back,
};

/// FAT16 and FAT32, the two sizes every test runs on.
const SIZES: [usize; 2] = [16, 64];

/// Deterministic bytes.
fn pattern(len: usize, seed: u32) -> Vec<u8> {
    (0..len as u32)
        .map(|i| ((seed.wrapping_add(i).wrapping_mul(2_654_435_761)) >> 24) as u8)
        .collect()
}

/// SHA-256, FIPS 180-4, small and slow, for the test only.
fn sha256(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    for block in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (i, c) in block.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(*c);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *x = x.wrapping_add(y);
        }
    }
    h.iter().map(|x| format!("{x:08x}")).collect()
}

/// A card of three levels and nine entries, in creation order.
fn tree() -> Vec<(&'static str, Option<Vec<u8>>)> {
    vec![
        ("BOOT", None),
        ("Readme.TXT", Some(b"read me\n".to_vec())),
        ("EMPTY.TXT", Some(Vec::new())),
        ("BOOT/KERNEL.IMG", Some(pattern(5000, 1))),
        ("BOOT/SUB", None),
        ("Long name of a file.txt", Some(b"long name\n".to_vec())),
        ("BOOT/SUB/DEEP.BIN", Some(pattern(70_000, 2))),
        ("BOOT/CFG", None),
        ("BOOT/CFG/K3.CFG", Some(b"[k3]\nx = 1\n".to_vec())),
    ]
}

fn build(mib: usize, tree: &[(&str, Option<Vec<u8>>)]) -> Result<Vec<u8>, Error> {
    let entries: Vec<Entry<'_>> = tree
        .iter()
        .map(|(path, data)| Entry {
            path,
            data: data.as_deref(),
        })
        .collect();
    build_card(mib, &entries)
}

#[test]
fn card_file_reads_what_was_written() {
    let t = tree();
    for mib in SIZES {
        let mut img = build(mib, &t).unwrap();
        for (path, data) in &t {
            if let Some(d) = data {
                assert_eq!(&card_file(&mut img, path).unwrap(), d, "{mib} MiB {path}");
            }
        }
        assert!(card_file(&mut img, "EMPTY.TXT").unwrap().is_empty());
    }
}

#[test]
fn card_file_changes_no_byte() {
    let t = tree();
    for mib in SIZES {
        let mut img = build(mib, &t).unwrap();
        let before = sha256(&img);
        for _ in 0..10 {
            card_file(&mut img, "BOOT/SUB/DEEP.BIN").unwrap();
        }
        assert_eq!(sha256(&img), before, "{mib} MiB");
    }
}

#[test]
fn card_file_reports_a_missing_file() {
    let mut img = build(16, &tree()).unwrap();
    let back = read_back(&mut img, "NOPE.TXT").unwrap_err().code;
    assert_eq!(back, -6, "FS_ERR_NOENT");
    assert_eq!(card_file(&mut img, "NOPE.TXT").unwrap_err().code, back);
}

#[test]
fn card_file_refuses_a_folder() {
    let mut img = build(16, &tree()).unwrap();
    let e = card_file(&mut img, "BOOT/SUB").unwrap_err();
    assert_eq!(e.code, -9, "FS_ERR_ISDIR: {e}");
}

/// The card size plus one sector: larger than the card, small enough that
/// code which allocates the claimed size first still fails safely.
#[test]
fn card_file_refuses_a_size_the_card_cannot_hold() {
    let mut img = build(16, &[("BIG.TXT", Some(b"big".to_vec()))]).unwrap();
    let at = img
        .windows(11)
        .position(|w| w == b"BIG     TXT")
        .expect("the short entry is on the card");
    let claim = u32::try_from(img.len() + 512).unwrap();
    img[at + 28..at + 32].copy_from_slice(&claim.to_le_bytes());
    let e = card_file(&mut img, "BIG.TXT").unwrap_err();
    assert!(e.text.contains("larger than the card"), "{e}");
}

#[test]
fn a_card_with_no_partition_is_an_error() {
    let mut zeros = vec![0u8; 16 * 1024 * 1024];
    assert!(card_file(&mut zeros, "A.TXT").is_err());
    let mut short = vec![0u8; 100];
    assert!(card_file(&mut short, "A.TXT").is_err());
}

fn e(path: &str, is_dir: bool, size: u32) -> CardEntry {
    es(path, is_dir, size, "")
}

fn es(path: &str, is_dir: bool, size: u32, short: &str) -> CardEntry {
    CardEntry {
        short_name: short.to_string(),
        path: path.to_string(),
        is_dir,
        size,
        attr: if is_dir { 0x10 } else { 0x20 },
    }
}

/// The entries of [`tree`], in the documented order.
fn tree_entries() -> Vec<CardEntry> {
    vec![
        e("BOOT", true, 0),
        es("Readme.TXT", false, 8, "README.TXT"),
        e("EMPTY.TXT", false, 0),
        es("Long name of a file.txt", false, 10, "LONGNA~1.TXT"),
        e("BOOT/KERNEL.IMG", false, 5000),
        e("BOOT/SUB", true, 0),
        e("BOOT/CFG", true, 0),
        e("BOOT/SUB/DEEP.BIN", false, 70_000),
        e("BOOT/CFG/K3.CFG", false, 11),
    ]
}

#[test]
fn entries_of_an_empty_card() {
    for mib in SIZES {
        let mut img = build(mib, &[]).unwrap();
        assert_eq!(card_entries(&mut img).unwrap(), Vec::new(), "{mib} MiB");
    }
}

#[test]
fn entries_list_files_and_folders() {
    let mut img = build(16, &tree()).unwrap();
    assert_eq!(card_entries(&mut img).unwrap(), tree_entries());
}

#[test]
fn entries_are_the_same_on_fat16_and_fat32() {
    let t = tree();
    let fat16 = card_entries(&mut build(16, &t).unwrap()).unwrap();
    let fat32 = card_entries(&mut build(64, &t).unwrap()).unwrap();
    assert_eq!(fat16, fat32);
    assert_eq!(fat32, tree_entries());
}

#[test]
fn entries_change_no_byte() {
    let t = tree();
    for mib in SIZES {
        let mut img = build(mib, &t).unwrap();
        let before = sha256(&img);
        card_entries(&mut img).unwrap();
        assert_eq!(sha256(&img), before, "{mib} MiB");
    }
}

#[test]
fn entries_keep_the_stored_spelling() {
    let mut img = build(16, &tree()).unwrap();
    let list = card_entries(&mut img).unwrap();
    assert!(list.iter().any(|e| e.path == "Readme.TXT"), "{list:?}");
    assert!(!list.iter().any(|e| e.path == "README.TXT"), "{list:?}");
}

#[test]
fn entries_twice_give_the_same_list() {
    let mut img = build(16, &tree()).unwrap();
    let a = card_entries(&mut img).unwrap();
    let b = card_entries(&mut img).unwrap();
    assert!(!a.is_empty());
    assert_eq!(a, b);
}

#[test]
fn entries_stop_at_the_depth_limit() {
    let mut img = build(16, &[("A", None), ("A/B", None), ("A/B/C", None)]).unwrap();
    let err = card_entries_within(&mut img, 2, 1000).unwrap_err();
    assert!(err.text.contains("depth"), "{err}");
    assert_eq!(card_entries_within(&mut img, 3, 1000).unwrap().len(), 3);
}

#[test]
fn entries_stop_at_the_count_limit() {
    let t: Vec<(&str, Option<Vec<u8>>)> = ["A.TXT", "B.TXT", "C.TXT", "D.TXT", "E.TXT", "F.TXT"]
        .into_iter()
        .map(|p| (p, Some(b"x".to_vec())))
        .collect();
    let mut img = build(16, &t).unwrap();
    let err = card_entries_within(&mut img, 32, 5).unwrap_err();
    assert!(err.text.contains("entries"), "{err}");
    assert_eq!(card_entries_within(&mut img, 32, 6).unwrap().len(), 6);
}

fn le16(img: &[u8], at: usize) -> usize {
    usize::from(u16::from_le_bytes([img[at], img[at + 1]]))
}

/// A folder of 600 entries whose second cluster is cut from its chain. A
/// walk that reads the whole folder first meets the broken chain, while a
/// walk that stops at the limit never reads that far.
#[test]
fn entries_stop_at_the_count_limit_before_reading_the_rest() {
    let names: Vec<String> = (0..600).map(|i| format!("BULK/F{i:03}.TXT")).collect();
    let mut t: Vec<(&str, Option<Vec<u8>>)> = vec![("BULK", None)];
    t.extend(names.iter().map(|p| (p.as_str(), Some(Vec::new()))));
    let mut img = build(16, &t).unwrap();
    let part = u32::from_le_bytes(img[0x1C6..0x1CA].try_into().unwrap()) as usize * 512;
    let bps = le16(&img, part + 11);
    let cluster_bytes = bps * usize::from(img[part + 13]);
    assert!(600 * 32 > cluster_bytes, "the folder spans clusters");
    let fat = part + le16(&img, part + 14) * bps;
    let at = img
        .windows(11)
        .position(|w| w == b"BULK       ")
        .expect("the short entry is on the card");
    let first = le16(&img, at + 26);
    // A next cluster of 1 is never valid: the chain is broken.
    img[fat + 2 * first..fat + 2 * first + 2].copy_from_slice(&1u16.to_le_bytes());
    let err = card_entries_within(&mut img, 32, 3).unwrap_err();
    assert!(err.text.contains("entries"), "{err}");
}

#[test]
fn every_listed_file_can_be_read() {
    let mut img = build(64, &tree()).unwrap();
    let list = card_entries(&mut img).unwrap();
    assert!(!list.is_empty());
    for entry in list.iter().filter(|e| !e.is_dir) {
        let data = card_file(&mut img, &entry.path).unwrap();
        assert_eq!(data.len(), entry.size as usize, "{}", entry.path);
    }
}

/// `build_card` cannot set an attribute, so the test sets the attribute
/// byte of the short directory entry by hand: hidden on one file, system
/// on another. Both are listed with their bits.
#[test]
fn entries_list_hidden_and_system_files() {
    let t = vec![
        ("HIDDEN.TXT", Some(b"h".to_vec())),
        ("SYSTEM.TXT", Some(b"s".to_vec())),
    ];
    let mut img = build(16, &t).unwrap();
    for (name, bit) in [(b"HIDDEN  TXT", 0x02u8), (b"SYSTEM  TXT", 0x04u8)] {
        let at = img
            .windows(11)
            .position(|w| w == name)
            .expect("the short entry is on the card");
        img[at + 11] |= bit;
    }
    let list = card_entries(&mut img).unwrap();
    let paths: Vec<(&str, u8)> = list.iter().map(|e| (e.path.as_str(), e.attr)).collect();
    assert_eq!(paths, vec![("HIDDEN.TXT", 0x22), ("SYSTEM.TXT", 0x24)]);
}

/// A file with a long name lists its 8.3 name beside it. A name that is
/// already 8.3 in upper case has no separate short name.
#[test]
fn entries_give_the_short_name_of_a_long_named_file() {
    for mib in SIZES {
        let t = vec![
            ("A long file name.text", Some(b"x".to_vec())),
            ("PLAIN.TXT", Some(b"y".to_vec())),
        ];
        let mut img = build(mib, &t).unwrap();
        let list = card_entries(&mut img).unwrap();
        let names: Vec<(&str, &str)> = list
            .iter()
            .map(|e| (e.path.as_str(), e.short_name.as_str()))
            .collect();
        assert_eq!(
            names,
            vec![("A long file name.text", "ALONGF~1.TEX"), ("PLAIN.TXT", "")],
            "{mib} MiB"
        );
    }
}
