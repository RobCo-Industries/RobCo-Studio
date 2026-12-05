// SPDX-License-Identifier: GPL-3.0-or-later

//! The window, headless, through the accessibility tree.

use eframe::egui::{self, Event, Key, Modifiers, accesskit::Role};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use robco_studio::Studio;
use robco_studio::app::{CHECKING, Front, Judge, Page, Place};
use std::path::{Path, PathBuf};

const MAIN_C: &str = "#include <pipos/pip.h>\n\nint pip_main(void)\n{\n\treturn 0;\n}\n";

/// A sample project folder, removed when the test ends, pass or fail.
struct Sample(PathBuf);

impl std::ops::Deref for Sample {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Sample {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The manifest of the sample project: SAMPLE, with no title.
const SAMPLE_ROBCO: &str = "format = 1\n\n[project]\nname = \"SAMPLE\"\nversion = \"1.0.0\"\nkind = \"holotape\"\nsubtype = \"game\"\n\n[target]\nplatform = \"pipos\"\nabi = \"1.3\"\n";

/// A sample project in a fresh folder of its own, with the manifest
/// SAMPLE.robco, so the window opens it.
fn sample(tag: &str) -> std::io::Result<Sample> {
    let d = bare(tag)?;
    std::fs::write(d.join("SAMPLE.robco"), SAMPLE_ROBCO)?;
    Ok(d)
}

/// The sample's files in a fresh folder of its own, with no manifest:
/// no project, so the window shows the launcher.
fn bare(tag: &str) -> std::io::Result<Sample> {
    let d = Sample(
        std::env::temp_dir().join(format!("robco-studio-test-{tag}-{}", std::process::id())),
    );
    let _ = std::fs::remove_dir_all(&*d);
    std::fs::create_dir_all(d.join("src"))?;
    std::fs::write(d.join("src/main.c"), MAIN_C)?;
    std::fs::write(d.join("notes.txt"), "plain\r\ntext\r\n")?;
    Ok(d)
}

/// The sample project with a manifest: PIPES, for Pip-OS ABI 1.3.
fn pipes(tag: &str) -> std::io::Result<Sample> {
    let d = bare(tag)?;
    std::fs::write(
        d.join("PIPES.robco"),
        "format = 1\n\n[project]\nname = \"PIPES\"\ntitle = \"Pipes\"\nversion = \"1.0.0\"\nkind = \"holotape\"\nsubtype = \"game\"\n\n[target]\nplatform = \"pipos\"\nabi = \"1.3\"\n\n[build]\nbackend = \"robco\"\nsources = [\"src/*.c\"]\n",
    )?;
    Ok(d)
}

fn harness(folder: Option<&Path>) -> Harness<'static, Studio> {
    harness_at(folder, 720.0)
}

fn harness_at(folder: Option<&Path>, height: f32) -> Harness<'static, Studio> {
    harness_sized(folder, egui::vec2(1280.0, height))
}

fn harness_sized(folder: Option<&Path>, size: egui::Vec2) -> Harness<'static, Studio> {
    let mut h = Harness::builder()
        .with_size(size)
        .build_ui_state(|ui, s: &mut Studio| s.ui(ui), Studio::new(folder));
    h.run_steps(3);
    h
}

fn open_main(h: &mut Harness<'static, Studio>) {
    h.get_by_label("src").click();
    h.run_steps(2);
    h.get_by_label("main.c").click();
    h.run_steps(2);
}

#[test]
fn every_region_has_its_name() {
    let d = sample("regions").unwrap();
    let h = harness(Some(&*d));
    for name in [
        "Menu bar",
        "Toolbar",
        "Page",
        "Status bar",
        "Files",
        "Editor",
        "Simulator",
        "Tape",
        "Bottom pane",
    ] {
        assert!(
            h.query_all_by_label(name)
                .any(|n| n.accesskit_node().role() != Role::MenuItem),
            "{name}"
        );
    }
    for menu in [
        "File",
        "Edit",
        "View",
        "Project",
        "Build",
        "Simulator",
        "Device",
        "Help",
    ] {
        assert!(
            h.query_all_by_label(menu)
                .any(|n| n.accesskit_node().role() == Role::MenuItem),
            "{menu}"
        );
    }
    for page in ["Project", "Card", "Device", "SDK"] {
        assert!(
            h.query_all_by_label(page)
                .any(|n| n.accesskit_node().role() == Role::Tab),
            "{page}"
        );
    }
    h.get_by_label("RobCo Studio");
}

/// The tab of `page` in the pages control.
fn page_tab<'a>(h: &'a Harness<'static, Studio>, page: &'a str) -> Option<egui_kittest::Node<'a>> {
    h.query_all_by_label(page)
        .find(|n| n.accesskit_node().role() == Role::Tab)
}

/// The pages the control shows selected.
fn selected_pages(h: &Harness<'static, Studio>) -> Vec<String> {
    ["Project", "Card", "Device", "SDK"]
        .into_iter()
        .filter(|p| page_tab(h, p).is_some_and(|n| n.accesskit_node().is_selected() == Some(true)))
        .map(str::to_owned)
        .collect()
}

#[test]
fn the_pages_control_is_one_named_tab_list_in_the_toolbar() {
    let d = sample("pages-list").unwrap();
    let h = harness(Some(&*d));
    let list = h
        .query_all_by_label("Pages")
        .find(|n| n.accesskit_node().role() == Role::TabList)
        .expect("a tab list named Pages");
    let tool = h.state().place_rect(Place::Toolbar).unwrap();
    assert!(tool.contains_rect(list.rect()), "{:?}", list.rect());
    for p in ["Project", "Card", "Device", "SDK"] {
        assert!(
            list.rect().contains_rect(page_tab(&h, p).unwrap().rect()),
            "{p}"
        );
    }
    assert_eq!(selected_pages(&h), ["Project"]);
}

#[test]
fn no_widget_is_named_for_the_rail() {
    let h = harness(None);
    assert!(h.query_all_by_label("Rail").next().is_none());
    assert!(
        h.query_all(egui_kittest::kittest::by().role(Role::Navigation))
            .next()
            .is_none()
    );
}

#[test]
fn the_pages_control_switches_pages() {
    let d = sample("pages-switch").unwrap();
    let mut h = harness(Some(&*d));
    h.get_by_label("No file is open. Choose one in Files.");
    let sdk = h
        .query_all_by_label("SDK")
        .find(|n| n.accesskit_node().role() == Role::Tab)
        .unwrap();
    sdk.click();
    h.run_steps(2);
    assert_eq!(h.state().page, Page::Sdk);
    h.get_by_label("Studio has not fetched the package index yet.");
    h.query_all_by_label("Card")
        .find(|n| n.accesskit_node().role() == Role::Tab)
        .unwrap()
        .click();
    h.run_steps(2);
    assert_eq!(h.state().page, Page::Card);
    assert_eq!(selected_pages(&h), ["Card"]);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Num1);
    h.run_steps(2);
    assert_eq!(h.state().page, Page::Project);
    assert_eq!(selected_pages(&h), ["Project"]);
}

#[test]
fn the_arrow_keys_move_between_pages_in_one_tab_stop() {
    let d = sample("pages-arrows").unwrap();
    let mut h = harness(Some(&*d));
    page_tab(&h, "Project").unwrap().focus();
    h.run_steps(2);
    h.key_press(Key::ArrowRight);
    h.run_steps(2);
    assert_eq!(h.state().page, Page::Card);
    assert_eq!(selected_pages(&h), ["Card"]);
    assert!(
        page_tab(&h, "Card").unwrap().accesskit_node().is_focused(),
        "focus follows"
    );
    h.key_press(Key::ArrowLeft);
    h.run_steps(2);
    h.key_press(Key::ArrowLeft);
    h.run_steps(2);
    assert_eq!(h.state().page, Page::Sdk, "the left arrow wraps");
    h.key_press(Key::ArrowRight);
    h.run_steps(2);
    assert_eq!(h.state().page, Page::Project, "the right arrow wraps");
    // One stop: Tab from the first part leaves the control, it does not
    // walk its parts.
    h.key_press(Key::Tab);
    h.run_steps(2);
    assert!(h.ctx.memory(|m| m.focused()).is_some());
    for p in ["Project", "Card", "Device", "SDK"] {
        assert!(
            !page_tab(&h, p).unwrap().accesskit_node().is_focused(),
            "{p}"
        );
    }
    assert_eq!(h.state().page, Page::Project);
}

#[test]
fn the_selection_follows_the_view_menu_and_the_shortcuts() {
    let d = sample("pages-menu").unwrap();
    let mut h = harness(Some(&*d));
    for (key, page, name) in [
        (Key::Num2, Page::Card, "Card"),
        (Key::Num3, Page::Device, "Device"),
        (Key::Num4, Page::Sdk, "SDK"),
        (Key::Num1, Page::Project, "Project"),
    ] {
        h.key_press_modifiers(Modifiers::COMMAND, key);
        h.run_steps(2);
        assert_eq!(h.state().page, page);
        assert_eq!(selected_pages(&h), [name]);
    }
    h.state_mut()
        .pending
        .push(robco_studio::menus::Command::PageDevice);
    h.run_steps(2);
    assert_eq!(h.state().page, Page::Device);
    assert_eq!(selected_pages(&h), ["Device"]);
}

#[test]
fn files_open_edit_and_save() {
    let d = sample("edit").unwrap();
    let mut h = harness(Some(&*d));
    h.get_by_label("notes.txt");
    assert!(h.query_by_label("main.c").is_none(), "folders start closed");
    open_main(&mut h);
    assert_eq!(h.state().editor.current().unwrap().text, MAIN_C);
    let end = MAIN_C.chars().count();
    h.state_mut().editor.docs[0].pending_sel = Some((end, end));
    h.run_steps(3);
    h.event(Event::Text("// end\n".into()));
    h.run_steps(2);
    assert!(h.state().editor.current().unwrap().is_dirty());
    h.get_by_label("main.c, not saved");
    assert_eq!(
        std::fs::read_to_string(d.join("src/main.c")).unwrap(),
        MAIN_C,
        "nothing written yet"
    );
    h.key_press_modifiers(Modifiers::COMMAND, Key::S);
    h.run_steps(2);
    assert_eq!(
        std::fs::read(d.join("src/main.c")).unwrap(),
        format!("{MAIN_C}// end\n").into_bytes()
    );
    assert!(!h.state().editor.current().unwrap().is_dirty());
}

#[test]
fn crlf_file_keeps_its_bytes() {
    let d = sample("crlf").unwrap();
    let mut h = harness(Some(&*d));
    h.get_by_label("notes.txt").click();
    h.run_steps(2);
    let doc = h.state().editor.current().unwrap();
    assert_eq!(doc.text, "plain\ntext\n");
    h.key_press_modifiers(Modifiers::COMMAND, Key::S);
    h.run_steps(2);
    assert_eq!(
        std::fs::read(d.join("notes.txt")).unwrap(),
        b"plain\r\ntext\r\n"
    );
}

#[test]
fn an_unsaved_file_asks_before_it_is_closed() {
    let d = sample("ask").unwrap();
    let mut h = harness(Some(&*d));
    open_main(&mut h);
    h.state_mut().editor.docs[0].pending_sel = Some((0, 0));
    h.run_steps(3);
    h.event(Event::Text("x".into()));
    h.run_steps(2);
    h.key_press_modifiers(Modifiers::COMMAND, Key::W);
    h.run_steps(2);
    assert!(
        h.query_all_by_label("Save src/main.c before closing?")
            .next()
            .is_some()
    );
    h.get_by_label("Cancel").click();
    h.run_steps(2);
    assert_eq!(h.state().editor.docs.len(), 1, "Cancel keeps the tab");
    assert!(h.state().editor.docs[0].text.starts_with('x'));
    h.get_by_label("Close main.c").click();
    h.run_steps(2);
    h.get_by_label("Do not save").click();
    h.run_steps(2);
    assert!(h.state().editor.docs.is_empty());
    assert_eq!(
        std::fs::read_to_string(d.join("src/main.c")).unwrap(),
        MAIN_C
    );
}

#[test]
fn quitting_with_edits_asks_and_save_writes() {
    let d = sample("quit").unwrap();
    let mut h = harness(Some(&*d));
    open_main(&mut h);
    h.state_mut().editor.docs[0].pending_sel = Some((0, 0));
    h.run_steps(3);
    h.event(Event::Text("y".into()));
    h.run_steps(2);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Q);
    h.run_steps(2);
    assert!(!h.state().editor.quit_allowed);
    assert!(
        h.query_all_by_label("Save src/main.c before closing?")
            .next()
            .is_some()
    );
    h.query_all_by_label("Save")
        .find(|n| n.accesskit_node().role() == Role::Button)
        .unwrap()
        .click();
    h.run_steps(2);
    assert!(h.state().editor.quit_allowed);
    assert_eq!(
        std::fs::read_to_string(d.join("src/main.c")).unwrap(),
        format!("y{MAIN_C}")
    );
}

#[test]
fn f6_moves_through_the_panes_in_reading_order() {
    let d = sample("f6").unwrap();
    let mut h = harness(Some(&*d));
    let mut seen = Vec::new();
    for _ in 0..9 {
        h.key_press(Key::F6);
        h.run_steps(2);
        seen.push(h.state().focused_place(&h.ctx));
    }
    use Place::*;
    let want = [
        Toolbar, Files, Editor, Simulator, Tape, Bottom, Status, Toolbar, Files,
    ];
    assert_eq!(seen, want.map(Some).to_vec());
    h.key_press_modifiers(Modifiers::SHIFT, Key::F6);
    h.run_steps(2);
    assert_eq!(h.state().focused_place(&h.ctx), Some(Toolbar));
}

#[test]
fn find_and_replace() {
    let d = sample("find").unwrap();
    let mut h = harness(Some(&*d));
    open_main(&mut h);
    h.key_press_modifiers(Modifiers::COMMAND, Key::F);
    h.run_steps(2);
    h.state_mut().editor.find.query = "return".into();
    h.state_mut().editor.find.replace = "goto".into();
    h.run_steps(1);
    h.get_by_label("Next").click();
    h.run_steps(4);
    h.get_by_label("1 of 1");
    h.query_all_by_label("Replace")
        .find(|n| n.accesskit_node().role() == Role::Button)
        .unwrap()
        .click();
    h.run_steps(3);
    assert!(
        h.state()
            .editor
            .current()
            .unwrap()
            .text
            .contains("\tgoto 0;")
    );
}

#[test]
fn a_folder_without_manifest_says_so() {
    // At start, the launcher says why.
    let d = bare("nomanifest").unwrap();
    let h = harness(Some(&*d));
    h.get_by_label(&refused(&d, "This folder has no .robco file."));
    // A project whose manifest breaks later keeps its banner.
    let d = sample("nomanifest-later").unwrap();
    let mut h = harness(Some(&*d));
    broke(
        &mut h,
        robco_studio::project::Manifest::Missing { old: false },
    );
    h.get_by_label("This folder has no .robco file, so Studio cannot build it.");
}

/// The launcher's line for the refused folder `d`.
fn refused(d: &Path, sentence: &str) -> String {
    format!("Studio did not open {}. {sentence}", d.display())
}

/// The open project's manifest breaks: it now says `m`.
#[allow(
    clippy::unwrap_used,
    reason = "a test helper; a failed unwrap is a failed test"
)]
fn broke(h: &mut Harness<'static, Studio>, m: robco_studio::project::Manifest) {
    h.state_mut().project.as_mut().unwrap().manifest = m;
    h.run_steps(3);
}

/// A manifest given in place of its folder opens that folder.
#[test]
fn a_manifest_file_opens_its_project() {
    let d = pipes("by-file").unwrap();
    let h = harness(Some(&d.join("PIPES.robco")));
    assert!(tree_root(&h, "PIPES").is_some());
    assert_eq!(h.state().title(), "PIPES - RobCo Studio");
}

/// Two manifests in one folder: the banner gives the reason.
#[test]
fn two_manifests_are_refused_with_the_reason() {
    let d = pipes("two-manifests").unwrap();
    std::fs::copy(d.join("PIPES.robco"), d.join("OTHER.robco")).unwrap();
    let h = harness(Some(&*d));
    h.get_by_label(&refused(
        &d,
        "Studio cannot read this project: project: many: the folder holds OTHER.robco, PIPES.robco",
    ));
}

/// A manifest whose file name is not its project's name is refused.
#[test]
fn a_wrong_manifest_name_is_refused_with_the_reason() {
    let d = pipes("wrong-manifest-name").unwrap();
    std::fs::rename(d.join("PIPES.robco"), d.join("pipes.robco")).unwrap();
    let h = harness(Some(&*d));
    h.get_by_label(&refused(
        &d,
        "Studio cannot read this project: manifest: file: pipes.robco: the manifest of PIPES must be named PIPES.robco",
    ));
}

#[test]
fn the_sample_folder_goes_when_the_test_ends() {
    let path = {
        let d = sample("drop").unwrap();
        assert!(d.exists());
        d.to_path_buf()
    };
    assert!(!path.exists());
}

#[test]
fn two_files_with_one_name_get_their_own_tabs() {
    let d = sample("samename").unwrap();
    std::fs::create_dir_all(d.join("tests")).unwrap();
    std::fs::write(d.join("tests/main.c"), "int t;\n").unwrap();
    let mut h = harness(Some(&*d));
    open_main(&mut h);
    h.query_all_by_label("main.c")
        .find(|n| n.accesskit_node().role() == Role::Tab)
        .unwrap()
        .focus();
    h.run_steps(2);
    let tab = h.ctx.memory(|m| m.focused());
    assert!(tab.is_some(), "the tab took focus");
    h.state_mut()
        .editor
        .open(&d.join("tests/main.c"), "tests/main.c".into());
    h.run_steps(3);
    h.get_by_label("src/main.c");
    h.get_by_label("tests/main.c");
    assert_eq!(
        h.ctx.memory(|m| m.focused()),
        tab,
        "focus stays on the tab whose label grew"
    );
    h.get_by_label("Close tests/main.c").click();
    h.run_steps(2);
    let docs = &h.state().editor.docs;
    assert_eq!(docs.len(), 1);
    assert!(docs[0].path.ends_with("src/main.c"));
}

#[test]
fn replace_goes_forward_and_stops_at_the_last_match() {
    let d = sample("replace").unwrap();
    std::fs::write(d.join("a.txt"), "x a b a c a\n").unwrap();
    let mut h = harness(Some(&*d));
    h.get_by_label("a.txt").click();
    h.run_steps(2);
    h.key_press_modifiers(Modifiers::COMMAND, Key::F);
    h.run_steps(2);
    h.state_mut().editor.find.query = "a".into();
    h.state_mut().editor.find.replace = "aa".into();
    h.run_steps(1);
    h.get_by_label("Next").click();
    h.run_steps(4);
    for _ in 0..6 {
        h.query_all_by_label("Replace")
            .find(|n| n.accesskit_node().role() == Role::Button)
            .unwrap()
            .click();
        h.run_steps(4);
    }
    assert_eq!(h.state().editor.current().unwrap().text, "x aa b aa c aa\n");
}

/// At every editor width the layout allows, from the widest down to the
/// narrowest, each control of the find bar lies inside the editor pane,
/// and each field keeps at least its smallest width.
#[test]
fn the_find_bar_fits_the_editor() {
    use robco_studio::theme::size;
    let d = sample("findfit").unwrap();
    let mut h = harness(Some(&*d));
    open_main(&mut h);
    h.key_press_modifiers(Modifiers::COMMAND, Key::F);
    h.run_steps(2);
    h.state_mut().editor.find.query = "return".into();
    h.state_mut().editor.find.replace = "goto".into();
    h.run_steps(3);
    let mut widths = Vec::new();
    let mut sim = size::SIM_W;
    loop {
        h.state_mut().layout.sim_w = sim;
        h.run_steps(3);
        let editor = h.state().place_rect(Place::Editor).unwrap();
        widths.push(editor.width());
        let (left, right) = (editor.left(), editor.right());
        for label in [
            "Find",
            "Replace with",
            "Previous",
            "Next",
            "Replace",
            "Replace all",
            "Close find",
            "1 matches",
        ] {
            let mut seen = false;
            for n in h.query_all_by_label(label) {
                let r = n.rect();
                if r.top() < editor.top() || r.top() > editor.bottom() {
                    continue; // not the find bar
                }
                seen = true;
                assert!(
                    r.left() > left && r.right() < right && r.width() > 0.0,
                    "{label} {r:?} is not inside {left}..{right}"
                );
                // The node is the text inside the field's padding.
                if n.accesskit_node().role() == Role::TextInput {
                    assert!(
                        r.width() >= size::FIND_MIN - size::UNIT * 4.0,
                        "{label} {r:?} at {right}"
                    );
                }
            }
            assert!(seen, "{label} at editor width {}", editor.width());
        }
        // The layout clamps the simulator: once the editor stops shrinking,
        // this is the narrowest editor.
        if widths.len() > 1 && widths[widths.len() - 1] >= widths[widths.len() - 2] {
            break;
        }
        sim += 20.0;
    }
    let narrowest = widths.iter().copied().fold(f32::INFINITY, f32::min);
    assert!(narrowest <= size::FILES_MIN + 1.0, "{widths:?}");
}

