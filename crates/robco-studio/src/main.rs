// SPDX-License-Identifier: GPL-3.0-or-later

//! `robco-studio [--theme NAME] [FOLDER | NAME.robco]` opens the Studio
//! window, on FOLDER as the project when one is given, or on the folder
//! that holds the manifest NAME.robco, with the theme NAME, a theme
//! that ships or one of the person's own, in any case. With a theme asked
//! for, it writes no file of the settings folder in the run, the recent
//! list included. `robco-studio --version` prints the version.
#![forbid(unsafe_code)]

use robco_studio::Studio;
use robco_studio::screen::{self, Adapter};
use robco_studio::theme;
use std::ffi::OsString;
use std::path::PathBuf;

const USAGE: &str = "usage: robco-studio [--theme NAME] [FOLDER | NAME.robco]";

/// What the command line asks for.
#[derive(Debug, PartialEq)]
enum Args {
    /// Print the version.
    Version,
    /// Open the window.
    Open {
        /// The project's folder.
        folder: Option<PathBuf>,
        /// The theme's name, as typed.
        theme: Option<String>,
    },
}

/// Read the arguments, the program's name left out. An error is the
/// message to print, usage line included.
fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Args, String> {
    let mut args = args.into_iter();
    let mut folder = None;
    let mut asked = None;
    while let Some(a) = args.next() {
        if a == "--version" {
            return Ok(Args::Version);
        }
        if a == "--theme" {
            match args.next().and_then(|n| n.into_string().ok()) {
                Some(n) => asked = Some(n),
                None => return Err(format!("robco-studio: --theme takes a name\n{USAGE}")),
            }
        } else if folder.is_none() {
            folder = Some(PathBuf::from(a));
        } else {
            return Err(format!("robco-studio: one project at most\n{USAGE}"));
        }
    }
    Ok(Args::Open {
        folder,
        theme: asked,
    })
}

/// The place of the theme named `name` in `studio`'s list. The error is
/// the message to print, usage line included.
fn find(studio: &Studio, name: &str) -> Result<usize, String> {
    studio
        .theme_index(name)
        .ok_or_else(|| format!("robco-studio: no theme is named {name}\n{USAGE}"))
}

/// The window's state before it opens: the project at `folder`, the
/// settings folder `dir`, the place of the theme `asked`, and the cache
/// folder or why there is none. A theme asked for holds the settings. The
/// error is the message to print.
fn start(
    folder: Option<&std::path::Path>,
    dir: Option<PathBuf>,
    asked: Option<&str>,
    cache: Result<PathBuf, String>,
) -> Result<(Studio, Option<usize>), String> {
    let mut studio = Studio::new(folder).with_cache(cache);
    if let Some(dir) = dir {
        studio = studio.with_settings(dir);
    }
    let asked = asked.map(|n| find(&studio, n)).transpose()?;
    if asked.is_some() {
        studio.hold_settings();
    }
    Ok((studio, asked))
}

