//! Runs plugins for the tests the way `wren.exe` does for the editor: as a
//! scanner or a plugin's helper process.

fn main() {
    std::process::exit(ld_vst::run_child_if_asked(std::env::args_os().skip(1)).unwrap_or(2));
}
