//! Start with Windows: the HKCU Run value [`RUN_VALUE`]. The registry is the truth (nothing is
//! cached); `set(None)` removes the value.

use super::*;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW};
use windows::core::HSTRING;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

pub fn get() -> Option<String> {
    let mut buf = vec![0u16; 2048];
    let mut len = (buf.len() * 2) as u32;
    // SAFETY: buf is len bytes long; RegGetValueW null-terminates REG_SZ.
    let r = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(RUN_KEY), &HSTRING::from(RUN_VALUE), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut len))
    };
    if r != ERROR_SUCCESS {
        return None;
    }
    let n = (len as usize / 2).saturating_sub(1);
    Some(String::from_utf16_lossy(&buf[..n.min(buf.len())]))
}

pub fn set(value: Option<&str>) -> anyhow::Result<()> {
    let r = match value {
        Some(v) => {
            let w: Vec<u16> = v.encode_utf16().chain([0]).collect();
            // SAFETY: w is a null-terminated UTF-16 string of w.len()*2 bytes.
            unsafe {
                RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(RUN_KEY), &HSTRING::from(RUN_VALUE), REG_SZ.0, Some(w.as_ptr().cast()), (w.len() * 2) as u32)
            }
        }
        None => {
            let r = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(RUN_KEY), &HSTRING::from(RUN_VALUE)) };
            // Already gone is fine.
            if r == windows::Win32::Foundation::ERROR_FILE_NOT_FOUND { ERROR_SUCCESS } else { r }
        }
    };
    if r != ERROR_SUCCESS {
        anyhow::bail!("Windows refused to change the start-up entry (error {})", r.0);
    }
    Ok(())
}
