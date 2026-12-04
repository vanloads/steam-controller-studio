//! Linux: no icon or product-name reader. Native programs carry neither, and reading them
//! from a Proton game's `.exe` would mean a PE resource parser; the Games page shows its
//! usual placeholder and the folder name instead.

pub fn icon_rgba(_exe: &str, _size: u32) -> Option<(u32, u32, Vec<u8>)> {
    None
}

pub fn file_version(_path: &str) -> Option<(u32, u32)> {
    None
}

pub fn product_name(_exe: &str) -> Option<String> {
    None
}
