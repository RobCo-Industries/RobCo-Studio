// SPDX-License-Identifier: GPL-3.0-or-later

//! File, New project: a dialog of the window that makes a project from a
//! template of the installed `templates` package, as `robco new` does, and
//! opens it. The core makes every check and writes every file: the dialog
//! only gathers the template, the name and the folder.

use super::{Next, Studio};
use crate::art::Icon;
use crate::chooser::Ask;
use crate::kit::{Button, ButtonKind, Kit, Level};
use crate::launch;
use crate::theme::{Type, size};
use eframe::egui::{self, CornerRadius, Id, Key, Rect, Sense, WidgetInfo, accesskit::Role};
use std::path::{Path, PathBuf};
use studio_core::new_project::{self, Error, Request};
use studio_core::templates::Template;

/// The dialog's title, and the name of its button and menu item.
pub const TITLE: &str = "New project";
/// The name of the template choice.
pub const TEMPLATE: &str = "Template";
/// The name of the name field.
pub const NAME: &str = "Name";
/// The label of the folder line.
pub const FOLDER: &str = "Folder";
/// The quiet line under the name field.
pub const NAME_RULE: &str = "1 to 8 characters: A to Z, 0 to 9, _ and -";
/// The folder line with no folder.
pub const NO_FOLDER: &str = "No folder chosen";
/// The button that asks the folder chooser.
pub const CHOOSE: &str = "Choose";
/// The button that makes the project.
pub const CREATE: &str = "Create";
/// The button that closes the dialog.
pub const CANCEL: &str = "Cancel";
/// The button that reads the cache again.
pub const CHECK_AGAIN: &str = "Check again";
/// What the dialog says with no templates package.
pub const NO_TEMPLATES: &str =
    "No templates package is installed. This command installs one, then check again:";
/// The command that installs the templates package.
pub const INSTALL: &str = "robco sdk install templates";
/// Why Create waits with no templates package.
pub const NO_PACKAGE: &str = "No templates package is installed.";
/// Why Create waits for a name.
pub const TYPE_A_NAME: &str = "Type a name.";
/// Why Create waits for a folder.
pub const CHOOSE_A_FOLDER: &str = "Choose a folder.";
/// Why a command waits while the dialog is open.
pub const MAKING: &str = "Create or cancel the new project first.";

/// The code of a cache folder that cannot be had.
const CACHE_PATH: &str = "cache: path";

/// The line that says what Create will make.
pub fn will_make(place: &Path, name: &str) -> String {
    format!(
        "Studio will make {} with {name}.robco in it.",
        launch::shown_path(&place.join(name))
    )
}

/// The status line when a person cancels a question after Create.
pub fn made_not_opened(root: &Path) -> String {
    format!(
        "Studio made {} and did not open it.",
        launch::shown_path(root)
    )
}

/// The sentence of an error of the core. Its detail names the path or
/// the field, as the command line prints it after the code, and reads as
/// a sentence for every code but three: a read or a write the system
/// refused, and a missing cache folder, give only the path and the
/// system's word, so those say so.
pub fn failure(e: &Error) -> String {
    let d = shown_detail(&e.detail);
    let d = d.trim_end_matches('.');
    // The detail is shown as the core wrote it: no letter changes.
    match e.code {
        "io: read" => format!("The system refused a read: {d}."),
        "io: write" => format!("The system refused a write: {d}."),
        CACHE_PATH => format!("Studio has no cache folder: {d}."),
        _ => format!("{d}."),
    }
}

/// A detail with each path in it as the screen shows a path: a long
/// Windows drive path loses its prefix, by [`launch::shown_text`].
fn shown_detail(text: &str) -> String {
    const PREFIX: &str = r"\\?\";
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find(PREFIX) {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        if launch::shown_text(tail).len() == tail.len() {
            out.push_str(PREFIX);
        }
        rest = &tail[PREFIX.len()..];
    }
    out.push_str(rest);
    out
}

/// The row a template shows: its id, then its title, or its description
/// when it has no title.
pub fn row_text(t: &Template) -> String {
    let more = if t.title.is_empty() {
        &t.description
    } else {
        &t.title
    };
    if more.is_empty() {
        t.id.clone()
    } else {
        format!("{}, {more}", t.id)
    }
}