/// A project folder that is there but cannot be listed is reported at
/// open, as the tree reports it, and the status line does not say opened.
#[cfg(unix)]
#[test]
fn an_unlistable_folder_says_so_at_open() {
    use std::os::unix::fs::PermissionsExt;
    struct Locked(PathBuf);
    impl Drop for Locked {
        fn drop(&mut self) {
            let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let d = Locked(
        std::env::temp_dir().join(format!("robco-studio-test-locked-{}", std::process::id())),
    );
    let _ = std::fs::remove_dir_all(&d.0);
    std::fs::create_dir_all(&d.0).unwrap();
    std::fs::set_permissions(&d.0, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read_dir(&d.0).is_ok() {
        eprintln!("skipped: this user can list a mode 000 folder, likely root");
        return;
    }
    // No manifest can be read there: the launcher says why, and the
    // status line does not say opened.
    let h = harness(Some(&d.0));
    assert!(h.state().launcher_shown());
    let why = h.state().refusal().unwrap().reason.sentence();
    assert!(
        why.starts_with("Studio cannot read this project's manifest"),
        "{why}"
    );
    h.get_by_label(&refused(&d.0, &why));
    assert!(!h.state().status.1.contains("Opened"));
}

/// With more tabs than the header holds, the active tab is drawn inside
/// the editor, and the menu at the end lists every tab.
#[test]
fn tabs_past_the_header_scroll_into_view() {
    let d = sample("manytabs").unwrap();
    let names: Vec<String> = (0..30).map(|i| format!("file_number_{i:02}.txt")).collect();
    for n in &names {
        std::fs::write(d.join(n), "x\n").unwrap();
    }
    let mut h = harness(Some(&*d));
    for n in &names {
        let p = d.join(n);
        h.state_mut().open_file(&p);
        h.run_steps(2);
    }
    let editor = h
        .state()
        .place_rect(Place::Editor)
        .expect("the editor is drawn");
    let last = names.last().unwrap();
    let tab = h
        .query_all_by_label(last)
        .find(|n| n.accesskit_node().role() == Role::Tab)
        .expect("the last tab");
    let r = tab.accesskit_node().bounding_box().expect("a box");
    assert!(
        r.x0 >= f64::from(editor.left()) && r.x1 <= f64::from(editor.right()),
        "{r:?} outside {editor:?}"
    );
    // The wheel over the strip scrolls it back towards the first tab.
    let y = (r.y0 + r.y1) / 2.0;
    h.input_mut()
        .events
        .push(Event::PointerMoved(egui::pos2(editor.center().x, y as f32)));
    h.input_mut().events.push(Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, 400.0),
        phase: egui::TouchPhase::Move,
        modifiers: Modifiers::NONE,
        source: egui::MouseWheelSource::Wheel,
    });
    h.run_steps(30);
    let moved = h
        .query_all_by_label(last)
        .find(|n| n.accesskit_node().role() == Role::Tab)
        .and_then(|n| n.accesskit_node().bounding_box())
        .expect("the last tab");
    assert!(
        moved.x0 > r.x0 + 100.0,
        "{moved:?} did not scroll from {r:?}"
    );
    h.get_by_label("All tabs").click();
    h.run_steps(2);
    assert!(
        h.query_all_by_label(&names[0])
            .any(|n| n.accesskit_node().role() == Role::MenuItem)
    );
}

/// The header's one image, and its height.
fn header_h(h: &Harness<'static, Studio>) -> f32 {
    h.query_all_by_label("RobCo Studio")
        .find(|n| n.accesskit_node().role() == Role::Image)
        .map_or(f32::NAN, |n| n.rect().height())
}

#[test]
fn the_header_is_compact_under_720_points_and_by_choice() {
    use robco_studio::theme::{size, stroke};
    let band = |h: f32| h - stroke::FRAME;
    let mut h = harness(None);
    assert_eq!(header_h(&h), band(size::HEADER_H));
    h.state_mut().run(
        &egui::Context::default(),
        robco_studio::menus::Command::CompactHeader,
    );
    h.run_steps(2);
    assert_eq!(header_h(&h), band(size::HEADER_COMPACT_H));
    let h = harness_at(None, 700.0);
    assert_eq!(header_h(&h), band(size::HEADER_COMPACT_H));
}

#[test]
fn the_view_menu_has_compact_header() {
    let view = robco_studio::menus::menus()
        .into_iter()
        .find(|m| m.title == "View")
        .unwrap();
    assert!(view.items.iter().any(|i| i.text == "Compact header"
        && i.command == robco_studio::menus::Command::CompactHeader
        && i.unavailable.is_none()));
}

#[test]
fn the_menu_row_is_absent_where_the_system_has_a_menu_bar() {
    let mut h = harness(None);
    assert!(h.query_by_label("Menu bar").is_some());
    h.state_mut().menu_row = false;
    h.run_steps(2);
    assert!(h.query_by_label("Menu bar").is_none());
    assert!(
        h.query_all_by_label("File")
            .all(|n| n.accesskit_node().role() != Role::MenuItem)
    );
}

/// The rectangles of the toolbar's controls, left to right.
fn toolbar_controls(h: &Harness<'static, Studio>) -> Option<Vec<(String, egui::Rect)>> {
    let mut v = vec![(
        "Pages".to_owned(),
        h.query_all_by_label("Pages")
            .find(|n| n.accesskit_node().role() == Role::TabList)?
            .rect(),
    )];
    for (name, role) in [
        ("Target: Pip-OS, ABI 1.3", Role::ComboBox),
        ("Build", Role::Button),
        ("Run", Role::Button),
        ("Debug", Role::Button),
        ("Write card", Role::Button),
    ] {
        let n = h
            .query_all_by_label(name)
            .find(|n| n.accesskit_node().role() == role)?;
        v.push((name.to_owned(), n.rect()));
    }
    Some(v)
}

#[test]
fn the_toolbar_fits_1280_points_with_no_overlap() {
    use robco_studio::theme::size;
    let d = pipes("toolbar").unwrap();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 720.0))
        .build_ui_state(
            |ui, s: &mut Studio| {
                // The whole screen, as eframe gives it, with no margin.
                let r = ui.ctx().content_rect();
                ui.scope_builder(egui::UiBuilder::new().max_rect(r), |ui| s.ui(ui));
            },
            Studio::new(Some(&*d)),
        );
    h.run_steps(3);
    let tool = h.state().place_rect(Place::Toolbar).unwrap();
    assert_eq!(tool.width(), 1280.0);
    let all = toolbar_controls(&h).unwrap();
    for (name, r) in &all {
        assert!(tool.contains_rect(*r), "{name} {r:?} outside {tool:?}");
    }
    for w in all.windows(2) {
        assert!(
            w[0].1.right() + size::TOOLBAR_GAP <= w[1].1.left(),
            "{} {:?} crowds {} {:?}",
            w[0].0,
            w[0].1,
            w[1].0,
            w[1].1
        );
    }
    assert_eq!(all.len(), 6, "pages, target, four actions");
    for (name, b) in &all[2..] {
        assert_eq!(b.width(), size::TOOLBAR_ACTION_W, "{name}: one width");
        assert_eq!(b.height(), size::CONTROL_H, "{name}");
    }
    // The dropdown's width holds the longest target name whole.
    assert!(
        all[1].1.width() >= size::TARGET_DROPDOWN_W,
        "{:?}",
        all[1].1
    );
}

/// The rectangle of the footer button `name`.
fn footer_button(h: &Harness<'static, Studio>, name: &str) -> Option<egui::Rect> {
    h.query_all_by_label(name)
        .find(|n| n.accesskit_node().role() == Role::Button)
        .map(|n| n.rect())
}

#[test]
fn settings_and_help_stand_at_the_right_end_of_the_footer() {
    let h = harness(None);
    let foot = h.state().place_rect(Place::Status).unwrap();
    let set = footer_button(&h, "Settings").unwrap();
    let help = footer_button(&h, "Help").unwrap();
    assert!(foot.contains_rect(set) && foot.contains_rect(help));
    assert!(set.right() <= help.left());
    let link = h.get_by_label("Link off").rect();
    assert!(link.right() <= set.left(), "after the last segment");
}

#[test]
fn settings_and_help_are_the_last_to_give_way() {
    let h = harness_sized(None, egui::vec2(400.0, 720.0));
    let foot = h.state().place_rect(Place::Status).unwrap();
    assert!(
        h.query_by_label("Link off").is_none(),
        "the window is narrow enough that segments gave way"
    );
    for name in ["Settings", "Help"] {
        assert!(
            foot.contains_rect(footer_button(&h, name).unwrap()),
            "{name}"
        );
    }
}

#[test]
fn the_log_filters_stand_in_the_tab_row_while_the_log_is_on() {
    let d = sample("the-log-filters-stand-in-the-tab-row-whi").unwrap();
    let mut h = harness(Some(&*d));
    assert!(h.query_by_label("Filter the log").is_none());
    h.query_all_by_label("Log")
        .find(|n| n.accesskit_node().role() == Role::Tab)
        .unwrap()
        .click();
    h.run_steps(2);
    let tab = h
        .query_all_by_label("Log")
        .find(|n| n.accesskit_node().role() == Role::Tab)
        .unwrap()
        .rect();
    let field = h.get_by_label("Filter the log").rect();
    assert!(field.center().y > tab.top() && field.center().y < tab.bottom());
    for part in ["All", "Markers", "Text"] {
        assert!(
            h.query_all_by_label(part)
                .any(|n| n.accesskit_node().role() == Role::RadioButton),
            "{part}"
        );
    }
    h.get_by_label("Markers").click();
    h.run_steps(2);
    assert_eq!(h.state().log.show, 1);
    assert!(h.query_by_label("Follow").is_some());
}

#[test]
fn the_new_parts_have_their_names() {
    let d = sample("names").unwrap();
    let h = harness(Some(&*d));
    for (name, role) in [
        ("RobCo Studio", Role::Image),
        ("RobCo Industries", Role::Image),
        ("Stop", Role::Button),
        ("Reset", Role::Button),
        ("Fit", Role::Button),
        ("Smaller", Role::Button),
        ("Larger", Role::Button),
    ] {
        assert!(
            h.query_all_by_label(name)
                .any(|n| n.accesskit_node().role() == role),
            "{name}"
        );
    }
    // A short status line leaves room for the division.
    harness(None).get_by_label("Engineering division");
}

#[test]
fn the_zoom_menu_and_the_row_share_one_step() {
    use robco_studio::menus::Command;
    let d = sample("the-zoom-menu-and-the-row-share-one-step").unwrap();
    let mut h = harness(Some(&*d));
    assert_eq!(h.state().sim_zoom, 1);
    // At the side of a 1280 px window only 1x fits: 2x from the menu
    // is refused and says why, and Larger says the same.
    h.state_mut()
        .run(&egui::Context::default(), Command::SimZoom(2));
    h.run_steps(2);
    assert_eq!(h.state().sim_zoom, 1);
    assert!(h.state().status.1.contains("2x does not fit"));
    let larger = h
        .query_all_by_label("Larger")
        .find(|n| n.accesskit_node().role() == Role::Button)
        .unwrap();
    assert!(larger.accesskit_node().is_disabled());
    assert!(
        larger
            .accesskit_node()
            .description()
            .is_some_and(|s| s.contains("2x does not fit"))
    );
    // With room for it, the menu's step is the row's step.
    let mut h = harness_sized(Some(&*d), egui::vec2(1400.0, 1200.0));
    h.state_mut().layout.sim_w = 1000.0;
    h.state_mut().layout.files = false;
    h.state_mut().layout.bottom = false;
    h.run_steps(2);
    h.state_mut()
        .run(&egui::Context::default(), Command::SimZoom(2));
    h.run_steps(2);
    assert_eq!(h.state().sim_zoom, 2);
    h.get_by_label("2x");
}

/// The folder name a sample without a manifest goes by.
fn folder_name(d: &Path) -> String {
    d.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

#[test]
fn a_dropdown_shows_its_list_on_the_click_that_opens_it() {
    let d = pipes("dropdown").unwrap();
    let name = "Pip-OS, ABI 1.3";
    let mut h = harness(Some(&*d));
    h.get_by_label(&format!("Target: {name}")).click();
    // The click's frame lays the new list out unseen, as egui does for
    // every new popup, and asks itself for the frame that shows it.
    h.step();
    assert!(h.ctx.has_requested_repaint());
    h.step();
    assert!(
        h.query_all_by_label(name)
            .any(|n| n.accesskit_node().role() == Role::ListBoxOption),
        "the list shows in the frame after the click, with no new input"
    );
}

#[test]
fn a_long_project_name_is_cut_and_given_in_full_on_hover() {
    // A manifest name is short: a project goes by its folder's long name
    // once its manifest breaks.
    let d = sample("a-long-project-name").unwrap();
    let name = folder_name(&d);
    let mut h = harness(Some(&*d));
    broke(
        &mut h,
        robco_studio::project::Manifest::Missing { old: false },
    );
    // The status bar names the project too: count before the hover.
    let before = h.query_all_by_label(&name).count();
    tree_root(&h, &name).unwrap().hover();
    h.run_steps(90);
    assert_eq!(
        h.query_all_by_label(&name).count(),
        before + 1,
        "a cut name gives its full text in a tooltip"
    );
}

/// The tree's root row named `name`.
fn tree_root<'a>(h: &'a Harness<'static, Studio>, name: &'a str) -> Option<egui_kittest::Node<'a>> {
    h.query_all_by_label(name)
        .find(|n| n.accesskit_node().role() == Role::TreeItem)
}

/// The toolbar holds no project dropdown and no PROJECT label.
#[test]
fn no_widget_is_named_for_the_project_dropdown() {
    let d = pipes("no-project-dropdown").unwrap();
    let h = harness(Some(&*d));
    let tool = h.state().place_rect(Place::Toolbar).unwrap();
    let combos: Vec<String> = h
        .query_all(egui_kittest::kittest::by().role(Role::ComboBox))
        .filter(|n| tool.contains_rect(n.rect()))
        .filter_map(|n| n.accesskit_node().label())
        .collect();
    assert_eq!(combos, ["Target: Pip-OS, ABI 1.3"]);
    assert!(h.query_by_label("Project: PIPES").is_none());
    assert!(h.query_by_label("Project:").is_none());
}

/// The window's title names the project, then the application.
#[test]
fn the_window_title_follows_the_project() {
    let d = pipes("title").unwrap();
    assert_eq!(harness(Some(&*d)).state().title(), "PIPES - RobCo Studio");
    let f = sample("title-folder").unwrap();
    assert_eq!(harness(Some(&*f)).state().title(), "SAMPLE - RobCo Studio");
    assert_eq!(harness(None).state().title(), "RobCo Studio");
}

/// The project is the tree's root row: open at first, with the folder
/// under it; closing it hides the tree; arrows and keys reach it.
#[test]
fn the_tree_has_the_project_as_its_root() {
    let d = pipes("tree-root").unwrap();
    let mut h = harness(Some(&*d));
    let root = tree_root(&h, "PIPES").unwrap();
    assert_eq!(root.accesskit_node().data().is_expanded(), Some(true));
    let below = |h: &Harness<'static, Studio>, n: &str| {
        h.query_all_by_label(n)
            .any(|x| x.accesskit_node().role() == Role::TreeItem)
    };
    assert!(below(&h, "src") && below(&h, "PIPES.robco"));
    // The rows hang one step in from the root.
    assert!(h.get_by_label("src").rect().top() > tree_root(&h, "PIPES").unwrap().rect().top());
    tree_root(&h, "PIPES").unwrap().click();
    h.run_steps(2);
    assert_eq!(
        tree_root(&h, "PIPES")
            .unwrap()
            .accesskit_node()
            .data()
            .is_expanded(),
        Some(false)
    );
    assert!(!below(&h, "src") && !below(&h, "PIPES.robco"));
    // The keys open it again, and Down moves from the root to its first row.
    tree_root(&h, "PIPES").unwrap().focus();
    h.run_steps(1);
    h.key_press(Key::ArrowRight);
    h.run_steps(2);
    assert!(below(&h, "src"));
    tree_root(&h, "PIPES").unwrap().focus();
    h.run_steps(1);
    h.key_press(Key::ArrowDown);
    h.run_steps(2);
    assert!(h.get_by_label("src").accesskit_node().is_focused());
    // One row a press, not two.
    h.key_press(Key::ArrowDown);
    h.run_steps(2);
    assert!(h.get_by_label("notes.txt").accesskit_node().is_focused());
    // A project whose manifest broke goes by its folder's name.
    let f = sample("tree-folder").unwrap();
    let mut h = harness(Some(&*f));
    broke(
        &mut h,
        robco_studio::project::Manifest::Missing { old: false },
    );
    tree_root(&h, &folder_name(&f)).unwrap();
}

/// What the project dropdown offered lives in the File menu.
#[test]
fn the_file_menu_opens_a_project() {
    use robco_studio::menus::{Command, menus};
    let file = menus().into_iter().find(|m| m.title == "File").unwrap();
    let open = file
        .items
        .iter()
        .find(|i| i.command == Command::OpenFolder)
        .unwrap();
    assert_eq!(open.text, "Open folder");
    assert_eq!(open.unavailable, None);
    let mut h = harness(None);
    h.get_by_label("File").click();
    h.run_steps(2);
    assert!(
        h.query_all_by_label("Open folder")
            .any(|n| n.accesskit_node().role() == Role::MenuItem)
    );
}

/// The empty Tape pane's Build and the empty Debug tab's Debug act and
/// say they are not here yet.
#[test]
fn the_empty_states_jobs_act_and_say_so() {
    // The Tape pane is empty once the manifest breaks.
    let d = sample("empty-jobs").unwrap();
    let mut h = harness(Some(&*d));
    broke(
        &mut h,
        robco_studio::project::Manifest::Missing { old: false },
    );
    let tape = h.state().place_rect(Place::Tape).unwrap();
    h.query_all_by_label("Build")
        .find(|n| n.accesskit_node().role() == Role::Button && tape.intersects(n.rect()))
        .unwrap()
        .click();
    h.run_steps(3);
    h.get_by_label("Build is not in this version yet.");
    h.query_all_by_label("Debug")
        .find(|n| n.accesskit_node().role() == Role::Tab)
        .unwrap()
        .click();
    h.run_steps(3);
    let bottom = h.state().place_rect(Place::Bottom).unwrap();
    let b = h
        .query_all_by_label("Debug")
        .find(|n| n.accesskit_node().role() == Role::Button && bottom.contains_rect(n.rect()))
        .unwrap();
    assert!(!b.accesskit_node().is_disabled());
    h.state_mut().status = (robco_studio::kit::Level::Info, "Ready.".to_owned());
    h.run_steps(2);
    h.query_all_by_label("Debug")
        .find(|n| n.accesskit_node().role() == Role::Button && bottom.contains_rect(n.rect()))
        .unwrap()
        .click();
    h.run_steps(3);
    h.get_by_label("Debug is not in this version yet.");
}

#[test]
fn a_long_file_name_is_cut_in_the_tree_and_given_in_full_on_hover() {
    let d = sample("longfile").unwrap();
    let name = "a_file_name_far_too_long_for_the_files_pane_to_show_in_one_row.c";
    std::fs::write(d.join(name), "").unwrap();
    let mut h = harness(Some(&*d));
    let before = h.query_all_by_label(name).count();
    h.get_by_label(name).hover();
    h.run_steps(90);
    assert_eq!(
        h.query_all_by_label(name).count(),
        before + 1,
        "a cut name gives its full text in a tooltip"
    );
}

#[test]
fn news_from_a_native_menu_command_shows_without_input() {
    let d = sample("news").unwrap();
    let mut h = harness(Some(&*d));
    h.run_steps(30);
    assert!(!h.ctx.has_requested_repaint(), "the window is idle");
    h.state_mut()
        .pending
        .push(robco_studio::menus::Command::SaveAll);
    h.step();
    assert!(h.ctx.has_requested_repaint());
    h.step();
    h.get_by_label("Nothing to save.");
}

/// With a long line, a scroll to the right leaves the gutter in place, and
/// a scroll down keeps the first number on the first text row in view.
#[test]
fn the_gutter_stays_put_across_and_follows_down() {
    let d = sample("gutter").unwrap();
    let mut long = "x".repeat(2000);
    long.push('\n');
    for i in 0..200 {
        long.push_str(&format!("line {i}\n"));
    }
    std::fs::write(d.join("src/long.c"), long).unwrap();
    let mut h = harness(Some(&*d));
    h.get_by_label("src").click();
    h.run_steps(2);
    h.get_by_label("long.c").click();
    h.run_steps(3);
    let before = h.state().editor.gutter.unwrap();
    assert_eq!(before.offset, egui::Vec2::ZERO);
    let editor = h.state().place_rect(Place::Editor).unwrap();
    h.hover_at(editor.center());
    // Shift turns the wheel sideways.
    for (delta, modifiers) in [
        (egui::vec2(0.0, -400.0), Modifiers::SHIFT),
        (egui::vec2(0.0, -537.0), Modifiers::NONE),
    ] {
        h.event_modifiers(
            Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta,
                modifiers,
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
            },
            modifiers,
        );
        h.run_steps(4);
    }
    let after = h.state().editor.gutter.unwrap();
    assert!(after.offset.x > 100.0, "{after:?}");
    assert!(after.offset.y > 100.0, "{after:?}");
    assert_eq!(after.rect, before.rect);
    // The first text row in view: the one whose bottom is below the top.
    let line_h = h.state().theme.code_line();
    let (n, y) = after.first.unwrap();
    let row_top = after.text_top - after.offset.y + (n - 1) as f32 * line_h;
    assert_eq!(
        n,
        (after.offset.y / line_h).floor() as usize + 1,
        "{after:?}"
    );
    assert!((y - (row_top + line_h / 2.0)).abs() < 1.0, "{after:?}");
}

/// The four jobs are drawn ready. A click on one, in the toolbar or in the
/// simulator's empty state, says on the status line that it is not here yet.
#[test]
fn the_jobs_act_and_say_they_are_not_here_yet() {
    let d = sample("jobs").unwrap();
    let mut h = harness(Some(&*d));
    for job in ["Build", "Run", "Debug", "Write card"] {
        let b = h
            .query_all_by_label(job)
            .find(|n| {
                n.accesskit_node().role() == Role::Button && !n.accesskit_node().is_disabled()
            })
            .unwrap_or_else(|| panic!("{job} is not an able button"));
        b.click();
        h.run_steps(3);
        h.get_by_label(&format!("{job} is not in this version yet."));
    }
    h.state_mut().status = (robco_studio::kit::Level::Info, "Ready.".to_owned());
    h.run_steps(2);
    // The simulator's own Run, below the toolbar.
    let runs: Vec<_> = h
        .query_all_by_label("Run")
        .filter(|n| n.accesskit_node().role() == Role::Button)
        .map(|n| n.rect())
        .collect();
    assert_eq!(runs.len(), 2, "{runs:?}");
    let low = runs.iter().map(|r| r.top()).fold(f32::MIN, f32::max);
    h.query_all_by_label("Run")
        .find(|n| n.accesskit_node().role() == Role::Button && n.rect().top() == low)
        .unwrap()
        .click();
    h.run_steps(3);
    h.get_by_label("Run is not in this version yet.");
}

