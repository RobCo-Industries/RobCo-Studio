// SPDX-License-Identifier: GPL-3.0-or-later

//! The launcher: the page the window shows while no project is open. It
//! lists the recent projects, opens a folder, and says why the last path
//! was refused. The list of recent projects lives here too: one place adds
//! each project that opens, and writes the list.

use super::{Studio, page_area};
use crate::art::Icon;
use crate::kit::{Button, ButtonKind, Kit, Level};
use crate::launch::{self, Refusal};
use crate::menus::Command;
use crate::project::{Manifest, Project};
use crate::recent::{self, Recent};
use crate::store::Note;
use crate::theme::{Type, size, stroke};
use eframe::egui::{self, CornerRadius, Rect, Sense, Ui, UiBuilder, WidgetInfo, accesskit::Role};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::Receiver;

/// The line of an empty recent list.
pub const NONE_YET: &str = "Projects you open are listed here.";
/// The button of a refused row.
pub const REMOVE: &str = "Remove from the list";
/// The button that starts the folder chooser.
pub const OPEN: &str = "Open a folder";
/// The button that makes a project.
pub const NEW: &str = "New project";
/// The button that dismisses the refusal.
pub const DISMISS: &str = "Dismiss";
/// The title of the recent list's pane.
pub const RECENT_TITLE: &str = "Recent projects";
/// Why a command that needs a project does not act on the launcher.
pub const NEEDS_PROJECT: &str = "Open a project first.";
/// The status line when a path is refused while a project is open.
pub fn refused_line(r: &Refusal) -> String {
    format!("Studio did not open that folder. {}", r.reason.sentence())
}

/// The banner of a refusal on the launcher: the path and the reason.
pub fn refusal_text(r: &Refusal) -> String {
    format!(
        "Studio did not open {}. {}",
        launch::shown_path(&r.path),
        r.reason.sentence()
    )
}

/// Whether command `c` needs an open project to act.
pub fn needs_project(c: Command) -> bool {
    use Command as C;
    matches!(
        c,
        C::CloseProject
            | C::Save
            | C::SaveAll
            | C::CloseTab
            | C::OpenInEditor
            | C::Undo
            | C::Redo
            | C::CutCopyPaste
            | C::Find
            | C::FindNext
            | C::FindPrevious
            | C::GoToLine
            | C::PageProject
            | C::PageCard
            | C::PageDevice
            | C::PageSdk
            | C::ToggleFiles
            | C::ToggleBottom
            | C::SimulatorPlace
            | C::ResetLayout
            | C::ProjectSettings
            | C::NewFile
            | C::Export
            | C::ShowFolder
            | C::Build
            | C::Run
            | C::Debug
            | C::Stop
            | C::RunTests
            | C::NextError
            | C::PreviousError
            | C::Breakpoint
            | C::WriteCard
            | C::ResetMachine
            | C::KeyLegend
            | C::SimZoom(_)
            | C::InsertTape
            | C::EjectTape
            | C::Continue
            | C::Step
            | C::Break
            | C::GiveKeysBack
            | C::Connect
            | C::SaveLog
            | C::PushAndRun
    )
}

/// The quiet word of a row whose verdict has not come yet.
pub const CHECKING: &str = "Checking";
/// What a screen reader hears of a row whose verdict has not come yet.
const CHECKING_SENTENCE: &str = "Studio is checking this folder.";

/// The function that judges a path of the recent list. The window holds
/// the real [`launch::admit`] by default; a test gives one it controls.
#[derive(Clone)]
pub struct Judge(pub Arc<JudgeFn>);

/// What a judge does: admit a path or refuse it.
pub type JudgeFn = dyn Fn(&Path) -> Result<Project, Refusal> + Send + Sync;

impl Default for Judge {
    fn default() -> Self {
        Judge(Arc::new(launch::admit))
    }
}

impl std::fmt::Debug for Judge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Judge")
    }
}

/// The verdict on one row: the project's name and title, or the sentence
/// of its refusal.
type Verdict = Result<(String, String), String>;