/// The dialog's state.
#[derive(Debug, Default)]
pub(super) struct NewProject {
    /// The dialog is open.
    pub open: bool,
    /// The templates, or why there are none, read when the dialog opens
    /// and on Check again.
    templates: Option<Result<Vec<Template>, Error>>,
    /// The place of the chosen template.
    choice: usize,
    /// The name, as typed, in capitals.
    pub name: String,
    /// The folder the project folder is made in.
    pub place: Option<PathBuf>,
    /// The last failure of Create.
    error: Option<String>,
    /// The name field takes the focus on the next frame.
    focus: bool,
    /// The dialog's rectangle, as last drawn.
    rect: Option<Rect>,
    /// The error is new: it scrolls into view on the next frame.
    error_new: bool,
}

impl NewProject {
    /// Why the name breaks a rule, or None. An empty name breaks none yet.
    fn name_fault(&self) -> Option<String> {
        if self.name.is_empty() {
            return None;
        }
        studio_core::manifest::check_project_name(&self.name)
            .err()
            .map(|e| e.detail())
    }

    /// Why Create cannot act, or None.
    fn why_not(&self) -> Option<String> {
        match &self.templates {
            None => return Some(NO_PACKAGE.to_owned()),
            Some(Err(e)) if e.code == "templates: none" => return Some(NO_PACKAGE.to_owned()),
            Some(Err(e)) => return Some(failure(e)),
            Some(Ok(t)) if t.is_empty() => return Some(NO_PACKAGE.to_owned()),
            Some(Ok(_)) => {}
        }
        if self.name.is_empty() {
            return Some(TYPE_A_NAME.to_owned());
        }
        if let Some(f) = self.name_fault() {
            return Some(f);
        }
        if self.place.is_none() {
            return Some(CHOOSE_A_FOLDER.to_owned());
        }
        None
    }
}

/// What the person asked of the dialog this frame.
#[derive(Default)]
struct Asked {
    create: bool,
    close: bool,
    choose: bool,
    again: bool,
}

impl Studio {
    /// The name in the New project dialog.
    pub fn new_project_name(&self) -> &str {
        &self.new_project.name
    }

    /// Open the New project dialog, fresh: the templates read from the
    /// cache, an empty name, and the folder of the newest recent project.
    pub(super) fn open_new_project(&mut self) {
        let place = self
            .launch
            .recent
            .entries()
            .first()
            .and_then(|e| Path::new(&e.path).parent().map(Path::to_path_buf))
            .filter(|p| p.is_dir());
        self.new_project = NewProject {
            open: true,
            templates: Some(self.read_templates()),
            choice: 0,
            name: String::new(),
            place,
            error: None,
            focus: true,
            rect: None,
            error_new: false,
        };
    }

    /// The templates of the cache, or why there are none.
    fn read_templates(&self) -> Result<Vec<Template>, Error> {
        match &self.cache {
            Ok(c) => new_project::templates(c).map(|t| t.templates),
            Err(e) => Err(Error {
                code: CACHE_PATH,
                detail: e.clone(),
            }),
        }
    }

    /// The folder the chooser answered for the new project.
    pub(super) fn new_project_place(&mut self, place: PathBuf) {
        // A new folder makes the last error of Create stale.
        if self.new_project.place.as_ref() != Some(&place) {
            self.new_project.error = None;
        }
        self.new_project.place = Some(place);
    }

    /// Where the chooser starts for the new project's folder.
    pub(super) fn new_project_start(&self) -> Option<PathBuf> {
        self.new_project.place.clone().or_else(|| {
            crate::chooser::start_folder(self.project.as_ref().map(|p| p.root.as_path()))
        })
    }

    /// Make the project, then open it as Open folder does. A failure stays
    /// in the dialog.
    fn create_project(&mut self) {
        let np = &self.new_project;
        if np.why_not().is_some() {
            return;
        }
        let (Ok(cache), Some(Ok(list)), Some(place)) = (&self.cache, &np.templates, &np.place)
        else {
            return;
        };
        let Some(t) = list.get(np.choice) else {
            return;
        };
        let req = Request {
            template: &t.id,
            name: &np.name,
            cwd: place,
        };
        match new_project::create(cache, &req) {
            Ok(w) => {
                let root = place.join(&w.name);
                self.new_project.open = false;
                match launch::admit(&root) {
                    Ok(p) => self.switch_to(Next::Made(Box::new(p))),
                    // The line says the project was made, and why it
                    // did not open.
                    Err(r) => self.say(
                        Level::Error,
                        format!("{} {}", made_not_opened(&root), r.reason.sentence()),
                    ),
                }
            }
            Err(e) => {
                self.new_project.error = Some(failure(&e));
                self.new_project.error_new = true;
            }
        }
    }