/// The Target dropdown names the target with a comma; the Tape pane's
/// NEEDS row states the same ABI as a bare fact.
#[test]
fn the_target_is_named_with_a_comma() {
    let d = pipes("target").unwrap();
    let mut h = harness(Some(&*d));
    h.get_by_label("Target: Pip-OS, ABI 1.3");
    h.get_by_label("Pip-OS ABI 1.3");
    // The dropdown shows the name whole: no tooltip gives it in full.
    h.get_by_label("Target: Pip-OS, ABI 1.3").hover();
    h.run_steps(90);
    assert_eq!(h.query_all_by_label("Pip-OS, ABI 1.3").count(), 0);
}

/// The log filter field leaves the row's gap on both sides: to the
/// segmented control at its left and to Follow at its right.
#[test]
fn the_log_filter_keeps_the_rows_gap() {
    use robco_studio::theme::size;
    let d = sample("the-log-filter-keeps-the-rows-gap").unwrap();
    let mut h = harness(Some(&*d));
    h.state_mut().bottom_tab = robco_studio::app::BottomTab::Log;
    h.run_steps(2);
    // The node is the text inside the field's padding.
    let field = h
        .get_by_label("Filter the log")
        .rect()
        .expand2(egui::vec2(size::UNIT * 2.0, size::UNIT));
    let text = h
        .query_all_by_label("Text")
        .find(|n| n.accesskit_node().role() == Role::RadioButton)
        .unwrap()
        .rect();
    let follow = h
        .query_all_by_label("Follow")
        .find(|n| n.accesskit_node().role() == Role::Button)
        .unwrap()
        .rect();
    let gap = size::UNIT * 2.0;
    let before = field.left() - text.right();
    let after = follow.left() - field.right();
    assert!(before >= gap - 0.5, "{text:?} {field:?}");
    assert!(after >= gap - 0.5, "{field:?} {follow:?}");
    assert_eq!(field.width(), size::LOG_FILTER_W);
}

/// What the fake folder chooser was asked, and what it answers.
#[derive(Default)]
struct FakeState {
    /// The answer to give; None keeps the chooser open.
    answer: Option<robco_studio::chooser::Choice>,
    /// The start folder of each time it was shown.
    starts: Vec<Option<PathBuf>>,
}

struct FakeChooser(std::sync::Arc<std::sync::Mutex<FakeState>>);

impl robco_studio::chooser::FolderChooser for FakeChooser {
    fn start(
        &mut self,
        _ctx: &egui::Context,
        start: Option<&Path>,
        _ask: robco_studio::chooser::Ask,
    ) {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .starts
            .push(start.map(Path::to_path_buf));
    }
    fn poll(&mut self) -> Option<robco_studio::chooser::Choice> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .answer
            .take()
    }
}

type Fake = std::sync::Arc<std::sync::Mutex<FakeState>>;

/// A window on `folder` whose chooser answers `answer`.
fn with_fake(
    folder: Option<&Path>,
    answer: Option<robco_studio::chooser::Choice>,
) -> (Harness<'static, Studio>, Fake) {
    let fake = Fake::default();
    fake.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .answer = answer;
    let studio = Studio::new(folder).with_chooser(Box::new(FakeChooser(fake.clone())));
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 720.0))
        .build_ui_state(|ui, s: &mut Studio| s.ui(ui), studio);
    h.run_steps(3);
    (h, fake)
}

fn press_open(h: &mut Harness<'static, Studio>) {
    h.key_press_modifiers(Modifiers::COMMAND, Key::O);
    h.run_steps(3);
}

use robco_studio::chooser::Choice;

#[test]
fn open_folder_switches_the_project() {
    let a = pipes("switch-from").unwrap();
    let b = sample("switch-to").unwrap();
    let (mut h, fake) = with_fake(Some(&*a), Some(Choice::Chosen(b.to_path_buf())));
    assert_eq!(h.state().title(), "PIPES - RobCo Studio");
    press_open(&mut h);
    let name = "SAMPLE";
    assert_eq!(
        fake.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .starts,
        [std::fs::canonicalize(&*a)
            .unwrap()
            .parent()
            .map(Path::to_path_buf)]
    );
    assert_eq!(h.state().title(), format!("{name} - RobCo Studio"));
    assert!(tree_root(&h, name).is_some());
    assert!(tree_root(&h, "PIPES").is_none());
    assert_eq!(h.state().status, Studio::new(Some(&*b)).status);
}

#[test]
fn open_folder_starts_at_home_without_a_project() {
    let (mut h, fake) = with_fake(None, Some(Choice::Cancelled));
    press_open(&mut h);
    assert_eq!(
        fake.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .starts,
        [std::env::home_dir()]
    );
}

#[test]
fn cancel_in_the_chooser_changes_nothing() {
    let a = pipes("chooser-cancel").unwrap();
    let (mut h, fake) = with_fake(Some(&*a), Some(Choice::Cancelled));
    let status = h.state().status.clone();
    press_open(&mut h);
    assert_eq!(
        fake.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .starts
            .len(),
        1
    );
    assert_eq!(h.state().status, status);
    assert_eq!(h.state().title(), "PIPES - RobCo Studio");
    assert!(tree_root(&h, "PIPES").is_some());
}

#[test]
fn a_chosen_folder_says_what_the_command_line_says() {
    let a = pipes("chooser-msg-from").unwrap();
    // No manifest: the project stays, and the line says why, as the
    // launcher does at start.
    let b = bare("chooser-msg-bare").unwrap();
    let (mut h, _) = with_fake(Some(&*a), Some(Choice::Chosen(b.to_path_buf())));
    press_open(&mut h);
    let why = Studio::new(Some(&*b)).refusal().unwrap().reason.sentence();
    assert_eq!(
        h.state().status,
        (
            robco_studio::kit::Level::Error,
            format!("Studio did not open that folder. {why}")
        )
    );
    assert_eq!(h.state().title(), "PIPES - RobCo Studio");
    // Not a folder: the same.
    let file = b.join("notes.txt");
    let (mut h, _) = with_fake(Some(&*a), Some(Choice::Chosen(file.clone())));
    press_open(&mut h);
    let why = Studio::new(Some(&file))
        .refusal()
        .unwrap()
        .reason
        .sentence();
    assert_eq!(
        h.state().status.1,
        format!("Studio did not open that folder. {why}")
    );
    assert_eq!(h.state().status.0, robco_studio::kit::Level::Error);
    assert_eq!(h.state().title(), "PIPES - RobCo Studio");
}

#[test]
fn edits_are_asked_about_before_the_switch() {
    let a = sample("chooser-edit-from").unwrap();
    let b = pipes("chooser-edit-to").unwrap();
    let (mut h, fake) = with_fake(Some(&*a), Some(Choice::Chosen(b.to_path_buf())));
    open_main(&mut h);
    h.state_mut().editor.docs[0].pending_sel = Some((0, 0));
    h.run_steps(3);
    h.event(Event::Text("x".into()));
    h.run_steps(2);
    press_open(&mut h);
    assert!(
        h.query_all_by_label("Save src/main.c before closing?")
            .next()
            .is_some()
    );
    assert!(tree_root(&h, "SAMPLE").is_some(), "no switch yet");
    h.get_by_label("Cancel").click();
    h.run_steps(3);
    assert!(
        tree_root(&h, "SAMPLE").is_some(),
        "Cancel keeps the project"
    );
    assert_eq!(h.state().editor.docs.len(), 1);
    assert!(
        h.state().editor.docs[0].text.starts_with('x'),
        "and the edit"
    );
    // Asked again, Do not save drops the edit and opens the project.
    fake.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .answer = Some(Choice::Chosen(b.to_path_buf()));
    press_open(&mut h);
    h.get_by_label("Do not save").click();
    h.run_steps(3);
    assert!(tree_root(&h, "PIPES").is_some());
    assert!(h.state().editor.docs.is_empty());
    assert_eq!(
        std::fs::read_to_string(a.join("src/main.c")).unwrap(),
        MAIN_C
    );
}

#[test]
fn a_chooser_error_shows_in_the_status_bar() {
    let a = pipes("chooser-error").unwrap();
    let e = "No folder dialog opened.";
    let (mut h, _) = with_fake(Some(&*a), Some(Choice::Failed(e.to_owned())));
    press_open(&mut h);
    assert_eq!(
        h.state().status,
        (robco_studio::kit::Level::Error, e.to_owned())
    );
    assert_eq!(h.state().title(), "PIPES - RobCo Studio");
}

#[test]
fn the_menu_opens_the_chooser_as_the_shortcut_does() {
    let a = pipes("chooser-menu-from").unwrap();
    let b = sample("chooser-menu-to").unwrap();
    let (mut h, fake) = with_fake(Some(&*a), Some(Choice::Chosen(b.to_path_buf())));
    h.get_by_label("File").click();
    h.run_steps(2);
    h.query_all_by_label("Open folder")
        .find(|n| n.accesskit_node().role() == Role::MenuItem)
        .unwrap()
        .click();
    h.run_steps(3);
    assert_eq!(
        fake.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .starts
            .len(),
        1
    );
    assert!(tree_root(&h, "SAMPLE").is_some());
}

#[test]
fn an_open_chooser_takes_no_other_command() {
    let a = pipes("chooser-busy").unwrap();
    let (mut h, fake) = with_fake(Some(&*a), None);
    press_open(&mut h);
    assert!(h.state().choosing());
    press_open(&mut h);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Num2);
    h.run_steps(2);
    assert_eq!(
        fake.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .starts
            .len(),
        1,
        "no second chooser"
    );
    assert_eq!(h.state().page, Page::Project, "no other command");
    fake.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .answer = Some(Choice::Cancelled);
    h.run_steps(2);
    assert!(!h.state().choosing());
    press_open(&mut h);
    assert_eq!(
        fake.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .starts
            .len(),
        2
    );
}

/// Opens main.c and notes.txt and edits both.
fn edit_two(h: &mut Harness<'static, Studio>) {
    open_main(h);
    h.get_by_label("notes.txt").click();
    h.run_steps(2);
    for d in &mut h.state_mut().editor.docs {
        d.text.insert(0, 'x');
    }
    h.run_steps(2);
    assert_eq!(h.state().editor.docs.len(), 2);
}

#[test]
fn cancel_on_the_second_question_keeps_both_edits_in_a_switch() {
    let a = sample("chooser-two-from").unwrap();
    let b = pipes("chooser-two-to").unwrap();
    let (mut h, _) = with_fake(Some(&*a), Some(Choice::Chosen(b.to_path_buf())));
    edit_two(&mut h);
    press_open(&mut h);
    h.get_by_label("Do not save").click();
    h.run_steps(3);
    h.get_by_label("Cancel").click();
    h.run_steps(3);
    assert!(tree_root(&h, "SAMPLE").is_some());
    let docs = &h.state().editor.docs;
    assert_eq!(docs.len(), 2, "no document dropped");
    assert!(
        docs.iter().all(|d| d.text.starts_with('x')),
        "no edit dropped"
    );
}

#[test]
fn cancel_on_the_second_question_keeps_both_edits_in_a_quit() {
    let a = sample("quit-two").unwrap();
    let mut h = harness(Some(&*a));
    edit_two(&mut h);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Q);
    h.run_steps(3);
    h.get_by_label("Do not save").click();
    h.run_steps(3);
    h.get_by_label("Cancel").click();
    h.run_steps(3);
    assert!(!h.state().editor.quit_allowed);
    let docs = &h.state().editor.docs;
    assert_eq!(docs.len(), 2, "no document dropped");
    assert!(
        docs.iter().all(|d| d.text.starts_with('x')),
        "no edit dropped"
    );
}

#[test]
fn an_open_chooser_takes_no_click() {
    let a = pipes("chooser-click").unwrap();
    let (mut h, _) = with_fake(Some(&*a), None);
    press_open(&mut h);
    assert!(h.state().choosing());
    page_tab(&h, "Card").unwrap().click();
    h.run_steps(2);
    assert_eq!(h.state().page, Page::Project, "the page tab does not act");
    // A screen reader's click reaches the widget past the scrim.
    page_tab(&h, "Card").unwrap().click_accesskit();
    h.run_steps(2);
    assert_eq!(h.state().page, Page::Project, "nor by a screen reader");
    h.get_by_label(robco_studio::app::CHOOSING);
}

#[test]
fn a_folder_opened_as_dot_is_refused_as_given() {
    // The tests run in the crate's folder; "." is that folder, read only.
    // It holds no manifest, so the launcher shows "." as it was given.
    let (h, _) = with_fake(Some(Path::new(".")), Some(Choice::Cancelled));
    assert!(h.state().launcher_shown());
    h.get_by_label(&refused(Path::new("."), "This folder has no .robco file."));
}

/// The Simulator menu's scale items, each with its reason when it is not
/// available. None when the menu or an item is missing.
fn scale_items(h: &mut Harness<'static, Studio>) -> Option<Vec<Option<String>>> {
    h.query_all_by_label("Simulator")
        .find(|n| n.accesskit_node().role() == Role::MenuItem)?
        .click();
    h.run_steps(2);
    let v = ["Scale 1x", "Scale 2x", "Scale 3x"]
        .into_iter()
        .map(|l| {
            let n = h
                .query_all_by_label(l)
                .find(|n| n.accesskit_node().role() == Role::MenuItemRadio)?;
            let a = n.accesskit_node();
            Some(
                a.is_disabled()
                    .then(|| a.description().unwrap_or_default().to_owned()),
            )
        })
        .collect();
    h.key_press(Key::Escape);
    h.run_steps(2);
    v
}

#[test]
fn the_scale_items_follow_the_panes_room() {
    let d = sample("the-scale-items-follow-the-panes-room").unwrap();
    let mut h = harness(Some(&*d));
    let at_720 = scale_items(&mut h).unwrap();
    assert_eq!(at_720[0], None);
    assert!(
        at_720[1]
            .as_deref()
            .is_some_and(|s| s.contains("2x does not fit"))
    );
    assert!(
        at_720[2]
            .as_deref()
            .is_some_and(|s| s.contains("3x does not fit"))
    );
    let mut h = harness_sized(Some(&*d), egui::vec2(1400.0, 1200.0));
    h.state_mut().layout.sim_w = 1000.0;
    h.state_mut().layout.files = false;
    h.state_mut().layout.bottom = false;
    h.run_steps(2);
    let roomy = scale_items(&mut h).unwrap();
    assert_eq!(&roomy[..2], [None, None]);
    // A state the window's menu and the macOS bar both read.
    let it = robco_studio::menus::menus()
        .into_iter()
        .flat_map(|m| m.items)
        .find(|i| i.text == "Scale 2x")
        .unwrap();
    assert_eq!(h.state().unavailable(&it), None);
}

/// The room comes from the layout, not from drawing the pane: on the Card
/// page a resize changes the scale items with no Project page drawn, and
/// a chosen 2x that stops fitting becomes 1x with one status line.
#[test]
fn the_scale_items_follow_a_resize_on_another_page() {
    use robco_studio::app::Page;
    use robco_studio::menus::Command;
    let d = sample("the-scale-items-follow-a-resize-on-anoth").unwrap();
    let mut h = harness(Some(&*d));
    h.state_mut().layout.sim_w = 1000.0;
    h.state_mut().layout.files = false;
    h.state_mut().layout.bottom = false;
    h.state_mut().page = Page::Card;
    h.run_steps(2);
    assert!(scale_items(&mut h).unwrap()[1].is_some());
    h.set_size(egui::vec2(1400.0, 1200.0));
    h.run_steps(2);
    assert_eq!(scale_items(&mut h).unwrap()[1], None);
    h.state_mut()
        .run(&egui::Context::default(), Command::SimZoom(2));
    h.run_steps(2);
    assert_eq!(h.state().sim_zoom, 2);
    h.state_mut().status.1.clear();
    h.set_size(egui::vec2(1280.0, 720.0));
    h.run_steps(1);
    assert_eq!(h.state().sim_zoom, 1);
    assert_eq!(
        h.state().status.1,
        "2x no longer fits. The simulator is at 1x."
    );
    // Once: a later frame does not say it again.
    h.state_mut().status.1.clear();
    h.run_steps(2);
    assert!(h.state().status.1.is_empty());
    assert!(scale_items(&mut h).unwrap()[1].is_some());
    assert_eq!(h.state().page, Page::Card);
}

#[test]
fn the_empty_states_open_folder_opens_the_chooser() {
    let b = sample("empty-open-to").unwrap();
    let (mut h, fake) = with_fake(None, Some(Choice::Chosen(b.to_path_buf())));
    h.query_all_by_label("Open a folder")
        .find(|n| n.accesskit_node().role() == Role::Button)
        .unwrap()
        .click();
    h.run_steps(3);
    assert_eq!(
        fake.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .starts,
        [std::env::home_dir()]
    );
    assert!(tree_root(&h, "SAMPLE").is_some());
    // The banner's button of a project whose manifest broke does the same.
    broke(
        &mut h,
        robco_studio::project::Manifest::Missing { old: false },
    );
    let c = pipes("empty-open-next").unwrap();
    fake.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .answer = Some(Choice::Chosen(c.to_path_buf()));
    h.get_by_label("Open another folder").click();
    h.run_steps(3);
    assert!(tree_root(&h, "PIPES").is_some());
}

#[test]
fn an_eight_character_name_stays_inside_the_tape_label() {
    let d = pipes("longname").unwrap();
    let manifest = std::fs::read_to_string(d.join("PIPES.robco")).unwrap();
    std::fs::remove_file(d.join("PIPES.robco")).unwrap();
    std::fs::write(
        d.join("LONGNAME.robco"),
        manifest.replace("name = \"PIPES\"", "name = \"LONGNAME\""),
    )
    .unwrap();
    let mut h = harness(Some(&d));
    h.run_steps(2);
    let (field, name) = h.state().tape_label().expect("the tape is shown");
    assert!(name.width() > 0.0);
    assert!(
        field.contains_rect(name),
        "{name:?} is not inside {field:?}"
    );
    let label = h.get_by_label("LONGNAME.HTP");
    assert_eq!(label.accesskit_node().role(), Role::Image);
}

/// The places of the themes that ship.
const GREEN: usize = 0;
const ARCADE: usize = 4;
const FLAT: usize = 5;

/// The window with a real adapter as far as the rules know, in the theme
/// that ships at place `theme`, with reduce motion `reduce`. No GPU here:
/// the pass does not draw, but every rule around it holds.
fn themed(theme: usize, reduce: bool) -> Harness<'static, Studio> {
    themed_on(None, theme, reduce)
}

/// A window on `folder` as [`themed`] makes it.
fn themed_on(folder: Option<&Path>, theme: usize, reduce: bool) -> Harness<'static, Studio> {
    let mut s = Studio::new(folder);
    s.choose_screen(
        robco_studio::screen::Adapter::Hardware,
        Some(reduce),
        Some(theme),
    );
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 720.0))
        .build_ui_state(|ui, s: &mut Studio| s.ui(ui), s);
    h.run_steps(3);
    h
}

/// The six names of the themes that ship.
const SIX: [&str; 6] = ["Green", "Amber", "Blue", "White", "Arcade", "Flat"];

/// Open View, Theme and read each theme's row: available, and checked.
/// None when the menu or a row is missing.
fn theme_rows(h: &mut Harness<'static, Studio>) -> Option<Vec<(String, bool, bool)>> {
    use egui::accesskit::Toggled;
    h.query_all_by_label("View")
        .find(|n| n.accesskit_node().role() == Role::MenuItem)?
        .click();
    h.run_steps(2);
    let sub = h
        .query_all_by_label("Theme")
        .find(|n| n.accesskit_node().role() == Role::MenuItem)?
        .rect();
    h.hover_at(sub.center());
    h.run_steps(3);
    SIX.iter()
        .map(|l| {
            let n = h
                .query_all_by_label(l)
                .find(|n| n.accesskit_node().role() == Role::MenuItemRadio)?;
            let a = n.accesskit_node();
            Some((
                (*l).to_owned(),
                !a.is_disabled(),
                a.toggled() == Some(Toggled::True),
            ))
        })
        .collect()
}

#[test]
fn the_theme_menu_shows_the_themes_and_the_choice() {
    use robco_studio::theme::Screen;
    // No adapter: every theme is there, Green is marked, and a note says
    // what holds it.
    let mut h = harness(None);
    let rows = theme_rows(&mut h).unwrap();
    assert!(rows.iter().all(|(_, on, _)| *on), "{rows:?}");
    let checked: Vec<_> = rows.iter().map(|(_, _, c)| *c).collect();
    assert_eq!(checked, [true, false, false, false, false, false]);
    let note = h
        .query_all_by_label(robco_studio::theme::HELD_SIMPLER)
        .find(|n| n.accesskit_node().role() == Role::MenuItem)
        .unwrap();
    assert!(note.accesskit_node().is_disabled());
    for row in ["Edit theme", "Add a theme file", "Show the themes folder"] {
        assert!(menu_item(&h, row).is_some(), "{row}");
    }
    // Flat from the menu.
    h.query_all_by_label("Flat")
        .find(|n| n.accesskit_node().role() == Role::MenuItemRadio)
        .unwrap()
        .click();
    h.run_steps(2);
    assert_eq!(h.state().current, FLAT);
    assert_eq!(h.state().theme.screen(), Screen::Off);
    assert_eq!(h.state().status.1, "Theme: Flat.");

    // With an adapter, Green at Live, and no note.
    let mut h = themed(GREEN, false);
    let rows = theme_rows(&mut h).unwrap();
    assert!(rows[0].2, "{rows:?}");
    assert_eq!(h.state().theme.screen(), Screen::Live);
    assert!(h.query_all_by_label_contains("Shown ").next().is_none());
}

#[test]
fn high_legibility_holds_the_theme_flat() {
    use robco_studio::theme::Screen;
    let mut h = themed(ARCADE, false);
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::L);
    h.run_steps(2);
    assert!(h.state().theme.high_legibility);
    assert_eq!(h.state().theme.screen(), Screen::Off);
    let rows = theme_rows(&mut h).unwrap();
    assert!(rows.iter().all(|(_, on, _)| *on));
    assert!(rows[ARCADE].2, "Arcade stays the choice: {rows:?}");
    assert!(
        h.query_all_by_label(robco_studio::theme::HELD_FLAT)
            .next()
            .is_some()
    );
    // No curve while it is held.
    assert!(h.state().theme.halo().is_none());
    assert_eq!(h.state().spec().strengths, robco_studio::theme::crt::ARCADE);
}

