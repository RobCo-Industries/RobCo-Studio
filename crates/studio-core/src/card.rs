// SPDX-License-Identifier: GPL-3.0-or-later

//! Judges the image of a released card, as a second reader beside the
//! suite's own tools. [`check`] takes the bytes of a card and gives back one
//! [`Verdict`] per check and subject, in the order of the spec's table of
//! checks. It never changes the card: it works on a copy.

use std::fmt;

pub use studio_sys::CardEntry;

/// A check of a card. The text form is the fixed word of the spec.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Check {
    /// The MBR, the partition and the FAT32 volume.
    Layout,
    /// The card holds exactly one chain.
    Chain,
    /// One file of the chain passes its validation steps.
    Image,
    /// One holotape item: its kind, title and icon.
    Item,
    /// No firmware file is on the card.
    Firmware,
    /// The suite manifest parses and keeps its shape.
    Manifest,
    /// One image seals the version the manifest names.
    Version,
    /// The version table of the card agrees with the manifest.
    Commits,
    /// The sums file holds the right SHA-256 of the card.
    Sums,
    /// A boot: one stage of the chain started in its place.
    Stage,
    /// A boot: the last line of the chain came.
    End,
    /// A boot: each marker of the Events table came from a stage its row
    /// names.
    Marker,
    /// A boot: no stage printed a fault, a shell or a halt.
    Clean,
    /// A boot: one input exchange held.
    Input,
}

impl Check {
    /// Every check of a card, in the order of the spec's table.
    pub const ALL: [Check; 9] = [
        Check::Layout,
        Check::Chain,
        Check::Image,
        Check::Item,
        Check::Firmware,
        Check::Manifest,
        Check::Version,
        Check::Commits,
        Check::Sums,
    ];

    /// Every check of a boot, in the order of the spec's table "Checks of
    /// a boot". They come after the checks of [`Check::ALL`].
    pub const BOOT: [Check; 5] = [
        Check::Stage,
        Check::End,
        Check::Marker,
        Check::Clean,
        Check::Input,
    ];

    /// The word of the spec, such as `layout`.
    pub fn name(self) -> &'static str {
        match self {
            Check::Layout => "layout",
            Check::Chain => "chain",
            Check::Image => "image",
            Check::Item => "item",
            Check::Firmware => "firmware",
            Check::Manifest => "manifest",
            Check::Version => "version",
            Check::Commits => "commits",
            Check::Sums => "sums",
            Check::Stage => "stage",
            Check::End => "end",
            Check::Marker => "marker",
            Check::Clean => "clean",
            Check::Input => "input",
        }
    }
}

impl fmt::Display for Check {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// The state of a verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum State {
    /// The check held.
    Held,
    /// The check failed.
    Failed,
    /// The check could not run, because an earlier one failed.
    NotRun,
}

impl State {
    /// The word of the spec: `held`, `failed` or `not run`.
    pub fn name(self) -> &'static str {
        match self {
            State::Held => "held",
            State::Failed => "failed",
            State::NotRun => "not run",
        }
    }
}

impl fmt::Display for State {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// The chain a card holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Chain {
    /// The terminal chain: `/RETROS.IMG` and no `/PIPOS.IMG`.
    Terminal,
    /// The Pip-Boy chain: `/PIPOS.IMG` and no `/RETROS.IMG`.
    Pipboy,
}

impl Chain {
    /// The word of the spec: `terminal` or `pipboy`.
    pub fn name(self) -> &'static str {
        match self {
            Chain::Terminal => "terminal",
            Chain::Pipboy => "pipboy",
        }
    }
}

impl fmt::Display for Chain {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// One check of a card on one subject.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict {
    /// The check.
    pub check: Check,
    /// What the check looked at, such as `/ROBCO/UOS.SYS`. Empty for a check
    /// of the whole card, and when the chain is not known.
    pub subject: String,
    /// Held, failed or not run.
    pub state: State,
    /// Text for a person, on one line. Empty when there is nothing to name.
    pub detail: String,
}

impl Verdict {
    fn new(
        check: Check,
        subject: impl Into<String>,
        state: State,
        detail: impl Into<String>,
    ) -> Self {
        Self {
            check,
            subject: subject.into(),
            state,
            detail: detail.into(),
        }
    }

    /// A check of the whole card, or of a chain that is not known, that
    /// could not run.
    fn not_run(check: Check, detail: &str) -> Self {
        Self::new(check, "", State::NotRun, detail)
    }

    /// A verdict that held or failed by `res`.
    fn of(check: Check, subject: impl Into<String>, res: Result<String, String>) -> Self {
        match res {
            Ok(d) => Self::new(check, subject, State::Held, d),
            Err(d) => Self::new(check, subject, State::Failed, d),
        }
    }
}

/// What [`check`] found: the chain, when `chain` held, and every verdict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// The chain of the card, or `None` when `chain` did not hold.
    pub chain: Option<Chain>,
    /// Every verdict, in the order of the spec's table of checks.
    pub verdicts: Vec<Verdict>,
}