    /// Draw the dialog in front, under its scrim. `enabled` is false while
    /// the chooser is open over it. The dialog is as tall as what it holds,
    /// up to the window less its margins; past that the part above Create
    /// and Cancel scrolls, and the buttons stay at the bottom.
    pub(super) fn new_project_dialog(
        &mut self,
        kit: &Kit<'_>,
        ctx: &egui::Context,
        full: Rect,
        enabled: bool,
    ) {
        let p = kit.p();
        let room = full.shrink(size::NEW_PROJECT_MARGIN);
        let pad = size::PAD_SIDE + size::UNIT;
        let outer_w = size::NEW_PROJECT_W.min(room.width()).max(pad * 2.0);
        let w = outer_w - pad * 2.0;
        let gap = size::UNIT * 2.0;
        let mut asked = Asked {
            close: enabled
                && !egui::Popup::is_any_open(ctx)
                && ctx.input(|i| i.key_pressed(Key::Escape)),
            ..Asked::default()
        };
        let why_not = self.new_project.why_not();
        let fault = self.new_project.name_fault();
        let np = &mut self.new_project;
        let last = np.rect;
        let shown = egui::Area::new(Id::unique("new-project"))
            .order(egui::Order::Foreground)
            .pivot(egui::Align2::CENTER_CENTER)
            .fixed_pos(full.center())
            .constrain_to(room)
            .accessible_name(TITLE)
            .show(ctx, |ui| {
                if !enabled {
                    ui.disable();
                }
                // The frame goes under the content, once its size is known.
                let halo_at = ui.painter().add(egui::Shape::Noop);
                let fill_at = ui.painter().add(egui::Shape::Noop);
                let top = ui.cursor().top();
                let mut name_resp = None;
                let inner = egui::Frame::NONE.inner_margin(pad).show(ui, |ui| {
                    ui.set_width(w);
                    ui.spacing_mut().item_spacing.y = gap;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = size::UNIT * 2.0;
                        let (r, _) = ui.allocate_exact_size(
                            egui::vec2(size::ICON, size::CONTROL_H),
                            Sense::hover(),
                        );
                        kit.art.icon(ui.painter(), r, Icon::Add, p.bright);
                        kit.text(ui, TITLE, Type::BodyBold, p.text);
                    });
                    // What is left above the buttons, inside the margins.
                    let used = ui.cursor().top() - top;
                    let scroll_h = (room.height() - used - pad - gap - size::CONTROL_H).max(0.0);
                    egui::ScrollArea::vertical()
                        .id_salt("new-project-scroll")
                        .max_height(scroll_h)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.set_width(w);
                            ui.spacing_mut().item_spacing.y = gap;
                            name_resp = Some(fields(kit, ui, np, fault.as_ref(), w, &mut asked));
                        });
                    // Create and Cancel, at the bottom.
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = size::STEP_12;
                        let mut b = Button::quiet(CREATE).kind(ButtonKind::Filled);
                        if let Some(why) = &why_not {
                            b = b.unavailable(why);
                        }
                        if kit.button(ui, b).clicked() {
                            asked.create = true;
                        }
                        if kit.button(ui, Button::quiet(CANCEL)).clicked() {
                            asked.close = true;
                        }
                    });
                });
                let rect = inner.response.rect;
                if let Some(h) = kit.theme.halo() {
                    ui.painter()
                        .set(halo_at, h.as_shape(rect, CornerRadius::ZERO));
                }
                ui.painter().set(
                    fill_at,
                    egui::epaint::RectShape::filled(rect, CornerRadius::ZERO, p.pane),
                );
                ui.painter().rect_stroke(
                    rect,
                    CornerRadius::ZERO,
                    kit.theme.frame(p.bright),
                    egui::StrokeKind::Inside,
                );
                // Focus that left the dialog comes back to the name.
                let inside = ui
                    .memory(|m| m.focused())
                    .and_then(|f| ui.ctx().read_response(f))
                    .is_some_and(|r| rect.contains(r.rect.center()));
                if enabled
                    && !inside
                    && let Some(r) = &name_resp
                {
                    r.request_focus();
                }
                rect
            });
        self.new_project.rect = Some(shown.inner);
        if last != Some(shown.inner) {
            // The area centres on its size of the frame before.
            ctx.request_repaint();
        }
        if !enabled {
            return;
        }
        if asked.again {
            self.new_project.templates = Some(self.read_templates());
            self.new_project.choice = 0;
            self.new_project.error = None;
        }
        if asked.choose {
            self.choosing = super::Choosing::Due;
            self.asking = Ask::Place;
        }
        if asked.create {
            self.create_project();
        }
        if asked.close {
            self.new_project.open = false;
        }
        if asked.close || asked.create || asked.choose || asked.again {
            ctx.request_repaint();
        }
    }

    /// The New project dialog's rectangle, as last drawn. None when it
    /// is closed.
    pub fn new_project_rect(&self) -> Option<Rect> {
        self.new_project
            .open
            .then_some(self.new_project.rect)
            .flatten()
    }

    /// The New project dialog is in front of the window.
    pub(super) fn new_project_shown(&self) -> bool {
        self.new_project.open
    }
}

