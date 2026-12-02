//! Windows' own folder / program / JSON file dialog.

use super::Pick;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, FileOpenDialog,
    FileSaveDialog, IFileDialog, IFileOpenDialog, IFileSaveDialog, SIGDN_FILESYSPATH,
};
use windows::core::{HSTRING, Interface, w};

/// Shows Windows' standard Open / Save dialog and returns the chosen path (None if
/// cancelled). Blocks; run it on its own thread. `owner` = window handle (0 = none).
pub fn pick(kind: &Pick, owner: isize) -> Option<String> {
    unsafe {
        let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let r = (|| -> windows::core::Result<String> {
            let d: IFileDialog = match kind {
                Pick::SaveJson(_) => CoCreateInstance::<_, IFileSaveDialog>(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?.cast()?,
                _ => CoCreateInstance::<_, IFileOpenDialog>(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?.cast()?,
            };
            let mut opts = d.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST;
            let json = [COMDLG_FILTERSPEC { pszName: w!("Studio preset (*.json)"), pszSpec: w!("*.json") }];
            let title = match kind {
                Pick::Folder => {
                    opts |= FOS_PICKFOLDERS;
                    "Choose a folder your games are installed in"
                }
                Pick::Exe => {
                    opts |= FOS_FILEMUSTEXIST;
                    d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: w!("Programs (*.exe)"), pszSpec: w!("*.exe") }])?;
                    "Choose a game's program (.exe)"
                }
                Pick::OpenJson => {
                    opts |= FOS_FILEMUSTEXIST;
                    d.SetFileTypes(&json)?;
                    "Import a preset"
                }
                Pick::SaveJson(name) => {
                    opts |= FOS_OVERWRITEPROMPT;
                    d.SetFileTypes(&json)?;
                    d.SetDefaultExtension(w!("json"))?;
                    d.SetFileName(&HSTRING::from(name.as_str()))?;
                    "Export the preset"
                }
            };
            d.SetOptions(opts)?;
            d.SetTitle(&HSTRING::from(title))?;
            let owner = (owner != 0).then_some(HWND(owner as *mut _));
            d.Show(owner)?;
            let item = d.GetResult()?;
            let p = item.GetDisplayName(SIGDN_FILESYSPATH)?;
            let s = p.to_string().unwrap_or_default();
            CoTaskMemFree(Some(p.0 as *const _));
            Ok(s)
        })();
        if init {
            CoUninitialize();
        }
        r.ok().filter(|s| !s.is_empty())
    }
}