/// A click where the curved screen draws a tab lands on that tab. The
/// same place on the flat screen misses it.
#[test]
fn a_click_on_the_curve_lands_where_it_is_drawn() {
    use robco_studio::screen::drawn_at;
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 720.0));
    // Where the tab is laid out: the tree follows the curve, so read it
    // with no curve.
    let d = pipes("curve-click").unwrap();
    let tab = themed_on(Some(&*d), FLAT, false)
        .query_all_by_label("Card")
        .find(|n| n.accesskit_node().role() == Role::Tab)
        .unwrap()
        .rect();
    let click = |theme: usize| {
        let mut h = themed_on(Some(&*d), theme, false);
        // egui grows a hit area by 5 points, which hides a small miss.
        h.ctx
            .all_styles_mut(|s| s.interaction.interact_radius = 0.0);
        h.run_steps(2);
        // The bottom edge of the tab, which the curve draws lower.
        let target = egui::pos2(tab.center().x, tab.max.y - 1.5);
        let glass = drawn_at(target, screen, robco_studio::theme::crt::ARCADE.curvature);
        assert!((glass - target).length() > 3.0, "the curve moved nothing");
        h.hover_at(glass);
        h.run_steps(1);
        for pressed in [true, false] {
            h.event(Event::PointerButton {
                pos: glass,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
            h.run_steps(1);
        }
        h.run_steps(1);
        h.state().page
    };
    assert_eq!(click(ARCADE), Page::Card);
    assert_eq!(click(FLAT), Page::Project);
}

#[test]
fn adjust_moves_a_strength_and_reset_brings_it_back() {
    use robco_studio::theme::crt;
    let mut h = themed(GREEN, false);
    h.state_mut()
        .pending
        .push(robco_studio::menus::Command::ThemeEdit);
    h.state_mut().theme_editor.tab = robco_studio::app::ThemeTab::Screen;
    h.run_steps(2);
    assert!(h.state().theme_editor.open);
    let bloom = h
        .query_all_by_label("Bloom")
        .find(|n| n.accesskit_node().role() == Role::Slider)
        .unwrap();
    bloom.set_value_accesskit(0.9);
    h.run_steps(2);
    assert!((h.state().spec().strengths.bloom - 0.9).abs() < 1e-6);
    assert!(h.state().changed.is_some());
    assert_eq!(h.state().status.1, "Theme: Green, changed. Not saved.");
    assert!(shown(&h, "Theme: Green, changed"));
    // The theme that ships keeps its numbers.
    assert_eq!(h.state().themes()[GREEN].strengths, crt::LIVE);
    // Revert drops the change.
    h.query_all_by_label("Revert")
        .find(|n| !n.accesskit_node().is_disabled())
        .unwrap()
        .click();
    h.run_steps(2);
    assert_eq!(h.state().spec().strengths, crt::LIVE);
    assert!(h.state().changed.is_none());
    assert_eq!(h.state().status.1, "Theme: Green.");
    // The frame rate choice.
    h.get_by_label("60").click();
    h.run_steps(2);
    assert_eq!(h.state().spec().rate, 60);
    assert!(h.state().changed.is_some());
    h.get_by_label("Close").click();
    h.run_steps(2);
    assert!(!h.state().theme_editor.open);
}

/// The delay before the frame the window asks for, or None.
fn repaint_asked(h: &Harness<'static, Studio>) -> Option<std::time::Duration> {
    let d = h
        .output()
        .viewport_output
        .get(&egui::ViewportId::ROOT)?
        .repaint_delay;
    (d < std::time::Duration::from_secs(1000)).then_some(d)
}

#[test]
fn only_a_focused_live_screen_asks_for_frames() {
    use robco_studio::theme::Screen;
    // Off, Soft with no adapter, Still by reduce motion.
    let mut soft = harness(None);
    soft.run_steps(2);
    for (mut h, level) in [
        (themed(FLAT, false), Screen::Off),
        (soft, Screen::Soft),
        (themed(GREEN, true), Screen::Still),
    ] {
        assert_eq!(h.state().theme.screen(), level);
        h.run_steps(4);
        assert_eq!(repaint_asked(&h), None, "{level:?}");
    }
    let mut h = themed(GREEN, false);
    h.run_steps(4);
    let d = repaint_asked(&h).unwrap();
    assert!(d <= std::time::Duration::from_secs(1) / 30, "{d:?}");
    // Without persistence: the harness counts some of its own frames as a
    // change, and the afterglow then never ends. The afterglow has its own
    // tests on the clock.
    h.state_mut().edit_theme(|t| t.strengths.persistence = 0.0);
    h.input_mut().focused = false;
    h.run_steps(4);
    assert_eq!(repaint_asked(&h), None);
}

/// Steps until the window asks for no frame, at most `max`.
fn settle(h: &mut Harness<'static, Studio>, max: u32) -> u32 {
    let mut n = 0;
    loop {
        h.step();
        n += 1;
        if !h.ctx.has_requested_repaint() || n >= max {
            return n;
        }
    }
}

/// Persistence alone, at Still: a change of the picture starts frames that
/// end once the afterglow has faded, and the screen's own frames do not
/// count as changes. Without persistence the window settles at once.
#[test]
fn persistence_alone_asks_for_frames_after_a_change_then_stops() {
    use robco_studio::screen::Adapter;
    use robco_studio::theme::{Strengths, crt};
    for persistence in [0.0, 1.0] {
        let mut h = Harness::builder()
            .with_size(egui::vec2(1280.0, 720.0))
            .with_step_dt(1.0 / 30.0)
            .build_ui_state(|ui, s: &mut Studio| s.ui(ui), Studio::new(None));
        let s = h.state_mut();
        s.choose_screen(Adapter::Hardware, Some(false), Some(GREEN));
        // A theme that does not move draws no persistence: this one moves,
        // with persistence the one moving strength.
        s.edit_theme(|t| {
            t.strengths = Strengths {
                persistence,
                scanlines: 0.0,
                ..crt::LIVE.still()
            };
        });
        assert!(settle(&mut h, 300) < 300, "{persistence}: settles at start");
        h.hover_at(egui::pos2(640.0, 400.0));
        let n = settle(&mut h, 300);
        assert!(n < 300, "{persistence}: the afterglow ends");
        if persistence > 0.0 {
            // At 30 frames a second the full afterglow fades in about 28.
            assert!(n > 20, "{persistence}: the afterglow runs, {n} frames");
        } else {
            assert!(n <= 3, "{persistence}: no afterglow, {n} frames");
        }
    }
}

/// With curvature, each button's reported rectangle holds the point of the
/// glass where a click lands on that button's centre: at the centre, near
/// the toolbar and near a corner, at Live's and Arcade's curvature.
#[test]
fn the_tree_follows_the_curve() {
    use robco_studio::screen::{Adapter, drawn_at, map_pointer};
    let d = sample("curve").unwrap();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 720.0));
    for level in [GREEN, ARCADE] {
        let at = |curvature: f32| {
            let mut h = harness(Some(&*d));
            let s = h.state_mut();
            s.choose_screen(Adapter::Hardware, Some(false), Some(level));
            s.edit_theme(|t| t.strengths.curvature = curvature);
            // The same footer for both: the change's news is not drawn.
            s.status.1 = "Ready".into();
            h.run_steps(3);
            h
        };
        let curvature = robco_studio::theme::SHIPPED[level].strengths.curvature;
        assert!(curvature > 0.0);
        let flat = at(0.0);
        let curved = at(curvature);
        let mut seen = [false; 3];
        for b in flat.query_all_by_role(Role::Button) {
            let id = b.accesskit_node().id();
            let Some(c) = curved
                .query_all_by_role(Role::Button)
                .find(|n| n.accesskit_node().id() == id)
            else {
                continue;
            };
            let laid = b.rect();
            // The glass point a click goes to so it lands at the centre.
            let glass = drawn_at(laid.center(), screen, curvature);
            assert!((map_pointer(glass, screen, curvature) - laid.center()).length() < 0.05);
            let reported = c.rect();
            assert!(
                reported.expand(0.01).contains(glass),
                "{level:?} {:?}: {reported:?} lacks {glass:?}, laid out at {laid:?}",
                b.accesskit_node().label()
            );
            let p = laid.center();
            let off = (glass - p).length();
            if (p - screen.center()).length() < 300.0 {
                seen[0] = true;
            }
            if p.y < 120.0 && off > 2.0 {
                seen[1] = true;
            }
            let corner = [
                screen.left_top(),
                screen.right_top(),
                screen.left_bottom(),
                screen.right_bottom(),
            ]
            .iter()
            .map(|k| (p - *k).length())
            .fold(f32::MAX, f32::min);
            if corner < 120.0 && off > 5.0 {
                seen[2] = true;
            }
        }
        assert_eq!(seen, [true; 3], "{level:?}: centre, toolbar, corner");
    }
}

/// A window at Live on `folder` whose chooser stays open once asked.
fn live_with_fake(folder: &Path) -> Harness<'static, Studio> {
    let fake = Fake::default();
    let mut s = Studio::new(Some(folder)).with_chooser(Box::new(FakeChooser(fake)));
    s.choose_screen(
        robco_studio::screen::Adapter::Hardware,
        Some(false),
        Some(GREEN),
    );
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 720.0))
        .build_ui_state(|ui, s: &mut Studio| s.ui(ui), s);
    h.run_steps(3);
    h
}

fn menu_item<'a>(
    h: &'a Harness<'static, Studio>,
    label: &'a str,
) -> Option<egui_kittest::Node<'a>> {
    h.query_all_by_label(label)
        .find(|n| n.accesskit_node().role() == Role::MenuItem)
}

/// While the chooser is open the Adjust dialog, drawn above the scrim,
/// takes no drag, no click and no screen reader's action, and a click
/// that would open a menu opens none.
#[test]
fn an_open_chooser_holds_the_adjust_dialog_and_the_menus() {
    let a = pipes("chooser-adjust").unwrap();
    let mut h = live_with_fake(&a);
    h.state_mut()
        .pending
        .push(robco_studio::menus::Command::ThemeEdit);
    h.state_mut().theme_editor.tab = robco_studio::app::ThemeTab::Screen;
    h.run_steps(2);
    let bloom = h
        .query_all_by_label("Bloom")
        .find(|n| n.accesskit_node().role() == Role::Slider)
        .unwrap();
    bloom.set_value_accesskit(0.9);
    h.run_steps(2);
    let before = h.state().spec().strengths;
    assert!((before.bloom - 0.9).abs() < 1e-6);
    press_open(&mut h);
    assert!(h.state().choosing());
    assert!(h.state().theme_editor.open);
    // A drag along the slider, from its left end to its right end.
    let r = h
        .query_all_by_label("Bloom")
        .find(|n| n.accesskit_node().role() == Role::Slider)
        .unwrap()
        .rect();
    let (from, to) = (r.left_center(), r.right_center());
    h.event(Event::PointerMoved(from));
    h.event(Event::PointerButton {
        pos: from,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    h.run_steps(1);
    h.event(Event::PointerMoved(to));
    h.event(Event::PointerButton {
        pos: to,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    h.run_steps(2);
    h.query_all_by_label("Bloom")
        .find(|n| n.accesskit_node().role() == Role::Slider)
        .unwrap()
        .set_value_accesskit(0.1);
    h.run_steps(2);
    let reverts = h.query_all_by_label("Revert").count();
    assert!(reverts > 0);
    for i in 0..reverts {
        h.query_all_by_label("Revert").nth(i).unwrap().click();
        h.run_steps(2);
    }
    h.query_all_by_label("Close")
        .next()
        .unwrap()
        .click_accesskit();
    h.run_steps(2);
    assert_eq!(h.state().spec().strengths, before, "the dialog took input");
    assert!(h.state().theme_editor.open, "Close acted");
    // A click on View opens no menu.
    menu_item(&h, "View").unwrap().click();
    h.run_steps(3);
    assert!(menu_item(&h, "Theme").is_none(), "a menu opened");
}

/// The Bloom slider of the Adjust dialog, open on a window at Live whose
/// chooser answers what `fake` holds.
fn adjust_with_fake(folder: &Path) -> (Harness<'static, Studio>, Fake, egui::Rect) {
    let fake = Fake::default();
    let mut s = Studio::new(Some(folder)).with_chooser(Box::new(FakeChooser(fake.clone())));
    s.choose_screen(
        robco_studio::screen::Adapter::Hardware,
        Some(false),
        Some(GREEN),
    );
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 720.0))
        .build_ui_state(|ui, s: &mut Studio| s.ui(ui), s);
    h.run_steps(3);
    h.state_mut()
        .pending
        .push(robco_studio::menus::Command::ThemeEdit);
    h.state_mut().theme_editor.tab = robco_studio::app::ThemeTab::Screen;
    h.run_steps(2);
    let r = bloom(&h).map_or(egui::Rect::NOTHING, |n| n.rect());
    (h, fake, r)
}

fn bloom<'a>(h: &'a Harness<'static, Studio>) -> Option<egui_kittest::Node<'a>> {
    h.query_all_by_label("Bloom")
        .find(|n| n.accesskit_node().role() == Role::Slider)
}

fn close_chooser(h: &mut Harness<'static, Studio>, fake: &Fake) {
    fake.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .answer = Some(Choice::Cancelled);
    h.run_steps(3);
    assert!(!h.state().choosing());
}

/// A press held when the chooser opens and released while it is open
/// ends in egui with no click and no drag once the chooser closes.
#[test]
fn a_press_held_over_the_chooser_ends_with_no_click() {
    let a = pipes("chooser-press").unwrap();
    let (mut h, fake, r) = adjust_with_fake(&a);
    let at = r.right_center() - egui::vec2(4.0, 0.0);
    h.event(Event::PointerMoved(at));
    h.event(Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    h.run_steps(1);
    // A slider follows a press at once: the value from here on must hold.
    let before = h.state().spec().strengths;
    press_open(&mut h);
    assert!(h.state().choosing());
    h.event(Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    h.run_steps(2);
    close_chooser(&mut h, &fake);
    assert!(
        h.ctx
            .input(|i| !i.pointer.any_down() && i.pointer.press_origin().is_none()),
        "a press is left down"
    );
    h.event(Event::PointerMoved(r.left_center()));
    h.run_steps(2);
    h.event(Event::PointerMoved(r.center()));
    h.run_steps(2);
    assert_eq!(
        h.state().spec().strengths,
        before,
        "a click or a drag acted"
    );
}

/// A key held when the chooser opens is released for egui, and its
/// repeats after the chooser closes do nothing until a new press.
#[test]
fn a_key_held_over_the_chooser_does_not_repeat() {
    let a = pipes("chooser-key").unwrap();
    let (mut h, fake, _) = adjust_with_fake(&a);
    bloom(&h).unwrap().focus();
    h.run_steps(2);
    let key = |h: &mut Harness<'static, Studio>, pressed, repeat| {
        h.event(Event::Key {
            key: Key::ArrowLeft,
            physical_key: None,
            pressed,
            repeat,
            modifiers: Modifiers::NONE,
        });
        h.run_steps(2);
    };
    let bloom_now = |h: &Harness<'static, Studio>| h.state().spec().strengths.bloom;
    let start = bloom_now(&h);
    key(&mut h, true, false);
    let pressed = bloom_now(&h);
    assert!(pressed < start, "the arrow moves the focused slider");
    press_open(&mut h);
    assert!(h.state().choosing());
    key(&mut h, true, true);
    close_chooser(&mut h, &fake);
    assert!(
        h.ctx.input(|i| !i.key_down(Key::ArrowLeft)),
        "the key is left down"
    );
    bloom(&h).unwrap().focus();
    h.run_steps(2);
    key(&mut h, true, true);
    key(&mut h, true, true);
    assert_eq!(bloom_now(&h), pressed, "a repeat acted");
    key(&mut h, false, false);
    key(&mut h, true, false);
    assert!(bloom_now(&h) < pressed, "a new press acts");
}

/// A key held when the chooser opens whose release goes to the chooser
/// and never reaches the window: after the chooser closes its repeats do
/// nothing, and one new press acts once.
#[test]
fn a_key_released_in_the_chooser_acts_on_its_next_press() {
    let a = pipes("chooser-key-lost").unwrap();
    let (mut h, fake, _) = adjust_with_fake(&a);
    bloom(&h).unwrap().focus();
    h.run_steps(2);
    let key = |h: &mut Harness<'static, Studio>, pressed, repeat| {
        h.event(Event::Key {
            key: Key::ArrowLeft,
            physical_key: None,
            pressed,
            repeat,
            modifiers: Modifiers::NONE,
        });
        h.run_steps(2);
    };
    let bloom_now = |h: &Harness<'static, Studio>| h.state().spec().strengths.bloom;
    key(&mut h, true, false);
    let held = bloom_now(&h);
    press_open(&mut h);
    assert!(h.state().choosing());
    close_chooser(&mut h, &fake);
    bloom(&h).unwrap().focus();
    h.run_steps(2);
    key(&mut h, true, true);
    assert_eq!(bloom_now(&h), held, "a repeat of the old press acted");
    key(&mut h, true, false);
    let once = bloom_now(&h);
    assert!(once < held, "the first new press is dropped");
    h.run_steps(2);
    assert_eq!(bloom_now(&h), once, "the press acted more than once");
}

/// A menu open when the chooser opens is closed.
#[test]
fn the_chooser_closes_an_open_menu() {
    let a = pipes("chooser-menu").unwrap();
    let mut h = live_with_fake(&a);
    menu_item(&h, "View").unwrap().click();
    h.run_steps(3);
    assert!(menu_item(&h, "Theme").is_some(), "View is open");
    h.state_mut()
        .pending
        .push(robco_studio::menus::Command::OpenFolder);
    h.run_steps(3);
    assert!(h.state().choosing());
    assert!(menu_item(&h, "Theme").is_none(), "the menu stayed open");
}

/// A window started on `folder` with the screen chosen for `adapter` and
/// Reduce Motion `reduce`, as `main` starts it, after its first frames.
fn started(
    folder: &Path,
    adapter: robco_studio::screen::Adapter,
    reduce: bool,
) -> Harness<'static, Studio> {
    let mut s = Studio::new(Some(folder));
    s.choose_screen(adapter, Some(reduce), None);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 720.0))
        .build_ui_state(|ui, s: &mut Studio| s.ui(ui), s);
    h.run_steps(2);
    h
}

/// The held note shows as the tooltip of the status line's level icon.
fn held_tooltip(h: &mut Harness<'static, Studio>, error: &str, note: &str) {
    let line = h.get_by_label(error).rect();
    h.hover_at(egui::pos2(line.left() - 12.0, line.center().y));
    h.run_steps(90);
    h.get_by_label(note);
}

#[test]
fn a_start_error_keeps_the_line_over_the_screen_note() {
    use robco_studio::kit::Level;
    use robco_studio::screen::Adapter;
    // A refused path is no error at start: it shows on the launcher.
    // An error said at start stands for one.
    let error = (Level::Error, "A start error.".to_owned());
    for (adapter, reduce, word) in [
        (Adapter::Software, false, "Theme: Green, shown without it."),
        (Adapter::Hardware, true, "Theme: Green, shown still."),
    ] {
        let mut s = Studio::new(None);
        s.say(error.0, error.1.clone());
        s.choose_screen(adapter, Some(reduce), None);
        let mut h = Harness::builder()
            .with_size(egui::vec2(1280.0, 720.0))
            .build_ui_state(|ui, s: &mut Studio| s.ui(ui), s);
        h.run_steps(2);
        assert_eq!(h.state().status, error);
        let note = h.state().held().expect("the screen note is held").clone();
        assert_eq!(note.0, Level::Info);
        assert!(note.1.ends_with(word), "{}", note.1);
        held_tooltip(&mut h, &error.1, &note.1);
    }
}

#[test]
fn a_good_start_shows_the_screen_note() {
    let a = pipes("start-soft").unwrap();
    let h = started(&a, robco_studio::screen::Adapter::Software, false);
    assert!(
        h.state()
            .status
            .1
            .ends_with("Theme: Green, shown without it."),
        "{:?}",
        h.state().status
    );
    assert!(h.state().held().is_none());
}

#[test]
fn a_plain_message_replaces_an_error_once_it_was_read() {
    use robco_studio::kit::Level;
    let mut h = harness(None);
    h.state_mut().say(Level::Error, "A start error.".to_owned());
    h.run_steps(2);
    let error = h.state().status.clone();
    h.state_mut().say(Level::Info, "Plain.".to_owned());
    assert_eq!(h.state().status, error);
    // A higher or equal level always takes the line.
    h.state_mut().say(Level::Error, "Worse.".to_owned());
    assert_eq!(h.state().status.1, "Worse.");
    h.run_steps(1);
    h.key_press(Key::Escape);
    h.run_steps(1);
    h.state_mut().say(Level::Info, "Plain.".to_owned());
    assert_eq!(h.state().status, (Level::Info, "Plain.".to_owned()));
    assert!(h.state().held().is_none());
}

/// A window on a sample project at Live, where Adjust works, with
/// main.c open and edited, and Adjust open.
fn adjusting(tag: &str) -> Option<(Sample, Harness<'static, Studio>)> {
    let d = sample(tag).ok()?;
    let mut s = Studio::new(Some(&*d));
    s.choose_screen(
        robco_studio::screen::Adapter::Hardware,
        Some(false),
        Some(GREEN),
    );
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 720.0))
        .build_ui_state(|ui, s: &mut Studio| s.ui(ui), s);
    h.run_steps(3);
    open_main(&mut h);
    h.state_mut().editor.docs[0].text.insert(0, 'x');
    h.state_mut()
        .pending
        .push(robco_studio::menus::Command::ThemeEdit);
    h.state_mut().theme_editor.tab = robco_studio::app::ThemeTab::Screen;
    h.run_steps(3);
    (h.state().front() == Front::Theme).then_some((d, h))
}

fn shown(h: &Harness<'static, Studio>, label: &str) -> bool {
    h.query_all_by_label(label).next().is_some()
}

const ASK_CLOSE: &str = "Save src/main.c before closing?";
const ASK_QUIT: &str = ASK_CLOSE;

fn adjust_item() -> Option<robco_studio::menus::Item> {
    robco_studio::menus::theme_items(&robco_studio::theme::SHIPPED, None, &[])
        .into_iter()
        .find(|i| i.command == robco_studio::menus::Command::ThemeEdit)
}

