use serde::{de::DeserializeOwned, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

pub fn app_directory(parent: PathBuf) -> PathBuf {
    #[cfg(windows)]
    let parent = parent.join("HannyaStudio");
    parent.join("Casterwall")
}

pub const WALL: &str = "wall.json";
pub const WALL_SWAP: &str = "wall-swap.json";
pub const WALLS: &str = "walls.json";
pub const GUEST_RECENT: &str = "guest-recent.json";
pub const CHANNEL_GROUPS: &str = "channel-groups.json";
pub const CHAT: &str = "chat-preferences.json";
pub const RECENT: &str = "recent-emotes.json";
pub const WINDOWS: &str = "chat-windows.json";
pub const WALL_WINDOWS: &str = "wall-chat-windows.json";
pub const OPEN_WALLS: &str = "open-walls.json";
pub const PLAYER: &str = "player.json";
pub const PLUGINS: &str = "plugin-settings.json";
pub const PLUGIN_DATA: &str = "plugin-data.json";

use crate::saved::{self, Home};

pub const DATA_FILES: [&str; saved::count(Home::Data)] = saved::names(Home::Data);

pub fn has_existing_data(dir: &Path) -> bool {
    DATA_FILES
        .iter()
        .chain(&["privacy-notice.json", crate::storage::POINTER])
        .any(|name| dir.join(name).exists())
}

pub fn size_limit(file: &Path) -> u64 {
    saved::of(file)
        .filter(|entry| entry.valid.is_some())
        .and_then(|entry| entry.limit)
        .unwrap_or(saved::SMALL)
}

pub fn read<T: DeserializeOwned>(file: &Path) -> Option<T> {
    if !file.symlink_metadata().ok()?.file_type().is_file() {
        return None;
    }
    let limit = size_limit(file);
    let file = fs::File::open(file).ok()?;
    if file.metadata().ok()?.len() > limit {
        return None;
    }
    serde_json::from_reader(file).ok()
}

pub fn fits<T: Serialize + ?Sized>(file: &Path, value: &T) -> bool {
    serde_json::to_vec(value).is_ok_and(|bytes| bytes.len() as u64 <= size_limit(file))
}

pub fn write<T: Serialize + ?Sized>(file: &Path, value: &T) -> io::Result<()> {
    let parent = file.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(parent)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    put(&mut temp, value)?;
    temp.as_file().sync_all()?;
    temp.persist(file)?;
    Ok(())
}

pub fn put<T: Serialize + ?Sized>(out: &mut impl io::Write, value: &T) -> io::Result<()> {
    out.write_all(&serde_json::to_vec(value)?)
}

pub fn write_bytes(file: &Path, bytes: &[u8]) -> io::Result<()> {
    use io::Write;
    let parent = file.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(parent)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    temp.persist(file)?;
    Ok(())
}

pub fn location(base: &Path) -> PathBuf {
    crate::storage::resolve(base)
        .map(|p| p.root)
        .unwrap_or_else(|_| base.to_owned())
}




