// No console window behind the editor in release builds.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::path::PathBuf;

fn main() -> eframe::Result {
    // Wren runs copies of itself to look inside each plugin file and to run
    // each plugin.
    if let Some(code) = ld_vst::run_child_if_asked(std::env::args_os().skip(1)) {
        std::process::exit(code);
    }
    // Not beside the projects, so that their folders can be renamed in Windows.
    ld_app::on_disk::keep_marks_with_settings();
    // A copy of Wren also finishes an update, once the program has closed.
    if let Some(code) = ld_app::install::finish_if_asked(std::env::args_os().skip(1)) {
        std::process::exit(code);
    }
    // The first argument that is not an option is a project to open, which is
    // how Windows passes a double-clicked file.
    let project = std::env::args_os()
        .nth(1)
        .filter(|a| !a.to_string_lossy().starts_with("--"))
        .map(PathBuf::from);
    ld_app::ui::run(project)
}