/// Adjust is modal: closing a tab behind it does nothing at all.
#[test]
fn adjust_is_modal_and_close_tab_waits() {
    let (_d, mut h) = adjusting("adjust-modal").unwrap();
    h.key_press_modifiers(Modifiers::COMMAND, Key::W);
    h.run_steps(3);
    assert!(!shown(&h, ASK_CLOSE), "no question behind Adjust");
    assert_eq!(h.state().editor.docs.len(), 1, "the tab stays");
    assert_eq!(h.state().front(), Front::Theme);
    assert!(shown(&h, robco_studio::app::THEME_TITLE));
    // The native menu bar says why.
    let close = robco_studio::menus::menus()
        .into_iter()
        .flat_map(|m| m.items)
        .find(|i| i.command == robco_studio::menus::Command::CloseTab)
        .unwrap();
    assert_eq!(
        h.state().unavailable(&close).as_deref(),
        Some(robco_studio::app::ADJUSTING)
    );
}

/// A question raised while Adjust is open, by quitting, comes in front.
/// Adjust is put aside, then comes back as it was. Escape cancels the
/// question only; a click on Cancel does the same.
#[test]
fn a_question_beats_adjust_and_adjust_comes_back() {
    let (_d, mut h) = adjusting("adjust-question").unwrap();
    let strengths = h.state().spec().strengths;
    for answer_by_click in [false, true] {
        h.key_press_modifiers(Modifiers::COMMAND, Key::Q);
        h.run_steps(2);
        assert_eq!(h.state().front(), Front::Question);
        assert!(shown(&h, ASK_QUIT));
        assert!(
            !shown(&h, robco_studio::app::THEME_TITLE),
            "Adjust is put aside"
        );
        // No Adjust command while a question is open, in any menu.
        assert_eq!(
            h.state().unavailable(&adjust_item().unwrap()).as_deref(),
            Some(robco_studio::app::ASKING)
        );
        if answer_by_click {
            h.get_by_label("Cancel").click();
        } else {
            h.key_press(Key::Escape);
        }
        h.run_steps(3);
        assert!(!shown(&h, ASK_QUIT));
        assert_eq!(h.state().front(), Front::Theme, "Escape left Adjust");
        assert!(shown(&h, robco_studio::app::THEME_TITLE));
        assert_eq!(h.state().spec().strengths, strengths);
        assert_eq!(h.state().editor.docs.len(), 1);
    }
    // Escape then closes Adjust, the one in front.
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert_eq!(h.state().front(), Front::Nothing);
}

/// A theme from the macOS menu bar, while a quit question covers Adjust
/// with a moved slider, changes nothing; after Cancel, Adjust is back with
/// the slider where it was.
#[test]
fn a_native_theme_waits_behind_a_question_over_adjust() {
    let (_d, mut h) = adjusting("adjust-native-level").unwrap();
    bloom(&h).unwrap().set_value_accesskit(0.9);
    h.run_steps(2);
    let moved = h.state().spec().strengths;
    assert!((moved.bloom - 0.9).abs() < 1e-6);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Q);
    h.run_steps(2);
    assert_eq!(h.state().front(), Front::Question);
    for l in 0..robco_studio::theme::SHIPPED.len() {
        h.state_mut()
            .pending
            .push(robco_studio::menus::Command::Theme(
                robco_studio::menus::ThemeId::At(l),
            ));
        h.run_steps(2);
        assert_eq!(h.state().front(), Front::Question, "{l:?}");
        assert_eq!(h.state().theme.screen(), robco_studio::theme::Screen::Live);
        assert_eq!(h.state().spec().strengths, moved, "{l:?}");
        assert!(h.state().theme_editor.open, "{l:?}");
    }
    h.get_by_label("Cancel").click();
    h.run_steps(3);
    assert_eq!(h.state().front(), Front::Theme);
    assert!(shown(&h, robco_studio::app::THEME_TITLE));
    assert_eq!(h.state().spec().strengths, moved);
}

/// While a question is open, the Adjust command does not open Adjust.
#[test]
fn a_question_refuses_the_adjust_command() {
    let (_d, mut h) = adjusting("adjust-refused").unwrap();
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert_eq!(h.state().front(), Front::Nothing);
    h.key_press_modifiers(Modifiers::COMMAND, Key::W);
    h.run_steps(2);
    assert_eq!(h.state().front(), Front::Question);
    h.state_mut()
        .pending
        .push(robco_studio::menus::Command::ThemeEdit);
    h.state_mut().theme_editor.tab = robco_studio::app::ThemeTab::Screen;
    h.run_steps(3);
    assert!(!h.state().theme_editor.open);
    assert!(!shown(&h, robco_studio::app::THEME_TITLE));
    assert!(shown(&h, ASK_CLOSE));
    assert_eq!(h.state().status.1, robco_studio::app::ASKING);
}

/// The folder chooser's hold beats a question and Adjust both: the
/// question is drawn, held, and Adjust waits behind it.
#[test]
fn the_chooser_beats_a_question_and_adjust() {
    let a = pipes("chooser-front").unwrap();
    let (mut h, fake) = with_fake(Some(&*a), None);
    open_main(&mut h);
    h.state_mut().editor.docs[0].text.insert(0, 'x');
    press_open(&mut h);
    assert!(h.state().choosing());
    h.state_mut().theme_editor.open = true;
    h.state_mut().theme_editor.tab = robco_studio::app::ThemeTab::Screen;
    assert!(!h.state_mut().editor.request_quit());
    h.run_steps(3);
    assert_eq!(h.state().front(), Front::Chooser);
    assert!(!shown(&h, robco_studio::app::THEME_TITLE));
    assert!(shown(&h, ASK_QUIT));
    // Escape goes to the chooser, held: the question stays.
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert!(h.state().editor.question.is_some());
    fake.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .answer = Some(Choice::Cancelled);
    h.run_steps(3);
    assert_eq!(h.state().front(), Front::Question);
}

/// What is in front of the window: how a test brings it and sends it away.
#[derive(Clone, Copy, Debug)]
enum Dialog {
    Adjust,
    Question,
    Chooser,
}

/// The editor's text, caret and selection, and undo history.
fn editor_state(h: &Harness<'static, Studio>) -> Option<(String, String, String)> {
    use robco_studio::editor::Editor;
    let doc = h.state().editor.current()?;
    let st = egui::text_edit::TextEditState::load(&h.ctx, Editor::text_id(doc.id))?;
    Some((
        doc.text.clone(),
        format!("{:?}", st.cursor.char_range()),
        format!("{:?}", st.undoer()),
    ))
}

/// While a dialog is in front, the editor that had focus takes no key,
/// text, paste or IME commit, Tab stays in front, and when the dialog goes
/// the editor has focus again with its caret and selection.
#[test]
fn the_window_behind_a_dialog_takes_no_keys_and_gets_its_focus_back() {
    use egui::text::{CCursor, CCursorRange};
    use robco_studio::editor::{Editor, Question};
    use robco_studio::screen::Adapter;
    for dialog in [Dialog::Adjust, Dialog::Question, Dialog::Chooser] {
        let d = pipes(&format!("inert-{dialog:?}").to_lowercase()).unwrap();
        let (mut h, fake) = with_fake(Some(&*d), None);
        h.state_mut()
            .choose_screen(Adapter::Hardware, Some(true), Some(GREEN));
        open_main(&mut h);
        let doc = h.state().editor.current().unwrap().id;
        let id = Editor::text_id(doc);
        h.ctx.memory_mut(|m| m.request_focus(id));
        h.run_steps(2);
        // An edit, so that closing the tab asks.
        h.event(Event::Text("// ".into()));
        h.run_steps(2);
        let mut st = egui::text_edit::TextEditState::load(&h.ctx, id).unwrap();
        st.cursor
            .set_char_range(Some(CCursorRange::two(CCursor::new(5), CCursor::new(9))));
        st.store(&h.ctx, id);
        // Two seconds: egui's undo history takes the new selection as a
        // point of its own after a pause.
        h.run_steps(120);
        assert_eq!(h.ctx.memory(|m| m.focused()), Some(id), "{dialog:?}");
        let before = editor_state(&h).unwrap();
        match dialog {
            Dialog::Adjust => {
                h.state_mut().theme_editor.open = true;
                h.state_mut().theme_editor.tab = robco_studio::app::ThemeTab::Screen;
            }
            Dialog::Question => h.state_mut().editor.question = Some(Question::CloseTab { doc }),
            Dialog::Chooser => press_open(&mut h),
        }
        h.run_steps(2);
        assert_ne!(h.state().front(), Front::Nothing, "{dialog:?}");
        if matches!(dialog, Dialog::Question) {
            assert!(h.state().editor.question_text().is_some());
        }
        h.event(Event::Text("typed".into()));
        h.event(Event::Paste("pasted".into()));
        h.event(Event::Ime(egui::ImeEvent::Commit("ime".into())));
        h.run_steps(1);
        h.key_press(Key::Backspace);
        // Enter belongs to the question: it presses its focused button.
        if !matches!(dialog, Dialog::Question) {
            h.key_press(Key::Enter);
        }
        h.run_steps(1);
        assert_ne!(h.state().front(), Front::Nothing, "{dialog:?}");
        for _ in 0..4 {
            h.key_press(Key::Tab);
            h.run_steps(1);
            let f = h.ctx.memory(|m| m.focused());
            assert_ne!(f, Some(id), "{dialog:?}: Tab left the dialog");
            if !matches!(dialog, Dialog::Chooser) {
                assert!(f.is_some(), "{dialog:?}: a control of the dialog has focus");
            }
        }
        h.run_steps(2);
        // egui draws a field without focus with no selection; the text
        // and the undo history stay.
        let (text, _, undo) = editor_state(&h).unwrap();
        assert_eq!(
            (text, undo),
            (before.0.clone(), before.2.clone()),
            "{dialog:?}: the document changed"
        );
        match dialog {
            // Enter opened the Theme list: the first Escape closes it,
            // the second the editor.
            Dialog::Adjust => {
                h.key_press(Key::Escape);
                h.run_steps(2);
                assert_eq!(h.state().front(), Front::Theme, "the list goes first");
                h.key_press(Key::Escape);
            }
            Dialog::Question => h.key_press(Key::Escape),
            Dialog::Chooser => {
                fake.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .answer = Some(Choice::Cancelled);
            }
        }
        h.run_steps(3);
        assert_eq!(h.state().front(), Front::Nothing, "{dialog:?}");
        assert_eq!(h.ctx.memory(|m| m.focused()), Some(id), "{dialog:?}");
        assert_eq!(editor_state(&h).unwrap(), before, "{dialog:?}");
        h.event(Event::Text("Z".into()));
        h.run_steps(2);
        let text = &h.state().editor.current().unwrap().text;
        assert_ne!(text, &before.0, "{dialog:?}: typing works again");
        assert_eq!(text.chars().nth(5), Some('Z'), "{dialog:?}");
    }
}

/// The arrow keys move the focused slider of Adjust.
#[test]
fn the_arrow_keys_move_a_slider_of_adjust() {
    use robco_studio::screen::Adapter;
    let mut h = harness(None);
    h.state_mut()
        .choose_screen(Adapter::Hardware, Some(true), Some(GREEN));
    h.state_mut().theme_editor.open = true;
    h.state_mut().theme_editor.tab = robco_studio::app::ThemeTab::Screen;
    h.run_steps(3);
    bloom(&h).unwrap().focus();
    h.run_steps(2);
    let before = h.state().spec().strengths;
    h.key_press(Key::ArrowRight);
    h.run_steps(2);
    assert_ne!(h.state().spec().strengths, before);
}

/// High legibility in the window's View menu is a check box whose state
/// follows the toggle, as the macOS bar's check item does.
#[test]
fn high_legibility_is_a_checked_box_in_the_window_menu() {
    use egui::accesskit::Toggled;
    let state = |h: &mut Harness<'static, Studio>| -> Option<Toggled> {
        h.query_all_by_label("View")
            .find(|n| n.accesskit_node().role() == Role::MenuItem)?
            .click();
        h.run_steps(2);
        let t = h
            .query_all_by_label("High legibility")
            .find(|n| n.accesskit_node().role() == Role::MenuItemCheckBox)?
            .accesskit_node()
            .toggled();
        h.key_press(Key::Escape);
        h.run_steps(2);
        t
    };
    let mut h = harness(None);
    assert_eq!(state(&mut h), Some(Toggled::False));
    h.state_mut().theme.high_legibility = true;
    h.run_steps(2);
    assert_eq!(state(&mut h), Some(Toggled::True));
}

/// A window at Live with the theme editor open on `tab`, reduce motion
/// as `reduce`.
fn theme_editor(tab: robco_studio::app::ThemeTab, reduce: bool) -> Harness<'static, Studio> {
    let mut h = themed(GREEN, reduce);
    h.state_mut()
        .pending
        .push(robco_studio::menus::Command::ThemeEdit);
    h.state_mut().theme_editor.tab = tab;
    h.run_steps(3);
    assert_eq!(h.state().front(), Front::Theme);
    h
}

fn node_of<'a>(
    h: &'a Harness<'static, Studio>,
    label: &'a str,
    role: Role,
) -> Option<egui_kittest::Node<'a>> {
    h.query_all_by_label(label)
        .find(|n| n.accesskit_node().role() == role)
}

/// Each new part of the kit gives a screen reader its role, its name and
/// its value: the colour sliders, the quick colours, the samples, the
/// checkbox, a strength, and a held strength with its reason.
#[test]
fn the_theme_editor_parts_have_role_name_and_value() {
    use egui::accesskit::Toggled;
    use robco_studio::app::ThemeTab;
    let mut h = theme_editor(ThemeTab::Colour, false);
    // The pane is a dialog named Theme, with a tab list of two tabs.
    node_of(&h, "Theme", Role::Dialog).unwrap();
    node_of(&h, "Theme parts", Role::TabList).unwrap();
    assert!(
        node_of(&h, "Colour", Role::Tab)
            .unwrap()
            .accesskit_node()
            .is_selected()
            == Some(true)
    );
    // Green's base colour: hue, saturation and lightness, by their words.
    let hue = node_of(&h, "Hue", Role::Slider).unwrap();
    let v = hue.accesskit_node().value().unwrap().to_owned();
    assert!(v.ends_with(" degrees, green"), "{v}");
    let sat = node_of(&h, "Saturation", Role::Slider).unwrap();
    assert!(sat.accesskit_node().value().unwrap().ends_with(" percent"));
    node_of(&h, "Lightness", Role::Slider).unwrap();
    node_of(&h, "Quick colours", Role::RadioGroup).unwrap();
    let rose = node_of(&h, "Rose", Role::RadioButton).unwrap();
    assert_eq!(rose.accesskit_node().value().as_deref(), Some("#ff91b0"));
    let green = node_of(&h, "Green", Role::RadioButton).unwrap();
    assert_eq!(green.accesskit_node().toggled(), Some(Toggled::True));
    // The samples name their colours.
    let p = h.state().theme.palette();
    for (word, c) in [
        ("Error colour", p.alarm),
        ("Warning colour", p.warn),
        ("String colour", p.lit),
    ] {
        let said = format!("{word} {}", robco_studio::palette::hex_text(c));
        node_of(&h, &said, Role::Label).unwrap();
    }
    node_of(&h, "Base colour", Role::TextInput).unwrap();
    // A quick colour picked by a click.
    node_of(&h, "Rose", Role::RadioButton).unwrap().click();
    h.run_steps(2);
    assert_eq!(h.state().spec().base, robco_studio::palette::hex(0xff91b0));
    assert_eq!(h.state().theme_editor.hex(), "#ff91b0");
    assert_eq!(h.state().status.1, "Theme: Green, changed. Not saved.");
    assert!(shown(&h, "Theme: Green, changed"));

    // The Screen tab: a strength, the checkbox, and with high legibility
    // on, every strength held with its reason and saved number.
    node_of(&h, "Screen", Role::Tab).unwrap().click();
    h.run_steps(2);
    let bloom = node_of(&h, "Bloom", Role::Slider).unwrap();
    assert_eq!(bloom.accesskit_node().value().as_deref(), Some("0.35"));
    assert_eq!(
        bloom.accesskit_node().numeric_value(),
        Some(f64::from(0.35f32))
    );
    let moves = node_of(&h, "The screen moves", Role::CheckBox).unwrap();
    assert_eq!(moves.accesskit_node().toggled(), Some(Toggled::True));
    moves.click();
    h.run_steps(2);
    assert!(!h.state().spec().moves);
    let noise = node_of(&h, "Noise", Role::Slider).unwrap();
    assert!(noise.accesskit_node().is_disabled());
    assert_eq!(
        noise.accesskit_node().description().as_deref(),
        Some("Held at 0 while the screen does not move. Saved: 0.10.")
    );
    h.state_mut().theme.high_legibility = true;
    h.run_steps(2);
    let bloom = node_of(&h, "Bloom", Role::Slider).unwrap();
    assert!(bloom.accesskit_node().is_disabled());
    assert_eq!(
        bloom.accesskit_node().description().as_deref(),
        Some("Held at 0 while high legibility is on. Saved: 0.35.")
    );
    assert!(shown(&h, robco_studio::theme::HELD_FLAT));
}

/// Arrow, Shift+arrow, Home and End on a strength; the hue wraps.
#[test]
fn the_keys_move_a_slider_of_the_theme_editor() {
    use robco_studio::app::ThemeTab;
    let mut h = theme_editor(ThemeTab::Screen, false);
    node_of(&h, "Bloom", Role::Slider).unwrap().focus();
    h.run_steps(2);
    let bloom = |h: &Harness<'static, Studio>| f64::from(h.state().spec().strengths.bloom);
    let near = |a: f64, b: f64| (a - b).abs() < 1e-4;
    let start = bloom(&h);
    h.key_press(Key::ArrowRight);
    h.run_steps(2);
    assert!(near(bloom(&h), start + 0.01), "{}", bloom(&h));
    h.key_press_modifiers(Modifiers::SHIFT, Key::ArrowRight);
    h.run_steps(2);
    assert!(near(bloom(&h), start + 0.11), "{}", bloom(&h));
    h.key_press_modifiers(Modifiers::SHIFT, Key::ArrowLeft);
    h.run_steps(2);
    assert!(near(bloom(&h), start + 0.01), "{}", bloom(&h));
    h.key_press(Key::PageDown);
    h.run_steps(2);
    assert!(near(bloom(&h), start - 0.09), "{}", bloom(&h));
    h.key_press(Key::Home);
    h.run_steps(2);
    assert!(near(bloom(&h), 0.0));
    h.key_press(Key::End);
    h.run_steps(2);
    assert!(near(bloom(&h), 1.0));
    // The hue: Home is 0, and left of 0 is 359.
    h.state_mut().theme_editor.tab = ThemeTab::Colour;
    h.run_steps(2);
    node_of(&h, "Hue", Role::Slider).unwrap().focus();
    h.run_steps(2);
    h.key_press(Key::Home);
    h.run_steps(2);
    let hue = |h: &Harness<'static, Studio>| {
        node_of(h, "Hue", Role::Slider)
            .unwrap()
            .accesskit_node()
            .numeric_value()
            .unwrap()
    };
    assert_eq!(hue(&h), 0.0);
    h.key_press(Key::ArrowLeft);
    h.run_steps(2);
    assert_eq!(hue(&h), 359.0);
    h.key_press(Key::End);
    h.run_steps(2);
    assert_eq!(hue(&h), 359.0);
}

/// Type `text` into the base colour field over what it holds.
fn type_colour(h: &mut Harness<'static, Studio>, text: &str) {
    if let Some(n) = node_of(h, "Base colour", Role::TextInput) {
        n.focus();
    }
    h.run_steps(2);
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.run_steps(1);
    h.event(Event::Text(text.to_owned()));
    h.run_steps(2);
}

/// The base colour field: three digits act on Enter, six at once, a
/// raised colour says so, and text that is not a colour keeps the last.
#[test]
fn the_base_colour_field_takes_hex_digits() {
    use robco_studio::app::ThemeTab;
    use robco_studio::palette::hex;
    let mut h = theme_editor(ThemeTab::Colour, false);
    let base = |h: &Harness<'static, Studio>| h.state().spec().base;
    let green = base(&h);
    type_colour(&mut h, "#f00");
    assert_eq!(base(&h), green, "three digits wait for Enter");
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert_eq!(base(&h), hex(0xff0000));
    type_colour(&mut h, "5AFF7F");
    assert_eq!(base(&h), hex(0x5aff7f), "six digits act at once");
    assert_eq!(h.state().theme_editor.hex(), "5AFF7F");
    type_colour(&mut h, "#ff7a1a");
    assert_eq!(base(&h), hex(0xff7a1a));
    assert!(shown(&h, "Raised to #ff995f to stay readable."));
    type_colour(&mut h, "zz");
    assert_eq!(base(&h), hex(0xff7a1a), "the last colour stays");
    assert!(shown(&h, "A colour is 3 or 6 hex digits, such as 5aff7f."));
    assert!(!shown(&h, "Raised to #ff995f to stay readable."));
}

