// SPDX-License-Identifier: GPL-3.0-or-later

//! The QEMU command line of a board, read from `boot.json`.
//!
//! `boot.json` holds the boot arguments of each board as data. The format is
//! the "boot.json" section of `docs/spec/TESTING.md` in RobCo-Core, with
//! "Order of checks" of `docs/spec/STUDIO_CLI.md`, read at commit
//! `e004c73`. This module reads the file and builds the program and its
//! arguments for a board, a mode, three paths and the TCP ports. It starts
//! no process.
//!
//! Boards, programs, modes and arguments are closed: the parser holds them
//! to the forms of RobCo-Core's package checker, `tools/sdk_check.py`, and
//! keeps each as a typed value. So the command line holds no string the
//! parser did not check. A key the reader does not know is ignored in the
//! top object and in a board entry, as the spec says for a tool, where the
//! checker refuses it. In `boards` and in `modes` such a key is refused.
//!
//! The order of the command line is the spec's:
//!
//! 1. The program, `-M`, the machine.
//! 2. `common`.
//! 3. QMP, then qtest when used.
//! 4. The PL011 serial port, then the mini UART when used.
//! 5. `-S`.
//! 6. The arguments of the mode.
//! 7. `sd` when an SD image is attached.
//!
//! QMP, qtest and the serial ports use TCP on `127.0.0.1` on every system.

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;

use serde_json::Value;

/// The `format` this module reads. A larger one fails.
pub const FORMAT: u64 = 1;

/// The host that QMP, qtest and the serial ports listen on or connect to.
pub const HOST: &str = "127.0.0.1";

/// A board, by its QEMU machine name. A board's key and its `machine`
/// are the same name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Machine {
    /// `raspi0`.
    Raspi0,
    /// `raspi1ap`.
    Raspi1ap,
    /// `raspi2b`.
    Raspi2b,
    /// `raspi3b`.
    Raspi3b,
}

impl Machine {
    /// Every board, in the spec's order.
    pub const ALL: [Self; 4] = [Self::Raspi0, Self::Raspi1ap, Self::Raspi2b, Self::Raspi3b];

    /// The QEMU machine name.
    pub fn name(self) -> &'static str {
        match self {
            Self::Raspi0 => "raspi0",
            Self::Raspi1ap => "raspi1ap",
            Self::Raspi2b => "raspi2b",
            Self::Raspi3b => "raspi3b",
        }
    }

    /// The board of a name, if it is one of the four.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.name() == name)
    }

    /// Whether the board may list a `hyp` mode.
    pub fn has_hyp(self) -> bool {
        matches!(self, Self::Raspi2b | Self::Raspi3b)
    }
}

/// The QEMU program of a board.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Program {
    /// `qemu-system-arm`.
    Arm,
    /// `qemu-system-aarch64`.
    Aarch64,
}

impl Program {
    /// The program name.
    pub fn name(self) -> &'static str {
        match self {
            Self::Arm => "qemu-system-arm",
            Self::Aarch64 => "qemu-system-aarch64",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        [Self::Arm, Self::Aarch64]
            .into_iter()
            .find(|p| p.name() == name)
    }
}

/// A mode a board may list. `svc` is required.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ModeName {
    /// `svc`.
    Svc,
    /// `hyp`, on `raspi2b` and `raspi3b` only.
    Hyp,
}

impl ModeName {
    /// The mode's name in the file.
    pub fn name(self) -> &'static str {
        match self {
            Self::Svc => "svc",
            Self::Hyp => "hyp",
        }
    }

    /// The mode of a name, if it is `svc` or `hyp`.
    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Svc, Self::Hyp]
            .into_iter()
            .find(|m| m.name() == name)
    }
}

/// An argument pair or flag of `common`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommonArg {
    /// `-display none`.
    DisplayNone,
    /// `-monitor none`.
    MonitorNone,
    /// `-no-user-config`.
    NoUserConfig,
}

impl CommonArg {
    fn push(self, out: &mut Vec<String>) {
        let words: &[&str] = match self {
            Self::DisplayNone => &["-display", "none"],
            Self::MonitorNone => &["-monitor", "none"],
            Self::NoUserConfig => &["-no-user-config"],
        };
        out.extend(words.iter().map(|w| (*w).to_owned()));
    }
}

/// An argument pair of `sd`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SdArg {
    /// `-drive if=sd,format=raw,file={sd}`.
    Drive,
}

/// A `-device` pair of a mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModeArg {
    /// `loader,file={stub},addr=0x0,force-raw=on`.
    LoadStub,
    /// `loader,file={image},addr=0x8000,force-raw=on`.
    LoadImage,
    /// `loader,addr=<addr>,data=<data>,data-len=4`: one 32-bit word at a
    /// 4-aligned address under 4 GiB.
    Word {
        /// The address.
        addr: u32,
        /// The word.
        data: u32,
    },
    /// `loader,addr=0x80000,cpu-num=<cpu>`: core 0 to 3 starts at 0x80000.
    Start {
        /// The core.
        cpu: u8,
    },
}

impl ModeArg {
    fn value(self, stub: &str, image: &str) -> String {
        match self {
            Self::LoadStub => format!("loader,file={stub},addr=0x0,force-raw=on"),
            Self::LoadImage => format!("loader,file={image},addr=0x8000,force-raw=on"),
            Self::Word { addr, data } => {
                format!("loader,addr=0x{addr:x},data=0x{data:08x},data-len=4")
            }
            Self::Start { cpu } => format!("loader,addr=0x80000,cpu-num={cpu}"),
        }
    }
}

/// A parsed `boot.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BootFile {
    /// Arguments every boot passes after `-M`.
    pub common: Vec<CommonArg>,
    /// Arguments that attach an SD image.
    pub sd: Vec<SdArg>,
    /// The boards. A board's key is its `machine`.
    pub boards: BTreeMap<Machine, Board>,
}

/// One board entry of `boot.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Board {
    /// The QEMU program.
    pub qemu: Program,
    /// The mode used when the caller asks for the default.
    pub default_mode: ModeName,
    /// The arguments of each mode.
    pub modes: BTreeMap<ModeName, Vec<ModeArg>>,
}

/// The mode a caller asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode<'a> {
    /// The board's `default_mode`.
    Default,
    /// A mode by name, such as `svc` or `hyp`.
    Named(&'a str),
}

/// The TCP ports of one boot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ports {
    /// QMP. QEMU listens on it.
    pub qmp: u16,
    /// qtest, when used. QEMU connects to it, so the tool listens first.
    pub qtest: Option<u16>,
    /// The PL011 serial port. QEMU listens on it.
    pub pl011: u16,
    /// The mini UART, when used. QEMU listens on it.
    pub mini_uart: Option<u16>,
}

/// What to boot.
#[derive(Debug, Clone, Copy)]
pub struct BootRequest<'a> {
    /// The QEMU machine name, a key of `boards`.
    pub board: &'a str,
    /// The mode.
    pub mode: Mode<'a>,
    /// The firmware stub, `fwstub.bin`, for `{stub}`.
    pub stub: &'a Path,
    /// The raw image, for `{image}`.
    pub image: &'a Path,
    /// The SD image, for `{sd}`. `sd` is added only when this is set.
    pub card: Option<&'a Path>,
    /// The TCP ports.
    pub ports: Ports,
}