impl Report {
    /// How many verdicts have the state `state`.
    pub fn count(&self, state: State) -> usize {
        self.verdicts.iter().filter(|v| v.state == state).count()
    }
}

/// Judges the image of a released card. `card` is the bytes of the image
/// file. It returns every verdict, in the order of the spec's table: a
/// check runs also after another failed, and a check that an earlier
/// failure blocks is `not run`. Bytes that are no card at all fail
/// `layout`. The function never changes `card`: it mounts a copy. So it
/// needs memory for one more copy of the card, plus the largest file on it.
///
/// With `manifest`, a suite manifest, it adds the checks `manifest`,
/// `version` and `commits`. With `sums`, the text of a `SHA256SUMS` file
/// named by the card's file name, it adds the check `sums`.
pub fn check(card: &[u8], manifest: Option<Named<'_>>, sums: Option<Named<'_>>) -> Report {
    let mut copy = card.to_vec();
    let mut out = Vec::new();
    let entries = match layout(&mut copy) {
        Ok(e) => {
            out.push(Verdict::new(Check::Layout, "", State::Held, ""));
            Some(e)
        }
        Err(d) => {
            out.push(Verdict::new(Check::Layout, "", State::Failed, d));
            None
        }
    };
    let chain = match &entries {
        None => {
            out.push(Verdict::not_run(Check::Chain, "layout failed"));
            None
        }
        Some(e) => {
            let c = chain_of(e);
            out.push(Verdict::of(
                Check::Chain,
                "",
                c.clone().map(|c| c.name().to_string()),
            ));
            c.ok()
        }
    };
    let files = match (&entries, chain) {
        (Some(e), Some(c)) => Some(images(&mut copy, e, c)),
        _ => None,
    };
    match &files {
        None => out.push(Verdict::not_run(Check::Image, "chain did not hold")),
        Some(fs) => out.extend(fs.iter().map(|f| f.verdict.clone())),
    }
    match &files {
        None => out.push(Verdict::not_run(Check::Item, "chain did not hold")),
        Some(fs) => out.extend(fs.iter().filter_map(item)),
    }
    out.push(match &entries {
        None => Verdict::not_run(Check::Firmware, "layout failed"),
        Some(e) => Verdict::of(Check::Firmware, "", firmware(e)),
    });
    if let Some(m) = manifest {
        let parsed = crate::suite::parse(m.bytes);
        out.push(Verdict::of(
            Check::Manifest,
            m.name,
            parsed.as_ref().map(|_| String::new()).map_err(refusal),
        ));
        let parsed = parsed.ok();
        match &files {
            None => out.push(Verdict::not_run(Check::Version, "chain did not hold")),
            Some(fs) => out.extend(fs.iter().filter_map(|f| version(f, parsed.as_ref()))),
        }
        out.push(match (chain, &entries, &parsed) {
            (None, _, _) | (_, None, _) => Verdict::not_run(Check::Commits, "chain did not hold"),
            (Some(c), _, None) => Verdict::new(
                Check::Commits,
                versions_path(c),
                State::NotRun,
                "manifest failed",
            ),
            (Some(c), Some(e), Some(m)) => Verdict::of(
                Check::Commits,
                versions_path(c),
                commits(&mut copy, e, c, m),
            ),
        });
    }
    if let Some(sm) = sums {
        out.push(Verdict::of(Check::Sums, sm.name, sum(card, sm)));
    }
    Report {
        chain,
        verdicts: out,
    }
}

/// What [`first_stage`] found: the checks `layout`, `chain` and `image`
/// for the first-stage image alone, and that image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FirstStage {
    /// The chain of the card, or `None` when `chain` did not hold.
    pub chain: Option<Chain>,
    /// The `layout`, `chain` and `image` verdicts, in that order. One
    /// `image` line with an empty subject when the chain is not known.
    pub verdicts: Vec<Verdict>,
    /// The path of the first-stage image on the card, such as
    /// `/RETROS.IMG`, and its bytes, when its `image` line held.
    pub image: Option<(String, Vec<u8>)>,
}

impl FirstStage {
    /// Whether every check held, so a machine may start.
    pub fn held(&self) -> bool {
        self.verdicts.iter().all(|v| v.state == State::Held)
    }
}