/// A held slider does not move, by key, by a screen reader or by the
/// pointer, and its saved number stays in the theme.
#[test]
fn a_held_slider_does_not_move_and_keeps_its_number() {
    use robco_studio::app::ThemeTab;
    let mut h = theme_editor(ThemeTab::Screen, true);
    let saved = h.state().spec().strengths;
    let noise = node_of(&h, "Noise", Role::Slider).unwrap();
    assert!(noise.accesskit_node().is_disabled());
    assert_eq!(
        noise.accesskit_node().description().as_deref(),
        Some("Held at 0 while reduce motion is on. Saved: 0.10.")
    );
    let r = noise.rect();
    noise.set_value_accesskit(0.9);
    h.run_steps(2);
    h.event(Event::PointerMoved(r.right_center()));
    h.event(Event::PointerButton {
        pos: r.right_center(),
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    h.run_steps(1);
    h.event(Event::PointerButton {
        pos: r.right_center(),
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    h.run_steps(2);
    assert_eq!(h.state().spec().strengths, saved);
    assert!(h.state().changed.is_none());
    // The switch is held too.
    let moves = node_of(&h, "The screen moves", Role::CheckBox).unwrap();
    assert!(moves.accesskit_node().is_disabled());
    moves.click();
    h.run_steps(2);
    assert!(h.state().spec().moves);
    // A strength that is not held still moves.
    node_of(&h, "Bloom", Role::Slider)
        .unwrap()
        .set_value_accesskit(0.9);
    h.run_steps(2);
    assert!((h.state().spec().strengths.bloom - 0.9).abs() < 1e-6);
    assert_eq!(h.state().spec().strengths.noise, saved.noise);
}

/// The window behind the editor takes no click, and a click there says
/// why. Escape closes the editor.
#[test]
fn a_click_behind_the_theme_editor_says_why() {
    use robco_studio::app::ThemeTab;
    let mut h = theme_editor(ThemeTab::Colour, false);
    let page = h.state().page;
    let card = h.get_by_label("Open a folder").rect();
    for pressed in [true, false] {
        h.event(Event::PointerMoved(card.center()));
        h.event(Event::PointerButton {
            pos: card.center(),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        h.run_steps(1);
    }
    h.run_steps(1);
    assert_eq!(h.state().page, page);
    assert!(!h.state().choosing());
    assert_eq!(h.state().status.1, robco_studio::app::ADJUSTING);
    assert_eq!(h.state().front(), Front::Theme);
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert_eq!(h.state().front(), Front::Nothing);
}

/// The banner of a refused name.
const BAD_NAME: &str = "Studio cannot read this project: manifest: name: \"@NAME@\": '@' is not one of A to Z, 0 to 9, _ and -";

/// The banner's text and button lie inside the editor pane and the window.
fn banner_fits(h: &Harness<'static, Studio>, text: &str) -> Option<egui::Rect> {
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 720.0));
    let pane = h.state().place_rect(Place::Editor)?;
    let label = h.get_by_label(text).rect();
    let button = h
        .query_all_by_label("Open another folder")
        .find(|n| n.accesskit_node().role() == Role::Button)?
        .rect();
    for (what, r) in [("text", label), ("button", button)] {
        assert!(pane.contains_rect(r), "{what} {r:?} is not inside {pane:?}");
        assert!(
            screen.contains_rect(r),
            "{what} {r:?} is outside the window"
        );
    }
    assert!(
        label.width() <= pane.width(),
        "{label:?} is wider than {pane:?}"
    );
    Some(pane)
}

#[test]
fn a_long_banner_wraps_and_keeps_its_button() {
    // A refused manifest is refused at open: the banner shows when the
    // manifest of an open project breaks.
    let a = pipes("bad-name").unwrap();
    let b = sample("bad-name-next").unwrap();
    let (mut h, _fake) = with_fake(Some(&*a), Some(Choice::Chosen(b.to_path_buf())));
    let why = BAD_NAME
        .strip_prefix("Studio cannot read this project: ")
        .unwrap();
    broke(
        &mut h,
        robco_studio::project::Manifest::Refused(why.to_owned()),
    );
    banner_fits(&h, BAD_NAME).unwrap();
    // The narrowest editor the layout allows.
    h.state_mut().layout.files = true;
    h.state_mut().layout.files_w = 1.0e4;
    h.state_mut().layout.sim_w = 1.0e4;
    h.run_steps(3);
    let pane = banner_fits(&h, BAD_NAME).unwrap();
    assert!(pane.width() <= 200.0, "the editor is {pane:?}");
    h.get_by_label("Open another folder").click();
    h.run_steps(3);
    assert!(tree_root(&h, "SAMPLE").is_some());
}

#[test]
fn a_short_banner_stays_on_one_line() {
    let d = sample("short-banner").unwrap();
    let text = "This folder has no .robco file, so Studio cannot build it.";
    let mut h = harness(Some(&*d));
    broke(
        &mut h,
        robco_studio::project::Manifest::Missing { old: false },
    );
    // A wide editor: Files hidden, the simulator at its least.
    h.state_mut().layout.files = false;
    h.state_mut().layout.sim_w = 0.0;
    h.run_steps(3);
    banner_fits(&h, text).unwrap();
    let label = h.get_by_label(text).rect();
    let button = h.get_by_label("Open another folder").rect();
    assert!(label.height() <= button.height(), "{label:?} wraps");
    assert!(
        button.left() > label.right(),
        "{button:?} is not right of {label:?}"
    );
    assert!(
        button.top() < label.bottom(),
        "{button:?} is not on the text's line"
    );
}

/// The banner of a folder that holds the manifest's old name.
const OLD_NAME: &str = "This folder has no .robco file, so Studio cannot build it. It holds robco.toml, the old name of the manifest: rename it to the project's name followed by .robco.";

#[test]
fn a_folder_with_the_old_name_says_to_rename_it() {
    let d = sample("old-name").unwrap();
    let mut h = harness(Some(&*d));
    broke(
        &mut h,
        robco_studio::project::Manifest::Missing { old: true },
    );
    banner_fits(&h, OLD_NAME).unwrap();
    // The narrowest editor the layout allows.
    h.state_mut().layout.files = true;
    h.state_mut().layout.files_w = 1.0e4;
    h.state_mut().layout.sim_w = 1.0e4;
    h.run_steps(3);
    banner_fits(&h, OLD_NAME).unwrap();
    assert!(h.state().project.is_some());
}

#[test]
fn a_folder_named_robco_toml_gets_no_hint() {
    let d = bare("old-name-dir").unwrap();
    std::fs::create_dir(d.join("robco.toml")).unwrap();
    let h = harness(Some(&*d));
    h.get_by_label(&refused(&d, "This folder has no .robco file."));
    assert!(h.query_all_by_label(OLD_NAME).next().is_none());
}

// The launcher.

/// A settings folder of its own, removed when the test ends.
#[allow(
    clippy::unwrap_used,
    reason = "a test helper; a failed unwrap is a failed test"
)]
fn settings(tag: &str) -> Sample {
    let d = Sample(std::env::temp_dir().join(format!(
        "robco-studio-test-settings-{tag}-{}",
        std::process::id()
    )));
    let _ = std::fs::remove_dir_all(&*d);
    std::fs::create_dir_all(&*d).unwrap();
    d
}

/// A window on `folder` with the settings folder `dir`, whose chooser
/// answers `answer`.
fn launch(
    folder: Option<&Path>,
    dir: &Path,
    answer: Option<Choice>,
) -> (Harness<'static, Studio>, Fake) {
    let (mut h, fake) = launch_judged(folder, dir, answer, Judge::default());
    settle_rows(&mut h);
    (h, fake)
}

/// A window as [`launch`] makes it, whose recent rows `judge` judges. It
/// does not wait for the verdicts.
fn launch_judged(
    folder: Option<&Path>,
    dir: &Path,
    answer: Option<Choice>,
    judge: Judge,
) -> (Harness<'static, Studio>, Fake) {
    let fake = Fake::default();
    fake.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .answer = answer;
    let studio = Studio::new(folder)
        .with_settings(dir.to_path_buf())
        .with_chooser(Box::new(FakeChooser(fake.clone())))
        .with_judge(judge);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 720.0))
        .build_ui_state(|ui, s: &mut Studio| s.ui(ui), studio);
    h.run_steps(3);
    (h, fake)
}

/// Step frames until every recent row has its verdict, with a bound.
fn settle_rows(h: &mut Harness<'static, Studio>) {
    step_until(h, |h| h.state().recent_settled());
}

/// Step frames until `done`, with a bound. Panics past the bound.
fn step_until(h: &mut Harness<'static, Studio>, done: impl Fn(&Harness<'static, Studio>) -> bool) {
    for _ in 0..20_000 {
        h.step();
        if done(h) {
            break;
        }
        std::thread::yield_now();
    }
    assert!(done(h), "the verdicts did not come");
    // Two more frames draw what came.
    h.run_steps(2);
}

/// A judge that holds each path until the test lets it go.
#[derive(Clone, Default)]
struct Gate(std::sync::Arc<(std::sync::Mutex<Vec<PathBuf>>, std::sync::Condvar)>);

impl Gate {
    /// Let the judge give its verdict on `p`.
    fn release(&self, p: &Path) {
        let (m, c) = &*self.0;
        m.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(p.to_path_buf());
        c.notify_all();
    }

    /// The judge: the real one, once the path is let go.
    fn judge(&self) -> Judge {
        let g = self.clone();
        Judge(std::sync::Arc::new(move |p: &Path| {
            let (m, c) = &*g.0;
            let mut out = m.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            while !out.iter().any(|x| x == p) {
                out = c
                    .wait(out)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
            }
            drop(out);
            robco_studio::launch::admit(p)
        }))
    }
}

/// The paths `recent.toml` of `dir` lists, newest first. The product's
/// reader reads the file, so a path in any TOML string form reads back.
fn listed(dir: &Path) -> Vec<String> {
    let (list, _) = robco_studio::recent::Recent::read(dir);
    list.entries().iter().map(|e| e.path.clone()).collect()
}

#[test]
fn listed_reads_a_backslash_and_a_single_quote() {
    let s = settings("listed-quotes");
    let base = std::path::absolute(&*s).unwrap();
    let back = base.join("a\\b");
    let quote = base.join("it's");
    let mut list = robco_studio::recent::Recent::default();
    list.opened(&back, 1).unwrap();
    list.opened(&quote, 2).unwrap();
    assert!(list.write(&s).unwrap());
    assert_eq!(
        listed(&s),
        [
            quote.to_string_lossy().into_owned(),
            back.to_string_lossy().into_owned()
        ]
    );
}

#[allow(
    clippy::unwrap_used,
    reason = "a test helper; a failed unwrap is a failed test"
)]
fn root(d: &Path) -> String {
    std::fs::canonicalize(d)
        .unwrap()
        .to_string_lossy()
        .into_owned()
}

const PROJECT_PANES: [&str; 6] = [
    "Toolbar",
    "Files",
    "Editor",
    "Simulator",
    "Tape",
    "Bottom pane",
];

fn shows_launcher(h: &Harness<'static, Studio>) -> bool {
    h.query_all_by_label(robco_studio::app::RECENT_TITLE)
        .next()
        .is_some()
}

fn no_project_panes(h: &Harness<'static, Studio>) {
    for name in PROJECT_PANES {
        assert!(
            h.query_all_by_label(name)
                .all(|n| n.accesskit_node().role() == Role::MenuItem),
            "{name}"
        );
    }
    assert!(page_tab(h, "Project").is_none());
    assert!(
        h.query_by_label("Build")
            .is_none_or(|n| n.accesskit_node().role() != Role::Button)
    );
}

#[test]
fn a_start_with_no_path_shows_the_launcher() {
    let s = settings("launch-none");
    let (h, _) = launch(None, &s, None);
    assert!(h.state().launcher_shown());
    assert!(shows_launcher(&h));
    no_project_panes(&h);
    h.get_by_label("Projects you open are listed here.");
    h.get_by_label("Open a folder");
    h.get_by_label("New project");
    h.get_by_label("Menu bar");
    h.get_by_label("Status bar");
}

#[test]
fn a_start_on_a_project_shows_it_and_no_launcher() {
    let d = pipes("launch-ok").unwrap();
    let s = settings("launch-ok");
    let (h, _) = launch(Some(&*d), &s, None);
    assert!(!h.state().launcher_shown());
    assert!(!shows_launcher(&h));
    h.get_by_label("Files");
    assert_eq!(listed(&s), [root(&d)]);
}

#[test]
fn a_start_on_a_folder_that_is_no_project_shows_why() {
    let d = bare("launch-bare").unwrap();
    let s = settings("launch-bare");
    let (h, _) = launch(Some(&*d), &s, None);
    assert!(h.state().launcher_shown());
    let text = format!(
        "Studio did not open {}. This folder has no .robco file.",
        d.display()
    );
    h.get_by_label(&text);
    no_project_panes(&h);
    assert!(listed(&s).is_empty());
}

#[test]
fn open_a_folder_from_the_launcher() {
    let d = pipes("launch-open").unwrap();
    let s = settings("launch-open");
    let (mut h, _) = launch(None, &s, Some(Choice::Chosen(d.to_path_buf())));
    h.get_by_label("Open a folder").click();
    h.run_steps(4);
    assert!(!h.state().launcher_shown());
    assert_eq!(h.state().title(), "PIPES - RobCo Studio");
    assert_eq!(listed(&s), [root(&d)]);
}

#[test]
fn a_refused_folder_keeps_the_launcher() {
    let d = bare("launch-refused").unwrap();
    let s = settings("launch-refused");
    let (mut h, _) = launch(None, &s, Some(Choice::Chosen(d.to_path_buf())));
    press_open(&mut h);
    h.run_steps(2);
    assert!(h.state().launcher_shown());
    h.get_by_label(&format!(
        "Studio did not open {}. This folder has no .robco file.",
        d.display()
    ));
    assert!(listed(&s).is_empty());
    h.get_by_label("Dismiss").click();
    h.run_steps(2);
    assert!(h.state().refusal().is_none());
}

#[test]
fn a_refused_folder_keeps_the_open_project() {
    let a = pipes("launch-keep").unwrap();
    let b = bare("launch-keep-bare").unwrap();
    let s = settings("launch-keep");
    let (mut h, _) = launch(Some(&*a), &s, Some(Choice::Chosen(b.to_path_buf())));
    press_open(&mut h);
    assert!(!h.state().launcher_shown());
    assert_eq!(h.state().title(), "PIPES - RobCo Studio");
    assert_eq!(
        h.state().status,
        (
            robco_studio::kit::Level::Error,
            "Studio did not open that folder. This folder has no .robco file.".to_owned()
        )
    );
    assert_eq!(listed(&s), [root(&a)]);
}

/// A settings folder whose list holds `paths`, newest first.
#[allow(
    clippy::unwrap_used,
    reason = "a test helper; a failed unwrap is a failed test"
)]
fn list_of(tag: &str, paths: &[&Path]) -> Sample {
    let s = settings(tag);
    let mut r = robco_studio::recent::Recent::default();
    for (i, p) in paths.iter().rev().enumerate() {
        r.opened(p, i as u64).unwrap();
    }
    r.write(&s).unwrap();
    s
}

#[test]
fn a_recent_row_opens_its_project_on_a_click_and_on_enter() {
    let d = pipes("launch-row").unwrap();
    let path = std::fs::canonicalize(&*d).unwrap();
    let s = list_of("launch-row", &[&path]);
    let (mut h, _) = launch(None, &s, None);
    h.get_by_label("PIPES, Pipes").click();
    h.run_steps(3);
    assert!(!h.state().launcher_shown());
    // Enter, from the first focus.
    let (mut h, _) = launch(None, &s, None);
    assert!(h.get_by_label("PIPES, Pipes").accesskit_node().is_focused());
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert!(!h.state().launcher_shown());
}

#[test]
fn a_gone_folder_is_dimmed_and_can_be_removed() {
    let d = pipes("launch-gone").unwrap();
    let gone = std::env::temp_dir().join(format!("robco-studio-test-gone-{}", std::process::id()));
    let path = std::fs::canonicalize(&*d).unwrap();
    let s = list_of("launch-gone", &[&gone, &path]);
    let (mut h, _) = launch(None, &s, None);
    let name = folder_name(&gone);
    let row = h.get_by_label(&name);
    assert_eq!(
        row.accesskit_node().description(),
        Some(format!("There is no such folder. {}", gone.display()))
    );
    row.click();
    h.run_steps(3);
    assert!(h.state().launcher_shown(), "a refused row does not open");
    h.get_by_label("Remove from the list").click();
    h.run_steps(3);
    assert!(h.query_by_label(&name).is_none());
    assert_eq!(listed(&s), [path.to_string_lossy().into_owned()]);
}

#[test]
fn a_template_folder_is_refused_with_the_template_sentence() {
    let d = bare("launch-template").unwrap();
    std::fs::write(
        d.join("template.robco"),
        "format = 1\n\n[project]\nname = \"{{name}}\"\nversion = \"1.0.0\"\nkind = \"holotape\"\nsubtype = \"game\"\n\n[target]\nplatform = \"pipos\"\nabi = \"1.3\"\n",
    )
    .unwrap();
    let s = settings("launch-template");
    let (h, _) = launch(Some(&*d), &s, None);
    h.get_by_label(&format!(
        "Studio did not open {}. This folder is a template. Make a project from it.",
        d.display()
    ));
}

#[test]
fn the_launcher_keeps_apart_at_the_smallest_window() {
    let d = pipes("launch-small").unwrap();
    let path = std::fs::canonicalize(&*d).unwrap();
    let long = std::env::temp_dir().join(format!(
        "robco-studio-test-{}-{}",
        "a-very-long-folder-name-that-goes-on-".repeat(8),
        std::process::id()
    ));
    let s = list_of("launch-small", &[&path, &long]);
    let (h, _) = launch(None, &s, None);
    let pane = h.state().place_rect(Place::Page).unwrap();
    let open = h.get_by_label("Open a folder").rect();
    let new = h.get_by_label("New project").rect();
    assert!(pane.contains_rect(open), "{pane:?} {open:?}");
    assert!(open.max.x <= new.min.x, "{open:?} {new:?}");
    let rows = [
        h.get_by_label("PIPES, Pipes").rect(),
        h.get_by_label(&folder_name(&long)).rect(),
    ];
    for r in rows {
        assert!(pane.contains_rect(r), "{pane:?} {r:?}");
    }
    assert!(rows[0].max.y <= rows[1].min.y);
    assert!(rows[1].max.y <= open.min.y, "{rows:?} {open:?}");
    let remove = h.get_by_label("Remove from the list").rect();
    assert!(rows[1].contains_rect(remove), "{remove:?}");
    let status = h.state().place_rect(Place::Status).unwrap();
    assert!(open.max.y <= status.min.y);
}

#[test]
fn tab_walks_the_launcher_in_reading_order() {
    let d = pipes("launch-tab").unwrap();
    let path = std::fs::canonicalize(&*d).unwrap();
    let gone =
        std::env::temp_dir().join(format!("robco-studio-test-tab-gone-{}", std::process::id()));
    let s = list_of("launch-tab", &[&path, &gone]);
    let (mut h, _) = launch(None, &s, None);
    let gone = folder_name(&gone);
    let focused = |h: &Harness<'static, Studio>, n: &str| {
        h.query_all_by_label(n)
            .any(|x| x.accesskit_node().is_focused())
    };
    assert!(
        focused(&h, "PIPES, Pipes"),
        "the first row has the first focus"
    );
    for n in [
        gone.as_str(),
        "Remove from the list",
        "Open a folder",
        "New project",
    ] {
        h.key_press(Key::Tab);
        h.run_steps(2);
        assert!(focused(&h, n), "{n}");
    }
    // An empty list gives the first focus to Open a folder.
    let s = settings("launch-tab-empty");
    let (h, _) = launch(None, &s, None);
    assert!(focused(&h, "Open a folder"));
}

#[test]
fn a_command_that_needs_a_project_waits_on_the_launcher() {
    let s = settings("launch-menu");
    let (mut h, _) = launch(None, &s, None);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Num2);
    h.run_steps(2);
    assert!(h.state().launcher_shown());
    assert_eq!(h.state().status.1, robco_studio::app::NEEDS_PROJECT);
}

#[test]
fn a_row_with_no_verdict_says_checking_and_does_not_open() {
    let d = pipes("launch-check").unwrap();
    let path = std::fs::canonicalize(&*d).unwrap();
    let s = list_of("launch-check", &[&path]);
    let gate = Gate::default();
    let (mut h, _) = launch_judged(None, &s, None, gate.judge());
    let name = format!("{}, {CHECKING}", folder_name(&path));
    assert_eq!(
        h.get_by_label(&name).accesskit_node().description(),
        Some(format!(
            "Studio is checking this folder. {}",
            robco_studio::launch::shown_path(&path)
        ))
    );
    h.get_by_label(&name).click();
    h.run_steps(3);
    assert!(
        h.state().launcher_shown(),
        "a row being checked does not open"
    );
    assert!(h.get_by_label(&name).accesskit_node().is_focused());
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert!(h.state().launcher_shown());
    // The verdict comes later and turns the row into its final form.
    gate.release(&path);
    step_until(&mut h, |h| h.query_by_label("PIPES, Pipes").is_some());
    assert!(h.query_by_label(&name).is_none());
    h.get_by_label("PIPES, Pipes").click();
    h.run_steps(3);
    assert!(!h.state().launcher_shown());
}

#[test]
fn open_a_folder_works_while_the_judge_is_held() {
    let d = pipes("launch-held").unwrap();
    let held = std::env::temp_dir().join(format!("robco-studio-test-held-{}", std::process::id()));
    let s = list_of("launch-held", &[&held]);
    let gate = Gate::default();
    let (mut h, _) = launch_judged(
        None,
        &s,
        Some(Choice::Chosen(d.to_path_buf())),
        gate.judge(),
    );
    h.get_by_label("Open a folder").click();
    h.run_steps(4);
    assert!(!h.state().launcher_shown());
    assert_eq!(h.state().title(), "PIPES - RobCo Studio");
    gate.release(&held);
}

#[test]
fn a_removed_entrys_late_verdict_changes_nothing() {
    let d = pipes("launch-late").unwrap();
    let path = std::fs::canonicalize(&*d).unwrap();
    let gone = std::env::temp_dir().join(format!("robco-studio-test-late-{}", std::process::id()));
    let s = list_of("launch-late", &[&gone, &path]);
    let gate = Gate::default();
    let (mut h, _) = launch_judged(None, &s, None, gate.judge());
    let checking = format!("{}, {CHECKING}", folder_name(&gone));
    let row = h.get_by_label(&checking).rect();
    h.query_all_by_label("Remove from the list")
        .find(|b| row.contains_rect(b.rect()))
        .unwrap()
        .click();
    h.run_steps(3);
    assert!(h.query_by_label(&checking).is_none());
    gate.release(&gone);
    gate.release(&path);
    step_until(&mut h, |h| h.query_by_label("PIPES, Pipes").is_some());
    assert!(h.query_by_label(&checking).is_none());
    assert!(h.query_by_label(&folder_name(&gone)).is_none());
    assert_eq!(listed(&s), [path.to_string_lossy().into_owned()]);
}

