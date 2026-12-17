//! How save locations are written. SaveShip uses Ludusavi's format, for example
//! `<winDocuments>/My Games/Quest/*.sav` or `HKEY_CURRENT_USER/Software/Quest`.

use std::path::{Path, PathBuf};

use crate::custom_games::contains;
use crate::save_folders::is_shared;

/// Only Ludusavi can tell where these are, because it depends on the game or the platform.
const DECIDED_BY_LUDUSAVI: [&str; 6] = [
    "<root>",
    "<base>",
    "<game>",
    "<storeUserId>",
    "<storeGameId>",
    "<osUserName>",
];

/// The folders that have a name of their own in Ludusavi's format.
fn named_folders() -> Vec<(&'static str, PathBuf)> {
    let variable = |name| std::env::var_os(name).map(PathBuf::from);
    let home = dirs::home_dir();
    let local_low = home.as_ref().map(|home| home.join("AppData\\LocalLow"));
    [
        ("<home>", home),
        ("<winAppData>", dirs::data_dir()),
        ("<winLocalAppData>", dirs::data_local_dir()),
        ("<winLocalAppDataLow>", local_low),
        ("<winDocuments>", dirs::document_dir()),
        ("<winPublic>", dirs::public_dir()),
        ("<winProgramData>", variable("PROGRAMDATA")),
        ("<winDir>", variable("WINDIR")),
    ]
    .into_iter()
    .filter_map(|(name, folder)| Some((name, folder?)))
    .collect()
}

pub fn is_registry_key(location: &str) -> bool {
    location.to_uppercase().starts_with("HKEY_")
}

/// Turns what the user typed or chose into Ludusavi's format.
pub fn from_user(text: &str) -> String {
    // Windows puts quotes around a path when you use "Copy as path", and its Registry
    // Editor puts "Computer" in front of a key.
    let text = text.trim().trim_matches('"').trim();
    let text = text.strip_prefix("Computer\\").unwrap_or(text);
    let path = Path::new(text);
    if path.is_absolute() && path.exists() {
        escape(path)
    } else {
        text.replace('\\', "/").trim_end_matches('/').to_string()
    }
}

/// The other way around: how a location is shown. `from_user` turns it back.
pub fn to_user(location: &str) -> String {
    let path = unescape(location).replace('/', "\\");
    let has_wildcards = location.contains(['<', '*', '?', '[']);
    if is_registry_key(location) || !has_wildcards || Path::new(&path).exists() {
        path
    } else {
        location.to_string()
    }
}

/// Ludusavi treats `[` and `]` as wildcards, so real brackets have to be escaped.
/// Without this, a folder like `[Demo] Saves` would silently match nothing.
pub fn escape(path: &Path) -> String {
    let mut location = String::new();
    for char in path.to_string_lossy().replace('\\', "/").chars() {
        match char {
            '[' => location.push_str("[[]"),
            ']' => location.push_str("[]]"),
            other => location.push(other),
        }
    }
    location.trim_end_matches('/').to_string()
}

fn unescape(location: &str) -> String {
    location
        .replace("[[]", "\u{1}")
        .replace("[]]", "]")
        .replace('\u{1}', "[")
}

/// The folder a location can't reach out of, or `None` if only Ludusavi knows. Stops at
/// the first part that could be anything, so `C:/Games/*/Saves` gives `C:/Games`.
pub fn outer_folder(location: &str) -> Option<PathBuf> {
    if is_registry_key(location) {
        return None;
    }
    let (first, rest) = location.split_once('/').unwrap_or((location, ""));
    let mut folder = if first.starts_with('<') {
        let (_, folder) = named_folders()
            .into_iter()
            .find(|(name, _)| *name == first)?;
        folder.to_string_lossy().replace('\\', "/")
    } else {
        first.to_string()
    };
    for part in rest.split('/').filter(|part| !part.is_empty()) {
        let part = unescape(part);
        let could_be_anything = part.contains(['*', '?']) && !part.contains(char::is_alphanumeric);
        if could_be_anything || part.contains('<') {
            break;
        }
        folder = format!("{folder}/{part}");
    }
    Some(folder.into())
}