/// The template, the name, the folder and the last error, top down in
/// `ui` of width `w`. Returns the name field's response.
fn fields(
    kit: &Kit<'_>,
    ui: &mut egui::Ui,
    np: &mut NewProject,
    fault: Option<&String>,
    w: f32,
    asked: &mut Asked,
) -> egui::Response {
    let p = kit.p();
    // A new name or template makes the last error of Create stale.
    let before = (np.choice, np.name.clone());
    let resp = fields_drawn(kit, ui, np, fault, w, asked);
    if before != (np.choice, np.name.clone()) {
        np.error = None;
    }
    if let Some(e) = &np.error {
        let r = live_line(kit, ui, e, p.alarm, w);
        // A new error scrolls into view.
        if std::mem::take(&mut np.error_new) {
            r.scroll_to_me(Some(egui::Align::Max));
        }
    }
    resp
}

/// The template, the name and the folder, top down in `ui` of width `w`.
/// Returns the name field's response.
fn fields_drawn(
    kit: &Kit<'_>,
    ui: &mut egui::Ui,
    np: &mut NewProject,
    fault: Option<&String>,
    w: f32,
    asked: &mut Asked,
) -> egui::Response {
    let p = kit.p();
    // The template, or why there is none.
    let template_label = field_label(kit, ui, TEMPLATE);
    match &np.templates {
        Some(Ok(list)) if !list.is_empty() => {
            let rows: Vec<String> = list.iter().map(row_text).collect();
            let rows: Vec<&str> = rows.iter().map(String::as_str).collect();
            let at = np.choice.min(rows.len() - 1);
            let (r, chosen) = kit.dropdown_response(
                ui,
                TEMPLATE,
                Icon::Folder,
                rows[at],
                Some(at),
                false,
                w,
                &rows,
            );
            tie(ui, r.id, template_label);
            if let Some(i) = chosen {
                np.choice = i;
            }
        }
        Some(Err(e)) if e.code == "templates: none" => {
            let r = live_line(kit, ui, NO_TEMPLATES, p.text, w);
            tie(ui, r.id, template_label);
            ui.horizontal(|ui| {
                let mut cmd = INSTALL;
                let bw = kit.button_width(ui, &Button::quiet(CHECK_AGAIN));
                let fw = (w - bw - ui.spacing().item_spacing.x).max(0.0);
                ui.add_sized(
                    egui::vec2(fw, size::FIELD_H),
                    egui::TextEdit::singleline(&mut cmd)
                        .font(kit.theme.font(Type::Body))
                        .text_color(p.text),
                );
                if kit.button(ui, Button::quiet(CHECK_AGAIN)).clicked() {
                    asked.again = true;
                }
            });
        }
        other => {
            let text = match other {
                Some(Err(e)) => failure(e),
                _ => NO_PACKAGE.to_owned(),
            };
            ui.horizontal(|ui| {
                let bw = kit.button_width(ui, &Button::quiet(CHECK_AGAIN));
                let tw = (w - bw - ui.spacing().item_spacing.x).max(0.0);
                let r = live_line(kit, ui, &text, p.alarm, tw);
                tie(ui, r.id, template_label);
                if kit.button(ui, Button::quiet(CHECK_AGAIN)).clicked() {
                    asked.again = true;
                }
            });
        }
    }

    // The name, with its rule or why it is refused.
    let name_label = field_label(kit, ui, NAME);
    let id = Id::unique("new-project-name");
    let resp = kit.text_field(ui, id, &mut np.name, NAME, "", w, fault.is_some());
    tie(ui, id, name_label);
    if np.name.chars().any(|c| c.is_ascii_lowercase()) {
        np.name = np.name.to_ascii_uppercase();
    }
    if std::mem::take(&mut np.focus) {
        resp.request_focus();
    }
    if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
        asked.create = true;
    }
    match fault {
        Some(f) => {
            live_line(kit, ui, f, p.alarm, w);
        }
        None => {
            kit.text(ui, NAME_RULE, Type::Small, p.dim);
        }
    }

    // The folder, and Choose.
    let folder_label = field_label(kit, ui, FOLDER);
    ui.horizontal(|ui| {
        let bw = kit.button_width(ui, &Button::quiet(CHOOSE));
        let tw = (w - bw - ui.spacing().item_spacing.x).max(0.0);
        let text = np
            .place
            .as_deref()
            .map_or_else(|| NO_FOLDER.to_owned(), launch::shown_path);
        let r = path_line(kit, ui, &text, tw);
        tie(ui, r.id, folder_label);
        if kit.button(ui, Button::quiet(CHOOSE)).clicked() {
            asked.choose = true;
        }
    });
    if let Some(place) = &np.place
        && !np.name.is_empty()
    {
        let text = will_make(place, &np.name);
        left_label(kit, ui, &text, Type::Small, p.dim, w);
    }
    resp
}

