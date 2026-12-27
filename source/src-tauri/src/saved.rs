use crate::{account::owned, runtime, settings};
use std::path::Path;

pub const SMALL: u64 = 64 << 10;
pub const LARGE: u64 = 4 << 20;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    File,
    Folder,
    Family,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Home {
    Data,
    Shared,
    Default,
    Cache,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Move {
    Carried,
    Recognized,
    Reserved,
}

pub struct Saved {
    pub name: &'static str,
    pub kind: Kind,
    pub limit: Option<u64>,
    pub valid: Option<fn(&Path) -> bool>,
    pub account: bool,
    pub home: Home,
    pub backup: Option<u64>,
    pub moved: Move,
    pub cleared: bool,
    pub uninstalled: bool,
}

const fn data(
    name: &'static str,
    limit: u64,
    valid: fn(&Path) -> bool,
    account: bool,
    backup: Option<u64>,
    uninstalled: bool,
) -> Saved {
    Saved {
        name,
        kind: Kind::File,
        limit: Some(limit),
        valid: Some(valid),
        account,
        home: Home::Data,
        backup,
        moved: Move::Carried,
        cleared: true,
        uninstalled,
    }
}

const fn plain(
    name: &'static str,
    kind: Kind,
    limit: Option<u64>,
    home: Home,
    moved: Move,
    cleared: bool,
    uninstalled: bool,
) -> Saved {
    Saved {
        name,
        kind,
        limit,
        valid: None,
        account: false,
        home,
        backup: None,
        moved,
        cleared,
        uninstalled,
    }
}

#[rustfmt::skip]
pub const FILES: [Saved; 39] = {
    use Home::{Cache, Data, Default, Shared};
    use Kind::{Family, File, Folder};
    use Move::{Carried, Recognized, Reserved};
    [
        data(settings::WALL, LARGE, owned::wall, false, Some(LARGE), true),
        data(settings::WALLS, LARGE, owned::walls, false, Some(LARGE), true),
        data(crate::wall::LAYOUT_LOCKS_FILE, SMALL, crate::wall::owns_layout_locks, false, None, true),
        data(crate::wall::PATROL_AUDIO_FILE, LARGE, crate::wall::owns_patrol_audio, false, None, true),
        plain("larger-slots", Folder, None, Data, Carried, true, true),
        data(settings::WALL_SWAP, LARGE * 2, crate::wall::owns_swap, false, None, true),
        data(settings::OPEN_WALLS, SMALL, owned::open_walls, false, None, true),
        data(settings::WALL_WINDOWS, SMALL, owned::wall_windows, true, Some(SMALL), true),
        data(settings::CHAT, SMALL, owned::chat, false, Some(SMALL), true),
        data(settings::RECENT, SMALL, owned::recent, true, None, true),
        data(settings::WINDOWS, SMALL, owned::windows, true, Some(SMALL), true),
        data(settings::PLAYER, SMALL, owned::player, false, Some(SMALL), true),
        data(settings::PLUGINS, LARGE, owned::plugins, false, Some(LARGE), true),
        data(settings::PLUGIN_DATA, LARGE, owned::plugins, false, None, true),
        data(settings::CHANNEL_GROUPS, LARGE, owned::groups, true, Some(LARGE), true),
        data(settings::GUEST_RECENT, SMALL, owned::guest_recent, false, None, true),
        plain(crate::locale::FILE, File, Some(SMALL), Shared, Carried, false, true),
        plain(crate::archive::policy::FILE, File, Some(LARGE), Shared, Carried, true, true),
        plain("window-diagnostics.json", File, None, Shared, Carried, true, true),
        plain("privacy-notice.json", File, Some(SMALL), Shared, Carried, false, true),
        plain(crate::preferences_window::size::FILE, File, Some(SMALL), Default, Reserved, false, true),
        plain(crate::account::panes::FILE, File, Some(SMALL), Default, Reserved, false, true),
        plain(crate::storage::POINTER, File, Some(SMALL), Default, Reserved, false, true),
        plain(crate::eventsub::SESSION_FILE, File, Some(SMALL), Default, Reserved, false, true),
        plain("account.lock", File, None, Default, Reserved, false, true),
        plain(crate::updates::DISMISSED_FILE, File, Some(SMALL), Default, Reserved, false, true),
        plain("plugin-catalog-sequence.json", File, Some(SMALL), Default, Reserved, false, true),
        plain(runtime::SEQUENCE_FILE, File, Some(SMALL), Default, Reserved, false, true),
        plain("logout-pending", File, None, Default, Reserved, false, true),
        plain(runtime::STATE, File, Some(SMALL), Default, Reserved, false, true),
        plain(runtime::ADOPTED, File, Some(SMALL), Default, Reserved, false, true),
        plain(runtime::FOLDER, Folder, None, Default, Reserved, false, true),
        Saved { account: true, ..plain(crate::whispers::FOLDER, Folder, None, Default, Reserved, true, true) },
        plain("WebView2", Folder, None, Default, Reserved, false, true),
        plain("logs", Folder, None, Data, Recognized, true, true),
        plain("logs/app", Folder, Some(20_000_000), Data, Recognized, true, true),
        plain("chat-history", Folder, None, Data, Carried, true, true),
        plain("fonts", Folder, None, Cache, Carried, true, true),
        plain("CasterWall-BeforeRestore-*.zip", Family, Some(9 << 20), Data, Carried, false, true),
    ]
};

impl Saved {
    fn named(&self, name: &str) -> bool {
        match self.name.split_once('*') {
            Some((start, end)) if self.kind == Kind::Family => {
                name.starts_with(start) && name.ends_with(end)
            }
            _ => self.name == name,
        }
    }
}

pub fn find(name: &str) -> Option<&'static Saved> {
    FILES.iter().find(|entry| entry.named(name))
}

pub fn of(file: &Path) -> Option<&'static Saved> {
    find(file.file_name()?.to_str()?)
}

pub const fn count(home: Home) -> usize {
    let (mut index, mut count) = (0, 0);
    while index < FILES.len() {
        if FILES[index].home as u8 == home as u8 && matches!(FILES[index].kind, Kind::File) {
            count += 1;
        }
        index += 1;
    }
    count
}

pub const fn names<const N: usize>(home: Home) -> [&'static str; N] {
    let mut names = [""; N];
    let (mut index, mut next) = (0, 0);
    while index < FILES.len() {
        if FILES[index].home as u8 == home as u8 && matches!(FILES[index].kind, Kind::File) {
            names[next] = FILES[index].name;
            next += 1;
        }
        index += 1;
    }
    assert!(next == N);
    names
}