#[test]
fn two_refused_rows_of_one_name_are_told_apart() {
    let base = settings("launch-twins-base");
    let a = base.join("one").join("proj");
    let b = base.join("two").join("proj");
    let s = list_of("launch-twins", &[&a, &b]);
    let (mut h, _) = launch(None, &s, None);
    let descs: Vec<String> = h
        .query_all_by_label("proj")
        .filter_map(|n| n.accesskit_node().description())
        .collect();
    assert_eq!(
        descs,
        [
            format!("There is no such folder. {}", a.display()),
            format!("There is no such folder. {}", b.display()),
        ]
    );
    let removes: Vec<Option<String>> = h
        .query_all_by_label("Remove from the list")
        .map(|n| n.accesskit_node().description())
        .collect();
    assert_eq!(
        removes,
        [Some(a.display().to_string()), Some(b.display().to_string())]
    );
    let bs = b.display().to_string();
    h.query_all_by_label("Remove from the list")
        .find(|n| n.accesskit_node().description().as_deref() == Some(bs.as_str()))
        .unwrap()
        .click();
    h.run_steps(3);
    assert_eq!(listed(&s), [a.to_string_lossy().into_owned()]);
}

/// A window as `robco-studio --theme` makes it: the settings folder `dir`
/// is given, then the settings are held, before the first frame.
fn launch_held(folder: Option<&Path>, dir: &Path) -> Harness<'static, Studio> {
    let mut studio = Studio::new(folder).with_settings(dir.to_path_buf());
    assert!(studio.theme_index("Arcade").is_some());
    studio.hold_settings();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 720.0))
        .build_ui_state(|ui, s: &mut Studio| s.ui(ui), studio);
    h.run_steps(3);
    settle_rows(&mut h);
    h
}

#[test]
fn a_theme_run_on_a_project_writes_no_recent_list() {
    let d = pipes("held-start").unwrap();
    let s = settings("held-start");
    let h = launch_held(Some(&*d), &s);
    assert!(!h.state().launcher_shown());
    assert!(!s.join("recent.toml").exists());
    // An existing list keeps its bytes.
    let gone = std::env::temp_dir().join(format!(
        "robco-studio-test-held-start-gone-{}",
        std::process::id()
    ));
    let s = list_of("held-start-list", &[&gone]);
    let before = std::fs::read(s.join("recent.toml")).unwrap();
    let h = launch_held(Some(&*d), &s);
    assert!(!h.state().launcher_shown());
    assert_eq!(std::fs::read(s.join("recent.toml")).unwrap(), before);
    // The list still works in memory.
    assert_eq!(h.state().recent().entries().len(), 2);
}

#[test]
fn an_open_and_a_remove_in_a_theme_run_leave_the_list() {
    let d = pipes("held-acts").unwrap();
    let path = std::fs::canonicalize(&*d).unwrap();
    let gone = std::env::temp_dir().join(format!(
        "robco-studio-test-held-gone-{}",
        std::process::id()
    ));
    let s = list_of("held-acts", &[&gone, &path]);
    let before = std::fs::read(s.join("recent.toml")).unwrap();
    let mut h = launch_held(None, &s);
    let name = folder_name(&gone);
    let row = h.get_by_label(&name).rect();
    h.query_all_by_label("Remove from the list")
        .find(|b| row.contains_rect(b.rect()))
        .unwrap()
        .click();
    h.run_steps(3);
    assert!(h.query_by_label(&name).is_none());
    h.get_by_label("PIPES, Pipes").click();
    h.run_steps(3);
    assert!(!h.state().launcher_shown());
    assert_eq!(std::fs::read(s.join("recent.toml")).unwrap(), before);
}

// File, Close project and File, Open recent.

/// Open the File menu and click its item `label`. False when the item is
/// not there.
fn file_menu_click(h: &mut Harness<'static, Studio>, label: &str) -> bool {
    open_file_menu(h);
    let Some(n) = menu_item(h, label) else {
        return false;
    };
    n.click();
    h.run_steps(3);
    true
}

/// Open the File menu, unless it is open.
fn open_file_menu(h: &mut Harness<'static, Studio>) {
    if menu_item(h, "Open folder").is_some() {
        return;
    }
    if let Some(m) = menu_item(h, "File") {
        m.click();
    }
    h.run_steps(2);
}

#[test]
fn close_project_shows_the_launcher_with_the_project_first() {
    let a = pipes("close-plain").unwrap();
    let gone = std::env::temp_dir().join(format!(
        "robco-studio-test-close-gone-{}",
        std::process::id()
    ));
    let s = list_of("close-plain", &[&gone]);
    let (mut h, _) = launch(Some(&*a), &s, None);
    assert_eq!(h.state().title(), "PIPES - RobCo Studio");
    assert!(file_menu_click(&mut h, "Close project"));
    settle_rows(&mut h);
    assert!(h.state().launcher_shown());
    assert!(h.state().refusal().is_none());
    assert_eq!(h.state().title(), "RobCo Studio");
    assert_eq!(listed(&s)[0], root(&a));
    assert_eq!(h.state().recent().entries()[0].path, root(&a));
    assert!(h.get_by_label("PIPES, Pipes").accesskit_node().is_focused());
    // The shortcut does the same.
    let (mut h, _) = launch(Some(&*a), &s, None);
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::W);
    h.run_steps(3);
    assert!(h.state().launcher_shown());
}

#[test]
fn close_project_asks_about_edits_first() {
    let a = sample("close-edit").unwrap();
    let s = settings("close-edit");
    let (mut h, _) = launch(Some(&*a), &s, None);
    edit_two(&mut h);
    assert!(file_menu_click(&mut h, "Close project"));
    assert!(
        h.query_all_by_label("Save src/main.c before closing?")
            .next()
            .is_some()
    );
    h.get_by_label("Cancel").click();
    h.run_steps(3);
    assert!(!h.state().launcher_shown(), "Cancel keeps the project");
    assert_eq!(h.state().editor.docs.len(), 2);
    assert!(
        h.state()
            .editor
            .docs
            .iter()
            .all(|d| d.text.starts_with('x'))
    );
    // Do not save, twice, closes as a switch does, and writes nothing.
    assert!(file_menu_click(&mut h, "Close project"));
    h.get_by_label("Do not save").click();
    h.run_steps(3);
    assert!(!h.state().launcher_shown(), "one question is left");
    h.get_by_label("Do not save").click();
    h.run_steps(3);
    assert!(h.state().launcher_shown());
    assert!(h.state().editor.docs.is_empty());
    assert_eq!(
        std::fs::read_to_string(a.join("src/main.c")).unwrap(),
        MAIN_C
    );
}

#[test]
fn close_project_saves_when_asked() {
    let a = sample("close-save").unwrap();
    let s = settings("close-save");
    let (mut h, _) = launch(Some(&*a), &s, None);
    open_main(&mut h);
    h.state_mut().editor.docs[0].text.insert(0, 'x');
    h.run_steps(2);
    assert!(file_menu_click(&mut h, "Close project"));
    h.get_by_label("Save").click();
    h.run_steps(4);
    assert!(h.state().launcher_shown());
    assert!(
        std::fs::read_to_string(a.join("src/main.c"))
            .unwrap()
            .starts_with('x')
    );
}

#[test]
fn close_project_is_unavailable_on_the_launcher() {
    let s = settings("close-launcher");
    let (mut h, _) = launch(None, &s, None);
    open_file_menu(&mut h);
    let n = menu_item(&h, "Close project").expect("the item is there");
    let a = n.accesskit_node();
    assert!(a.is_disabled());
    assert_eq!(
        a.description().as_deref(),
        Some(robco_studio::app::NEEDS_PROJECT)
    );
}

/// Open File, Open recent and give the labels of its rows.
fn recent_rows(h: &mut Harness<'static, Studio>) -> Vec<String> {
    open_file_menu(h);
    let Some(sub) = menu_item(h, robco_studio::menus::OPEN_RECENT) else {
        return Vec::new();
    };
    let r = sub.rect();
    h.hover_at(r.center());
    h.run_steps(3);
    let rows: Vec<String> = h
        .state()
        .recent()
        .entries()
        .iter()
        .map(|e| robco_studio::menus::recent_text(&e.path))
        .chain([
            robco_studio::menus::NO_RECENT.to_owned(),
            robco_studio::menus::CLEAR_RECENT.to_owned(),
        ])
        .collect();
    rows.into_iter()
        .filter(|l| menu_item(h, l).is_some())
        .collect()
}

/// Click the row `label` of File, Open recent.
#[allow(
    clippy::expect_used,
    reason = "a test helper; a failed expect is a failed test"
)]
fn recent_click(h: &mut Harness<'static, Studio>, label: &str) {
    recent_rows(h);
    menu_item(h, label).expect("the row is there").click();
    h.run_steps(3);
}

#[test]
fn open_recent_lists_the_entries_and_opens_them() {
    let a = pipes("recent-menu-a").unwrap();
    let b = sample("recent-menu-b").unwrap();
    let (pa, pb) = (
        std::fs::canonicalize(&*a).unwrap(),
        std::fs::canonicalize(&*b).unwrap(),
    );
    let s = list_of("recent-menu", &[&pa, &pb]);
    let (mut h, _) = launch(None, &s, None);
    let ta = robco_studio::menus::recent_text(&pa.to_string_lossy());
    let tb = robco_studio::menus::recent_text(&pb.to_string_lossy());
    assert!(ta.starts_with(&format!("{}, ", folder_name(&pa))), "{ta}");
    assert_eq!(
        recent_rows(&mut h),
        [ta.clone(), tb.clone(), "Clear the list".to_owned()]
    );
    // From the launcher.
    recent_click(&mut h, &tb);
    assert!(!h.state().launcher_shown());
    assert_eq!(h.state().title(), "SAMPLE - RobCo Studio");
    // From another project, which goes to the top of the list.
    let tb = robco_studio::menus::recent_text(&root(&b));
    let ta = robco_studio::menus::recent_text(&root(&a));
    assert_eq!(recent_rows(&mut h)[..2], [tb, ta.clone()]);
    recent_click(&mut h, &ta);
    assert_eq!(h.state().title(), "PIPES - RobCo Studio");
    assert_eq!(listed(&s), [root(&a), root(&b)]);
}

#[test]
fn open_recent_asks_about_edits_before_it_switches() {
    let a = sample("recent-edit-a").unwrap();
    let b = pipes("recent-edit-b").unwrap();
    let pb = std::fs::canonicalize(&*b).unwrap();
    let s = list_of("recent-edit", &[&pb]);
    let (mut h, _) = launch(Some(&*a), &s, None);
    open_main(&mut h);
    h.state_mut().editor.docs[0].text.insert(0, 'x');
    h.run_steps(2);
    let tb = robco_studio::menus::recent_text(&root(&b));
    recent_click(&mut h, &tb);
    h.get_by_label("Cancel").click();
    h.run_steps(3);
    assert_eq!(h.state().title(), "SAMPLE - RobCo Studio");
    assert!(h.state().editor.docs[0].text.starts_with('x'));
}

#[test]
fn open_recent_on_a_gone_folder_says_why() {
    let gone = std::env::temp_dir().join(format!(
        "robco-studio-test-recent-gone-{}",
        std::process::id()
    ));
    let s = list_of("recent-gone", &[&gone]);
    let t = robco_studio::menus::recent_text(&gone.to_string_lossy());
    // On the launcher the refusal shows.
    let (mut h, _) = launch(None, &s, None);
    recent_click(&mut h, &t);
    assert!(h.state().launcher_shown());
    h.get_by_label(&format!(
        "Studio did not open {}. There is no such folder.",
        gone.display()
    ));
    // With a project open, it stays and the status line says why.
    let a = pipes("recent-gone-a").unwrap();
    let (mut h, _) = launch(Some(&*a), &s, None);
    let t = robco_studio::menus::recent_text(&gone.to_string_lossy());
    recent_click(&mut h, &t);
    assert_eq!(h.state().title(), "PIPES - RobCo Studio");
    assert_eq!(
        h.state().status,
        (
            robco_studio::kit::Level::Error,
            "Studio did not open that folder. There is no such folder.".to_owned()
        )
    );
}

#[test]
fn open_recent_with_an_empty_list_shows_its_note_and_clear_empties_the_list() {
    let s = settings("recent-empty");
    let (mut h, _) = launch(None, &s, None);
    assert_eq!(
        recent_rows(&mut h),
        ["No recent projects", "Clear the list"]
    );
    let note = menu_item(&h, "No recent projects").unwrap();
    assert!(note.accesskit_node().is_disabled());
    // Clear the list empties the page's list and the file.
    let gone = std::env::temp_dir().join(format!(
        "robco-studio-test-recent-clear-{}",
        std::process::id()
    ));
    let s = list_of("recent-clear", &[&gone]);
    let (mut h, _) = launch(None, &s, None);
    assert_eq!(listed(&s).len(), 1);
    recent_click(&mut h, "Clear the list");
    h.run_steps(2);
    assert!(h.state().recent().entries().is_empty());
    h.get_by_label("Projects you open are listed here.");
    assert!(listed(&s).is_empty());
    assert!(s.join("recent.toml").exists());
}

#[test]
fn clear_the_list_in_a_theme_run_leaves_the_file() {
    let gone = std::env::temp_dir().join(format!(
        "robco-studio-test-recent-held-{}",
        std::process::id()
    ));
    let s = list_of("recent-held", &[&gone]);
    let before = std::fs::read(s.join("recent.toml")).unwrap();
    let mut h = launch_held(None, &s);
    recent_click(&mut h, "Clear the list");
    assert!(h.state().recent().entries().is_empty());
    assert_eq!(std::fs::read(s.join("recent.toml")).unwrap(), before);
}

/// A long drive path of Windows shows without its prefix: on the
/// launcher's refusal on every system, since the text is the same code.
#[test]
fn a_long_drive_path_shows_without_its_prefix() {
    let s = settings("prefix-banner");
    let given = format!(r"\\?\C:\robco-studio-test-prefix-{}", std::process::id());
    let (h, _) = launch(Some(Path::new(&given)), &s, None);
    assert!(h.state().launcher_shown());
    h.get_by_label(&format!(
        "Studio did not open {}. There is no such folder.",
        &given[4..]
    ));
}

/// A recent row of a long drive path shows it without its prefix. Only
/// Windows lists such a path: elsewhere it is not absolute.
#[cfg(windows)]
#[test]
fn a_recent_row_shows_a_long_drive_path_without_its_prefix() {
    let given = format!(
        r"\\?\C:\robco-studio-test-prefix-row-{}",
        std::process::id()
    );
    let s = list_of("prefix-row", &[Path::new(&given)]);
    let (h, _) = launch(None, &s, None);
    let name = format!("robco-studio-test-prefix-row-{}", std::process::id());
    let row = h.get_by_label(&name);
    assert_eq!(
        row.accesskit_node().description(),
        Some(format!("There is no such folder. {}", &given[4..]))
    );
    assert!(h.query_all_by_label_contains(r"\\?\").next().is_none());
}

/// On the launcher every command of every menu works without a project or
/// is unavailable with a reason. A new command that does neither fails
/// here until it is placed.
#[test]
fn on_the_launcher_every_command_works_or_says_why() {
    use robco_studio::menus::{Command as C, ThemeId};
    let s = settings("sweep");
    let (h, _) = launch(None, &s, None);
    let works = |c: C| {
        matches!(
            c,
            C::NewProject
                | C::OpenFolder
                | C::OpenRecent(_)
                | C::ClearRecent
                | C::Quit
                | C::CompactHeader
                | C::NextPane
                | C::PreviousPane
                | C::Theme(ThemeId::At(_))
                | C::ThemeEdit
                | C::ThemeAdd
                | C::ThemeFolder
                | C::HighLegibility
        )
    };
    let mut slipped = Vec::new();
    for m in h.state().menus() {
        for it in &m.items {
            match h.state().unavailable(it) {
                Some(why) => assert!(!why.is_empty(), "{}", it.text),
                None if works(it.command) => {}
                None => slipped.push(format!("{}: {}", m.title, it.text)),
            }
        }
    }
    assert!(slipped.is_empty(), "{slipped:?}");
}

// File, New project.

/// The manifest of the fixture's one template, with the name token.
const TEMPLATE_ROBCO: &str = "format = 1\n\n[project]\nname = \"@NAME@\"\ntitle = \"@NAME@\"\nversion = \"0.1.0\"\nkind = \"holotape\"\nsubtype = \"utility\"\n\n[target]\nplatform = \"pipos\"\nabi = \"1.0\"\n\n[build]\nbackend = \"robco\"\nsources = [\"src/*.c\"]\n";

/// The fixture's `templates.json`: one template, `holotape-c`.
const TEMPLATES_JSON: &str = r#"{
  "format": 1,
  "templates": [
    {
      "id": "holotape-c",
      "title": "Holotape in C",
      "description": "A holotape in C.",
      "kind": "holotape",
      "files": [
        {"path": "src/main.c", "substitute": false},
        {"path": "template.robco", "substitute": true}
      ]
    }
  ]
}
"#;

/// The row the fixture's template shows in the dialog.
const TEMPLATE_ROW: &str = "holotape-c, Holotape in C";
/// What the dialog says with no templates package.
const NO_TEMPLATES_TEXT: &str =
    "No templates package is installed. This command installs one, then check again:";

/// Writes a `templates` package into `cache` as an install leaves it:
/// `packages/templates/0.1.0/` with its files, `sdk.json` that lists them
/// with their sizes and hashes, and the record of a finished install.
#[allow(
    clippy::unwrap_used,
    reason = "a test helper; a failed unwrap is a failed test"
)]
fn install_templates(cache: &Path) {
    let files: [(&[&str], &[u8]); 4] = [
        (&["LICENSES", "MIT.txt"], b"MIT licence text\n"),
        (&["holotape-c", "src", "main.c"], MAIN_C.as_bytes()),
        (&["holotape-c", "template.robco"], TEMPLATE_ROBCO.as_bytes()),
        (&["templates.json"], TEMPLATES_JSON.as_bytes()),
    ];
    // One part per join, so the path has the system's separators.
    let pkg = cache.join("packages").join("templates").join("0.1.0");
    let mut listed = Vec::new();
    for (parts, bytes) in files {
        let mut at = pkg.clone();
        at.extend(parts);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(&at, bytes).unwrap();
        listed.push(format!(
            r#"{{"path": "{}", "size": {}, "sha256": "{}"}}"#,
            parts.join("/"),
            bytes.len(),
            studio_core::install::sha256_hex(bytes)
        ));
    }
    let sdk = format!(
        r#"{{"format": 1, "name": "templates", "version": "0.1.0", "built_from": [{{"repo": "RobCo-Reel", "commit": "3333333333333333333333333333333333333333"}}], "formats": {{"templates": 1, "project": 1, "scenario": 1}}, "requires": [], "licences": [{{"paths": [""], "spdx": "MIT"}}], "files": [{}]}}"#,
        listed.join(", ")
    );
    std::fs::write(pkg.join("sdk.json"), sdk).unwrap();
    std::fs::write(pkg.join(".robco-archive"), format!("{}\n", "a".repeat(64))).unwrap();
}

/// A cache folder of its own with the fixture installed, removed when the
/// test ends.
fn cache_with_templates(tag: &str) -> Sample {
    let c = settings(&format!("cache-{tag}"));
    install_templates(&c);
    c
}

/// A folder of its own to make projects in, removed when the test ends.
#[allow(
    clippy::unwrap_used,
    reason = "a test helper; a failed unwrap is a failed test"
)]
fn work_folder(tag: &str) -> Sample {
    let w = std::env::temp_dir().join(format!(
        "robco-studio-test-work-{tag}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&w);
    std::fs::create_dir_all(&w).unwrap();
    // Through links, as a project's root is.
    Sample(std::fs::canonicalize(&w).unwrap())
}

#[test]
fn the_fixture_is_a_templates_package_the_core_reads() {
    let c = cache_with_templates("fixture");
    let t = studio_core::new_project::templates(&c).unwrap();
    assert_eq!(t.templates.len(), 1);
    assert_eq!(t.templates[0].id, "holotape-c");
    assert_eq!(t.templates[0].title, "Holotape in C");
}

/// A window with the settings folder `dir` and the cache `cache`, whose
/// chooser answers `answer`.
fn launch_cached(
    folder: Option<&Path>,
    dir: &Path,
    cache: &Path,
    answer: Option<Choice>,
) -> (Harness<'static, Studio>, Fake) {
    let fake = Fake::default();
    fake.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .answer = answer;
    let studio = Studio::new(folder)
        .with_settings(dir.to_path_buf())
        .with_cache(Ok(cache.to_path_buf()))
        .with_chooser(Box::new(FakeChooser(fake.clone())));
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 720.0))
        .build_ui_state(|ui, s: &mut Studio| s.ui(ui), studio);
    h.run_steps(3);
    settle_rows(&mut h);
    (h, fake)
}

fn new_open(h: &Harness<'static, Studio>) -> bool {
    h.state().front() == Front::NewProject
}

/// Click the launcher's New project button.
#[allow(
    clippy::expect_used,
    reason = "a test helper; a failed expect is a failed test"
)]
fn click_new(h: &mut Harness<'static, Studio>) {
    node_of(h, "New project", Role::Button)
        .expect("the button is there")
        .click();
    h.run_steps(3);
}