/// The checks of a card that `robco card boot` makes before it starts a
/// machine: `layout`, `chain`, and `image` for the first-stage image of
/// the chain alone, `/RETROS.IMG` or `/PIPOS.IMG`. They give the same
/// verdicts as [`check`] gives for the same lines. It returns the bytes
/// of that image when they passed, for the run's folder. It never
/// changes `card`.
pub fn first_stage(card: &[u8]) -> FirstStage {
    let mut copy = card.to_vec();
    let mut verdicts = Vec::new();
    let entries = match layout(&mut copy) {
        Ok(e) => {
            verdicts.push(Verdict::new(Check::Layout, "", State::Held, ""));
            Some(e)
        }
        Err(d) => {
            verdicts.push(Verdict::new(Check::Layout, "", State::Failed, d));
            None
        }
    };
    let chain = match &entries {
        None => {
            verdicts.push(Verdict::not_run(Check::Chain, "layout failed"));
            None
        }
        Some(e) => {
            let c = chain_of(e);
            verdicts.push(Verdict::of(
                Check::Chain,
                "",
                c.clone().map(|c| c.name().to_string()),
            ));
            c.ok()
        }
    };
    let (Some(entries), Some(chain)) = (entries, chain) else {
        verdicts.push(Verdict::not_run(Check::Image, "chain did not hold"));
        return FirstStage {
            chain,
            verdicts,
            image: None,
        };
    };
    // The first row of each chain is its first-stage image.
    let Some(row) = ROWS.iter().find(|r| r.chain == chain) else {
        verdicts.push(Verdict::not_run(Check::Image, "no first-stage row"));
        return FirstStage {
            chain: Some(chain),
            verdicts,
            image: None,
        };
    };
    let subject = format!("/{}", row.path);
    let bytes = file(&entries, row.path)
        .ok_or_else(|| "nofile: the card lacks this required file".to_string())
        .and_then(|entry| {
            studio_sys::card_file(&mut copy, &entry.path)
                .map(|b| (entry.size, b))
                .map_err(|e| format!("io: {}", e.text))
        });
    let (verdict, image) = match bytes {
        Err(d) => (Verdict::new(Check::Image, subject, State::Failed, d), None),
        Ok((size, b)) => {
            let (_, res) = validate(&b, size, &What::Image(row));
            let held = res.is_ok();
            let v = Verdict::of(Check::Image, subject.clone(), res);
            (v, held.then_some((subject, b)))
        }
    };
    verdicts.push(verdict);
    FirstStage {
        chain: Some(chain),
        verdicts,
        image,
    }
}

/// A file the caller read: its name and its bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Named<'a> {
    /// For a manifest, the path of the file, the subject of `manifest`.
    /// For a sums file, the last component of the path of the card: the
    /// name its line must give, and the subject of `sums`.
    pub name: &'a str,
    /// The bytes of the file.
    pub bytes: &'a [u8],
}

/// A refused manifest on one line: the reason, and for a broken shape
/// the count of the broken rules and each rule.
fn refusal(r: &crate::suite::Refusal) -> String {
    use crate::suite::Refusal;
    match r {
        Refusal::Shape(problems) => {
            let rules: Vec<String> = problems.iter().map(ToString::to_string).collect();
            format!(
                "{} broken {}: {}",
                problems.len(),
                if problems.len() == 1 { "rule" } else { "rules" },
                rules.join("; ")
            )
        }
        Refusal::NotJson(_) | Refusal::KeyTwice(_) => r.to_string().replace('\n', " "),
    }
}

/// Checks the card against a sums file: exactly one line for the card's
/// file name, and its SHA-256 equals the SHA-256 of `card`. A line is
/// `HASH  NAME`, as `sha256sum` writes it. Other lines are not judged.
fn sum(card: &[u8], sums: Named<'_>) -> Result<String, String> {
    use sha2::Digest;
    let text = String::from_utf8_lossy(sums.bytes);
    let want: Vec<&str> = text
        .lines()
        .filter_map(|l| l.split_once("  "))
        .filter(|(_, name)| *name == sums.name)
        .map(|(hash, _)| hash)
        .collect();
    let [want] = want.as_slice() else {
        return Err(format!(
            "the sums file has {} lines for {}",
            want.len(),
            sums.name
        ));
    };
    let got: String = sha2::Sha256::digest(card)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if got == *want {
        Ok(String::new())
    } else {
        Err(format!(
            "the card has SHA-256 {got}, the sums file says {want}"
        ))
    }
}

/// The path of the version table of a chain's card.
fn versions_path(chain: Chain) -> &'static str {
    match chain {
        Chain::Terminal => "/ROBCO/VERSIONS.TXT",
        Chain::Pipboy => "/PIPBOY/VERSIONS.TXT",
    }
}

/// The rows of a version table, by repository: the commit cell and the
/// Note cell of each. It reads the table as `night_rows` of RobCo-Core's
/// `tools/release/manifest.py` does: a line that starts with `|`, split
/// at `|` into eight cells, whose first cell names a repository. Every
/// row is kept, so a second row cannot hide the first.
fn night_rows(text: &str) -> Vec<(&str, Vec<(String, String)>)> {
    let mut rows: Vec<(&str, Vec<(String, String)>)> = crate::suite::REPOSITORIES
        .iter()
        .map(|r| (*r, Vec::new()))
        .collect();
    for line in text.lines().filter(|l| l.starts_with('|')) {
        let cells: Vec<&str> = line
            .trim()
            .trim_matches('|')
            .split('|')
            .map(str::trim)
            .collect();
        if cells.len() != 8 {
            continue;
        }
        if let Some((_, found)) = rows.iter_mut().find(|(r, _)| *r == cells[0]) {
            found.push((cells[2].trim_matches('`').to_string(), cells[7].to_string()));
        }
    }
    rows
}

