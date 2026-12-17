//! Lists the running programs with their window titles and icons, to choose one from.

use std::collections::BTreeMap;
use std::env;
use std::ffi::c_void;
use std::path::{Path, PathBuf};

use base64::prelude::{BASE64_STANDARD, Engine};
use serde::Serialize;
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::Graphics::Gdi::{
    BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits,
    GetObjectW, HBITMAP, ReleaseDC,
};
use windows::Win32::UI::Shell::ExtractIconExW;
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, EnumWindows, GetIconInfo, GetWindowTextW, GetWindowThreadProcessId, HICON,
    ICONINFO, IsWindowVisible,
};
use windows::core::{BOOL, HSTRING};

use crate::custom_games::contains;
use crate::ludusavi::Ludusavi;
use crate::running_games::{GameMatcher, Programs};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunningProgram {
    path: PathBuf,
    /// Such as "game.exe".
    name: String,
    /// The title of its window, if it has one.
    title: Option<String>,
    /// An image address that `<img>` can show.
    icon: Option<String>,
    /// The game it seems to belong to, if there is exactly one.
    game: Option<String>,
}

impl Ludusavi {
    /// The running programs, with the game each one seems to belong to.
    pub fn running_programs(&self) -> Result<Vec<RunningProgram>, String> {
        let mut programs = running_programs()?;
        let settings = self.settings()?;
        let matcher = GameMatcher {
            folders: &self.last_game_folders(),
            library: &self.games_with_saves(),
            programs: &settings.programs,
            found: &self.found_programs(),
        };
        for program in &mut programs {
            let mut games = matcher.games(std::slice::from_ref(&program.path));
            if games.len() == 1 {
                program.game = games.pop_first();
            }
        }
        Ok(programs)
    }
}

/// Programs with a window come first. Windows' own programs and SaveShip are left out.
fn running_programs() -> Result<Vec<RunningProgram>, String> {
    let titles = window_titles();
    let windows_folder = PathBuf::from(env::var_os("SystemRoot").unwrap_or_default());
    let own_folder = env::current_exe().unwrap_or_default();
    let own_folder = own_folder.parent().unwrap_or(Path::new(""));

    // A program can run several times, so use its path as the key to list it once.
    let mut programs: BTreeMap<String, RunningProgram> = BTreeMap::new();
    for (id, path) in Programs::new()?.with_ids() {
        if contains(&windows_folder, &path) || contains(own_folder, &path) {
            continue;
        }
        let key = path.to_string_lossy().to_lowercase();
        let program = programs.entry(key).or_insert_with(|| RunningProgram {
            name: path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into(),
            icon: icon(&path),
            title: None,
            game: None,
            path,
        });
        if program.title.is_none() {
            program.title = titles.get(&id).cloned();
        }
    }
    let mut programs: Vec<RunningProgram> = programs.into_values().collect();
    programs.sort_by_key(|program| (program.title.is_none(), program.name.to_lowercase()));
    Ok(programs)
}

// `unsafe` marks calls into Windows itself, which Rust can't check for mistakes.

/// The title of each program's frontmost window, by process ID.
fn window_titles() -> BTreeMap<u32, String> {
    /// Windows calls this once for every window, from front to back.
    unsafe extern "system" fn visit(window: HWND, titles: LPARAM) -> BOOL {
        // This is the map from below. Windows only passes its address along.
        let titles = unsafe { &mut *(titles.0 as *mut BTreeMap<u32, String>) };
        let mut text = [0u16; 256];
        let mut id = 0;
        let length = unsafe {
            GetWindowThreadProcessId(window, Some(&mut id));
            if IsWindowVisible(window).as_bool() {
                GetWindowTextW(window, &mut text)
            } else {
                0
            }
        };
        if length > 0 {
            let title = String::from_utf16_lossy(&text[..length as usize]);
            titles.entry(id).or_insert(title);
        }
        true.into() // Go on with the next window.
    }

    let mut titles = BTreeMap::new();
    let address = LPARAM(&raw mut titles as isize);
    // Without titles the list is still useful, so ignore an error.
    let _ = unsafe { EnumWindows(Some(visit), address) };
    titles
}

/// Reads a program's icon and turns it into a PNG image.
fn icon(program: &Path) -> Option<String> {
    let path = HSTRING::from(program);
    let mut icon = HICON::default();
    let (width, height, pixels) = unsafe {
        ExtractIconExW(&path, 0, Some(&mut icon), None, 1);
        if icon.is_invalid() {
            return None;
        }
        let mut parts = ICONINFO::default();
        let image = GetIconInfo(icon, &mut parts).ok().and_then(|()| {
            let image = read_pixels(parts.hbmColor);
            // These are copies made for us, so clean them up.
            let _ = DeleteObject(parts.hbmColor.into());
            let _ = DeleteObject(parts.hbmMask.into());
            image
        });
        let _ = DestroyIcon(icon);
        image?
    };

    let mut image = Vec::new();
    let mut encoder = png::Encoder::new(&mut image, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(&pixels).ok()?;
    writer.finish().ok()?;
    let text = BASE64_STANDARD.encode(image);
    Some(format!("data:image/png;base64,{text}"))
}

/// Returns the width, the height, and four bytes for each pixel: red, green, blue, alpha.
unsafe fn read_pixels(bitmap: HBITMAP) -> Option<(u32, u32, Vec<u8>)> {
    let mut size = BITMAP::default();
    let bytes = size_of::<BITMAP>() as i32;
    let address: *mut c_void = (&raw mut size).cast();
    if unsafe { GetObjectW(bitmap.into(), bytes, Some(address)) } == 0 {
        return None; // Old black and white icons don't have this part.
    }
    let mut format = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size.bmWidth,
            biHeight: -size.bmHeight, // Negative means from top to bottom.
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    let (width, height) = (size.bmWidth as u32, size.bmHeight as u32);
    let mut pixels = vec![0u8; width as usize * height as usize * 4];
    let lines = unsafe {
        let screen = GetDC(None);
        let address = Some(pixels.as_mut_ptr().cast());
        let lines = GetDIBits(
            screen,
            bitmap,
            0,
            height,
            address,
            &mut format,
            DIB_RGB_COLORS,
        );
        ReleaseDC(None, screen);
        lines
    };
    if lines == 0 {
        return None;
    }
    // Icons without transparency have 0 everywhere, which would make them invisible.
    let solid = pixels.iter().skip(3).step_by(4).all(|alpha| *alpha == 0);
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2); // Windows has blue first.
        if solid {
            pixel[3] = 255;
        }
    }
    Some((width, height, pixels))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_an_icon() {
        let windows = PathBuf::from(env::var_os("SystemRoot").unwrap());
        let image = icon(&windows.join("explorer.exe")).unwrap();
        // Every PNG starts with the same bytes.
        assert!(image.starts_with("data:image/png;base64,iVBORw0KGgo"));
        assert!(icon(&windows.join("win.ini")).is_none());
    }

    #[test]
    fn leaves_out_windows_itself() {
        let programs = running_programs().unwrap();
        let in_windows = |program: &RunningProgram| {
            let path = program.path.to_string_lossy().to_lowercase();
            path.starts_with(r"c:\windows\")
        };
        assert!(!programs.iter().any(in_windows));
    }
}