/// Every entry of `dir`, sorted.
fn entries(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .map(|r| {
            r.filter_map(Result::ok)
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

/// Put `text` into the dialog's Name field, in place of what it holds.
fn type_name(h: &mut Harness<'static, Studio>, text: &str) {
    if let Some(n) = node_of(h, "Name", Role::TextInput) {
        n.focus();
    }
    h.run_steps(2);
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.run_steps(1);
    h.key_press(Key::Backspace);
    h.run_steps(1);
    if !text.is_empty() {
        h.event(Event::Text(text.to_owned()));
    }
    h.run_steps(2);
}

/// The Create button is there and acts.
fn create_able(h: &Harness<'static, Studio>) -> Option<bool> {
    node_of(h, "Create", Role::Button).map(|n| !n.accesskit_node().is_disabled())
}

#[test]
fn the_button_and_the_menu_open_the_dialog_and_escape_and_cancel_close_it() {
    let s = settings("new-open");
    let c = cache_with_templates("new-open");
    let w = work_folder("new-open");
    let (mut h, _) = launch_cached(None, &s, &c, None);
    let before = (entries(&s), entries(&c), entries(&w));
    click_new(&mut h);
    assert!(new_open(&h));
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert!(!new_open(&h), "Escape closes it");
    assert!(file_menu_click(&mut h, "New project"));
    assert!(new_open(&h));
    h.get_by_label("Cancel").click();
    h.run_steps(3);
    assert!(!new_open(&h), "Cancel closes it");
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::N);
    h.run_steps(3);
    assert!(new_open(&h), "the shortcut opens it");
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert_eq!((entries(&s), entries(&c), entries(&w)), before);
    // With a project open, the menu opens it too.
    let d = pipes("new-open-project").unwrap();
    let (mut h, _) = launch_cached(Some(&*d), &s, &c, None);
    assert!(file_menu_click(&mut h, "New project"));
    assert!(new_open(&h));
}

#[test]
fn new_project_is_no_longer_marked_not_built() {
    let s = settings("new-marks");
    let c = cache_with_templates("new-marks");
    let (mut h, _) = launch_cached(None, &s, &c, None);
    let b = node_of(&h, "New project", Role::Button).unwrap();
    assert!(!b.accesskit_node().is_disabled());
    open_file_menu(&mut h);
    let m = menu_item(&h, "New project").unwrap();
    assert!(!m.accesskit_node().is_disabled());
}

#[test]
fn the_dialog_lists_the_template() {
    let s = settings("new-list");
    let c = cache_with_templates("new-list");
    let (mut h, _) = launch_cached(None, &s, &c, None);
    click_new(&mut h);
    let label = format!("Template: {TEMPLATE_ROW}");
    assert!(node_of(&h, &label, Role::ComboBox).is_some());
}

#[test]
fn the_name_takes_capitals_and_says_why_it_is_refused() {
    let s = settings("new-name");
    let c = cache_with_templates("new-name");
    let w = work_folder("new-name");
    let (mut h, fake) = launch_cached(None, &s, &c, None);
    click_new(&mut h);
    fake.lock().unwrap().answer = Some(Choice::Chosen(w.to_path_buf()));
    h.get_by_label("Choose").click();
    h.run_steps(4);
    // Empty: the quiet rule and no error, and Create waits.
    h.get_by_label("1 to 8 characters: A to Z, 0 to 9, _ and -");
    assert_eq!(create_able(&h), Some(false));
    type_name(&mut h, "pipes");
    assert_eq!(h.state().new_project_name(), "PIPES");
    assert_eq!(create_able(&h), Some(true));
    type_name(&mut h, "pi.pes");
    let why = studio_core::manifest::check_project_name("PI.PES")
        .unwrap_err()
        .detail();
    h.get_by_label(&why);
    assert!(
        h.query_by_label("1 to 8 characters: A to Z, 0 to 9, _ and -")
            .is_none()
    );
    assert_eq!(create_able(&h), Some(false));
    type_name(&mut h, "toolongname");
    assert_eq!(create_able(&h), Some(false));
}

#[test]
fn choose_sets_the_place_and_a_cancelled_chooser_keeps_it() {
    let s = settings("new-place");
    let c = cache_with_templates("new-place");
    let w = work_folder("new-place");
    let (mut h, fake) = launch_cached(None, &s, &c, None);
    click_new(&mut h);
    h.get_by_label("No folder chosen");
    fake.lock().unwrap().answer = Some(Choice::Chosen(w.to_path_buf()));
    h.get_by_label("Choose").click();
    h.run_steps(4);
    assert!(new_open(&h), "the dialog stays after the chooser");
    h.get_by_label(&robco_studio::launch::shown_path(&w));
    type_name(&mut h, "PIPES");
    h.get_by_label(&format!(
        "Studio will make {} with PIPES.robco in it.",
        robco_studio::launch::shown_path(&w.join("PIPES"))
    ));
    fake.lock().unwrap().answer = Some(Choice::Cancelled);
    h.get_by_label("Choose").click();
    h.run_steps(4);
    h.get_by_label(&robco_studio::launch::shown_path(&w));
}

#[test]
fn the_place_starts_beside_the_newest_recent_project() {
    let w = work_folder("new-start");
    let p = w.join("OLD");
    std::fs::create_dir_all(&p).unwrap();
    let s = list_of("new-start", &[&p]);
    let c = cache_with_templates("new-start");
    let (mut h, _) = launch_cached(None, &s, &c, None);
    click_new(&mut h);
    h.get_by_label(&robco_studio::launch::shown_path(&w));
}

#[test]
fn tab_walks_the_dialog_in_reading_order_from_the_name() {
    let s = settings("new-tab");
    let c = cache_with_templates("new-tab");
    let w = work_folder("new-tab");
    let (mut h, fake) = launch_cached(None, &s, &c, None);
    click_new(&mut h);
    let focused = |h: &Harness<'static, Studio>, n: &str, r: Role| {
        node_of(h, n, r).is_some_and(|x| x.accesskit_node().is_focused())
    };
    assert!(
        focused(&h, "Name", Role::TextInput),
        "the name has the first focus"
    );
    fake.lock().unwrap().answer = Some(Choice::Chosen(w.to_path_buf()));
    h.get_by_label("Choose").click();
    h.run_steps(4);
    type_name(&mut h, "PIPES");
    let template = format!("Template: {TEMPLATE_ROW}");
    for (n, r) in [
        ("Choose", Role::Button),
        ("Create", Role::Button),
        ("Cancel", Role::Button),
        (template.as_str(), Role::ComboBox),
        ("Name", Role::TextInput),
    ] {
        h.key_press(Key::Tab);
        h.run_steps(2);
        assert!(focused(&h, n, r), "{n}");
    }
}

/// Open the dialog, choose `place` and type `name`.
fn fill_new(h: &mut Harness<'static, Studio>, fake: &Fake, place: &Path, name: &str) {
    if !new_open(h) {
        h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::N);
        h.run_steps(3);
    }
    fake.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .answer = Some(Choice::Chosen(place.to_path_buf()));
    h.get_by_label("Choose").click();
    h.run_steps(4);
    type_name(h, name);
}

#[test]
fn create_writes_the_project_and_opens_it() {
    let s = settings("new-create");
    let c = cache_with_templates("new-create");
    let w = work_folder("new-create");
    let (mut h, fake) = launch_cached(None, &s, &c, None);
    fill_new(&mut h, &fake, &w, "PIPES");
    h.get_by_label("Create").click();
    h.run_steps(4);
    assert!(w.join("PIPES").join("PIPES.robco").is_file());
    assert!(w.join("PIPES").join("src").join("main.c").is_file());
    assert!(!new_open(&h), "the dialog is gone");
    assert!(!h.state().launcher_shown());
    assert_eq!(h.state().title(), "PIPES - RobCo Studio");
    assert_eq!(listed(&s)[0], root(&w.join("PIPES")));
    // Enter in the name field acts as Create.
    let (mut h, fake) = launch_cached(None, &s, &c, None);
    fill_new(&mut h, &fake, &w, "TAPE");
    h.key_press(Key::Enter);
    h.run_steps(4);
    assert!(w.join("TAPE").join("TAPE.robco").is_file());
    assert_eq!(h.state().title(), "TAPE - RobCo Studio");
}

#[test]
fn a_folder_in_the_way_keeps_the_dialog_and_says_why() {
    let s = settings("new-exists");
    let c = cache_with_templates("new-exists");
    let w = work_folder("new-exists");
    std::fs::create_dir_all(w.join("PIPES")).unwrap();
    std::fs::write(w.join("PIPES").join("keep.txt"), "mine").unwrap();
    let (mut h, fake) = launch_cached(None, &s, &c, None);
    fill_new(&mut h, &fake, &w, "PIPES");
    let before = (entries(&w), entries(&w.join("PIPES")));
    h.get_by_label("Create").click();
    h.run_steps(4);
    assert!(new_open(&h), "the dialog stays");
    h.get_by_label("PIPES in the current folder is a folder that is not empty.");
    assert_eq!(h.state().new_project_name(), "PIPES", "the fields stay");
    h.get_by_label(&robco_studio::launch::shown_path(&w));
    assert_eq!((entries(&w), entries(&w.join("PIPES"))), before);
    assert!(h.state().launcher_shown());
}

#[test]
fn a_changed_request_clears_the_error_of_the_last_create() {
    const WHY: &str = "PIPES in the current folder is a folder that is not empty.";
    let s = settings("new-error-clears");
    let c = cache_with_templates("new-error-clears");
    let w = work_folder("new-error-clears");
    let other = work_folder("new-error-clears-other");
    std::fs::create_dir_all(w.join("PIPES")).unwrap();
    std::fs::write(w.join("PIPES").join("keep.txt"), "mine").unwrap();
    let (mut h, fake) = launch_cached(None, &s, &c, None);
    fill_new(&mut h, &fake, &w, "PIPES");
    h.get_by_label("Create").click();
    h.run_steps(4);
    h.get_by_label(WHY);
    // One letter more.
    h.event(Event::Text("2".to_owned()));
    h.run_steps(3);
    assert_eq!(h.state().new_project_name(), "PIPES2");
    assert!(h.query_all_by_label(WHY).next().is_none(), "a new name");
    // The same again, then a new folder from the chooser.
    type_name(&mut h, "PIPES");
    h.get_by_label("Create").click();
    h.run_steps(4);
    h.get_by_label(WHY);
    fake.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .answer = Some(Choice::Chosen(other.to_path_buf()));
    h.get_by_label("Choose").click();
    h.run_steps(4);
    h.get_by_label(&robco_studio::launch::shown_path(&other));
    assert!(h.query_all_by_label(WHY).next().is_none(), "a new folder");
}

#[test]
fn cancel_at_the_question_keeps_the_old_project_and_says_the_new_one_was_made() {
    let a = sample("new-unsaved").unwrap();
    let s = settings("new-unsaved");
    let c = cache_with_templates("new-unsaved");
    let w = work_folder("new-unsaved");
    let (mut h, fake) = launch_cached(Some(&*a), &s, &c, None);
    open_main(&mut h);
    h.state_mut().editor.docs[0].text.insert(0, 'x');
    h.run_steps(2);
    fill_new(&mut h, &fake, &w, "PIPES");
    h.get_by_label("Create").click();
    h.run_steps(3);
    assert!(!new_open(&h));
    h.get_by_label("Cancel").click();
    h.run_steps(3);
    assert!(w.join("PIPES").join("PIPES.robco").is_file());
    assert_eq!(h.state().title(), "SAMPLE - RobCo Studio");
    assert!(h.state().editor.docs[0].text.starts_with('x'));
    assert_eq!(
        h.state().status.1,
        robco_studio::app::made_not_opened(&w.join("PIPES"))
    );
}

#[test]
fn a_failed_save_at_the_question_keeps_the_notice_of_the_made_project() {
    let a = sample("new-save-fails").unwrap();
    let s = settings("new-save-fails");
    let c = cache_with_templates("new-save-fails");
    let w = work_folder("new-save-fails");
    let (mut h, fake) = launch_cached(Some(&*a), &s, &c, None);
    edit_two(&mut h);
    fill_new(&mut h, &fake, &w, "PIPES");
    h.get_by_label("Create").click();
    h.run_steps(3);
    assert!(!new_open(&h));
    h.get_by_label("Save").click();
    h.run_steps(3);
    // The folder goes before the last answer: the gate asks, the write
    // then fails.
    std::fs::remove_dir_all(a.join("src")).unwrap();
    h.get_by_label("Do not save").click();
    h.run_steps(3);
    h.get_by_label("Overwrite").click();
    h.run_steps(3);
    assert!(w.join("PIPES").join("PIPES.robco").is_file());
    assert_eq!(h.state().title(), "SAMPLE - RobCo Studio");
    let made = robco_studio::app::made_not_opened(&w.join("PIPES"));
    let line = &h.state().status.1;
    assert!(line.starts_with(&made), "{line}");
    assert!(line.len() > made.len(), "the line says why: {line}");
}

#[test]
fn a_run_that_holds_its_settings_makes_the_project_and_writes_no_list() {
    let s = settings("new-held");
    let c = cache_with_templates("new-held");
    let w = work_folder("new-held");
    let fake = Fake::default();
    let mut studio = Studio::new(None)
        .with_settings(s.to_path_buf())
        .with_cache(Ok(c.to_path_buf()))
        .with_chooser(Box::new(FakeChooser(fake.clone())));
    studio.hold_settings();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 720.0))
        .build_ui_state(|ui, s: &mut Studio| s.ui(ui), studio);
    h.run_steps(3);
    fill_new(&mut h, &fake, &w, "PIPES");
    h.get_by_label("Create").click();
    h.run_steps(4);
    assert!(w.join("PIPES").join("PIPES.robco").is_file());
    assert_eq!(h.state().title(), "PIPES - RobCo Studio");
    assert!(!s.join("recent.toml").exists());
}

#[test]
fn with_no_templates_package_the_dialog_says_how_to_install_one() {
    let s = settings("new-none");
    let c = settings("new-none-cache");
    let w = work_folder("new-none");
    let (mut h, fake) = launch_cached(None, &s, &c, None);
    fill_new(&mut h, &fake, &w, "PIPES");
    assert!(new_open(&h));
    h.get_by_label(
        "No templates package is installed. This command installs one, then check again:",
    );
    assert!(
        h.query_all_by_value("robco sdk install templates")
            .next()
            .is_some()
    );
    assert_eq!(create_able(&h), Some(false));
    let label = format!("Template: {TEMPLATE_ROW}");
    assert!(node_of(&h, &label, Role::ComboBox).is_none());
    // The person installs the package in a terminal, then checks again.
    install_templates(&c);
    h.get_by_label("Check again").click();
    h.run_steps(3);
    assert!(node_of(&h, &label, Role::ComboBox).is_some());
    assert_eq!(create_able(&h), Some(true));
    assert_eq!(h.state().new_project_name(), "PIPES", "the name stays");
}

#[test]
fn with_no_cache_folder_the_dialog_says_why() {
    let s = settings("new-no-cache");
    let studio = Studio::new(None)
        .with_settings(s.to_path_buf())
        .with_cache(Err("HOME is not set".to_owned()));
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 720.0))
        .build_ui_state(|ui, s: &mut Studio| s.ui(ui), studio);
    h.run_steps(3);
    click_new(&mut h);
    h.get_by_label("Studio has no cache folder: HOME is not set.");
    assert_eq!(create_able(&h), Some(false));
}

/// The last frame asked the window to close and did not take it back.
fn asked_to_close(h: &Harness<'static, Studio>) -> bool {
    let cmds: Vec<&egui::ViewportCommand> = h
        .output()
        .viewport_output
        .values()
        .flat_map(|v| v.commands.iter())
        .collect();
    cmds.contains(&&egui::ViewportCommand::Close)
        && !cmds.contains(&&egui::ViewportCommand::CancelClose)
}

/// Ask the window to close, as its close button does, and draw one frame.
fn close_button(h: &mut Harness<'static, Studio>) {
    if let Some(v) = h.input_mut().viewports.get_mut(&egui::ViewportId::ROOT) {
        v.events.push(egui::ViewportEvent::Close);
    }
    h.step();
}

/// Quit, by its shortcut, and draw one frame.
fn quit(h: &mut Harness<'static, Studio>) {
    h.key_press_modifiers(Modifiers::COMMAND, Key::Q);
    h.step();
}

#[test]
fn quit_and_the_close_button_close_the_dialog_and_the_window() {
    let s = settings("new-quit");
    let c = cache_with_templates("new-quit");
    let w = work_folder("new-quit");
    for close in [quit, close_button] {
        let (mut h, fake) = launch_cached(None, &s, &c, None);
        fill_new(&mut h, &fake, &w, "PIPES");
        let before = (entries(&s), entries(&c), entries(&w));
        close(&mut h);
        assert!(asked_to_close(&h), "the window closes");
        assert!(!new_open(&h), "the dialog is closed");
        assert_eq!((entries(&s), entries(&c), entries(&w)), before);
    }
}

#[test]
fn quit_and_the_close_button_ask_about_edits_with_no_dialog_behind() {
    let s = settings("new-quit-edit");
    let c = cache_with_templates("new-quit-edit");
    for (i, close) in [quit, close_button].into_iter().enumerate() {
        let a = sample(&format!("new-quit-edit-{i}")).unwrap();
        let (mut h, _) = launch_cached(Some(&*a), &s, &c, None);
        open_main(&mut h);
        h.state_mut().editor.docs[0].text.insert(0, 'x');
        h.run_steps(2);
        h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::N);
        h.run_steps(3);
        assert!(new_open(&h));
        close(&mut h);
        assert!(!asked_to_close(&h), "the question comes first");
        h.run_steps(2);
        assert_eq!(h.state().front(), Front::Question);
        assert!(
            h.query_all_by_label("Save src/main.c before closing?")
                .next()
                .is_some()
        );
        assert!(node_of(&h, "Create", Role::Button).is_none(), "no dialog");
        h.get_by_label("Cancel").click();
        h.run_steps(3);
        assert_eq!(h.state().front(), Front::Nothing, "no dialog comes back");
        assert!(node_of(&h, "Create", Role::Button).is_none());
        assert_eq!(h.state().title(), "SAMPLE - RobCo Studio");
        assert!(h.state().editor.docs[0].text.starts_with('x'));
        assert!(!h.state().editor.quit_allowed);
    }
}

#[test]
fn a_long_error_stays_above_the_buttons_inside_the_dialog() {
    let s = settings("new-long");
    // A long cache path makes a long error.
    let c = cache_with_templates(&format!("new-long-{}", "x".repeat(110)));
    let w = work_folder("new-long");
    for height in [720.0, 400.0] {
        let fake = Fake::default();
        let studio = Studio::new(None)
            .with_settings(s.to_path_buf())
            .with_cache(Ok(c.to_path_buf()))
            .with_chooser(Box::new(FakeChooser(fake.clone())));
        let mut h = Harness::builder()
            .with_size(egui::vec2(1280.0, height))
            .build_ui_state(|ui, s: &mut Studio| s.ui(ui), studio);
        h.run_steps(3);
        fill_new(&mut h, &fake, &w, "PIPES");
        // The package breaks after the dialog read it.
        let sdk = c
            .join("packages")
            .join("templates")
            .join("0.1.0")
            .join("sdk.json");
        let kept = std::fs::read(&sdk).unwrap();
        std::fs::remove_file(&sdk).unwrap();
        h.get_by_label("Create").click();
        h.run_steps(4);
        std::fs::write(&sdk, kept).unwrap();
        assert!(new_open(&h));
        let error = h
            .query_all(egui_kittest::kittest::by().label_contains("sdk.json is missing"))
            .next()
            .expect("the error is shown");
        let text = error.accesskit_node().value().unwrap_or_default();
        assert!(text.len() > 200, "{} characters", text.len());
        assert!(text.contains(&robco_studio::launch::shown_path(&c)));
        let error = error.rect();
        let create = node_of(&h, "Create", Role::Button).unwrap().rect();
        let cancel = node_of(&h, "Cancel", Role::Button).unwrap().rect();
        let row = create.union(cancel);
        let dialog = h.state().new_project_rect().expect("the dialog is drawn");
        let window = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, height));
        assert!(!error.intersects(row), "{height}: {error:?} and {row:?}");
        assert!(error.bottom() <= row.top(), "{height}: the error is above");
        assert!(
            dialog.contains_rect(error),
            "{height}: {error:?} in {dialog:?}"
        );
        assert!(dialog.contains_rect(row), "{height}: {row:?} in {dialog:?}");
        assert!(window.contains_rect(dialog), "{height}: {dialog:?}");
    }
}

/// The visible label `label` stands above the control `control` of role
/// `role`, and names it for a screen reader, which keeps its own name.
#[allow(
    clippy::expect_used,
    reason = "a test helper; a failed expect is a failed test"
)]
fn labelled(h: &Harness<'static, Studio>, label: &str, control: &str, role: Role) {
    let l = h
        .query_all(
            egui_kittest::kittest::by()
                .label(label)
                .role(Role::Label)
                .include_labels(),
        )
        .find(|n| n.accesskit_node().value().as_deref() == Some(label))
        .expect(label);
    let c = node_of(h, control, role).expect(control);
    assert!(
        l.rect().bottom() <= c.rect().top() && l.rect().left() <= c.rect().left() + 1.0,
        "{label} above {control}: {:?} {:?}",
        l.rect(),
        c.rect()
    );
    assert!(
        c.accesskit_node()
            .data()
            .labelled_by()
            .contains(&l.accesskit_node().locate().0),
        "{control} is tied to {label}"
    );
}

#[test]
fn the_three_fields_have_visible_labels() {
    let s = settings("new-labels");
    let c = cache_with_templates("new-labels");
    let w = work_folder("new-labels");
    let (mut h, fake) = launch_cached(None, &s, &c, None);
    click_new(&mut h);
    let template = format!("Template: {TEMPLATE_ROW}");
    labelled(&h, "Template", &template, Role::ComboBox);
    labelled(&h, "Name", "Name", Role::TextInput);
    labelled(&h, "Folder", "No folder chosen", Role::Label);
    // The folder line keeps its text, which names a line of text.
    let line = node_of(&h, "No folder chosen", Role::Label).unwrap();
    assert_eq!(
        line.accesskit_node().value().as_deref(),
        Some("No folder chosen")
    );
    fake.lock().unwrap().answer = Some(Choice::Chosen(w.to_path_buf()));
    h.get_by_label("Choose").click();
    h.run_steps(4);
    labelled(
        &h,
        "Folder",
        &robco_studio::launch::shown_path(&w),
        Role::Label,
    );
    // The quiet rule stays under the name.
    let name = node_of(&h, "Name", Role::TextInput).unwrap().rect();
    let rule = h
        .get_by_label("1 to 8 characters: A to Z, 0 to 9, _ and -")
        .rect();
    let folder = h
        .query_all(
            egui_kittest::kittest::by()
                .label("Folder")
                .role(Role::Label)
                .include_labels(),
        )
        .find(|n| n.accesskit_node().value().as_deref() == Some("Folder"))
        .unwrap()
        .rect();
    assert!(name.bottom() <= rule.top() && rule.bottom() <= folder.top());
    // With no templates package, the message stands under "Template".
    let empty = settings("new-labels-empty");
    let (mut h, _) = launch_cached(None, &s, &empty, None);
    click_new(&mut h);
    labelled(&h, "Template", NO_TEMPLATES_TEXT, Role::Label);
}