/// What a project or a refusal shows on its row.
fn verdict(admitted: Result<Project, Refusal>) -> Verdict {
    match admitted {
        Ok(p) => Ok(match &p.manifest {
            Manifest::Read { name, title, .. } => (name.clone(), title.clone()),
            _ => (p.name(), String::new()),
        }),
        Err(r) => Err(r.reason.sentence()),
    }
}

/// One row of the recent list.
#[derive(Debug, Clone)]
pub(super) struct LaunchRow {
    /// The project's root folder.
    path: PathBuf,
    /// The verdict, or None while the judge is at work.
    judged: Option<Verdict>,
    /// The path cut to its room, with the room and the font it was cut
    /// for.
    cut: Option<((u32, egui::FontId), String)>,
}

impl LaunchRow {
    /// The path cut to `max_w` in `font`, measured with `width`. It is cut
    /// again only when the room or the font changes.
    fn path_cut(
        &mut self,
        font: &egui::FontId,
        max_w: f32,
        width: impl FnMut(&str) -> f32,
    ) -> String {
        let key = (max_w.to_bits(), font.clone());
        if let Some((k, t)) = &self.cut
            && *k == key
        {
            return t.clone();
        }
        let (t, _) = middle_cut(&launch::shown_path(&self.path), max_w, width);
        self.cut = Some((key, t.clone()));
        t
    }
}

/// The state of the launcher, kept beside the window's.
#[derive(Debug, Default)]
pub(super) struct Launcher {
    /// The last refusal, shown on the launcher.
    pub refusal: Option<Refusal>,
    /// The list of recent projects.
    pub recent: Recent,
    /// The rows, in the order of the list.
    rows: Vec<LaunchRow>,
    /// The judge of the recent rows.
    pub judge: Judge,
    /// The verdicts that come from the judge's thread.
    inbox: Option<Receiver<(PathBuf, Verdict)>>,
    /// The paths the judge's thread was asked about.
    asked: Vec<PathBuf>,
    /// Give focus to the first row, or to Open a folder, for this many
    /// frames.
    pub focus: u8,
    /// The project open at start went to the top of the list, and the
    /// first frame writes the list.
    due: bool,
}

impl Launcher {
    /// Follow the list: keep the verdicts that still hold, take the
    /// verdicts that came, and ask a new thread about the new entries.
    /// Never waits. True while some verdict is still out.
    fn sync(&mut self, ctx: &egui::Context) -> bool {
        let paths: Vec<PathBuf> = self
            .recent
            .entries()
            .iter()
            .map(|e| PathBuf::from(&e.path))
            .collect();
        if paths.iter().ne(self.rows.iter().map(|r| &r.path)) {
            let mut old = std::mem::take(&mut self.rows);
            self.rows = paths
                .into_iter()
                .map(|path| match old.iter().position(|r| r.path == path) {
                    Some(i) => old.swap_remove(i),
                    None => LaunchRow {
                        path,
                        judged: None,
                        cut: None,
                    },
                })
                .collect();
        }
        if let Some(rx) = &self.inbox {
            while let Ok((path, v)) = rx.try_recv() {
                // A verdict for an entry that left the list is dropped.
                if let Some(r) = self
                    .rows
                    .iter_mut()
                    .find(|r| r.path == path && r.judged.is_none())
                {
                    r.judged = Some(v);
                }
            }
        }
        let open: Vec<PathBuf> = self
            .rows
            .iter()
            .filter(|r| r.judged.is_none())
            .map(|r| r.path.clone())
            .collect();
        if open.is_empty() {
            self.inbox = None;
            self.asked.clear();
            return false;
        }
        if open.iter().any(|p| !self.asked.contains(p)) {
            self.start(open, ctx);
        }
        true
    }

