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
use eframe::egui::{
    self, CornerRadius, Id, Key, Rect, Sense, UiBuilder, WidgetInfo, accesskit::Role,
};
use std::path::{Path, PathBuf};
use studio_core::new_project::{self, Error, Request};
use studio_core::templates::Template;

/// The dialog's title, and the name of its button and menu item.
pub const TITLE: &str = "New project";
/// The name of the template choice.
pub const TEMPLATE: &str = "Template";
/// The name of the name field.
pub const NAME: &str = "Name";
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
/// a sentence for every code but two: a read or a write the system
/// refused gives only the path and the system's word, so those say so.
pub fn failure(e: &Error) -> String {
    let d = e.detail.trim_end_matches('.');
    let mut s = match e.code {
        "io: read" => format!("The system refused a read: {d}."),
        "io: write" => format!("The system refused a write: {d}."),
        CACHE_PATH => format!("Studio has no cache folder: {d}."),
        _ => format!("{d}."),
    };
    if let Some(c) = s.get(..1)
        && c.chars().all(|c| c.is_ascii_lowercase())
    {
        s.replace_range(..1, &c.to_ascii_uppercase());
    }
    s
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
                    Err(r) => self.say(Level::Error, super::launcher::refused_line(&r)),
                }
            }
            Err(e) => self.new_project.error = Some(failure(&e)),
        }
    }

    /// Draw the dialog in front, under its scrim. `enabled` is false while
    /// the chooser is open over it.
    pub(super) fn new_project_dialog(
        &mut self,
        kit: &Kit<'_>,
        ctx: &egui::Context,
        full: Rect,
        enabled: bool,
    ) {
        let p = kit.p();
        let rect = Rect::from_center_size(
            full.center(),
            egui::vec2(size::NEW_PROJECT_W, size::NEW_PROJECT_H),
        );
        let mut asked = Asked {
            close: enabled
                && !egui::Popup::is_any_open(ctx)
                && ctx.input(|i| i.key_pressed(Key::Escape)),
            ..Asked::default()
        };
        let why_not = self.new_project.why_not();
        let fault = self.new_project.name_fault();
        let np = &mut self.new_project;
        egui::Area::new(Id::unique("new-project"))
            .order(egui::Order::Foreground)
            .fixed_pos(rect.min)
            .accessible_name(TITLE)
            .show(ctx, |ui| {
                if !enabled {
                    ui.disable();
                }
                ui.set_min_size(rect.size());
                if let Some(h) = kit.theme.halo() {
                    ui.painter().add(h.as_shape(rect, CornerRadius::ZERO));
                }
                ui.painter().rect_filled(rect, CornerRadius::ZERO, p.pane);
                ui.painter().rect_stroke(
                    rect,
                    CornerRadius::ZERO,
                    kit.theme.frame(p.bright),
                    egui::StrokeKind::Inside,
                );
                let inner = rect.shrink(size::PAD_SIDE + size::UNIT);
                let w = inner.width();
                let mut ui = ui.new_child(
                    UiBuilder::new()
                        .max_rect(inner)
                        .layout(egui::Layout::top_down(egui::Align::Min)),
                );
                ui.spacing_mut().item_spacing.y = size::UNIT * 2.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = size::UNIT * 2.0;
                    let (r, _) = ui.allocate_exact_size(
                        egui::vec2(size::ICON, size::CONTROL_H),
                        Sense::hover(),
                    );
                    kit.art.icon(ui.painter(), r, Icon::Add, p.bright);
                    kit.text(ui, TITLE, Type::BodyBold, p.text);
                });

                // The template, or why there is none.
                match &np.templates {
                    Some(Ok(list)) if !list.is_empty() => {
                        let rows: Vec<String> = list.iter().map(row_text).collect();
                        let rows: Vec<&str> = rows.iter().map(String::as_str).collect();
                        let at = np.choice.min(rows.len() - 1);
                        if let Some(i) = kit.dropdown(
                            &mut ui,
                            TEMPLATE,
                            Icon::Folder,
                            rows[at],
                            Some(at),
                            false,
                            w,
                            &rows,
                        ) {
                            np.choice = i;
                        }
                    }
                    Some(Err(e)) if e.code == "templates: none" => {
                        live_line(kit, &mut ui, NO_TEMPLATES, p.text, w);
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
                            live_line(kit, ui, &text, p.alarm, tw);
                            if kit.button(ui, Button::quiet(CHECK_AGAIN)).clicked() {
                                asked.again = true;
                            }
                        });
                    }
                }

                // The name, with its rule or why it is refused.
                let id = Id::unique("new-project-name");
                let resp = kit.text_field(&mut ui, id, &mut np.name, NAME, "", w, fault.is_some());
                if np.name.chars().any(|c| c.is_ascii_lowercase()) {
                    np.name = np.name.to_ascii_uppercase();
                }
                if std::mem::take(&mut np.focus) {
                    resp.request_focus();
                }
                if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    asked.create = true;
                }
                match &fault {
                    Some(f) => live_line(kit, &mut ui, f, p.alarm, w),
                    None => {
                        kit.text(&mut ui, NAME_RULE, Type::Small, p.dim);
                    }
                }

                // The folder, and Choose.
                ui.horizontal(|ui| {
                    let bw = kit.button_width(ui, &Button::quiet(CHOOSE));
                    let tw = (w - bw - ui.spacing().item_spacing.x).max(0.0);
                    let text = np
                        .place
                        .as_deref()
                        .map_or_else(|| NO_FOLDER.to_owned(), launch::shown_path);
                    path_line(kit, ui, &text, tw);
                    if kit.button(ui, Button::quiet(CHOOSE)).clicked() {
                        asked.choose = true;
                    }
                });
                if let Some(place) = &np.place
                    && !np.name.is_empty()
                {
                    let text = will_make(place, &np.name);
                    left_label(kit, &mut ui, &text, Type::Small, p.dim, w);
                }
                if let Some(e) = &np.error {
                    live_line(kit, &mut ui, e, p.alarm, w);
                }

                // Create and Cancel, at the bottom.
                let row = Rect::from_min_max(
                    egui::pos2(inner.left(), inner.bottom() - size::CONTROL_H),
                    inner.right_bottom(),
                );
                ui.scope_builder(
                    UiBuilder::new()
                        .max_rect(row)
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                    |ui| {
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
                    },
                );
                // Focus that left the dialog comes back to the name.
                let inside = ui
                    .memory(|m| m.focused())
                    .and_then(|f| ui.ctx().read_response(f))
                    .is_some_and(|r| rect.contains(r.rect.center()));
                if enabled && !inside {
                    resp.request_focus();
                }
            });
        if !enabled {
            return;
        }
        if asked.again {
            self.new_project.templates = Some(self.read_templates());
            self.new_project.choice = 0;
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

    /// The New project dialog is in front of the window.
    pub(super) fn new_project_shown(&self) -> bool {
        self.new_project.open
    }
}

/// A line of text that wraps in `width`, which a screen reader hears when
/// it changes.
fn live_line(kit: &Kit<'_>, ui: &mut egui::Ui, text: &str, colour: egui::Color32, width: f32) {
    let r = left_label(kit, ui, text, Type::Body, colour, width);
    ui.ctx()
        .accesskit_node_builder(r.id, |n| n.set_live(egui::accesskit::Live::Polite));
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
fn path_line(kit: &Kit<'_>, ui: &mut egui::Ui, text: &str, width: f32) {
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
    resp.on_hover_text(text);
}