/// Checks the version table of the card against the manifest by the rules
/// of `verify-night`: one row per repository, a 12-digit commit that
/// starts the manifest's commit, and an empty Note column.
fn commits(
    copy: &mut [u8],
    entries: &[CardEntry],
    chain: Chain,
    manifest: &crate::suite::Manifest,
) -> Result<String, String> {
    let path = &versions_path(chain)[1..];
    let Some(entry) = file(entries, path) else {
        return Err("the card lacks its version table".into());
    };
    let bytes = studio_sys::card_file(copy, &entry.path).map_err(|e| format!("io: {}", e.text))?;
    let text = std::str::from_utf8(&bytes).map_err(|_| "the version table is not UTF-8")?;
    let mut errors = Vec::new();
    for (name, rows) in night_rows(text) {
        let Some(want) = manifest.entry(name).map(|e| e.commit.as_str()) else {
            continue;
        };
        match rows.as_slice() {
            [] => errors.push(format!("{name}: no row in VERSIONS.txt")),
            [(short, note)] => {
                if short.len() != 12 || !want.starts_with(short.as_str()) {
                    errors.push(format!(
                        "{name}: the night built {short:?}, the manifest names {}",
                        &want[..12.min(want.len())]
                    ));
                }
                if !note.is_empty() {
                    errors.push(format!(
                        "{name}: the night notes a pin that differs: {note}"
                    ));
                }
            }
            more => errors.push(format!(
                "{name}: {} rows in VERSIONS.txt, one is expected",
                more.len()
            )),
        }
    }
    if errors.is_empty() {
        Ok(String::new())
    } else {
        Err(errors.join("; "))
    }
}

/// An image version as `MAJOR.MINOR.PATCH`.
fn triple(v: u32) -> String {
    format!("{}.{}.{}", v >> 16, (v >> 8) & 0xFF, v & 0xFF)
}

/// The `version` verdict of a card file, or `None` when no repository
/// builds it. `manifest` is `None` when the manifest was refused.
fn version(f: &CardFile, manifest: Option<&crate::suite::Manifest>) -> Option<Verdict> {
    let What::Image(row) = f.what else {
        return None;
    };
    let subject = f.verdict.subject.clone();
    let Some(m) = manifest else {
        return Some(Verdict::new(
            Check::Version,
            subject,
            State::NotRun,
            "manifest failed",
        ));
    };
    let (true, Some(sealed)) = (f.held(), f.sealed) else {
        return Some(Verdict::new(
            Check::Version,
            subject,
            State::NotRun,
            "the image line did not hold",
        ));
    };
    let res = match m.entry(row.built_by) {
        Some(e) if e.version.image_version() == sealed => Ok(String::new()),
        Some(e) => Err(format!(
            "the image seals {}, the manifest names {} {}",
            triple(sealed),
            row.built_by,
            triple(e.version.image_version())
        )),
        None => Err(format!("the manifest has no {}", row.built_by)),
    };
    Some(Verdict::of(Check::Version, subject, res))
}

/// The magic of a boot stage or an OS.
const BOOT: [u8; 8] = *b"BOOT\0\0\0\0";
/// The magic of a Pip-Boy ROM.
const ROM1: [u8; 8] = *b"ROM1\0\0\0\0";
/// The magic of a holotape item.
const ROBCO78: [u8; 8] = *b"ROBCO78\0";
/// `RIMG_E_BOUNDS`, the code of validation step 4.
const RC_BOUNDS: i32 = 6;
/// The slot of a holotape program, kinds 0 and 1.
const PROGRAM_SLOT: (u32, u32) = (0x0080_0000, 0x0040_0000);

/// One row of the spec's table of card files: a file the check `image`
/// validates, with the magic, the subtype and the slot of its row.
struct Row {
    chain: Chain,
    /// The path from the root, without the first `/`.
    path: &'static str,
    magic: [u8; 8],
    subtype: u32,
    /// The slot base and size.
    slot: (u32, u32),
    /// A required file fails when the card lacks it. Another is checked
    /// when present.
    required: bool,
    /// The repository that builds the image, for the check `version`.
    built_by: &'static str,
}

