//! Finds posters and keeps them on disk, so they load fast and work offline.
//!
//! The order is: your own image, Steam, SteamGridDB. If there is none, the window
//! shows a plain card with the game's name.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use reqwest::{StatusCode, Url};
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::running_games::simplify;

/// For some newer games Steam sends a plain gray image of about 1.7 KB instead of
/// a "not found" error. Real posters are well above this size.
const SMALLEST_REAL_POSTER: usize = 4 * 1024;

const STEAMGRIDDB: &str = "https://www.steamgriddb.com/api/v2";

// Steam's store website uses these two addresses. They need no key, but Steam doesn't
// document them, so they may change. If they do, games get a name card instead.
const STEAM_SEARCH: &str = "https://store.steampowered.com/api/storesearch/";
const STEAM_ITEMS: &str = "https://api.steampowered.com/IStoreBrowseService/GetItems/v1/";
const STEAM_IMAGES: &str = "https://shared.cloudflare.steamstatic.com/store_item_assets/";

#[derive(Deserialize)]
struct SteamSearch {
    items: Vec<SteamResult>,
}

#[derive(Deserialize)]
struct SteamResult {
    #[serde(rename = "type")]
    kind: String,
    #[serde(flatten)]
    game: FoundGame,
}

#[derive(Deserialize)]
struct SteamItems {
    response: SteamItemList,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct SteamItemList {
    store_items: Vec<SteamItem>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct SteamItem {
    /// Empty if Steam doesn't know the game.
    name: String,
    /// `library_capsule` is the poster. The other values aren't all text.
    assets: BTreeMap<String, serde_json::Value>,
}

/// SteamGridDB wraps every answer in `{ "success": true, "data": [...] }`.
#[derive(Deserialize)]
struct Answer<T> {
    data: Vec<T>,
}

#[derive(Deserialize)]
struct FoundGame {
    id: u64,
    name: String,
}

#[derive(Deserialize)]
struct Grid {
    url: String,
}

pub struct Posters {
    client: reqwest::Client,
    pub folder: PathBuf,
}

impl Posters {
    pub fn new(folder: PathBuf) -> reqwest::Result<Self> {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .build()?;
        Ok(Self { client, folder })
    }

    /// Returns the poster's path on disk, or `None` if there isn't one.
    ///
    /// `async` works much like it does in TypeScript, except `.await` goes after the call.
    pub async fn find(
        &self,
        name: &str,
        steam_id: Option<u32>,
        key: &str,
    ) -> Result<Option<PathBuf>, String> {
        let steam_file = steam_id.map(|id| format!("steam-{id}"));
        let grid_file = format!("grid-{}", file_name(name));

        let own = format!("own-{}-", file_name(name));
        let saved = self
            .saved(&own)
            .or_else(|| self.saved(&format!("{}.", steam_file.as_ref()?)))
            .or_else(|| self.saved(&format!("{grid_file}.")));
        if saved.is_some() {
            return Ok(saved);
        }

        // Keep a Steam problem for later, because SteamGridDB may still have the poster.
        let from_steam = self.steam_poster(name, steam_id).await;
        if let Ok(Some(image)) = &from_steam {
            let file = steam_file.as_ref().unwrap_or(&grid_file);
            return self.save(file, image);
        }
        if !key.is_empty()
            && let Some(url) = self.find_grid(name, steam_id, key).await?
            && let Some(image) = self.download(&url).await?
        {
            return self.save(&grid_file, &image);
        }
        from_steam.map(|_| None)
    }

    async fn steam_poster(
        &self,
        name: &str,
        steam_id: Option<u32>,
    ) -> Result<Option<Vec<u8>>, String> {
        let id = match steam_id {
            Some(id) => {
                let url = format!(
                    "https://cdn.cloudflare.steamstatic.com/steam/apps/{id}/library_600x900.jpg"
                );
                if let Some(image) = self.download(&url).await?
                    && is_poster(&image)
                {
                    return Ok(Some(image));
                }
                u64::from(id)
            }
            // Ludusavi doesn't know every game's Steam ID, so look for the name.
            None => match self.find_steam_id(name).await? {
                Some(id) => id,
                None => return Ok(None),
            },
        };

        // Newer posters have an address that can't be guessed, so ask Steam for it.
        let question = serde_json::json!({
            "ids": [{ "appid": id }],
            "context": { "language": "english", "country_code": "US" },
            "data_request": { "include_assets": true }
        });
        let answer = self
            .ask_steam(STEAM_ITEMS, &[("input_json", &question.to_string())])
            .await?;
        let Some(url) = steam_poster_url(&answer)? else {
            return Ok(None);
        };
        let image = self.download(&url).await?;
        Ok(image.filter(|image| is_poster(image)))
    }

    async fn find_steam_id(&self, name: &str) -> Result<Option<u64>, String> {
        // Steam finds nothing when a name has a long dash in it.
        let term = name.replace(['\u{2013}', '\u{2014}'], " ");
        let query = [("term", term.as_str()), ("l", "english"), ("cc", "US")];
        let answer = self.ask_steam(STEAM_SEARCH, &query).await?;
        steam_id_in(name, &answer)
    }

    async fn ask_steam(&self, address: &str, query: &[(&str, &str)]) -> Result<String, String> {
        let url = Url::parse_with_params(address, query).map_err(|e| e.to_string())?;
        let answer = self.download(url.as_str()).await?.unwrap_or_default();
        Ok(String::from_utf8_lossy(&answer).into_owned())
    }

    /// Uses the player's own image for a game, or goes back to the automatic
    /// poster when `image` is `None`.
    pub fn set_own(&self, name: &str, image: Option<&Path>) -> Result<(), String> {
        let own = format!("own-{}-", file_name(name));
        // Save the new image before deleting the old one, in case it can't be read.
        let old = self.all_saved(&own);
        let mut new = None;
        if let Some(path) = image {
            let bytes = fs::read(path).map_err(|e| format!("That image can't be read: {e}"))?;
            // The time makes the name unique, so the window doesn't show the old image.
            let time = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |time| time.as_millis());
            new = self.save(&format!("{own}{time}"), &bytes)?;
            if new.is_none() {
                return Err("Choose a JPG, PNG or WebP image.".into());
            }
        }
        for path in old {
            if Some(&path) != new.as_ref() {
                fs::remove_file(path).map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }

    /// Asks SteamGridDB something simple, to find out if it accepts the key.
    pub async fn check_key(&self, key: &str) -> Result<(), String> {
        let url = api_url(&["search", "autocomplete", "Portal"])?;
        self.ask::<FoundGame>(url, key).await.map(|_| ())
    }

    /// The address of the first matching poster on SteamGridDB.
    async fn find_grid(
        &self,
        name: &str,
        steam_id: Option<u32>,
        key: &str,
    ) -> Result<Option<String>, String> {
        if let Some(id) = steam_id {
            let url = api_url(&["grids", "steam", &id.to_string()])?;
            if let Some(grid) = self.first_poster(url, key).await? {
                return Ok(Some(grid));
            }
        }
        let url = api_url(&["search", "autocomplete", name])?;
        let found = self.ask::<FoundGame>(url, key).await?;
        match best_match(name, found) {
            Some(id) => {
                let url = api_url(&["grids", "game", &id.to_string()])?;
                self.first_poster(url, key).await
            }
            None => Ok(None),
        }
    }

    async fn first_poster(&self, mut url: Url, key: &str) -> Result<Option<String>, String> {
        // Only upright, still images.
        url.query_pairs_mut()
            .append_pair("dimensions", "600x900,342x482,660x930")
            .append_pair("types", "static");
        let grids = self.ask::<Grid>(url, key).await?;
        Ok(grids.into_iter().next().map(|grid| grid.url))
    }

    async fn ask<T: DeserializeOwned>(&self, url: Url, key: &str) -> Result<Vec<T>, String> {
        let request = self.client.get(url).bearer_auth(key);
        let response = request
            .send()
            .await
            .map_err(|_| "SteamGridDB can't be reached. Check your internet connection.")?;
        match response.status() {
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
                return Err("SteamGridDB didn't accept this API key.".into());
            }
            StatusCode::NOT_FOUND => return Ok(Vec::new()),
            _ => {}
        }
        let response = response.error_for_status().map_err(|e| e.to_string())?;
        let text = response.text().await.map_err(|e| e.to_string())?;
        let answer: Answer<T> = serde_json::from_str(&text)
            .map_err(|e| format!("SteamGridDB's answer can't be read: {e}"))?;
        Ok(answer.data)
    }

    async fn download(&self, url: &str) -> Result<Option<Vec<u8>>, String> {
        let response = self.client.get(url).send().await;
        let response = response.map_err(|e| e.to_string())?;
        if response.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let response = response.error_for_status().map_err(|e| e.to_string())?;
        let bytes = response.bytes().await.map_err(|e| e.to_string())?;
        Ok(Some(bytes.to_vec()))
    }

    /// Saves an image and returns its path, or `None` if it isn't an image.
    fn save(&self, name: &str, image: &[u8]) -> Result<Option<PathBuf>, String> {
        let Some(extension) = image_type(image) else {
            return Ok(None);
        };
        // Write to a temporary name first. If the app closes halfway through,
        // we never end up with a broken image in the cache.
        let path = self.folder.join(format!("{name}.{extension}"));
        let partial = self.folder.join(format!("part-{name}"));
        fs::create_dir_all(&self.folder).map_err(|e| e.to_string())?;
        fs::write(&partial, image).map_err(|e| e.to_string())?;
        fs::rename(&partial, &path).map_err(|e| e.to_string())?;
        Ok(Some(path))
    }

    fn saved(&self, start: &str) -> Option<PathBuf> {
        self.all_saved(start).into_iter().next()
    }

    fn all_saved(&self, start: &str) -> Vec<PathBuf> {
        let entries = fs::read_dir(&self.folder).into_iter().flatten().flatten();
        entries
            .filter(|entry| entry.file_name().to_string_lossy().starts_with(start))
            .map(|entry| entry.path())
            .collect()
    }
}

/// Builds an address. `extend` also escapes characters like `/` and `?` in names.
fn api_url(parts: &[&str]) -> Result<Url, String> {
    let mut url = Url::parse(STEAMGRIDDB).map_err(|e| e.to_string())?;
    if let Ok(mut path) = url.path_segments_mut() {
        path.extend(parts);
    }
    Ok(url)
}

/// False for Steam's gray placeholder, and for anything that isn't an image.
fn is_poster(image: &[u8]) -> bool {
    image.len() >= SMALLEST_REAL_POSTER && image_type(image).is_some()
}

fn steam_id_in(name: &str, answer: &str) -> Result<Option<u64>, String> {
    let found: SteamSearch = serde_json::from_str(answer)
        .map_err(|e| format!("Steam's search answer can't be read: {e}"))?;
    // Bundles ("sub") have IDs of their own that mean something else.
    let games = found.items.into_iter().filter(|item| item.kind == "app");
    Ok(best_match(name, games.map(|item| item.game).collect()))
}

/// The name of a game on Steam's store, or `None` if Steam doesn't know the App ID.
/// This waits for the answer, so it runs the request on a thread of its own.
pub fn steam_name(id: u32) -> Result<Option<String>, String> {
    let asking = thread::spawn(move || tauri::async_runtime::block_on(ask_steam_name(id)));
    asking
        .join()
        .map_err(|_| "Asking Steam failed.".to_string())?
}

async fn ask_steam_name(id: u32) -> Result<Option<String>, String> {
    let question = serde_json::json!({
        "ids": [{ "appid": id }],
        "context": { "language": "english", "country_code": "US" },
        "data_request": {}
    });
    let url = Url::parse_with_params(STEAM_ITEMS, [("input_json", question.to_string())])
        .map_err(|e| e.to_string())?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| e.to_string())?;
    let response = client.get(url).send().await;
    let response = response.and_then(|response| response.error_for_status());
    let answer = response.map_err(|e| format!("Steam didn't answer: {e}"))?;
    let text = answer.text().await.map_err(|e| e.to_string())?;
    steam_name_in(&text)
}

fn steam_name_in(answer: &str) -> Result<Option<String>, String> {
    let items: SteamItems =
        serde_json::from_str(answer).map_err(|e| format!("Steam's answer can't be read: {e}"))?;
    let item = items.response.store_items.into_iter().next();
    let name = item.unwrap_or_default().name.trim().to_string();
    Ok(Some(name).filter(|name| !name.is_empty()))
}

fn steam_poster_url(answer: &str) -> Result<Option<String>, String> {
    let items: SteamItems = serde_json::from_str(answer)
        .map_err(|e| format!("Steam's poster answer can't be read: {e}"))?;
    let item = items.response.store_items.into_iter().next();
    let assets = item.unwrap_or_default().assets;
    let text = |name: &str| assets.get(name).and_then(|value| value.as_str());
    Ok(text("library_capsule")
        .zip(text("asset_url_format"))
        .map(|(file, format)| format!("{STEAM_IMAGES}{}", format.replace("${FILENAME}", file))))
}

/// Only accepts the same name. The wrong game's poster is worse than a plain name card.
fn best_match(name: &str, found: Vec<FoundGame>) -> Option<u64> {
    let wanted = simplify(Path::new(name));
    found
        .into_iter()
        .find(|game| simplify(Path::new(&game.name)) == wanted)
        .map(|game| game.id)
}

/// Turns a game's name into something that is safe as a file name.
fn file_name(name: &str) -> String {
    let mut safe = String::new();
    for byte in name.bytes() {
        if byte.is_ascii_alphanumeric() {
            safe.push(byte as char);
        } else {
            safe.push_str(&format!("_{byte:02x}"));
        }
    }
    safe.truncate(150);
    safe
}

/// Recognizes an image by its first bytes, whatever its name or the server says.
fn image_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some("jpg")
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some("webp")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nfake";