/// A program and its arguments, ready for a process builder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QemuCommand {
    /// The QEMU program name, such as `qemu-system-arm`.
    pub program: String,
    /// The arguments, in the spec's order.
    pub args: Vec<String>,
}

/// Why `boot.json` could not be read or a board could not be booted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BootError {
    /// The text is not JSON.
    Json(String),
    /// A required field is missing or has the wrong type. Holds its path.
    Field(String),
    /// The file's `format` is larger than this module reads.
    NewerFormat(u64),
    /// The file does not list the board.
    UnknownBoard(String),
    /// The board does not list the mode.
    UnknownMode {
        /// The board.
        board: String,
        /// The mode asked for.
        mode: String,
    },
    /// A path is not valid UTF-8, so it cannot go into an argument.
    PathNotUtf8(String),
    /// The file's `format` is below 1.
    OlderFormat(i64),
    /// The file's `format` is missing or not an integer.
    BadFormat,
    /// A board's `default_mode` names a mode the board does not list.
    /// Holds the field's path and the mode.
    UnknownDefaultMode {
        /// The path of the field, such as `boards.raspi0.default_mode`.
        at: String,
        /// The mode it names.
        mode: String,
    },
    /// A board key, a name or an argument is outside the closed forms of
    /// the spec.
    NotAllowed {
        /// The path of the value, such as `boards.raspi0.modes.svc[3]`.
        at: String,
        /// The value.
        value: String,
    },
}

impl fmt::Display for BootError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Json(e) => write!(f, "boot.json is not valid JSON: {e}"),
            Self::Field(p) => write!(f, "boot.json: `{p}` is missing or has the wrong type"),
            Self::NewerFormat(n) => write!(
                f,
                "boot.json has format {n}, and this version of Studio reads format {FORMAT}: update Studio"
            ),
            Self::UnknownBoard(b) => write!(f, "boot.json lists no board `{b}`, so it cannot boot"),
            Self::UnknownMode { board, mode } => write!(
                f,
                "boot.json lists no mode `{mode}` for board `{board}`, so it cannot boot"
            ),
            Self::PathNotUtf8(p) => write!(f, "the path {p} is not valid UTF-8"),
            Self::BadFormat => write!(
                f,
                "boot.json: format is missing or not a positive integer: Studio reads format {FORMAT}"
            ),
            Self::OlderFormat(n) => write!(
                f,
                "boot.json has format {n}, which is not a valid format: Studio reads format {FORMAT}"
            ),
            Self::UnknownDefaultMode { at, mode } => write!(
                f,
                "boot.json: `{at}` names mode `{mode}`, which the board does not list"
            ),
            Self::NotAllowed { at, value } => write!(
                f,
                "boot.json: `{at}` is `{value}`, which the spec does not allow there"
            ),
        }
    }
}

impl std::error::Error for BootError {}

impl crate::codes::ErrorCode for BootError {
    /// Maps each error to its code, following "Order of checks" in
    /// `STUDIO_CLI.md`: a file that does not parse or a bad field is
    /// `package: manifest`, a bad `format` is `package: format`, and a board
    /// the file does not list is `run: board`. A mode the file does not
    /// list takes the code of a board it does not list. A path that is not
    /// UTF-8 has no code in the spec, so it takes `internal`.
    fn error_code(&self) -> &'static str {
        match self {
            Self::Json(_)
            | Self::Field(_)
            | Self::UnknownDefaultMode { .. }
            | Self::NotAllowed { .. } => "package: manifest",
            Self::NewerFormat(_) | Self::OlderFormat(_) | Self::BadFormat => "package: format",
            Self::UnknownBoard(_) | Self::UnknownMode { .. } => "run: board",
            Self::PathNotUtf8(_) => "internal",
        }
    }
}

fn not_allowed(at: impl Into<String>, value: &str) -> BootError {
    BootError::NotAllowed {
        at: at.into(),
        value: value.to_owned(),
    }
}

/// Reads the text of a `boot.json`. A key the reader does not know is
/// ignored in the top object and in a board entry. Board keys, mode keys,
/// names and arguments are closed.
pub fn parse(text: &str) -> Result<BootFile, BootError> {
    let root: Value = serde_json::from_str(text).map_err(|e| BootError::Json(e.to_string()))?;
    if !root.is_object() {
        return Err(BootError::Json("the top value is not an object".into()));
    }
    // Step 3 of "Order of checks": `format` before every other field.
    let format = root
        .get("format")
        .and_then(Value::as_number)
        .ok_or(BootError::BadFormat)?;
    match (format.as_u64(), format.as_i64()) {
        (Some(FORMAT), _) => {}
        (Some(n), _) if n > FORMAT => return Err(BootError::NewerFormat(n)),
        (_, Some(n)) => return Err(BootError::OlderFormat(n)),
        // A fraction or a number too large for an integer.
        _ => return Err(BootError::BadFormat),
    }
    let common = args(
        &strings(&root, "common", "common")?,
        "common",
        &["-display", "-monitor"],
        common_arg,
    )?;
    let sd = args(&strings(&root, "sd", "sd")?, "sd", &["-drive"], sd_arg)?;
    let boards_value = root
        .get("boards")
        .and_then(Value::as_object)
        .ok_or_else(|| BootError::Field("boards".into()))?;
    let mut boards = BTreeMap::new();
    for (name, entry) in boards_value {
        let at = format!("boards.{name}");
        let machine = Machine::from_name(name).ok_or_else(|| not_allowed("boards", name))?;
        if !entry.is_object() {
            return Err(BootError::Field(at));
        }
        let text = |key: &str| {
            entry
                .get(key)
                .and_then(Value::as_str)
                .ok_or_else(|| BootError::Field(format!("{at}.{key}")))
        };
        let qemu = text("qemu")?;
        let qemu =
            Program::from_name(qemu).ok_or_else(|| not_allowed(format!("{at}.qemu"), qemu))?;
        let machine_name = text("machine")?;
        if machine_name != name {
            return Err(not_allowed(format!("{at}.machine"), machine_name));
        }
        let default_mode = text("default_mode")?;
        let modes_value = entry
            .get("modes")
            .and_then(Value::as_object)
            .ok_or_else(|| BootError::Field(format!("{at}.modes")))?;
        if !modes_value.contains_key("svc") {
            return Err(BootError::Field(format!("{at}.modes.svc")));
        }
        if modes_value.contains_key("hyp") && !machine.has_hyp() {
            return Err(not_allowed(format!("{at}.modes"), "hyp"));
        }
        // Only `svc` and `hyp` exist. A key of `modes` is closed, so any
        // other key is refused.
        if let Some(k) = modes_value
            .keys()
            .find(|k| ModeName::from_name(k).is_none())
        {
            return Err(not_allowed(format!("{at}.modes"), k));
        }
        let mut modes = BTreeMap::new();
        for mode in [ModeName::Svc, ModeName::Hyp] {
            if !modes_value.contains_key(mode.name()) {
                continue;
            }
            let mode_at = format!("{at}.modes.{}", mode.name());
            let list = strings(&entry["modes"], mode.name(), &mode_at)?;
            modes.insert(mode, args(&list, &mode_at, &["-device"], mode_arg)?);
        }
        let default_mode = ModeName::from_name(default_mode)
            .filter(|m| modes.contains_key(m))
            .ok_or_else(|| BootError::UnknownDefaultMode {
                at: format!("{at}.default_mode"),
                mode: default_mode.to_owned(),
            })?;
        boards.insert(
            machine,
            Board {
                qemu,
                default_mode,
                modes,
            },
        );
    }
    Ok(BootFile { common, sd, boards })
}

