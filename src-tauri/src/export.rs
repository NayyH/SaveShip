//! Copies every backup into one zip file. The backups themselves are only read.

use std::fs::{self, File};
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::custom_games::contains;
use crate::ludusavi::Ludusavi;

impl Ludusavi {
    /// Returns how many games are in the zip. `progress` is called with how much is done,
    /// from 0 to 1.
    pub fn export_backups(&self, zip: &Path, progress: impl Fn(f64)) -> Result<usize, String> {
        let _busy = self.one_at_a_time();
        let folder = self.backup_folder()?;
        if !zip.is_absolute() || zip.file_name().is_none() {
            return Err("Choose where to save the zip file.".into());
        }
        if contains(&folder, zip) {
            return Err("Choose a place outside your backup folder.".into());
        }

        let (games, files) = list_backups(&folder)
            .map_err(|e| format!("Nothing was exported, because a backup can't be read: {e}"))?;
        if games == 0 {
            return Err("There are no backups to export yet.".into());
        }

        // Only use the real name once the zip is complete, so a failed export can't leave a
        // broken file there or replace an earlier one.
        let mut partial = zip.as_os_str().to_owned();
        partial.push(".part");
        let partial = PathBuf::from(partial);
        let result =
            write_zip(&partial, &folder, &files, progress).and_then(|()| fs::rename(&partial, zip));
        if let Err(problem) = result {
            let _ = fs::remove_file(&partial);
            return Err(format!("The export didn't finish: {problem}"));
        }
        Ok(games)
    }
}

/// Counts the games, and lists their files with the sizes.
fn list_backups(folder: &Path) -> io::Result<(usize, Vec<(PathBuf, u64)>)> {
    let mut games = 0;
    let mut files = Vec::new();
    for entry in fs::read_dir(folder)? {
        let game = entry?.path();
        // Every game's folder has this file. Anything else here isn't a backup.
        if game.join("mapping.yaml").is_file() {
            games += 1;
            list_files(&game, &mut files)?;
        }
    }
    Ok((games, files))
}

fn list_files(folder: &Path, files: &mut Vec<(PathBuf, u64)>) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            list_files(&entry.path(), files)?;
        } else if kind.is_file() {
            files.push((entry.path(), entry.metadata()?.len()));
        }
    }
    Ok(())
}

fn write_zip(
    zip: &Path,
    folder: &Path,
    files: &[(PathBuf, u64)],
    progress: impl Fn(f64),
) -> io::Result<()> {
    let total: u64 = files.iter().map(|(_, bytes)| bytes).sum();
    let mut done = 0;
    let mut shown = 0;
    progress(0.0);

    let mut writer = ZipWriter::new(BufWriter::new(File::create(zip)?));
    let mut buffer = vec![0; 256 * 1024];
    for (path, bytes) in files {
        let options = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            // Files of 4 GB and more need a newer kind of zip.
            .large_file(*bytes >= u32::MAX.into());
        let name = path.strip_prefix(folder).unwrap_or(path);
        writer.start_file(name.to_string_lossy().replace('\\', "/"), options)?;

        let mut file = File::open(path)?;
        loop {
            let count = file.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            writer.write_all(&buffer[..count])?;
            done += count as u64;
            // Only report whole percents, or the window gets thousands of messages.
            let percent = done * 100 / total.max(1);
            if percent > shown {
                shown = percent;
                progress(percent.min(100) as f64 / 100.0);
            }
        }
    }
    let file = writer.finish()?.into_inner().map_err(|e| e.into_error())?;
    // Make sure it is really on the disk before giving it its real name.
    file.sync_all()
}
