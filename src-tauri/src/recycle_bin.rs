//! Moves a folder to the Windows Recycle Bin.

use std::path::{Path, PathBuf};
use std::thread;

use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::UI::Shell::{
    FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOF_WANTNUKEWARNING,
    FileOperation, IFileOperation, IShellItem, SHCreateItemFromParsingName,
};
use windows::core::HSTRING;

/// On a drive without a Recycle Bin, Windows itself first asks whether to delete for good.
pub fn recycle(folder: &Path) -> Result<(), String> {
    // This also turns Ludusavi's forward slashes around, which Windows insists on here.
    let path: PathBuf = folder.components().collect();
    // Windows needs some setup for this, which is per thread. So use a new thread.
    let result = thread::spawn(move || unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let result = move_to_bin(&path);
        CoUninitialize();
        result
    });
    match result.join() {
        Ok(Ok(())) if !folder.exists() => Ok(()),
        Ok(Err(e)) => Err(format!("Windows couldn't delete {}: {e}", folder.display())),
        _ => Err(format!("{} is still there.", folder.display())),
    }
}

// `unsafe` marks calls into Windows itself, which Rust can't check for mistakes.
unsafe fn move_to_bin(path: &Path) -> windows::core::Result<()> {
    unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(path), None)?;
        let work: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        work.SetOperationFlags(
            FOF_ALLOWUNDO // This is what makes it use the Recycle Bin.
                | FOF_NOCONFIRMATION
                | FOF_NOERRORUI
                | FOF_SILENT
                | FOF_WANTNUKEWARNING,
        )?;
        work.DeleteItem(&item, None)?;
        work.PerformOperations()
    }
}