/// Reads one argument: the option and its value give the typed form and
/// whether it used the value.
type ReadArg<T> = fn(&str, Option<&str>) -> Option<(T, bool)>;

/// Reads an argument list with `one`, which takes the option and its value
/// and returns the typed form and whether it used the value. `paired`
/// names the options of the list that take a value, so a bad value is
/// named apart from a bad option.
fn args<T>(
    list: &[String],
    at: &str,
    paired: &[&str],
    one: ReadArg<T>,
) -> Result<Vec<T>, BootError> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < list.len() {
        let value = list.get(i + 1).map(String::as_str);
        let (arg, took) = one(&list[i], value).ok_or_else(|| match value {
            Some(v) if paired.contains(&list[i].as_str()) => {
                not_allowed(format!("{at}[{}]", i + 1), v)
            }
            _ => not_allowed(format!("{at}[{i}]"), &list[i]),
        })?;
        out.push(arg);
        i += if took { 2 } else { 1 };
    }
    Ok(out)
}

fn common_arg(option: &str, value: Option<&str>) -> Option<(CommonArg, bool)> {
    match (option, value) {
        ("-display", Some("none")) => Some((CommonArg::DisplayNone, true)),
        ("-monitor", Some("none")) => Some((CommonArg::MonitorNone, true)),
        ("-no-user-config", _) => Some((CommonArg::NoUserConfig, false)),
        _ => None,
    }
}

fn sd_arg(option: &str, value: Option<&str>) -> Option<(SdArg, bool)> {
    (option == "-drive" && value == Some("if=sd,format=raw,file={sd}"))
        .then_some((SdArg::Drive, true))
}

fn mode_arg(option: &str, value: Option<&str>) -> Option<(ModeArg, bool)> {
    if option != "-device" {
        return None;
    }
    device(value?).map(|d| (d, true))
}

/// The four forms of a `-device` value of a mode.
fn device(value: &str) -> Option<ModeArg> {
    match value {
        "loader,file={stub},addr=0x0,force-raw=on" => return Some(ModeArg::LoadStub),
        "loader,file={image},addr=0x8000,force-raw=on" => return Some(ModeArg::LoadImage),
        _ => {}
    }
    if let Some(cpu) = value.strip_prefix("loader,addr=0x80000,cpu-num=") {
        return match cpu.as_bytes() {
            [c @ b'0'..=b'3'] => Some(ModeArg::Start { cpu: c - b'0' }),
            _ => None,
        };
    }
    let rest = value
        .strip_prefix("loader,addr=0x")?
        .strip_suffix(",data-len=4")?;
    let (addr, data) = rest.split_once(",data=0x")?;
    let hex = |s: &str| s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    // The checker's form: 0x[0-9a-f]{0,7}[048c] and 0x[0-9a-f]{8}.
    let aligned = matches!(addr.as_bytes().last(), Some(b'0' | b'4' | b'8' | b'c'));
    if !(1..=8).contains(&addr.len()) || !hex(addr) || !aligned || data.len() != 8 || !hex(data) {
        return None;
    }
    Some(ModeArg::Word {
        addr: u32::from_str_radix(addr, 16).ok()?,
        data: u32::from_str_radix(data, 16).ok()?,
    })
}

fn strings(parent: &Value, key: &str, at: &str) -> Result<Vec<String>, BootError> {
    let bad = || BootError::Field(at.to_owned());
    parent
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(bad)?
        .iter()
        .map(|v| v.as_str().map(str::to_owned).ok_or_else(bad))
        .collect()
}

/// Doubles every comma, as QEMU reads a doubled comma in an option value
/// as one comma.
pub fn escape_commas(path: &str) -> String {
    path.replace(',', ",,")
}

fn path_text(path: &Path) -> Result<String, BootError> {
    path.to_str()
        .map(escape_commas)
        .ok_or_else(|| BootError::PathNotUtf8(path.display().to_string()))
}