    fn posters(test: &str) -> Posters {
        let id = std::process::id();
        let folder = std::env::temp_dir().join(format!("saveship-posters-{id}-{test}"));
        Posters::new(folder).unwrap()
    }

    #[test]
    fn your_own_image_replaces_the_previous_one() {
        let posters = posters("own");
        let image = posters.folder.join("picked.png");
        fs::create_dir_all(&posters.folder).unwrap();
        fs::write(&image, PNG).unwrap();

        let saved = || posters.all_saved("own-A_2fB-");
        posters.set_own("A/B", Some(&image)).unwrap();
        let first = saved();
        std::thread::sleep(Duration::from_millis(5));
        posters.set_own("A/B", Some(&image)).unwrap();
        assert_eq!(saved().len(), 1);
        assert_ne!(saved(), first);

        fs::write(&image, "not an image").unwrap();
        assert!(posters.set_own("A/B", Some(&image)).is_err());
        assert_eq!(saved().len(), 1, "a bad image keeps the old one");

        posters.set_own("A/B", None).unwrap();
        assert!(saved().is_empty());
        assert!(image.exists(), "the original is never deleted");
        fs::remove_dir_all(&posters.folder).unwrap();
    }

    #[test]
    fn reads_steamgriddb_answers() {
        // Shaped like the examples in SteamGridDB's API description.
        let games = r#"{"success": true, "data": [
            {"id": 1, "name": "Alan Wake", "types": ["steam"], "verified": true},
            {"id": 2, "name": "ALAN WAKE: Remastered", "types": [], "verified": true}]}"#;
        let found = || {
            serde_json::from_str::<Answer<FoundGame>>(games)
                .unwrap()
                .data
        };
        assert_eq!(best_match("Alan Wake Remastered", found()), Some(2));
        assert_eq!(best_match("Alan Wake 2", found()), None);

        let grids = r#"{"success": true, "page": 0, "total": 1, "limit": 50, "data": [
            {"id": 9, "score": 0, "style": "alternate", "url": "https://x/a.png",
             "thumb": "https://x/b.jpg", "tags": [], "author": {"name": "n"}}]}"#;
        let grids: Answer<Grid> = serde_json::from_str(grids).unwrap();
        assert_eq!(grids.data[0].url, "https://x/a.png");
    }

    #[test]
    fn reads_steam_answers() {
        // Shortened from real answers.
        let search = r#"{"total": 3, "items": [
            {"type": "sub", "name": "Battlefield 6", "id": 1, "tiny_image": ""},
            {"type": "app", "name": "Battlefield 6 Starter Pack", "id": 2},
            {"type": "app", "name": "Battlefield\u2122 6", "id": 2807960}]}"#;
        assert_eq!(steam_id_in("Battlefield 6", search), Ok(Some(2807960)));
        assert_eq!(steam_id_in("Battlefield 5", search), Ok(None));
        assert!(steam_id_in("Battlefield 6", "<html>").is_err());

        let items = r#"{"response": {"store_items": [{"appid": 5, "assets": {
            "asset_url_format": "steam/apps/5/${FILENAME}?t=7",
            "library_capsule": "abc/library_capsule.jpg"}}]}}"#;
        let url = format!("{STEAM_IMAGES}steam/apps/5/abc/library_capsule.jpg?t=7");
        assert_eq!(steam_poster_url(items), Ok(Some(url)));
        assert_eq!(steam_poster_url(r#"{"response": {}}"#), Ok(None));

        let known = r#"{"response":{"store_items":[{"id":3669870,"success":1,
            "name":"CONTROL Resonant","appid":3669870}]}}"#;
        assert_eq!(steam_name_in(known), Ok(Some("CONTROL Resonant".into())));
        let unknown = r#"{"response":{"store_items":[{"id":999999990,"success":15,
            "visible":false,"name":"","appid":0}]}}"#;
        assert_eq!(steam_name_in(unknown), Ok(None));
        assert!(steam_name_in("<html>").is_err());
    }

    /// Uses the internet, so it only runs with `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn asks_steam_for_names() {
        assert_eq!(steam_name(3669870), Ok(Some("CONTROL Resonant".into())));
        assert_eq!(steam_name(999999990), Ok(None));
    }

    /// Uses the internet, so it only runs with `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn finds_posters_without_a_key() {
        let posters = posters("online");
        let find = |name| tauri::async_runtime::block_on(posters.find(name, None, ""));
        for name in [
            "Battlefield 6",
            "Control Resonant",
            "Drunken Goddess Reflux",
            "Grand Theft Auto: Vice City \u{2013} The Definitive Edition",
        ] {
            let path = find(name).unwrap().expect(name);
            println!("{name}: {}", path.display());
            assert_eq!(
                find(name),
                Ok(Some(path)),
                "the second time it comes from disk"
            );
        }
        for name in ["Alan Wake Remastered", "No Such Game 12345"] {
            assert_eq!(find(name), Ok(None));
        }
        // The folder is kept, so the posters can be looked at.
    }

    #[test]
    fn escapes_names_in_addresses() {
        let url = api_url(&["search", "autocomplete", "What? A/B & C"]).unwrap();
        let wanted =
            "https://www.steamgriddb.com/api/v2/search/autocomplete/What%3F%20A%2FB%20&%20C";
        assert_eq!(url.as_str(), wanted);
    }
}