fn main() -> std::process::ExitCode {
    let (folder, asked) = match parse(std::env::args_os().skip(1)) {
        Ok(Args::Version) => {
            println!("robco-studio {}", studio_core::VERSION);
            return std::process::ExitCode::SUCCESS;
        }
        Ok(Args::Open { folder, theme }) => (folder, theme),
        Err(e) => {
            eprintln!("{e}");
            return std::process::ExitCode::FAILURE;
        }
    };
    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_inner_size(theme::size::WINDOW)
        .with_min_inner_size(theme::size::WINDOW)
        .with_title("RobCo Studio");
    if let Some(icon) = robco_studio::art::app_icon(theme::size::APP_ICON) {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    let dir = match robco_studio::store::folder(|n| std::env::var_os(n)) {
        Ok(dir) => Some(dir),
        Err(e) => {
            eprintln!("robco-studio: no settings folder, nothing is kept: {e}");
            None
        }
    };
    // The cache folder, for File, New project. Without one the window
    // still opens, and the dialog says why it cannot make a project.
    let cache = studio_core::cache::folder(|n| std::env::var_os(n));
    let (studio, asked) = match start(folder.as_deref(), dir, asked.as_deref(), cache) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            return std::process::ExitCode::FAILURE;
        }
    };
    let start = Box::new(
        |cc: &eframe::CreationContext<'_>| -> Result<Box<dyn eframe::App>, _> {
            let mut studio = studio;
            let rs = cc.wgpu_render_state.as_ref();
            let adapter = rs.map_or(Adapter::Unknown, |rs| {
                Adapter::of(rs.adapter.get_info().device_type)
            });
            // The pass is made only where it can run.
            let gpu = rs.filter(|_| adapter == Adapter::Hardware);
            let reduce = screen::system_reduce_motion();
            studio.start_screen(&cc.egui_ctx, adapter, gpu, reduce, asked);
            Ok(Box::new(Window::new(studio, &cc.egui_ctx)))
        },
    );
    match eframe::run_native("RobCo Studio", options, start) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("robco-studio: the window did not open: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}

/// The window, with the native menu bar where the system has one.
struct Window {
    studio: Studio,
    #[cfg(target_os = "macos")]
    _menu: Option<robco_studio::native_menu::NativeMenu>,
}

impl Window {
    #[cfg(target_os = "macos")]
    fn new(mut studio: Studio, ctx: &eframe::egui::Context) -> Self {
        let menu = match robco_studio::native_menu::NativeMenu::install(ctx.clone(), &studio) {
            Ok(m) => {
                studio.menu_row = false;
                Some(m)
            }
            Err(e) => {
                eprintln!("robco-studio: no menu bar, the menus stay in the window: {e}");
                None
            }
        };
        Self {
            studio,
            _menu: menu,
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn new(studio: Studio, _ctx: &eframe::egui::Context) -> Self {
        Self { studio }
    }
}

impl eframe::App for Window {
    fn ui(&mut self, ui: &mut eframe::egui::Ui, _frame: &mut eframe::Frame) {
        #[cfg(target_os = "macos")]
        if let Some(m) = &self._menu {
            self.studio.pending.extend(m.take_commands());
        }
        self.studio.ui(ui);
        #[cfg(target_os = "macos")]
        if let Some(m) = &mut self._menu {
            m.sync(&self.studio);
        }
    }

    fn on_exit(&mut self) {
        self.studio.save_settings();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> Result<Args, String> {
        parse(a.iter().map(OsString::from))
    }

    fn open(folder: Option<&str>, theme: Option<&str>) -> Result<Args, String> {
        Ok(Args::Open {
            folder: folder.map(PathBuf::from),
            theme: theme.map(String::from),
        })
    }

    #[test]
    fn the_usage_line() {
        assert_eq!(
            USAGE,
            "usage: robco-studio [--theme NAME] [FOLDER | NAME.robco]"
        );
        let e = args(&["a", "b"]).unwrap_err();
        assert!(e.ends_with(USAGE), "{e}");
        assert_eq!(args(&["--version"]), Ok(Args::Version));
        assert_eq!(args(&[]), open(None, None));
    }

    #[test]
    fn a_shipped_name_in_any_case() {
        assert_eq!(
            args(&["--theme", "Arcade", "pipes"]),
            open(Some("pipes"), Some("Arcade"))
        );
        let s = Studio::new(None);
        assert_eq!(find(&s, "Arcade"), Ok(4));
        assert_eq!(find(&s, "FLAT"), Ok(5));
    }

    /// A theme of the person's own, from a settings folder made for the
    /// test and removed after it.
    #[test]
    fn a_persons_theme() {
        /// Removes the folder when dropped, so a failing test cleans up too.
        struct Gone(std::path::PathBuf);
        impl Drop for Gone {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let g = Gone(std::env::temp_dir().join(format!(
            "robco-studio-main-a-persons-theme-{}",
            std::process::id()
        )));
        let d = &g.0;
        let _ = std::fs::remove_dir_all(d);
        let themes = d.join(robco_studio::store::THEMES);
        std::fs::create_dir_all(&themes).unwrap();
        std::fs::write(
            themes.join("ember.toml"),
            "version = 1\nname = \"Ember\"\nbase = \"#ff7a1a\"\n",
        )
        .unwrap();
        let s = Studio::new(None).with_settings(d.clone());
        assert_eq!(find(&s, "ember"), Ok(6));
    }

    /// A folder made for the test, removed when dropped.
    struct Gone(std::path::PathBuf);
    impl Drop for Gone {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A project folder and a settings folder whose list holds one
    /// made-up path, both made for the test.
    fn folders(tag: &str) -> (Gone, Gone, Vec<u8>) {
        let base =
            std::env::temp_dir().join(format!("robco-studio-main-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let p = Gone(base.join("project"));
        std::fs::create_dir_all(&p.0).unwrap();
        std::fs::write(
            p.0.join("PIPES.robco"),
            "format = 1\n\n[project]\nname = \"PIPES\"\nversion = \"1.0.0\"\nkind = \"holotape\"\nsubtype = \"game\"\n\n[target]\nplatform = \"pipos\"\nabi = \"1.3\"\n",
        )
        .unwrap();
        let s = Gone(base);
        let mut r = robco_studio::recent::Recent::default();
        r.opened(&s.0.join("made-up"), 1).unwrap();
        r.write(&s.0).unwrap();
        let bytes = std::fs::read(s.0.join(robco_studio::recent::RECENT)).unwrap();
        (p, s, bytes)
    }

    #[test]
    fn a_name_that_is_no_theme_leaves_the_list() {
        let (p, s, before) = folders("no-theme");
        let e = start(
            Some(&p.0),
            Some(s.0.clone()),
            Some("nope"),
            Err(String::new()),
        )
        .err();
        assert_eq!(
            e,
            Some(format!("robco-studio: no theme is named nope\n{USAGE}"))
        );
        let now = std::fs::read(s.0.join(robco_studio::recent::RECENT)).unwrap();
        assert_eq!(now, before);
    }

    #[test]
    fn a_theme_start_holds_the_list() {
        let (p, s, before) = folders("theme-start");
        let (studio, asked) = start(
            Some(&p.0),
            Some(s.0.clone()),
            Some("Arcade"),
            Err(String::new()),
        )
        .unwrap();
        assert_eq!(asked, Some(4));
        let mut h =
            egui_kittest::Harness::builder().build_ui_state(|ui, s: &mut Studio| s.ui(ui), studio);
        h.run_steps(3);
        assert!(!h.state().launcher_shown());
        let now = std::fs::read(s.0.join(robco_studio::recent::RECENT)).unwrap();
        assert_eq!(now, before);
    }

    #[test]
    fn a_start_without_a_theme_writes_the_list() {
        let (p, s, before) = folders("plain-start");
        let (studio, asked) =
            start(Some(&p.0), Some(s.0.clone()), None, Err(String::new())).unwrap();
        assert_eq!(asked, None);
        let mut h =
            egui_kittest::Harness::builder().build_ui_state(|ui, s: &mut Studio| s.ui(ui), studio);
        h.run_steps(3);
        let now = std::fs::read(s.0.join(robco_studio::recent::RECENT)).unwrap();
        assert_ne!(now, before);
        assert_eq!(h.state().recent().entries().len(), 2);
    }

    #[test]
    fn the_cache_folder_reaches_the_window() {
        let dir = std::env::temp_dir().join("robco-studio-main-made-up-cache");
        let (studio, _) = start(None, None, None, Ok(dir.clone())).unwrap();
        assert_eq!(studio.cache_folder(), Ok(dir.as_path()));
        let (studio, _) = start(None, None, None, Err("no home".to_owned())).unwrap();
        assert_eq!(studio.cache_folder(), Err("no home"));
        // A window made without one says so.
        assert!(Studio::new(None).cache_folder().is_err());
    }

    #[test]
    fn a_missing_name_fails_with_the_usage_line() {
        assert_eq!(
            args(&["--theme"]).unwrap_err(),
            format!("robco-studio: --theme takes a name\n{USAGE}")
        );
        assert_eq!(
            find(&Studio::new(None), "ember"),
            Err(format!("robco-studio: no theme is named ember\n{USAGE}"))
        );
    }
}