    /// Ask one new thread to judge `paths` in order. The old thread, if
    /// any, ends by itself once its channel is gone.
    fn start(&mut self, paths: Vec<PathBuf>, ctx: &egui::Context) {
        let (tx, rx) = std::sync::mpsc::channel();
        let judge = self.judge.0.clone();
        let ctx = ctx.clone();
        let job = paths.clone();
        let spawned = std::thread::Builder::new()
            .name("recent-judge".to_owned())
            .spawn(move || {
                for p in job {
                    let v = verdict(judge(&p));
                    if tx.send((p, v)).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            });
        if spawned.is_err() {
            for r in self.rows.iter_mut().filter(|r| r.judged.is_none()) {
                r.judged = Some(Err(COULD_NOT_CHECK.to_owned()));
            }
            self.inbox = None;
            self.asked.clear();
            return;
        }
        self.inbox = Some(rx);
        self.asked = paths;
    }

    /// Every row has its verdict.
    pub fn settled(&self) -> bool {
        self.rows.iter().all(|r| r.judged.is_some())
    }
}

/// The reason of a row when no thread could judge it.
const COULD_NOT_CHECK: &str = "Studio could not check this folder.";

/// The seconds since 1970 now.
fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// `text` cut in the middle with an ellipsis so that `width` of it is at
/// most `max_w`. True when it was cut. It measures about the log of the
/// length plus one times, never once per character.
pub(crate) fn middle_cut(
    text: &str,
    max_w: f32,
    mut width: impl FnMut(&str) -> f32,
) -> (String, bool) {
    if width(text) <= max_w {
        return (text.to_owned(), false);
    }
    let chars: Vec<char> = text.chars().collect();
    let cut = |keep: usize| -> String {
        let head: String = chars[..keep.div_ceil(2)].iter().collect();
        let tail: String = chars[chars.len() - keep / 2..].iter().collect();
        format!("{head}\u{2026}{tail}")
    };
    // A binary search for the most characters kept that fit: `lo` fits,
    // or is 0, and `hi` does not fit.
    let (mut lo, mut hi) = (0, chars.len());
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if width(&cut(mid)) <= max_w {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    (cut(lo), true)
}

impl Studio {
    /// The launcher shows: no project is open.
    pub fn launcher_shown(&self) -> bool {
        self.project.is_none()
    }

    /// The last refusal the launcher shows, if any.
    pub fn refusal(&self) -> Option<&Refusal> {
        self.launch.refusal.as_ref()
    }

    /// The list of recent projects.
    pub fn recent(&self) -> &Recent {
        &self.launch.recent
    }

    /// Read the list of recent projects from the settings folder. A
    /// project open now goes to its top.
    pub(super) fn read_recent(&mut self) {
        let Some(dir) = self.settings_dir() else {
            return;
        };
        let (r, note) = Recent::read(&dir);
        if let Some(n) = note {
            self.note(n);
        }
        self.launch.recent = r;
        // The write waits for the first frame: a run that ends before its
        // window opens, or holds its settings, writes nothing.
        if let Some(root) = self.project.as_ref().map(|p| p.root.clone()) {
            self.launch.due = self.launch.recent.opened(&root, now()).is_ok();
        }
    }

    /// Write the list the start changed, once, on the first frame.
    pub(super) fn frame_recent(&mut self) {
        if std::mem::take(&mut self.launch.due) {
            self.write_recent();
        }
    }

    /// The project at `root` opened now: the one place that puts it at
    /// the top of the list and writes the list.
    pub(super) fn remember(&mut self, root: &Path) {
        if self.launch.recent.opened(root, now()).is_ok() {
            self.write_recent();
        }
    }

    /// Write the list. A failure says why once, and the window goes on.
    /// A run that holds its settings writes no list: it lives in memory.
    fn write_recent(&mut self) {
        if self.settings_held() {
            return;
        }
        let Some(dir) = self.settings_dir() else {
            return;
        };
        if let Err(e) = self.launch.recent.write(&dir) {
            self.note(Note {
                level: Level::Warning,
                text: format!("Studio could not write {}: {e}.", recent::RECENT),
            });
        }
    }

    /// Open `path`, from the chooser or a recent row. A refusal stays on
    /// the launcher, or goes to the status line while a project is open.
    pub(super) fn open_path(&mut self, path: &Path) {
        match launch::admit(path) {
            Ok(p) => self.switch_to(super::Next::Open(Box::new(p))),
            Err(r) if self.project.is_some() => self.say(Level::Error, refused_line(&r)),
            Err(r) => self.launch.refusal = Some(r),
        }
    }

    /// Open the entry at place `i` of the recent list, as its row on the
    /// launcher does. An entry that is no longer listed does nothing.
    pub(super) fn open_recent(&mut self, i: usize) {
        if let Some(e) = self.launch.recent.entries().get(i) {
            let p = PathBuf::from(&e.path);
            self.open_path(&p);
        }
    }

    /// Empty the recent list and write it, by the rule of a held settings
    /// folder.
    pub(super) fn clear_recent(&mut self) {
        self.launch.recent.clear();
        self.write_recent();
    }

    /// Every recent row has its verdict.
    pub fn recent_settled(&self) -> bool {
        self.launch.settled()
    }

    /// The same window, judging the recent rows with `judge`.
    pub fn with_judge(mut self, judge: Judge) -> Self {
        self.launch.judge = judge;
        self
    }

    /// Draw the launcher on `page`: the refusal, the recent list, then
    /// Open a folder and New project.
    pub(super) fn launcher(&mut self, kit: &Kit<'_>, ui: &mut Ui, page: Rect) {
        if self.launch.sync(ui.ctx()) {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
        }
        let area = page_area(page);
        self.places.push((super::Place::Page, area));
        let focus = self.launch.focus > 0 || self.focus_request == Some(super::Place::Page);
        let w = area.width().clamp(0.0, size::LAUNCH_W);
        let col = Rect::from_min_max(
            egui::pos2(area.center().x - w / 2.0, area.top()),
            egui::pos2(area.center().x + w / 2.0, area.bottom()),
        );
        let mut c = ui.new_child(
            UiBuilder::new()
                .max_rect(col)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        let mut dismiss = false;
        if let Some(r) = &self.launch.refusal {
            let text = refusal_text(r);
            dismiss = kit
                .banner(&mut c, Level::Error, &text, Some(Button::quiet(DISMISS)))
                .is_some_and(|r| r.clicked());
            c.add_space(size::STEP_12);
        }
        let top = c.cursor().top().min(col.bottom());
        let buttons = Rect::from_min_max(
            egui::pos2(col.left(), (col.bottom() - size::CONTROL_H).max(top)),
            col.right_bottom(),
        );
        let list = Rect::from_min_max(
            egui::pos2(col.left(), top),
            egui::pos2(col.right(), (buttons.top() - size::STEP_12).max(top)),
        );
        let mut rows = std::mem::take(&mut self.launch.rows);
        let mut open = None;
        let mut remove = None;
        let mut first: Option<egui::Response> = None;
        kit.pane(ui, list, RECENT_TITLE, true, false, |ui, r| {
            if rows.is_empty() {
                kit.empty_state(ui, r.content, Icon::Folder, NONE_YET, &[]);
                return;
            }
            let mut inner = ui.new_child(
                UiBuilder::new()
                    .max_rect(r.content)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(&mut inner, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for row in &mut rows {
                        let (o, x, resp) = recent_row(kit, ui, row);
                        if o {
                            open = Some(row.path.clone());
                        }
                        if x {
                            remove = Some(row.path.clone());
                        }
                        if first.is_none() {
                            first = Some(resp);
                        }
                    }
                });
        });
        self.launch.rows = rows;
        let mut b = ui.new_child(
            UiBuilder::new()
                .max_rect(buttons)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        b.spacing_mut().item_spacing.x = size::STEP_12;
        let o = kit.button(
            &mut b,
            Button::quiet(OPEN)
                .kind(ButtonKind::Filled)
                .icon(Icon::Folder),
        );
        let n = kit.button(&mut b, Button::quiet(NEW).icon(Icon::Add));
        if o.clicked() {
            self.pending.push(Command::OpenFolder);
        }
        if n.clicked() {
            self.pending.push(Command::NewProject);
        }
        // Each act changes what the window shows after the launcher drew,
        // so the next frame comes even with no other input.
        if o.clicked() || n.clicked() || dismiss || remove.is_some() || open.is_some() {
            ui.ctx().request_repaint();
        }
        self.launch.focus = self.launch.focus.saturating_sub(1);
        if focus {
            first.as_ref().unwrap_or(&o).request_focus();
        }
        if dismiss {
            self.launch.refusal = None;
        }
        if let Some(p) = remove {
            self.launch.recent.remove(&p);
            self.write_recent();
        }
        if let Some(p) = open {
            self.open_path(&p);
        }
    }
}

/// One row of the recent list: the name and title, or the reason it is
/// refused, over the path. A refused row is dim, does not open, and has
/// its Remove button. A row still being checked shows its folder name and
/// the quiet word Checking, does not open, and can be removed too. Gives
/// open, remove, and the row's response.
fn recent_row(kit: &Kit<'_>, ui: &mut Ui, row: &mut LaunchRow) -> (bool, bool, egui::Response) {
    let p = kit.p();
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, size::LAUNCH_ROW_H), Sense::hover());
    let ok = matches!(row.judged, Some(Ok(_)));
    let shown = launch::shown_path(&row.path);
    let folder = row
        .path
        .file_name()
        .map_or_else(|| shown.clone(), |n| n.to_string_lossy().into_owned());
    let name = match &row.judged {
        Some(Ok((n, t))) if t.is_empty() => n.clone(),
        Some(Ok((n, t))) => format!("{n}, {t}"),
        Some(Err(_)) => folder.clone(),
        None => format!("{folder}, {CHECKING}"),
    };
    // The Remove button of a row that does not open stands at its right.
    let mut text_right = rect.right() - size::UNIT * 2.0;
    let mut removed = false;
    let id = ui.scope_id().with(("recent", &shown));
    let resp = ui.interact(rect, id, Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::ListItem, ok, &name));
    // A row that does not open says why and its full path, so two rows
    // of one folder name differ in the accessibility tree.
    let about = match &row.judged {
        Some(Ok(_)) => None,
        Some(Err(why)) => Some(format!("{why} {shown}")),
        None => Some(format!("{CHECKING_SENTENCE} {shown}")),
    };
    if let Some(d) = about {
        ui.ctx()
            .accesskit_node_builder(id, |n| n.set_description(d));
    }
    let painter = ui.painter().clone();
    if ok && resp.hovered() {
        painter.rect_filled(rect, CornerRadius::ZERO, p.raised);
    }
    if !ok {
        let bw = kit.button_width(ui, &Button::quiet(REMOVE).small());
        let br = Rect::from_min_max(
            egui::pos2(
                (rect.right() - size::UNIT * 2.0 - bw).max(rect.left()),
                rect.top(),
            ),
            egui::pos2(rect.right() - size::UNIT * 2.0, rect.bottom()),
        );
        let mut b = ui.new_child(
            UiBuilder::new()
                .max_rect(br)
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
        );
        let x = kit.button(&mut b, Button::quiet(REMOVE).small().width(br.width()));
        // The button says which row it removes.
        let path = shown.clone();
        ui.ctx()
            .accesskit_node_builder(x.id, |n| n.set_description(path));
        removed = x.clicked();
        text_right = br.left() - size::UNIT * 2.0;
    }
    let x = rect.left() + size::UNIT * 2.0;
    let max_w = (text_right - x).max(0.0);
    let (fg, sub) = if ok { (p.text, p.dim) } else { (p.dim, p.dim) };
    let line1 = rect.top() + size::LAUNCH_ROW_H / 4.0;
    let line2 = rect.top() + size::LAUNCH_ROW_H * 3.0 / 4.0;
    let title = match &row.judged {
        Some(Err(_)) | None => folder.as_str(),
        Some(Ok(_)) => name.as_str(),
    };
    let (g, _) = kit.fit(&painter, title, Type::BodyBold, fg, max_w);
    let name_w = g.size().x;
    painter.galley(egui::pos2(x, line1 - g.size().y / 2.0), g, fg);
    let second = match &row.judged {
        Some(Ok(_)) => None,
        Some(Err(why)) => Some(why.as_str()),
        None => Some(CHECKING),
    };
    if let Some(s) = second {
        let sx = x + name_w + size::UNIT * 2.0;
        let (g, _) = kit.fit(&painter, s, Type::Body, sub, (text_right - sx).max(0.0));
        painter.galley(egui::pos2(sx, line1 - g.size().y / 2.0), g, sub);
    }
    let font = kit.theme.font(Type::Small);
    let path_text = row.path_cut(&font, max_w, |t| {
        painter
            .layout_no_wrap(t.to_owned(), font.clone(), egui::Color32::PLACEHOLDER)
            .size()
            .x
    });
    let g = painter.layout_no_wrap(path_text, font, sub);
    painter.galley(egui::pos2(x, line2 - g.size().y / 2.0), g, sub);
    if resp.has_focus() {
        kit.focus_ring(
            &painter,
            rect.shrink(stroke::FOCUS_GAP + stroke::FOCUS_RING),
        );
    }
    let opened = ok && resp.clicked();
    let resp = resp.on_hover_text(shown);
    (opened, removed, resp)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A width of seven points a character, counting its calls.
    fn counted(calls: &std::cell::Cell<usize>) -> impl FnMut(&str) -> f32 + '_ {
        |t: &str| {
            calls.set(calls.get() + 1);
            t.chars().count() as f32 * 7.0
        }
    }

