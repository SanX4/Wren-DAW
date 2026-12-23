//! Sending files to the Recycle Bin, so that what Wren clears away can be put
//! back. Wren deletes nothing for good.

use std::path::{Path, PathBuf};

/// Whether files on the drive that holds `path` can go to the Recycle Bin.
/// Some drives, such as many USB sticks and network drives, have none: there
/// Windows would delete a file for good.
#[cfg(windows)]
pub fn has_recycle_bin(path: &Path) -> bool {
    use windows::Win32::UI::Shell::{SHQUERYRBINFO, SHQueryRecycleBinW};
    use windows::core::PCWSTR;
    let Some(root) = std::path::absolute(path).ok().and_then(|p| p.ancestors().last().map(Path::to_path_buf)) else {
        return false;
    };
    let wide = wide(&root);
    let mut info = SHQUERYRBINFO { cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
    // SAFETY: `wide` ends in a zero and outlives the call; `info` has its size
    // set as the call needs.
    unsafe { SHQueryRecycleBinW(PCWSTR(wide.as_ptr()), &mut info) }.is_ok()
}

#[cfg(not(windows))]
pub fn has_recycle_bin(_: &Path) -> bool {
    false
}

/// Moves `files` to the Recycle Bin, with Windows' own progress. Should Windows
/// find one that cannot go there after all (too big, say), it asks before
/// deleting that one for good. Returns the files still there afterwards, or
/// why nothing could be done.
#[cfg(windows)]
pub fn to_recycle_bin(files: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
    use windows::Win32::UI::Shell::{
        FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_SILENT, FOF_WANTNUKEWARNING, SHFILEOPSTRUCTW, SHFileOperationW,
    };
    use windows::core::PCWSTR;
    if files.is_empty() {
        return Ok(Vec::new());
    }
    // Full paths, each ending in a zero, and one more zero at the end.
    let mut from: Vec<u16> = Vec::new();
    for file in files {
        let full = std::path::absolute(file).map_err(|e| e.to_string())?;
        from.extend(wide(&full));
    }
    from.push(0);
    let flags = FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING | FOF_SILENT;
    let mut operation = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: PCWSTR(from.as_ptr()),
        fFlags: flags.0 as u16,
        ..Default::default()
    };
    // SAFETY: `from` is a list of zero-ended paths ending in another zero, and
    // outlives the call.
    let result = unsafe { SHFileOperationW(&mut operation) };
    let left: Vec<PathBuf> = files.iter().filter(|f| f.exists()).cloned().collect();
    if result != 0 && left.len() == files.len() {
        return Err(format!("Windows could not move them (error {result:#x})."));
    }
    Ok(left)
}

#[cfg(not(windows))]
pub fn to_recycle_bin(_: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
    Err("There is no Recycle Bin to use here.".to_string())
}

#[cfg(windows)]
fn wide(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn the_system_drive_has_a_recycle_bin() {
        let system = std::env::var_os("SystemDrive").map_or_else(|| PathBuf::from("C:\\"), |d| PathBuf::from(d).join("\\"));
        assert!(has_recycle_bin(&system));
    }
}