/// Builds the QEMU program and arguments for a request.
pub fn command(file: &BootFile, request: &BootRequest<'_>) -> Result<QemuCommand, BootError> {
    let unknown_board = || BootError::UnknownBoard(request.board.to_owned());
    let machine = Machine::from_name(request.board).ok_or_else(unknown_board)?;
    let board = file.boards.get(&machine).ok_or_else(unknown_board)?;
    let unknown_mode = |mode: &str| BootError::UnknownMode {
        board: request.board.to_owned(),
        mode: mode.to_owned(),
    };
    let mode = match request.mode {
        Mode::Default => board.default_mode,
        Mode::Named(m) => ModeName::from_name(m).ok_or_else(|| unknown_mode(m))?,
    };
    let mode_args = board
        .modes
        .get(&mode)
        .ok_or_else(|| unknown_mode(mode.name()))?;

    let stub = path_text(request.stub)?;
    let image = path_text(request.image)?;
    let card = request.card.map(path_text).transpose()?;

    let mut args = vec!["-M".to_owned(), machine.name().to_owned()];
    for a in &file.common {
        a.push(&mut args);
    }
    let ports = request.ports;
    args.push("-qmp".into());
    args.push(format!("tcp:{HOST}:{},server=on,wait=off", ports.qmp));
    if let Some(port) = ports.qtest {
        args.push("-qtest".into());
        args.push(format!("tcp:{HOST}:{port}"));
    }
    let mut serial = |id: &str, port: u16| {
        args.push("-chardev".into());
        args.push(format!(
            "socket,id={id},host={HOST},port={port},server=on,wait=off"
        ));
        args.push("-serial".into());
        args.push(format!("chardev:{id}"));
    };
    serial("ser0", ports.pl011);
    if let Some(port) = ports.mini_uart {
        serial("ser1", port);
    }
    args.push("-S".into());
    for a in mode_args {
        args.push("-device".into());
        args.push(a.value(&stub, &image));
    }
    if let Some(card) = &card {
        for SdArg::Drive in &file.sd {
            args.push("-drive".into());
            args.push(format!("if=sd,format=raw,file={card}"));
        }
    }
    Ok(QemuCommand {
        program: board.qemu.name().to_owned(),
        args,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The file RobCo-Core's harness writes, `tests/harness/bootjson.py`,
    /// byte for byte.
    const FIXTURE: &str = include_str!("../tests/fixtures/boot.json");

    const PORTS: Ports = Ports {
        qmp: 4001,
        qtest: None,
        pl011: 4002,
        mini_uart: None,
    };

    fn file() -> BootFile {
        parse(FIXTURE).unwrap()
    }

    fn req<'a>(board: &'a str, mode: Mode<'a>) -> BootRequest<'a> {
        BootRequest {
            board,
            mode,
            stub: Path::new("S"),
            image: Path::new("I"),
            card: None,
            ports: PORTS,
        }
    }

    fn head(machine: &str) -> Vec<String> {
        [
            "-M",
            machine,
            "-display",
            "none",
            "-monitor",
            "none",
            "-no-user-config",
            "-qmp",
            "tcp:127.0.0.1:4001,server=on,wait=off",
            "-chardev",
            "socket,id=ser0,host=127.0.0.1,port=4002,server=on,wait=off",
            "-serial",
            "chardev:ser0",
            "-S",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect()
    }

    fn loaders(w1: &str, w2: &str, w3: &str) -> Vec<String> {
        let mut v = vec![
            "-device".to_string(),
            "loader,file=S,addr=0x0,force-raw=on".into(),
            "-device".into(),
            "loader,file=I,addr=0x8000,force-raw=on".into(),
        ];
        for (addr, w) in [
            ("0x7f00", "0x57464352"),
            ("0x7f04", w1),
            ("0x7f08", w2),
            ("0x7f0c", w3),
        ] {
            v.push("-device".into());
            v.push(format!("loader,addr={addr},data={w},data-len=4"));
        }
        v
    }

    fn shim(third: &str) -> Vec<String> {
        let words = [
            "0xd2802620",
            "0xd51e1100",
            third,
            "0xd51e4000",
            "0xd2800000",
            "0xd51e4020",
            "0xd69f03e0",
        ];
        let mut v = Vec::new();
        for (i, w) in words.iter().enumerate() {
            v.push("-device".to_string());
            v.push(format!(
                "loader,addr=0x{:x},data={w},data-len=4",
                0x80000 + 4 * i
            ));
        }
        for cpu in 0..4 {
            v.push("-device".into());
            v.push(format!("loader,addr=0x80000,cpu-num={cpu}"));
        }
        v
    }

    fn check(board: &str, mode: Mode<'_>, program: &str, tail: Vec<String>) {
        let cmd = command(&file(), &req(board, mode)).unwrap();
        assert_eq!(cmd.program, program);
        let mut want = head(board);
        want.extend(tail);
        assert_eq!(cmd.args, want, "{board} {mode:?}");
    }

    #[test]
    fn every_board_and_mode_matches_the_spec() {
        let pi1 = loaders("0x00000c42", "0x20000000", "0x00000000");
        for b in ["raspi0", "raspi1ap"] {
            check(b, Mode::Named("svc"), "qemu-system-arm", pi1.clone());
            check(b, Mode::Default, "qemu-system-arm", pi1.clone());
        }
        let svc2 = loaders("0x00000c43", "0x40000000", "0x00000000");
        let hyp2 = loaders("0x00000c43", "0x40000000", "0x00000001");
        check(
            "raspi2b",
            Mode::Named("svc"),
            "qemu-system-arm",
            svc2.clone(),
        );
        check(
            "raspi2b",
            Mode::Named("hyp"),
            "qemu-system-arm",
            hyp2.clone(),
        );
        check("raspi2b", Mode::Default, "qemu-system-arm", hyp2);
        let mut svc3 = svc2.clone();
        svc3.extend(shim("0xd2803a60"));
        let mut hyp3 = svc2;
        hyp3.extend(shim("0xd2803b40"));
        check("raspi3b", Mode::Named("svc"), "qemu-system-aarch64", svc3);
        check(
            "raspi3b",
            Mode::Named("hyp"),
            "qemu-system-aarch64",
            hyp3.clone(),
        );
        check("raspi3b", Mode::Default, "qemu-system-aarch64", hyp3);
        assert_eq!(file().boards.len(), 4);
    }

    #[test]
    fn qtest_mini_uart_and_card_take_their_places() {
        let mut r = req("raspi0", Mode::Default);
        r.ports = Ports {
            qmp: 1,
            qtest: Some(2),
            pl011: 3,
            mini_uart: Some(4),
        };
        r.card = Some(Path::new("card.img"));
        let args = command(&file(), &r).unwrap().args;
        let at = |s: &str| args.iter().position(|a| a == s).unwrap();
        assert!(at("-qmp") < at("-qtest"));
        assert!(at("-qtest") < at("chardev:ser0"));
        assert!(at("chardev:ser0") < at("chardev:ser1"));
        assert!(at("chardev:ser1") < at("-S"));
        assert_eq!(args[at("-qtest") + 1], "tcp:127.0.0.1:2");
        assert_eq!(
            args[at("chardev:ser1") - 2],
            "socket,id=ser1,host=127.0.0.1,port=4,server=on,wait=off"
        );
        assert_eq!(
            &args[args.len() - 2..],
            ["-drive", "if=sd,format=raw,file=card.img"]
        );
    }

    #[test]
    fn sd_is_left_out_without_a_card() {
        let args = command(&file(), &req("raspi0", Mode::Default))
            .unwrap()
            .args;
        assert!(!args.iter().any(|a| a.contains("if=sd")));
    }

    fn image_arg(path: &str) -> String {
        let mut r = req("raspi0", Mode::Default);
        r.image = Path::new(path);
        r.card = Some(Path::new(path));
        let args = command(&file(), &r).unwrap().args;
        assert_eq!(
            args.last().unwrap(),
            &format!("if=sd,format=raw,file={}", escape_commas(path))
        );
        args.iter()
            .find(|a| a.contains("addr=0x8000,"))
            .unwrap()
            .clone()
    }

    #[test]
    fn a_comma_in_a_path_is_doubled() {
        assert_eq!(
            image_arg("a,b/c,,d.img"),
            "loader,file=a,,b/c,,,,d.img,addr=0x8000,force-raw=on"
        );
    }

    #[test]
    fn a_space_is_kept() {
        assert_eq!(
            image_arg("my dir/t.img"),
            "loader,file=my dir/t.img,addr=0x8000,force-raw=on"
        );
    }

    #[test]
    fn non_ascii_is_kept() {
        assert_eq!(
            image_arg("Ünïcødé/テープ.img"),
            "loader,file=Ünïcødé/テープ.img,addr=0x8000,force-raw=on"
        );
    }

    #[test]
    fn a_windows_path_is_kept() {
        assert_eq!(
            image_arg(r"C:\Users\x y\a,b.img"),
            r"loader,file=C:\Users\x y\a,,b.img,addr=0x8000,force-raw=on"
        );
    }

    #[test]
    fn a_path_holding_a_placeholder_is_not_replaced_again() {
        let mut r = req("raspi0", Mode::Default);
        r.image = Path::new("{stub}");
        let args = command(&file(), &r).unwrap().args;
        assert!(args.contains(&"loader,file={stub},addr=0x8000,force-raw=on".to_string()));
    }

    #[test]
    fn an_unknown_board_fails_with_a_message() {
        let e = command(&file(), &req("raspi4b", Mode::Default)).unwrap_err();
        assert_eq!(e, BootError::UnknownBoard("raspi4b".into()));
        assert!(e.to_string().contains("raspi4b"));
    }

    #[test]
    fn an_unknown_mode_fails_with_a_message() {
        let e = command(&file(), &req("raspi0", Mode::Named("hyp"))).unwrap_err();
        assert!(matches!(e, BootError::UnknownMode { .. }));
        assert!(e.to_string().contains("hyp") && e.to_string().contains("raspi0"));
    }

    #[test]
    fn a_larger_format_fails_with_a_message() {
        let text = FIXTURE.replacen("\"format\": 1", "\"format\": 2", 1);
        let e = parse(&text).unwrap_err();
        assert_eq!(e, BootError::NewerFormat(2));
        assert!(e.to_string().contains("format 2"));
    }

    #[test]
    fn a_missing_field_fails_with_its_path() {
        let cases = [
            ("\"common\":", "\"x_common\":", "common"),
            ("\"sd\":", "\"x_sd\":", "sd"),
            (
                "\"default_mode\": \"svc\",",
                "",
                "boards.raspi0.default_mode",
            ),
        ];
        for (from, to, path) in cases {
            let e = parse(&FIXTURE.replacen(from, to, 1)).unwrap_err();
            assert_eq!(e, BootError::Field(path.into()));
            assert!(e.to_string().contains(path));
        }
    }

    #[test]
    fn only_a_larger_format_asks_for_a_newer_studio() {
        use crate::codes::ErrorCode;
        let text = FIXTURE.replacen("\"format\": 1", "\"format\": 2", 1);
        assert!(
            parse(&text)
                .unwrap_err()
                .to_string()
                .contains("update Studio")
        );
        for f in ["0", "-1", "\"1\"", "1.5", "null", "{}"] {
            let text = FIXTURE.replacen("\"format\": 1", &format!("\"format\": {f}"), 1);
            let e = parse(&text).unwrap_err();
            assert_eq!(e.error_code(), "package: format", "{f}");
            assert!(!e.to_string().contains("update"), "{f}: {e}");
        }
        let e = parse(&FIXTURE.replacen("\"format\": 1,", "", 1)).unwrap_err();
        assert!(!e.to_string().contains("update"), "{e}");
    }

    #[test]
    fn a_format_below_one_fails_with_a_message() {
        for (n, v) in [("0", 0), ("-3", -3)] {
            let text = FIXTURE.replacen("\"format\": 1", &format!("\"format\": {n}"), 1);
            let e = parse(&text).unwrap_err();
            assert_eq!(e, BootError::OlderFormat(v));
            assert!(e.to_string().contains(&format!("format {n}")));
        }
        let text = FIXTURE.replacen("\"format\": 1", "\"format\": 1.5", 1);
        assert_eq!(parse(&text).unwrap_err(), BootError::BadFormat);
    }

    #[test]
    fn a_default_mode_the_board_lacks_fails_at_parse() {
        let text = FIXTURE.replacen("\"default_mode\": \"svc\"", "\"default_mode\": \"hyp\"", 1);
        let e = parse(&text).unwrap_err();
        assert_eq!(
            e,
            BootError::UnknownDefaultMode {
                at: "boards.raspi0.default_mode".into(),
                mode: "hyp".into()
            }
        );
        assert!(e.to_string().contains("boards.raspi0.default_mode"));
    }

    #[test]
    fn a_wrong_type_fails() {
        let text = FIXTURE.replacen("\"format\": 1", "\"format\": \"1\"", 1);
        assert_eq!(parse(&text).unwrap_err(), BootError::BadFormat);
        assert!(matches!(parse("{").unwrap_err(), BootError::Json(_)));
    }

    /// "Order of checks": the file parses, with an object at the top, then
    /// `format`, missing or not, before every other field.
    #[test]
    fn format_comes_first_with_its_code() {
        use crate::codes::ErrorCode;
        assert!(matches!(parse("[1]").unwrap_err(), BootError::Json(_)));
        assert_eq!(parse("[1]").unwrap_err().error_code(), "package: manifest");
        let text = FIXTURE.replacen("\"format\": 1,", "", 1);
        assert_eq!(parse(&text).unwrap_err(), BootError::BadFormat);
        let text =
            FIXTURE
                .replacen("\"format\": 1,", "", 1)
                .replacen("\"common\":", "\"x_common\":", 1);
        let e = parse(&text).unwrap_err();
        assert_eq!(e.error_code(), "package: format");
        assert_eq!(e.exit_code(), 4);
        let e = parse(&FIXTURE.replacen("\"format\": 1", "\"format\": 2", 1)).unwrap_err();
        assert_eq!(e.error_code(), "package: format");
    }

    /// An unknown key is ignored in the top object and in a board entry,
    /// and refused in `boards` and in `modes`.
    #[test]
    fn an_unknown_key_is_ignored_only_at_the_top_and_in_a_board() {
        let mut v: Value = serde_json::from_str(FIXTURE).unwrap();
        v["extra"] = serde_json::json!({"x": [1]});
        v["boards"]["raspi0"]["note"] = serde_json::json!(5);
        assert_eq!(parse(&v.to_string()).unwrap(), file());
        let e = parse(&with(
            "/boards/raspi0/modes/later",
            Some(serde_json::json!([])),
        ))
        .unwrap_err();
        assert_eq!(e, not_allowed("boards.raspi0.modes", "later"));
        let e = parse(&with("/boards/later", Some(serde_json::json!(1)))).unwrap_err();
        assert_eq!(e, not_allowed("boards", "later"));
    }

    #[test]
    fn the_harness_file_parses_into_typed_forms() {
        let f = file();
        assert_eq!(
            f.common,
            [
                CommonArg::DisplayNone,
                CommonArg::MonitorNone,
                CommonArg::NoUserConfig
            ]
        );
        assert_eq!(f.sd, [SdArg::Drive]);
        assert_eq!(f.boards.keys().copied().collect::<Vec<_>>(), Machine::ALL);
        let pi3 = &f.boards[&Machine::Raspi3b];
        assert_eq!(pi3.qemu, Program::Aarch64);
        assert_eq!(pi3.default_mode, ModeName::Hyp);
        let svc = &pi3.modes[&ModeName::Svc];
        assert_eq!(svc[0], ModeArg::LoadStub);
        assert_eq!(svc[1], ModeArg::LoadImage);
        assert_eq!(
            svc[2],
            ModeArg::Word {
                addr: 0x7f00,
                data: 0x5746_4352
            }
        );
        assert_eq!(svc.last(), Some(&ModeArg::Start { cpu: 3 }));
    }

    /// The fixture with the value at `ptr` set, or removed for `None`.
    fn with(ptr: &str, to: Option<Value>) -> String {
        let mut v: Value = serde_json::from_str(FIXTURE).unwrap();
        let (parent, key) = ptr.rsplit_once('/').unwrap();
        match (to, v.pointer_mut(parent).unwrap()) {
            (Some(to), Value::Array(a)) => a[key.parse::<usize>().unwrap()] = to,
            (Some(to), Value::Object(o)) => {
                o.insert(key.into(), to);
            }
            (None, Value::Object(o)) => {
                o.remove(key);
            }
            _ => panic!("{ptr}: bad row"),
        }
        v.to_string()
    }

    /// One row per field and per argument list: a value outside the closed
    /// forms of the checker fails at parse with its code, and a value
    /// inside them parses.
    #[test]
    fn each_field_is_held_to_the_spec() {
        use crate::codes::ErrorCode;
        use serde_json::json;
        let m = Some("package: manifest");
        let f = Some("package: format");
        let svc = "/boards/raspi0/modes/svc";
        let dev = |v: &str| json!(["-device", v]);
        let rows: Vec<(&str, String, Option<&str>)> = vec![
            // format.
            ("format 1.0", with("/format", Some(json!(1.0))), f),
            ("format -1", with("/format", Some(json!(-1))), f),
            ("format as text", with("/format", Some(json!("1"))), f),
            // Board keys.
            (
                "another board key",
                with("/boards/virt", Some(json!({}))),
                m,
            ),
            (
                "a board key in capitals",
                with("/boards/RASPI0", Some(json!({}))),
                m,
            ),
            (
                "a board not an object",
                with("/boards/raspi0", Some(json!(1))),
                m,
            ),
            ("boards not an object", with("/boards", Some(json!([]))), m),
            (
                "one board only",
                with(
                    "/boards",
                    Some(
                        json!({"raspi0": serde_json::from_str::<Value>(FIXTURE).unwrap()["boards"]["raspi0"]}),
                    ),
                ),
                None,
            ),
            // machine.
            ("no machine", with("/boards/raspi0/machine", None), m),
            (
                "machine of another board",
                with("/boards/raspi0/machine", Some(json!("raspi2b"))),
                m,
            ),
            (
                "machine with a comma",
                with("/boards/raspi0/machine", Some(json!("raspi0,usb=on"))),
                m,
            ),
            (
                "machine outside the four",
                with("/boards/raspi0/machine", Some(json!("virt"))),
                m,
            ),
            (
                "a placeholder in machine",
                with("/boards/raspi0/machine", Some(json!("{image}"))),
                m,
            ),
            // qemu.
            ("no qemu", with("/boards/raspi0/qemu", None), m),
            (
                "aarch64 on raspi0",
                with("/boards/raspi0/qemu", Some(json!("qemu-system-aarch64"))),
                None,
            ),
            (
                "another program",
                with("/boards/raspi0/qemu", Some(json!("sh"))),
                m,
            ),
            (
                "a program with a path",
                with("/boards/raspi0/qemu", Some(json!("/bin/qemu-system-arm"))),
                m,
            ),
            (
                "a program in capitals",
                with("/boards/raspi0/qemu", Some(json!("QEMU-SYSTEM-ARM"))),
                m,
            ),
            (
                "a placeholder in qemu",
                with("/boards/raspi0/qemu", Some(json!("{stub}"))),
                m,
            ),
            // default_mode and modes.
            (
                "no default mode",
                with("/boards/raspi0/default_mode", None),
                m,
            ),
            (
                "default mode svc on raspi2b",
                with("/boards/raspi2b/default_mode", Some(json!("svc"))),
                None,
            ),
            (
                "default mode outside the two",
                with("/boards/raspi0/default_mode", Some(json!("usr"))),
                m,
            ),
            (
                "default mode hyp unlisted",
                with("/boards/raspi0/default_mode", Some(json!("hyp"))),
                m,
            ),
            ("no svc mode", with("/boards/raspi2b/modes/svc", None), m),
            (
                "hyp on raspi0",
                with("/boards/raspi0/modes/hyp", Some(json!([]))),
                m,
            ),
            (
                "hyp on raspi1ap",
                with(
                    "/boards/raspi1ap/modes/hyp",
                    Some(dev("loader,addr=0x80000,cpu-num=0")),
                ),
                m,
            ),
            (
                "no hyp on raspi3b",
                with("/boards/raspi3b/modes/hyp", None),
                m,
            ),
            ("a mode not a list", with(svc, Some(json!({}))), m),
            (
                "a hyp mode not a list",
                with("/boards/raspi2b/modes/hyp", Some(json!(null))),
                m,
            ),
            (
                "a number in a mode",
                with("/boards/raspi3b/modes/hyp/0", Some(json!(0))),
                m,
            ),
            // common.
            ("no common", with("/common", None), m),
            ("common not a list", with("/common", Some(json!("-S"))), m),
            ("a number in common", with("/common/0", Some(json!(1))), m),
            (
                "common empty, as the checker",
                with("/common", Some(json!([]))),
                None,
            ),
            (
                "common option twice",
                with(
                    "/common",
                    Some(json!(["-display", "none", "-display", "none"])),
                ),
                None,
            ),
            (
                "common outside the forms",
                with("/common", Some(json!(["-S"]))),
                m,
            ),
            (
                "a host file in common",
                with(
                    "/common",
                    Some(json!(["-drive", "if=sd,format=raw,file=/etc/passwd"])),
                ),
                m,
            ),
            ("another display", with("/common/1", Some(json!("gtk"))), m),
            (
                "an option without its value",
                with("/common", Some(json!(["-monitor"]))),
                m,
            ),
            (
                "an extra word after a flag",
                with("/common", Some(json!(["-no-user-config", "x"]))),
                m,
            ),
            (
                "an extra word after a value",
                with("/common/1", Some(json!("none,x"))),
                m,
            ),
            (
                "sd's form in common",
                with(
                    "/common",
                    Some(json!(["-drive", "if=sd,format=raw,file={sd}"])),
                ),
                m,
            ),
            (
                "a placeholder in common",
                with("/common/1", Some(json!("{stub}"))),
                m,
            ),
            // sd.
            ("no sd", with("/sd", None), m),
            (
                "sd empty, as the checker",
                with("/sd", Some(json!([]))),
                None,
            ),
            (
                "a host file in sd",
                with("/sd/1", Some(json!("if=sd,format=raw,file=/etc/passwd"))),
                m,
            ),
            (
                "another placeholder in sd",
                with("/sd/1", Some(json!("if=sd,format=raw,file={image}"))),
                m,
            ),
            (
                "a placeholder with a space",
                with("/sd/1", Some(json!("if=sd,format=raw,file={ sd}"))),
                m,
            ),
            (
                "an extra word in sd",
                with(
                    "/sd/1",
                    Some(json!("if=sd,format=raw,file={sd},readonly=off")),
                ),
                m,
            ),
            (
                "a mode's form in sd",
                with("/sd", Some(dev("loader,file={stub},addr=0x0,force-raw=on"))),
                m,
            ),
            (
                "common's form in sd",
                with("/sd", Some(json!(["-display", "none"]))),
                m,
            ),
            // A mode.
            (
                "svc empty, as the checker",
                with(svc, Some(json!([]))),
                None,
            ),
            (
                "each mode form",
                with(
                    svc,
                    Some(json!([
                        "-device",
                        "loader,file={stub},addr=0x0,force-raw=on",
                        "-device",
                        "loader,file={image},addr=0x8000,force-raw=on",
                        "-device",
                        "loader,addr=0x0,data=0xffffffff,data-len=4",
                        "-device",
                        "loader,addr=0xfffffffc,data=0x00000000,data-len=4",
                        "-device",
                        "loader,addr=0x80000,cpu-num=3"
                    ])),
                ),
                None,
            ),
            (
                "another option in a mode",
                with(svc, Some(json!(["-kernel", "{image}"]))),
                m,
            ),
            ("another device", with(svc, Some(dev("virtio-net"))), m),
            (
                "a host file in a loader",
                with(
                    svc,
                    Some(dev("loader,file=/etc/passwd,addr=0x0,force-raw=on")),
                ),
                m,
            ),
            (
                "the stub at the image's address",
                with(
                    svc,
                    Some(dev("loader,file={stub},addr=0x8000,force-raw=on")),
                ),
                m,
            ),
            (
                "{sd} in a loader",
                with(svc, Some(dev("loader,file={sd},addr=0x0,force-raw=on"))),
                m,
            ),
            (
                "an odd address",
                with(
                    svc,
                    Some(dev("loader,addr=0x7f02,data=0x00000000,data-len=4")),
                ),
                m,
            ),
            (
                "an address over 4 GiB",
                with(
                    svc,
                    Some(dev("loader,addr=0x100000000,data=0x00000000,data-len=4")),
                ),
                m,
            ),
            (
                "an address in capitals",
                with(
                    svc,
                    Some(dev("loader,addr=0x7F00,data=0x00000000,data-len=4")),
                ),
                m,
            ),
            (
                "a short word",
                with(svc, Some(dev("loader,addr=0x7f00,data=0x0,data-len=4"))),
                m,
            ),
            (
                "another data length",
                with(
                    svc,
                    Some(dev("loader,addr=0x7f00,data=0x00000000,data-len=8")),
                ),
                m,
            ),
            (
                "core 4",
                with(svc, Some(dev("loader,addr=0x80000,cpu-num=4"))),
                m,
            ),
            (
                "a core at another address",
                with(svc, Some(dev("loader,addr=0x0,cpu-num=0"))),
                m,
            ),
            (
                "an extra word after a core",
                with(svc, Some(dev("loader,addr=0x80000,cpu-num=0,x=1"))),
                m,
            ),
            (
                "an extra word after a loader",
                with(
                    svc,
                    Some(dev("loader,file={image},addr=0x8000,force-raw=on,x")),
                ),
                m,
            ),
            (
                "common's form in a mode",
                with(svc, Some(json!(["-display", "none"]))),
                m,
            ),
            (
                "sd's form in a mode",
                with(svc, Some(json!(["-drive", "if=sd,format=raw,file={sd}"]))),
                m,
            ),
            (
                "a device without its value",
                with(svc, Some(json!(["-device"]))),
                m,
            ),
        ];
        let mut wrong = Vec::new();
        for (tag, text, want) in rows {
            let got = parse(&text).err().map(|e| e.error_code());
            if got != want {
                wrong.push(format!("{tag}: want {want:?}, got {got:?}"));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// The rows of `BOOT_VALUE_ROWS` and `BOOT_FIELDS` in RobCo-Core's
    /// `tests/tools/test_sdk_check.py`, so this reader and the checker are
    /// tested on the same rows. `None` passes. Then the refused examples
    /// and the cases that stay allowed of "What a tool accepts in
    /// boot.json" in `TESTING.md`.
    #[test]
    fn the_checker_rows_and_the_spec_examples_hold() {
        use crate::codes::ErrorCode;
        use serde_json::json;
        let m = Some("package: manifest");
        let f = Some("package: format");
        let b0 = "/boards/raspi0";
        let svc = "/boards/raspi0/modes/svc";
        let fixture: Value = serde_json::from_str(FIXTURE).unwrap();
        let mut svc_list: Vec<Value> = fixture["boards"]["raspi0"]["modes"]["svc"]
            .as_array()
            .unwrap()
            .clone();
        svc_list.reverse();
        let reordered = svc_list
            .chunks(2)
            .flat_map(|p| [p[1].clone(), p[0].clone()])
            .collect::<Vec<_>>();
        let rows: Vec<(&str, String, Option<&str>)> = vec![
            // BOOT_VALUE_ROWS.
            (
                "qemu aarch64 passes",
                with(&format!("{b0}/qemu"), Some(json!("qemu-system-aarch64"))),
                None,
            ),
            (
                "qemu other program",
                with(&format!("{b0}/qemu"), Some(json!("qemu-system-x86_64"))),
                m,
            ),
            (
                "qemu with a path",
                with(
                    &format!("{b0}/qemu"),
                    Some(json!("/usr/bin/qemu-system-arm")),
                ),
                m,
            ),
            (
                "machine not the key",
                with(&format!("{b0}/machine"), Some(json!("raspi2b"))),
                m,
            ),
            (
                "hyp on raspi0",
                with(&format!("{b0}/modes/hyp"), Some(json!([]))),
                m,
            ),
            (
                "common option twice passes",
                with(
                    "/common",
                    Some(json!(["-display", "none", "-display", "none"])),
                ),
                None,
            ),
            (
                "common value",
                with("/common", Some(json!(["-display", "gtk"]))),
                m,
            ),
            (
                "common no value",
                with("/common", Some(json!(["-monitor"]))),
                m,
            ),
            (
                "sd other file",
                with(
                    "/sd",
                    Some(json!(["-drive", "if=sd,format=raw,file=/etc/passwd"])),
                ),
                m,
            ),
            (
                "mode other option",
                with(svc, Some(json!(["-kernel", "x"]))),
                m,
            ),
            (
                "mode other device",
                with(svc, Some(json!(["-device", "virtio-net"]))),
                m,
            ),
            (
                "mode stub elsewhere",
                with(
                    svc,
                    Some(json!([
                        "-device",
                        "loader,file={stub},addr=0x8000,force-raw=on"
                    ])),
                ),
                m,
            ),
            (
                "mode host file",
                with(
                    svc,
                    Some(json!(["-device", "loader,file=/x,addr=0x0,force-raw=on"])),
                ),
                m,
            ),
            (
                "mode odd address",
                with(
                    svc,
                    Some(json!([
                        "-device",
                        "loader,addr=0x7f02,data=0x00000000,data-len=4"
                    ])),
                ),
                m,
            ),
            (
                "mode core 4",
                with(
                    svc,
                    Some(json!(["-device", "loader,addr=0x80000,cpu-num=4"])),
                ),
                m,
            ),
            (
                "mode word passes",
                with(
                    svc,
                    Some(json!([
                        "-device",
                        "loader,addr=0x7f00,data=0x00000001,data-len=4"
                    ])),
                ),
                None,
            ),
            ("board not known", with("/boards/virt", Some(json!({}))), m),
            // BOOT_FIELDS: a wrong type, a value outside the set, the field
            // left out. A tool ignores an extra key in the top object and in
            // a board entry, where the checker refuses it.
            ("format wrong type", with("/format", Some(json!("1"))), f),
            ("format outside", with("/format", Some(json!(2))), f),
            ("format left out", with("/format", None), f),
            (
                "common wrong type",
                with("/common", Some(json!("-display"))),
                m,
            ),
            ("common outside", with("/common", Some(json!(["-S"]))), m),
            ("common left out", with("/common", None), m),
            ("sd wrong type", with("/sd", Some(json!([1]))), m),
            (
                "sd outside",
                with("/sd", Some(json!(["-drive", "if=sd,file={sd}"]))),
                m,
            ),
            ("sd left out", with("/sd", None), m),
            ("boards wrong type", with("/boards", Some(json!([]))), m),
            ("boards left out", with("/boards", None), m),
            (
                "qemu wrong type",
                with(&format!("{b0}/qemu"), Some(json!(1))),
                m,
            ),
            (
                "qemu outside",
                with(&format!("{b0}/qemu"), Some(json!("/bin/sh"))),
                m,
            ),
            ("qemu left out", with(&format!("{b0}/qemu"), None), m),
            (
                "machine wrong type",
                with(&format!("{b0}/machine"), Some(json!(1))),
                m,
            ),
            (
                "machine outside",
                with(&format!("{b0}/machine"), Some(json!("virt"))),
                m,
            ),
            ("machine left out", with(&format!("{b0}/machine"), None), m),
            (
                "default_mode wrong type",
                with(&format!("{b0}/default_mode"), Some(json!(1))),
                m,
            ),
            (
                "default_mode outside",
                with(&format!("{b0}/default_mode"), Some(json!("usr"))),
                m,
            ),
            (
                "default_mode left out",
                with(&format!("{b0}/default_mode"), None),
                m,
            ),
            (
                "modes wrong type",
                with(&format!("{b0}/modes"), Some(json!([]))),
                m,
            ),
            ("modes left out", with(&format!("{b0}/modes"), None), m),
            ("svc wrong type", with(svc, Some(json!("x"))), m),
            (
                "svc outside",
                with(svc, Some(json!(["-kernel", "{image}"]))),
                m,
            ),
            ("svc left out", with(svc, None), m),
            ("extra key at the top", with("/later", Some(json!(1))), None),
            (
                "extra key in a board",
                with(&format!("{b0}/later"), Some(json!(1))),
                None,
            ),
            (
                "extra key in modes",
                with(&format!("{b0}/modes/later"), Some(json!(1))),
                m,
            ),
            (
                "extra key in boards",
                with("/boards/later", Some(json!(1))),
                m,
            ),
            // The refused examples of the spec.
            ("-kernel in a mode", with(svc, Some(json!(["-kernel"]))), m),
            (
                "-display, then gtk",
                with("/common/1", Some(json!("gtk"))),
                m,
            ),
            (
                "-monitor last in common",
                with("/common", Some(json!(["-monitor"]))),
                m,
            ),
            (
                "a drive of another file",
                with(
                    "/sd/1",
                    Some(json!("if=sd,format=raw,file=/somewhere/else.img")),
                ),
                m,
            ),
            (
                "{stub} at 0x8000",
                with(
                    &format!("{svc}/1"),
                    Some(json!("loader,file={stub},addr=0x8000,force-raw=on")),
                ),
                m,
            ),
            (
                "an address no multiple of 4",
                with(
                    &format!("{svc}/5"),
                    Some(json!("loader,addr=0x7f02,data=0x00000000,data-len=4")),
                ),
                m,
            ),
            (
                "an upper case digit",
                with(
                    &format!("{svc}/5"),
                    Some(json!("loader,addr=0x7F00,data=0x00000000,data-len=4")),
                ),
                m,
            ),
            (
                "core 4",
                with(
                    svc,
                    Some(json!(["-device", "loader,addr=0x80000,cpu-num=4"])),
                ),
                m,
            ),
            (
                "qemu by a path",
                with(
                    &format!("{b0}/qemu"),
                    Some(json!("/opt/tools/qemu-system-arm")),
                ),
                m,
            ),
            (
                "machine raspi2b in raspi0",
                with(&format!("{b0}/machine"), Some(json!("raspi2b"))),
                m,
            ),
            ("a board virt", with("/boards/virt", Some(json!({}))), m),
            // What the forms still allow.
            (
                "a word at another address",
                with(
                    &format!("{svc}/5"),
                    Some(json!("loader,addr=0xfffffffc,data=0xffffffff,data-len=4")),
                ),
                None,
            ),
            (
                "a core on another board",
                with(
                    svc,
                    Some(json!(["-device", "loader,addr=0x80000,cpu-num=3"])),
                ),
                None,
            ),
            (
                "the other program",
                with("/boards/raspi3b/qemu", Some(json!("qemu-system-arm"))),
                None,
            ),
            ("an empty list", with(svc, Some(json!([]))), None),
            (
                "a reordered list",
                with(svc, Some(Value::from(reordered))),
                None,
            ),
            ("the spec's example", FIXTURE.to_owned(), None),
        ];
        let mut wrong = Vec::new();
        for (tag, text, want) in rows {
            let got = parse(&text).err().map(|e| e.error_code());
            if got != want {
                wrong.push(format!("{tag}: want {want:?}, got {got:?}"));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn a_bad_value_is_named_by_its_path() {
        let cases = [
            (
                "/boards/virt",
                Some(serde_json::json!({})),
                "boards",
                "virt",
            ),
            (
                "/boards/raspi0/machine",
                Some(serde_json::json!("raspi0,usb=on")),
                "boards.raspi0.machine",
                "raspi0,usb=on",
            ),
            (
                "/boards/raspi0/qemu",
                Some(serde_json::json!("sh")),
                "boards.raspi0.qemu",
                "sh",
            ),
            (
                "/boards/raspi0/modes/hyp",
                Some(serde_json::json!([])),
                "boards.raspi0.modes",
                "hyp",
            ),
            (
                "/common/1",
                Some(serde_json::json!("gtk")),
                "common[1]",
                "gtk",
            ),
            (
                "/common/0",
                Some(serde_json::json!("-S")),
                "common[0]",
                "-S",
            ),
            (
                "/sd/1",
                Some(serde_json::json!("if=sd,format=raw,file=/x")),
                "sd[1]",
                "if=sd,format=raw,file=/x",
            ),
            (
                "/boards/raspi0/modes/svc/1",
                Some(serde_json::json!("virtio-net")),
                "boards.raspi0.modes.svc[1]",
                "virtio-net",
            ),
        ];
        for (ptr, to, at, value) in cases {
            let e = parse(&with(ptr, to)).unwrap_err();
            assert_eq!(
                e,
                BootError::NotAllowed {
                    at: at.into(),
                    value: value.into()
                },
                "{ptr}"
            );
            assert!(e.to_string().contains(at), "{e}");
        }
    }
}