    fn long_path(bytes: usize) -> String {
        let mut p = String::from("/head");
        while p.len() < bytes - 5 {
            p.push_str("/abc");
        }
        p.truncate(bytes - 5);
        p.push_str("/tail");
        p
    }

    #[test]
    fn a_row_cuts_its_path_once_per_width() {
        let mut row = LaunchRow {
            path: PathBuf::from(long_path(4096)),
            judged: None,
            cut: None,
        };
        let font = egui::FontId::monospace(12.0);
        let calls = std::cell::Cell::new(0);
        let a = row.path_cut(&font, 300.0, counted(&calls));
        let first = calls.get();
        assert!(first > 0);
        // The next frames measure nothing.
        for _ in 0..5 {
            assert_eq!(row.path_cut(&font, 300.0, counted(&calls)), a);
        }
        assert_eq!(calls.get(), first);
        // Another room cuts again.
        let b = row.path_cut(&font, 200.0, counted(&calls));
        assert!(calls.get() > first);
        assert!(b.chars().count() < a.chars().count());
    }

    #[test]
    fn a_path_that_fits_is_shown_whole() {
        let calls = std::cell::Cell::new(0);
        let (t, cut) = middle_cut("/a/b/c", 100.0, counted(&calls));
        assert_eq!((t.as_str(), cut), ("/a/b/c", false));
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn a_long_path_is_cut_to_fit_and_keeps_both_ends() {
        let p = long_path(4096);
        assert_eq!(p.len(), 4096);
        let calls = std::cell::Cell::new(0);
        let max_w = 300.0;
        let (t, cut) = middle_cut(&p, max_w, counted(&calls));
        assert!(cut);
        assert!(t.chars().count() as f32 * 7.0 <= max_w, "{}", t.len());
        // The widest cut that fits: one more character does not.
        assert_eq!(t.chars().count(), 42);
        assert!(t.starts_with("/head") && t.ends_with("/tail"), "{t}");
        assert!(t.contains('\u{2026}'));
    }

    #[test]
    fn the_cut_takes_few_measurements_whatever_the_length() {
        for bytes in [100, 1000, 4096] {
            let calls = std::cell::Cell::new(0);
            middle_cut(&long_path(bytes), 300.0, counted(&calls));
            assert!(calls.get() <= 16, "{bytes}: {}", calls.get());
        }
    }
}