/// Refuses locations that can't work, or that hold far more than one game's saves.
pub fn check(location: &str) -> Result<(), String> {
    let shown = to_user(location);
    let too_broad = || {
        Err(format!(
            "{shown} holds more than one game's saves. Choose the game's own folder."
        ))
    };
    if is_registry_key(location) {
        return if is_shared(location) {
            too_broad()
        } else {
            Ok(())
        };
    }

    let named = named_folders();
    // Every piece after a `<` should start with a name and a `>`.
    for piece in location.split('<').skip(1) {
        let name = piece.split_once('>').map(|(name, _)| format!("<{name}>"));
        let is_known = |name: &String| {
            DECIDED_BY_LUDUSAVI.contains(&name.as_str())
                || named.iter().any(|(known, _)| known == name)
        };
        if !name.as_ref().is_some_and(is_known) {
            let name = name.unwrap_or_else(|| format!("<{piece}"));
            return Err(format!("Ludusavi doesn't know {name}. Check its spelling."));
        }
    }
    if location.split('/').any(|part| part == "..") {
        return Err(format!("{shown} can't have “..” in it."));
    }

    let Some(folder) = outer_folder(location) else {
        // `<root>` is a whole game library. `<base>` is the game's own folder in it.
        let (first, rest) = location.split_once('/').unwrap_or((location, ""));
        return match first {
            "<base>" => Ok(()),
            "<root>" if rest.contains(char::is_alphanumeric) => Ok(()),
            "<root>" => too_broad(),
            _ => Err(not_a_full_path(&shown)),
        };
    };
    let path = folder.to_string_lossy();
    if is_shared(path.trim_end_matches('/')) {
        return too_broad();
    }
    if !folder.is_absolute() {
        return Err(not_a_full_path(&shown));
    }
    let more = [dirs::desktop_dir(), dirs::download_dir()];
    let mut broad = named
        .into_iter()
        .map(|(_, folder)| folder)
        .chain(more.into_iter().flatten());
    if broad.any(|broad| contains(&folder, &broad)) {
        return too_broad();
    }
    // With `<…>` or wildcards in it, the folder may not be there until the game makes it.
    if !location.contains(['<', '*', '?']) && !Path::new(&unescape(location)).exists() {
        return Err(format!("{shown} doesn't exist."));
    }
    Ok(())
}

fn not_a_full_path(shown: &str) -> String {
    format!("{shown} isn't a full path. It should look like C:\\Games\\Quest\\Saves.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tidies_up_what_the_user_enters() {
        for (text, location) in [
            (r#" "C:\No Such\Saves\" "#, "C:/No Such/Saves"),
            (r"<winDocuments>\Quest\*.sav", "<winDocuments>/Quest/*.sav"),
            (
                r"Computer\HKEY_CURRENT_USER\Software\Quest",
                "HKEY_CURRENT_USER/Software/Quest",
            ),
        ] {
            assert_eq!(from_user(text), location);
            assert_eq!(from_user(&to_user(location)), location);
        }
        assert_eq!(to_user("C:/No Such/Saves"), r"C:\No Such\Saves");
    }

    #[test]
    fn accepts_one_games_saves() {
        for location in [
            "<winLocalAppData>/Remedy/CONTROLResonant/renderer.ini",
            "<winDocuments>/My Games/Quest",
            "<winDocuments>/Quest*.sav",
            "<root>/userdata/<storeUserId>/3669870/remote",
            "<base>/saves",
            "<home>/AppData/LocalLow/Maker/Quest",
            "C:/No Such/*/Quest",
            "HKEY_CURRENT_USER/Software/Quest",
        ] {
            assert_eq!(check(location), Ok(()), "{location}");
        }
    }

    #[test]
    fn refuses_locations_with_much_more_in_them() {
        for location in [
            "C:",
            "C:/*",
            "C:/Users",
            "C:/Users/<osUserName>",
            "<home>",
            "<home>/AppData",
            "<home>/AppData/Local",
            "<winDocuments>",
            "<winDocuments>/**/*.*",
            "<winDocuments>/My Games",
            "<winLocalAppData>/*/Saved",
            "<winDir>",
            "<root>",
            "<root>/*",
            "HKEY_CURRENT_USER",
            "HKEY_CURRENT_USER/Software",
        ] {
            let error = check(location).unwrap_err();
            assert!(error.contains("more than one game"), "{location}: {error}");
        }
    }

    #[test]
    fn explains_mistakes() {
        for (location, problem) in [
            ("<winDocument>/Quest", "<winDocument>"),
            ("<winDocuments/Quest", "doesn't know"),
            ("<winDocuments>/Quest/../..", ".."),
            ("Quest/Saves", "full path"),
            ("<game>/Saves", "full path"),
            ("C:/No Such/Saves", "doesn't exist"),
        ] {
            let error = check(location).unwrap_err();
            assert!(error.contains(problem), "{location}: {error}");
        }
    }
}