/// The rows of the card files, in the order of the spec's table.
const ROWS: [Row; 8] = [
    Row {
        chain: Chain::Terminal,
        path: "RETROS.IMG",
        magic: BOOT,
        subtype: 5,
        slot: (0x0000_8000, 0x000F_8000),
        required: true,
        built_by: "RETROS-BIOS",
    },
    Row {
        chain: Chain::Terminal,
        path: "ROBCO/MFBOOT.SYS",
        magic: BOOT,
        subtype: 4,
        slot: (0x0020_0000, 0x0020_0000),
        required: true,
        built_by: "MFBootAgent",
    },
    Row {
        chain: Chain::Terminal,
        path: "ROBCO/MFBOOT.BAK",
        magic: BOOT,
        subtype: 4,
        slot: (0x0020_0000, 0x0020_0000),
        required: false,
        built_by: "MFBootAgent",
    },
    Row {
        chain: Chain::Terminal,
        path: "ROBCO/MAINT.SYS",
        magic: BOOT,
        subtype: 2,
        slot: (0x0040_0000, 0x00C0_0000),
        required: false,
        built_by: "MFBootAgent",
    },
    Row {
        chain: Chain::Terminal,
        path: "ROBCO/DIAG.SYS",
        magic: BOOT,
        subtype: 3,
        slot: (0x0040_0000, 0x00C0_0000),
        required: false,
        built_by: "MFBootAgent",
    },
    Row {
        chain: Chain::Terminal,
        path: "ROBCO/UOS.SYS",
        magic: BOOT,
        subtype: 0,
        slot: (0x0040_0000, 0x00C0_0000),
        required: true,
        built_by: "UOS",
    },
    Row {
        chain: Chain::Pipboy,
        path: "PIPOS.IMG",
        magic: BOOT,
        subtype: 6,
        slot: (0x0000_8000, 0x003F_8000),
        required: true,
        built_by: "Pip-OS",
    },
    Row {
        chain: Chain::Pipboy,
        path: "PIPBOY/ROM1.ROM",
        magic: ROM1,
        subtype: 0,
        slot: (0x0040_0000, 0x0040_0000),
        required: true,
        built_by: "Deitrix",
    },
];

/// The folder of holotape items of a chain, and the kinds it allows.
/// Its rows come after the rows of [`ROWS`] of the same chain.
struct Folder {
    chain: Chain,
    /// The path from the root, without the first `/`.
    path: &'static str,
    /// The lowest and highest known kind the folder allows.
    kinds: (u32, u32),
    /// Whether a folder right inside it is a stored tape, by "Stored tapes
    /// of a terminal" in IMAGE_FORMAT.md.
    tapes: bool,
}

/// The item folders, one per chain.
const FOLDERS: [Folder; 2] = [
    Folder {
        chain: Chain::Terminal,
        path: "UOS/HOLO",
        kinds: (4, 4),
        tapes: true,
    },
    Folder {
        chain: Chain::Pipboy,
        path: "PIPBOY/HOLO",
        kinds: (0, 4),
        tapes: false,
    },
];

/// The kinds a tape folder allows: text. `TAPE.HTP` may also be a label.
const TAPE_KINDS: (u32, u32) = (4, 4);
/// The file name of the label of a stored tape, in any case.
const TAPE_LABEL: &str = "TAPE.HTP";
/// The kind of a label.
const KIND_LABEL: u32 = 5;

/// The highest known kind of a holotape item, the label.
const KIND_KNOWN_MAX: u32 = 5;
/// The highest kind a listing accepts. Kinds 6 to this one are unknown.
const KIND_MAX: u32 = 255;