/// A line of text that wraps in `width`, which a screen reader hears when
/// it changes.
fn live_line(
    kit: &Kit<'_>,
    ui: &mut egui::Ui,
    text: &str,
    colour: egui::Color32,
    width: f32,
) -> egui::Response {
    let r = left_label(kit, ui, text, Type::Body, colour, width);
    ui.ctx()
        .accesskit_node_builder(r.id, |n| n.set_live(egui::accesskit::Live::Polite));
    r
}

/// A line of text that wraps in `width`, from the left.
fn left_label(
    kit: &Kit<'_>,
    ui: &mut egui::Ui,
    text: &str,
    t: Type,
    colour: egui::Color32,
    width: f32,
) -> egui::Response {
    ui.allocate_ui_with_layout(
        egui::vec2(width, 0.0),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            ui.set_width(width);
            ui.add(
                egui::Label::new(
                    egui::RichText::new(text)
                        .font(kit.theme.font(t))
                        .color(colour),
                )
                .wrap(),
            )
        },
    )
    .inner
}

/// A path on one line, cut in the middle to `width`, named in full for a
/// screen reader and on hover.
fn path_line(kit: &Kit<'_>, ui: &mut egui::Ui, text: &str, width: f32) -> egui::Response {
    let p = kit.p();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, size::CONTROL_H), Sense::hover());
    let font = kit.theme.font(Type::Body);
    let painter = ui.painter();
    let (cut, _) = super::middle_cut(text, width, |t| {
        painter
            .layout_no_wrap(t.to_owned(), font.clone(), egui::Color32::PLACEHOLDER)
            .size()
            .x
    });
    let g = painter.layout_no_wrap(cut, font, p.text);
    painter.galley(
        egui::pos2(rect.left(), rect.center().y - g.size().y / 2.0),
        g,
        p.text,
    );
    resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
    resp.on_hover_text(text)
}

/// The visible label of a field, in the type the theme editor labels its
/// fields with. Returns its id, to tie the field to it.
fn field_label(kit: &Kit<'_>, ui: &mut egui::Ui, text: &str) -> Id {
    kit.text(ui, text, Type::Body, kit.p().text).id
}

/// Tie the control `id` to its visible label `label`. The control keeps
/// its own name, which a screen reader reads over the label's, so the
/// word is not read twice.
fn tie(ui: &egui::Ui, id: Id, label: Id) {
    ui.ctx()
        .accesskit_node_builder(id, |n| n.push_labelled_by(label.accesskit_id()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_drive_path_in_an_error_loses_its_prefix() {
        let e = Error {
            code: "io: write",
            detail: r"\\?\C:\Users\a\work\PIPES: permission denied".to_owned(),
        };
        assert_eq!(
            failure(&e),
            r"The system refused a write: C:\Users\a\work\PIPES: permission denied."
        );
        let e = Error {
            code: "templates: package",
            detail: r"sdk.json is missing from the installed package \\?\D:\cache\x".to_owned(),
        };
        assert_eq!(
            failure(&e),
            r"sdk.json is missing from the installed package D:\cache\x."
        );
        // A prefix that is no drive path stays.
        let e = Error {
            code: "x",
            detail: r"at \\?\UNC\host\share".to_owned(),
        };
        assert_eq!(failure(&e), r"at \\?\UNC\host\share.");
    }

    #[test]
    fn a_detail_keeps_every_letter() {
        let e = Error {
            code: "templates: package",
            detail: "sdk.json is missing".to_owned(),
        };
        assert_eq!(failure(&e), "sdk.json is missing.");
        let e = Error {
            code: CACHE_PATH,
            detail: "no home folder".to_owned(),
        };
        assert_eq!(failure(&e), "Studio has no cache folder: no home folder.");
    }
}
