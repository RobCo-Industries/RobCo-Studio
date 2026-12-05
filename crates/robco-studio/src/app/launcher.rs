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
use crate::project::Manifest;
use crate::recent::{self, Recent};
use crate::store::Note;
use crate::theme::{Type, size, stroke};
use eframe::egui::{self, CornerRadius, Rect, Sense, Ui, UiBuilder, WidgetInfo, accesskit::Role};
use std::path::{Path, PathBuf};

/// The line of an empty recent list.
pub const NONE_YET: &str = "Projects you open are listed here.";
/// Why New project does not act yet.
pub const NOT_BUILT: &str = "Not built yet";
/// The button of a refused row.
pub const REMOVE: &str = "Remove from the list";
/// The button that starts the folder chooser.
pub const OPEN: &str = "Open a folder";
/// The button that will make a project.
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
        r.path.display(),
        r.reason.sentence()
    )
}

/// Whether command `c` needs an open project to act.
pub fn needs_project(c: Command) -> bool {
    use Command as C;
    matches!(
        c,
        C::Save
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

/// One row of the recent list, judged when the list last changed.
#[derive(Debug, Clone)]
pub(super) struct LaunchRow {
    /// The project's root folder.
    path: PathBuf,
    /// The project's name and title, or the sentence of its refusal.
    judged: Result<(String, String), String>,
}

/// The state of the launcher, kept beside the window's.
#[derive(Debug, Default)]
pub(super) struct Launcher {
    /// The last refusal, shown on the launcher.
    pub refusal: Option<Refusal>,
    /// The list of recent projects.
    pub recent: Recent,
    /// The rows, judged once; None asks for a new judgement.
    rows: Option<Vec<LaunchRow>>,
    /// Give focus to the first row, or to Open a folder, next frame.
    pub focus: bool,
}

/// The seconds since 1970 now.
fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// `text` cut in the middle with an ellipsis to fit `max_w` in `font`.
/// True when it was cut.
fn middle_cut(ui: &Ui, text: &str, font: &egui::FontId, max_w: f32) -> (String, bool) {
    let width = |t: &str| {
        ui.painter()
            .layout_no_wrap(t.to_owned(), font.clone(), egui::Color32::PLACEHOLDER)
            .size()
            .x
    };
    if width(text) <= max_w {
        return (text.to_owned(), false);
    }
    let chars: Vec<char> = text.chars().collect();
    let mut keep = chars.len();
    while keep > 0 {
        keep -= 1;
        let head: String = chars[..keep.div_ceil(2)].iter().collect();
        let tail: String = chars[chars.len() - keep / 2..].iter().collect();
        let t = format!("{head}\u{2026}{tail}");
        if width(&t) <= max_w {
            return (t, true);
        }
    }
    ("\u{2026}".to_owned(), true)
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
        self.launch.rows = None;
        if let Some(root) = self.project.as_ref().map(|p| p.root.clone()) {
            self.remember(&root);
        }
    }

    /// The project at `root` opened now: the one place that puts it at
    /// the top of the list and writes the list.
    pub(super) fn remember(&mut self, root: &Path) {
        if self.launch.recent.opened(root, now()).is_ok() {
            self.launch.rows = None;
            self.write_recent();
        }
    }

    /// Write the list. A failure says why once, and the window goes on.
    fn write_recent(&mut self) {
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
            Ok(p) => {
                self.editor.switch_allowed = false;
                self.next_project = Some(p);
                self.editor.request_switch();
                self.finish_switch();
            }
            Err(r) if self.project.is_some() => self.say(Level::Error, refused_line(&r)),
            Err(r) => self.launch.refusal = Some(r),
        }
    }

    /// Judge each row of the list, when it changed.
    fn judge_rows(&mut self) {
        if self.launch.rows.is_some() {
            return;
        }
        let rows = self
            .launch
            .recent
            .entries()
            .iter()
            .map(|e| {
                let path = PathBuf::from(&e.path);
                let judged = match launch::admit(&path) {
                    Ok(p) => Ok(match &p.manifest {
                        Manifest::Read { name, title, .. } => (name.clone(), title.clone()),
                        _ => (p.name(), String::new()),
                    }),
                    Err(r) => Err(r.reason.sentence()),
                };
                LaunchRow { path, judged }
            })
            .collect();
        self.launch.rows = Some(rows);
    }

    /// Draw the launcher on `page`: the refusal, the recent list, then
    /// Open a folder and New project.
    pub(super) fn launcher(&mut self, kit: &Kit<'_>, ui: &mut Ui, page: Rect) {
        self.judge_rows();
        let area = page_area(page);
        self.places.push((super::Place::Page, area));
        let focus = std::mem::take(&mut self.launch.focus)
            || self.focus_request == Some(super::Place::Page);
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
        let rows = self.launch.rows.clone().unwrap_or_default();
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
                    for row in &rows {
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
        kit.button(
            &mut b,
            Button::quiet(NEW).icon(Icon::Add).unavailable(NOT_BUILT),
        );
        if o.clicked() {
            self.pending.push(Command::OpenFolder);
            ui.ctx().request_repaint();
        }
        if focus {
            first.as_ref().unwrap_or(&o).request_focus();
        }
        if dismiss {
            self.launch.refusal = None;
        }
        if let Some(p) = remove {
            self.launch.recent.remove(&p);
            self.launch.rows = None;
            self.write_recent();
        }
        if let Some(p) = open {
            self.open_path(&p);
        }
    }
}

/// One row of the recent list: the name and title, or the reason it is
/// refused, over the path. A refused row is dim, does not open, and has
/// its Remove button. Gives open, remove, and the row's response.
fn recent_row(kit: &Kit<'_>, ui: &mut Ui, row: &LaunchRow) -> (bool, bool, egui::Response) {
    let p = kit.p();
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, size::LAUNCH_ROW_H), Sense::hover());
    let ok = row.judged.is_ok();
    let shown = row.path.display().to_string();
    let folder = row
        .path
        .file_name()
        .map_or_else(|| shown.clone(), |n| n.to_string_lossy().into_owned());
    let name = match &row.judged {
        Ok((n, t)) if t.is_empty() => n.clone(),
        Ok((n, t)) => format!("{n}, {t}"),
        Err(_) => folder.clone(),
    };
    // The Remove button of a refused row stands at its right.
    let mut text_right = rect.right() - size::UNIT * 2.0;
    let mut removed = false;
    let id = ui.scope_id().with(("recent", &shown));
    let resp = ui.interact(rect, id, Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::ListItem, ok, &name));
    if let Err(why) = &row.judged {
        let why = why.clone();
        ui.ctx()
            .accesskit_node_builder(id, |n| n.set_description(why));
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
        removed = kit
            .button(&mut b, Button::quiet(REMOVE).small().width(br.width()))
            .clicked();
        text_right = br.left() - size::UNIT * 2.0;
    }
    let x = rect.left() + size::UNIT * 2.0;
    let max_w = (text_right - x).max(0.0);
    let (fg, sub) = if ok { (p.text, p.dim) } else { (p.dim, p.dim) };
    let line1 = rect.top() + size::LAUNCH_ROW_H / 4.0;
    let line2 = rect.top() + size::LAUNCH_ROW_H * 3.0 / 4.0;
    let (g, _) = kit.fit(&painter, &name, Type::BodyBold, fg, max_w);
    let name_w = g.size().x;
    painter.galley(egui::pos2(x, line1 - g.size().y / 2.0), g, fg);
    let second = match &row.judged {
        Ok(_) => None,
        Err(why) => Some(why.as_str()),
    };
    if let Some(s) = second {
        let sx = x + name_w + size::UNIT * 2.0;
        let (g, _) = kit.fit(&painter, s, Type::Body, sub, (text_right - sx).max(0.0));
        painter.galley(egui::pos2(sx, line1 - g.size().y / 2.0), g, sub);
    }
    let font = kit.theme.font(Type::Small);
    let (path_text, _) = middle_cut(ui, &shown, &font, max_w);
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