/// What a card file is.
enum What {
    /// An image of a row of [`ROWS`].
    Image(&'static Row),
    /// A holotape item of a folder of [`FOLDERS`], or of one of its tape
    /// folders.
    Item(Place),
}

/// The folder that holds an item, and the kinds it allows there.
struct Place {
    /// The folder's path from the root, without the first `/`, in the
    /// spelling of the card for a tape folder.
    dir: String,
    /// The lowest and highest known kind the place allows.
    kinds: (u32, u32),
}

/// One file of the card's chain and its `image` verdict. It keeps only
/// what a later check reads, never the bytes of the file.
struct CardFile {
    what: What,
    /// The sealed `image_version`, when the library passed every
    /// validation step. The check `version` reads it.
    sealed: Option<u32>,
    /// The kind, title and icon of an item whose `image` line held. The
    /// check `item` reads it.
    meta: Option<ItemMeta>,
    verdict: Verdict,
}

/// What the check `item` says of an item.
struct ItemMeta {
    /// The kind by name, or by number when it is unknown.
    kind: String,
    /// The META title, or why it breaks the META rules.
    title: Result<String, String>,
    /// Whether one of the 128 icon bytes is not 0.
    icon: bool,
}

impl CardFile {
    fn held(&self) -> bool {
        self.verdict.state == State::Held
    }
}

/// The `subtype` field of a header, read here in Rust at file offset
/// `0x48`, by the spec's header table. The library gives the header only
/// to an image that passed every step, so a failed image and an item of an
/// unknown kind need this read. `None` when the file is too short.
fn raw_subtype(bytes: &[u8]) -> Option<u32> {
    bytes
        .get(0x48..0x4C)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// The files of the card's chain, in the order of the spec's table, each
/// with its `image` verdict. An optional row the card lacks gives no file.
fn images(copy: &mut [u8], entries: &[CardEntry], chain: Chain) -> Vec<CardFile> {
    let mut out = Vec::new();
    for row in ROWS.iter().filter(|r| r.chain == chain) {
        let subject = format!("/{}", row.path);
        let Some(entry) = file(entries, row.path) else {
            if row.required {
                out.push(CardFile {
                    what: What::Image(row),
                    sealed: None,
                    meta: None,
                    verdict: Verdict::new(
                        Check::Image,
                        subject,
                        State::Failed,
                        "nofile: the card lacks this required file",
                    ),
                });
            }
            continue;
        };
        out.push(read_and_validate(copy, entry, subject, What::Image(row)));
    }
    for folder in FOLDERS.iter().filter(|f| f.chain == chain) {
        let mut items: Vec<&CardEntry> = entries
            .iter()
            .filter(|e| !e.is_dir && is_item_of(&e.path, folder.path))
            .collect();
        items.sort_by(|a, b| a.path.as_bytes().cmp(b.path.as_bytes()));
        for entry in items {
            let name = &entry.path[folder.path.len() + 1..];
            let subject = format!("/{}/{name}", folder.path);
            let place = Place {
                dir: folder.path.into(),
                kinds: folder.kinds,
            };
            out.push(read_and_validate(copy, entry, subject, What::Item(place)));
        }
        if !folder.tapes {
            continue;
        }
        // The files of the tape folders come after the loose ones, by the
        // bytes of the folder name, then by the bytes of the file name.
        let mut taped: Vec<(&str, &CardEntry)> = entries
            .iter()
            .filter(|e| !e.is_dir)
            .filter_map(|e| tape_of(&e.path, folder.path).map(|d| (d, e)))
            .collect();
        taped.sort_by(|a, b| {
            (a.0.as_bytes(), a.1.path.as_bytes()).cmp(&(b.0.as_bytes(), b.1.path.as_bytes()))
        });
        for (tape, entry) in taped {
            let name = &entry.path[folder.path.len() + tape.len() + 2..];
            let dir = format!("{}/{tape}", folder.path);
            let subject = format!("/{dir}/{name}");
            let mut kinds = TAPE_KINDS;
            if name.eq_ignore_ascii_case(TAPE_LABEL) {
                kinds.1 = KIND_LABEL;
            }
            out.push(read_and_validate(
                copy,
                entry,
                subject,
                What::Item(Place { dir, kinds }),
            ));
        }
    }
    out
}

/// The name of the tape folder when `path` is a `.HTP` file right inside a
/// tape folder of `folder`. A tape folder is a folder right inside
/// `folder` whose name is 1 to 8 characters from `A-Z`, `0-9`, `_` and
/// `-`, in any case, starting with a letter or a digit.
fn tape_of<'a>(path: &'a str, folder: &str) -> Option<&'a str> {
    let head = path.get(..folder.len())?;
    let rest = path.get(folder.len()..)?.strip_prefix('/')?;
    let (tape, _) = rest.split_once('/')?;
    let valid = (1..=8).contains(&tape.len())
        && tape.as_bytes()[0].is_ascii_alphanumeric()
        && tape
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    let inner = &path[..folder.len() + 1 + tape.len()];
    (head.eq_ignore_ascii_case(folder) && valid && is_item_of(path, inner)).then_some(tape)
}

/// Whether `path` is a `.HTP` file right inside `folder`, in any case.
fn is_item_of(path: &str, folder: &str) -> bool {
    let Some(head) = path.get(..folder.len()) else {
        return false;
    };
    let Some(name) = path.get(folder.len()..).and_then(|r| r.strip_prefix('/')) else {
        return false;
    };
    head.eq_ignore_ascii_case(folder)
        && !name.contains('/')
        && name.len() > 4
        && name
            .get(name.len() - 4..)
            .is_some_and(|x| x.eq_ignore_ascii_case(".HTP"))
}

/// Reads one file and validates it by its row or folder. The bytes of the
/// file are dropped on return, once the verdict and the metadata are made.
fn read_and_validate(copy: &mut [u8], entry: &CardEntry, subject: String, what: What) -> CardFile {
    let bytes = match studio_sys::card_file(copy, &entry.path) {
        Ok(b) => b,
        Err(e) => {
            return CardFile {
                what,
                sealed: None,
                meta: None,
                verdict: Verdict::new(
                    Check::Image,
                    subject,
                    State::Failed,
                    format!("io: {}", e.text),
                ),
            };
        }
    };
    let (header, res) = validate(&bytes, entry.size, &what);
    let verdict = Verdict::of(Check::Image, subject, res);
    let meta = match what {
        What::Item(_) if verdict.state == State::Held => Some(item_meta(&bytes)),
        _ => None,
    };
    CardFile {
        what,
        sealed: header.map(|h| h.image_version),
        meta,
        verdict,
    }
}

/// The names of the known kinds of a holotape item, by value, from the
/// `RIMG_HOLO_*` names of the spec's table of item kinds.
const KIND_NAMES: [&str; 6] = ["game", "utility", "data", "audio", "text", "label"];

/// The `item` verdict of a card file, or `None` when it is no item.
fn item(f: &CardFile) -> Option<Verdict> {
    let What::Item(_) = f.what else {
        return None;
    };
    let subject = f.verdict.subject.clone();
    let (true, Some(m)) = (f.held(), f.meta.as_ref()) else {
        return Some(Verdict::new(
            Check::Item,
            subject,
            State::NotRun,
            "the image line failed",
        ));
    };
    let res = m.title.clone().map(|title| {
        format!(
            "kind {}, title {title:?}, {}",
            m.kind,
            if m.icon { "icon" } else { "no icon" }
        )
    });
    Some(Verdict::of(Check::Item, subject, res))
}

