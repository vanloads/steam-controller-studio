//! Win32: exe icons and version-info names (only for exes in the library).

use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDIBits, GetObjectW, HGDIOBJ,
};
use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows::Win32::UI::Shell::SHDefExtractIconW;
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};
use windows::core::HSTRING;

/// The exe's first icon as RGBA (size × size), or None.
pub fn icon_rgba(exe: &str, size: u32) -> Option<(u32, u32, Vec<u8>)> {
    unsafe {
        let mut large = HICON::default();
        SHDefExtractIconW(&HSTRING::from(exe), 0, 0, Some(&mut large), None, size & 0xFFFF).ok().ok()?;
        if large.is_invalid() {
            return None;
        }
        let mut info = ICONINFO::default();
        let got = GetIconInfo(large, &mut info).is_ok();
        let mut out = None;
        if got && !info.hbmColor.is_invalid() {
            let mut bm = BITMAP::default();
            GetObjectW(HGDIOBJ(info.hbmColor.0), std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut _));
            let (w, h) = (bm.bmWidth.max(0) as u32, bm.bmHeight.max(0) as u32);
            if w > 0 && h > 0 && w <= 256 && h <= 256 {
                let header = BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w as i32,
                    biHeight: -(h as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                };
                let mut bi = BITMAPINFO { bmiHeader: header, ..Default::default() };
                let mut buf = vec![0u8; (w * h * 4) as usize];
                let dc = CreateCompatibleDC(None);
                let lines = GetDIBits(dc, info.hbmColor, 0, h, Some(buf.as_mut_ptr() as *mut _), &mut bi, DIB_RGB_COLORS);
                let _ = DeleteDC(dc);
                if lines > 0 {
                    // BGRA -> RGBA; old icons without alpha get full opacity.
                    let no_alpha = buf.chunks(4).all(|p| p[3] == 0);
                    for p in buf.chunks_mut(4) {
                        p.swap(0, 2);
                        if no_alpha {
                            p[3] = 255;
                        }
                    }
                    out = Some((w, h, buf));
                }
            }
        }
        if got {
            let _ = DeleteObject(HGDIOBJ(info.hbmColor.0));
            let _ = DeleteObject(HGDIOBJ(info.hbmMask.0));
        }
        let _ = DestroyIcon(large);
        out
    }
}

/// The file version's first two numbers (e.g. Unity's `UnityPlayer.dll`: 6000.3), or None.
pub fn file_version(path: &str) -> Option<(u32, u32)> {
    use windows::Win32::Storage::FileSystem::VS_FIXEDFILEINFO;
    unsafe {
        let path = HSTRING::from(path);
        let size = GetFileVersionInfoSizeW(&path, None);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(&path, None, size, data.as_mut_ptr() as *mut _).ok()?;
        let mut ptr: *mut core::ffi::c_void = std::ptr::null_mut();
        let mut len = 0u32;
        if !VerQueryValueW(data.as_ptr() as *const _, &HSTRING::from("\\"), &mut ptr, &mut len).as_bool()
            || ptr.is_null()
            || (len as usize) < std::mem::size_of::<VS_FIXEDFILEINFO>()
        {
            return None;
        }
        let info = std::ptr::read_unaligned(ptr as *const VS_FIXEDFILEINFO);
        Some((info.dwFileVersionMS >> 16, info.dwFileVersionMS & 0xFFFF))
    }
}

/// ProductName, else FileDescription, from the exe's version info.
pub fn product_name(exe: &str) -> Option<String> {
    unsafe {
        let path = HSTRING::from(exe);
        let size = GetFileVersionInfoSizeW(&path, None);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(&path, None, size, data.as_mut_ptr() as *mut _).ok()?;
        let mut ptr: *mut core::ffi::c_void = std::ptr::null_mut();
        let mut len = 0u32;
        let lang = if VerQueryValueW(data.as_ptr() as *const _, &HSTRING::from(r"\VarFileInfo\Translation"), &mut ptr, &mut len).as_bool() && len >= 4 {
            let t = std::slice::from_raw_parts(ptr as *const u16, 2);
            format!("{:04x}{:04x}", t[0], t[1])
        } else {
            "040904b0".into()
        };
        for key in ["ProductName", "FileDescription"] {
            let q = HSTRING::from(format!(r"\StringFileInfo\{lang}\{key}"));
            if VerQueryValueW(data.as_ptr() as *const _, &q, &mut ptr, &mut len).as_bool() && len > 1 {
                let s = String::from_utf16_lossy(std::slice::from_raw_parts(ptr as *const u16, len as usize - 1)).trim().to_owned();
                if !s.is_empty() {
                    return Some(s);
                }
            }
        }
        None
    }
}