/// The kind, title and icon of an item. The META block is read here in
/// Rust, by the spec's META table: the title at file offset `0x60`, 64
/// bytes NUL-padded, and the icon at `0xA0`, 128 bytes. The library has no
/// call that gives either.
fn item_meta(bytes: &[u8]) -> ItemMeta {
    let kind = match raw_subtype(bytes) {
        Some(k) => KIND_NAMES
            .get(k as usize)
            .map_or_else(|| k.to_string(), |n| (*n).to_string()),
        None => "unknown".into(),
    };
    ItemMeta {
        kind,
        title: meta_title(bytes.get(0x60..0xA0).unwrap_or_default()),
        icon: bytes
            .get(0xA0..0x120)
            .is_some_and(|i| i.iter().any(|b| *b != 0)),
    }
}

/// The META title of `field`, its 64 bytes, by the spec's META table:
/// ASCII, NUL-padded. Bytes up to the first NUL are the title; every byte
/// after it must be NUL. A title may fill all 64 bytes, and may be empty.
/// No validation step reads the title, so a bad one fails `item` and not
/// `image`. This is the `item` row of "robco card check" in STUDIO_CLI.md.
fn meta_title(field: &[u8]) -> Result<String, String> {
    let end = field.iter().position(|b| *b == 0).unwrap_or(field.len());
    if let Some(at) = field[..end].iter().position(|b| !b.is_ascii()) {
        return Err(format!(
            "the META title holds byte {:#04x} at {at}, which is not ASCII",
            field[at]
        ));
    }
    if let Some(off) = field[end..].iter().position(|b| *b != 0) {
        return Err(format!(
            "the META title holds byte {:#04x} at {}, after its NUL padding began",
            field[end + off],
            end + off
        ));
    }
    Ok(field[..end].iter().map(|b| char::from(*b)).collect())
}

/// A failed validation step: the `RIMG_E_*` code and its `@RC` name.
type Step = (i32, String);

/// Runs the validation steps of a file. Returns the header when the
/// library passed every step, and the detail of the verdict.
fn validate(
    bytes: &[u8],
    fat_size: u32,
    what: &What,
) -> (Option<studio_sys::RimgHeader>, Result<String, String>) {
    let kind = raw_subtype(bytes);
    let (magic, slot) = match what {
        What::Image(row) => (row.magic, row.slot),
        What::Item(_) => match kind {
            Some(0 | 1) => (ROBCO78, PROGRAM_SLOT),
            _ => (ROBCO78, (0, 0)),
        },
    };
    let expect = studio_sys::Expect {
        magic: Some(magic),
        slot_base: slot.0,
        slot_size: slot.1,
        // 0 is on purpose: the library judges the image by its own major
        // for the magic. The tool is right for the cards of the library it
        // pins, so a new major comes with a new pin, not a number here.
        abi_major: 0,
        file_size: fat_size,
    };
    // A data item, kinds 2 to 5, gets no slot, so the library runs every
    // validation step on it, the data block part of step 4 included, and
    // checks its ABI major against its own major for the magic.
    let res: Result<Option<studio_sys::RimgHeader>, Step> =
        studio_sys::rimg_validate(bytes, &expect)
            .map(Some)
            .map_err(|e| (e.code, e.text));
    // Steps 1 to 3 passed when validation got as far as step 4.
    let past_step_3 = match &res {
        Ok(_) => true,
        Err((code, _)) => *code >= RC_BOUNDS,
    };
    let bounds = match what {
        What::Image(row) if past_step_3 && kind != Some(row.subtype) => Some(format!(
            "bounds: the subtype is {}, the row wants {}",
            kind.map_or_else(|| "unknown".into(), |k| k.to_string()),
            row.subtype
        )),
        What::Image(_) => None,
        What::Item(place) => {
            let k = kind.unwrap_or(u32::MAX);
            if (KIND_KNOWN_MAX + 1..=KIND_MAX).contains(&k) {
                return match res {
                    Err((RC_BOUNDS, _)) => {
                        (None, Ok(format!("kind {k} is unknown: steps 1 to 3 alone")))
                    }
                    Err((_, name)) => (None, Err(name)),
                    Ok(h) => (h, Ok(String::new())),
                };
            }
            (past_step_3 && !(place.kinds.0..=place.kinds.1).contains(&k))
                .then(|| format!("bounds: kind {k} is not allowed in /{}", place.dir))
        }
    };
    if let Some(b) = bounds {
        return (None, Err(b));
    }
    match res {
        Ok(h) => (h, Ok(String::new())),
        Err((_, name)) => (None, Err(name)),
    }
}

/// The firmware files a released card must not hold: the names of the
/// `FILES` line of RobCo-Core's `tools/fetch_firmware.sh`.
const FIRMWARE: [&str; 3] = ["bootcode.bin", "start.elf", "fixup.dat"];

/// Fails when a file in any folder has a firmware name, in any case, as
/// its long name or as its 8.3 short name. The first boot stage reads its
/// files by short name. The detail names each path and the name that
/// matched.
fn firmware(entries: &[CardEntry]) -> Result<String, String> {
    let is_firmware = |name: &str| FIRMWARE.iter().any(|f| f.eq_ignore_ascii_case(name));
    let found: Vec<String> = entries
        .iter()
        .filter(|e| !e.is_dir)
        .filter_map(|e| {
            let name = e.path.rsplit('/').next().unwrap_or_default();
            if is_firmware(name) {
                Some(format!("/{} by its long name", e.path))
            } else if is_firmware(&e.short_name) {
                Some(format!("/{} by its short name {}", e.path, e.short_name))
            } else {
                None
            }
        })
        .collect();
    if found.is_empty() {
        Ok(String::new())
    } else {
        Err(format!("the card holds firmware: {}", found.join(", ")))
    }
}

/// The partition type of FAT32 with LBA.
const PART_FAT32_LBA: u8 = 0x0C;
/// The first sector of the partition of a released card.
const PART_FIRST: u32 = 2048;

/// Checks the MBR by the spec's table of the layout of a released card.
/// The MBR is read here in Rust: the library has no call that reads it.
/// The entry at `0x1BE` is 16 bytes: the type at byte 4, the first sector
/// at bytes 8 to 11 and the sector count at bytes 12 to 15, little endian.
fn mbr(img: &[u8]) -> Result<(), String> {
    let sector = img
        .get(..512)
        .ok_or("the file is shorter than one sector")?;
    if sector[510..512] != [0x55, 0xAA] {
        return Err("sector 0 is no MBR: bytes 510 and 511 are not 55 AA".into());
    }
    let entry = &sector[0x1BE..0x1CE];
    if entry[4] != PART_FAT32_LBA {
        return Err(format!(
            "the first partition has the type 0x{:02X}, not 0x0C",
            entry[4]
        ));
    }
    let word = |b: &[u8]| u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    let first = word(&entry[8..12]);
    let count = word(&entry[12..16]);
    if first != PART_FIRST {
        return Err(format!(
            "the first partition starts at sector {first}, not 2048"
        ));
    }
    if count == 0 {
        return Err("the first partition has no sectors".into());
    }
    if (u64::from(first) + u64::from(count)) * 512 > img.len() as u64 {
        return Err("the first partition passes the end of the file".into());
    }
    if sector[0x1CE..0x1FE].iter().any(|b| *b != 0) {
        return Err("a partition entry other than the first is not all 0".into());
    }
    Ok(())
}

/// Checks that the first partition holds its whole volume. The boot
/// sector of a FAT32 volume states its total sector count in the 32-bit
/// field at offset `0x20`, little endian. A partition whose MBR sector
/// count is below it cannot hold the volume, though the volume mounts
/// from the first sector. A field of 0 is no FAT32 volume of this layout.
/// This is the `layout` row of "robco card check" in STUDIO_CLI.md.
fn fits(img: &[u8]) -> Result<(), String> {
    let word = |at: usize| {
        img.get(at..at + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .ok_or("the file is shorter than the boot sector of the volume")
    };
    let count = word(0x1BE + 12)?;
    let total = word(PART_FIRST as usize * 512 + 0x20)?;
    if total == 0 {
        return Err("the volume states no total sector count at 0x20".into());
    }
    if count < total {
        return Err(format!(
            "the first partition has {count} sectors, smaller than the {total} of its volume"
        ));
    }
    Ok(())
}

/// Checks the layout and lists the volume. `copy` may change: the library
/// probes the FAT type through a mount that can write.
fn layout(copy: &mut [u8]) -> Result<Vec<CardEntry>, String> {
    mbr(copy)?;
    let (_, fat) = studio_sys::card_types(copy)
        .map_err(|e| format!("the volume does not mount: {}", e.text))?;
    if fat != 32 {
        return Err(format!("the volume is FAT{fat}, not FAT32"));
    }
    fits(copy)?;
    studio_sys::card_entries(copy).map_err(|e| format!("the volume cannot be listed: {}", e.text))
}

/// The entry of a file at `path`, a path from the root without the first
/// `/`, in any case, as FAT finds names.
fn file<'a>(entries: &'a [CardEntry], path: &str) -> Option<&'a CardEntry> {
    entries
        .iter()
        .find(|e| !e.is_dir && e.path.eq_ignore_ascii_case(path))
}

/// The chain of a card, by the first-stage image it holds: `/RETROS.IMG`
/// alone is a terminal card, `/PIPOS.IMG` alone a Pip-Boy card. Both or
/// neither is an error that says which.
pub fn chain_of(entries: &[CardEntry]) -> Result<Chain, String> {
    match (
        file(entries, "RETROS.IMG").is_some(),
        file(entries, "PIPOS.IMG").is_some(),
    ) {
        (true, false) => Ok(Chain::Terminal),
        (false, true) => Ok(Chain::Pipboy),
        (true, true) => Err("the card holds both /RETROS.IMG and /PIPOS.IMG".into()),
        (false, false) => Err("the card holds neither /RETROS.IMG nor /PIPOS.IMG".into()),
    }
}

#[cfg(test)]
mod tests;
