use crate::{
    archive,
    cleanup::plain,
    locale,
    saved::{self, Home, Kind, Move},
    settings,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::{self, ErrorKind, Read},
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

pub(crate) const POINTER: &str = "settings-location.json";
const REQUEST: &str = "CASTERWALL_RELOCATION";
const PLUGIN_RESTART: &str = "CASTERWALL_PLUGIN_RESTART";
const SHARED: [&str; saved::count(Home::Shared)] = saved::names(Home::Shared);

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Pointer {
    Unified { root: PathBuf },
    Legacy(PathBuf),
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Paths {
    pub root: PathBuf,
    pub shared: PathBuf,
}

fn require(condition: bool) -> io::Result<()> {
    if condition {
        Ok(())
    } else {
        Err(ErrorKind::InvalidData.into())
    }
}

fn exists(path: &Path) -> io::Result<bool> {
    match path.symlink_metadata() {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

pub(crate) fn directory(path: &Path) -> io::Result<()> {
    require(
        path.is_absolute()
            && !path
                .components()
                .any(|c| c == std::path::Component::ParentDir),
    )?;
    for ancestor in path.ancestors() {
        #[cfg(target_os = "macos")]
        if ancestor == Path::new("/var") && ancestor.canonicalize()? == Path::new("/private/var") {
            continue;
        }
        require(plain(ancestor, true)?)?;
    }
    Ok(())
}

pub fn resolve(base: &Path) -> io::Result<Paths> {
    let file = base.join(POINTER);
    let (root, shared) = if exists(&file)? {
        require(plain(&file, false)?)?;
        match settings::read(&file).ok_or(ErrorKind::InvalidData)? {
            Pointer::Unified { root } => (root.clone(), root),
            Pointer::Legacy(root) => (root, base.to_owned()),
        }
    } else {
        return Ok(Paths {
            root: base.to_owned(),
            shared: base.to_owned(),
        });
    };
    directory(&root)?;
    require(!exists(&root.join(POINTER))?)?;
    Ok(Paths { root, shared })
}

pub fn cache(base: &Path, system: &Path, paths: &Paths) -> PathBuf {
    if paths.shared == base {
        system.to_owned()
    } else {
        paths.root.clone()
    }
}

#[derive(Debug, PartialEq)]
pub enum Launch {
    Normal,
    PluginRestart,
    Relocate(String),
}

#[derive(Debug, PartialEq)]
pub enum StartupError {
    InUse,
    DataFolder,
}

impl From<io::Error> for StartupError {
    fn from(_: io::Error) -> Self {
        Self::DataFolder
    }
}

fn lock(base: &Path, launch: &Launch) -> Result<File, StartupError> {
    fs::create_dir_all(base)?;
    directory(base)?;
    let path = base.join("account.lock");
    require(!exists(&path)? || plain(&path, false)?)?;
    let file = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)?;
    let timeout = match launch {
        Launch::Normal => Duration::from_millis(1500),
        Launch::PluginRestart => Duration::from_secs(5),
        Launch::Relocate(_) => Duration::from_secs(30),
    };
    let start = std::time::Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(fs::TryLockError::WouldBlock) => {
                let remaining = timeout.saturating_sub(start.elapsed());
                if remaining.is_zero() {
                    return Err(StartupError::InUse);
                }
                std::thread::sleep(remaining.min(Duration::from_millis(100)));
            }
            Err(fs::TryLockError::Error(e)) => return Err(e.into()),
        }
    }
}

#[derive(Serialize, Deserialize, PartialEq, Debug)]
pub struct Plan {
    source: Paths,
    target: PathBuf,
    switch: bool,
    extras: BTreeSet<String>,
}

fn external(base: &Path, paths: &Paths, target: &Path) -> io::Result<()> {
    let parent = target.parent().ok_or(ErrorKind::InvalidInput)?;
    directory(parent)?;
    directory(&paths.root)?;
    for source in [&paths.root, base] {
        let source = source.canonicalize()?;
        for ancestor in parent.ancestors() {
            require(ancestor.canonicalize()? != source)?;
        }
        if exists(target)? {
            directory(target)?;
            require(!source.starts_with(target.canonicalize()?))?;
        }
    }
    Ok(())
}

fn reserved(name: &str) -> bool {
    saved::find(name).is_some_and(|entry| entry.moved != Move::Carried)
        || matches!(name, ".DS_Store" | "desktop.ini" | "Thumbs.db")
}

fn owned(name: &str) -> bool {
    saved::find(name).is_some_and(|entry| entry.moved == Move::Carried)
}

fn folder(name: &str) -> bool {
    saved::find(name).is_some_and(|entry| entry.kind == Kind::Folder)
}

fn recognizes_data(dir: &Path, name: &str) -> bool {
    let file = dir.join(name);
    let nonempty = settings::read::<serde_json::Value>(&file).is_some_and(|value| match value {
        serde_json::Value::Object(entries) => !entries.is_empty(),
        serde_json::Value::Array(entries) => !entries.is_empty(),
        _ => false,
    });
    nonempty && crate::account::owned_setting(&file, name)
}

impl Plan {
    pub fn prepare(base: &Path, selected: &Path) -> io::Result<Self> {
        directory(selected)?;
        let selected = selected.canonicalize()?;
        let source = resolve(base)?;
        let switch = selected.file_name().is_some_and(|n| n == "CasterWall");
        let target = if switch {
            selected
        } else {
            selected.join("CasterWall")
        };
        external(base, &source, &target)?;
        let mut extras = BTreeSet::new();
        if switch {
            require(
                !exists(&target.join(POINTER))?
                    && settings::DATA_FILES
                        .iter()
                        .any(|name| recognizes_data(&target, name))
                    && archive::store::usage(&source.root).is_ok_and(|bytes| bytes == 0),
            )?;
            check_tree(&target)?;
            archive::verify_folder(&target)?;
        } else {
            if exists(&target)? {
                return Err(ErrorKind::AlreadyExists.into());
            }
            for entry in fs::read_dir(&source.root)? {
                let name = entry?
                    .file_name()
                    .into_string()
                    .map_err(|_| ErrorKind::InvalidData)?;
                if !reserved(&name) && !owned(&name) {
                    extras.insert(name);
                }
            }
        }
        Ok(Self {
            source,
            target,
            switch,
            extras,
        })
    }

    pub fn extra_prompt(&self) -> Option<String> {
        if self.extras.is_empty() {
            return None;
        }
        let names = self.extras.iter().cloned().collect::<Vec<_>>().join("\n");
        Some(locale::fmt("Also move these unrecognized items and their contents? Choose No to leave them in place.\n{}", &[&names]))
    }

    pub fn leave_extras(&mut self) {
        self.extras.clear()
    }

    pub fn confirmation(&self) -> (&'static str, String) {
        if self.switch {
            let message = locale::fmt("Restart now and use this existing folder on startup? Streams and chat will stop. Current data stays in place. No files will be moved or merged.\n{}", &[&self.target.display()]);
            (locale::tr("Restart and switch"), message)
        } else {
            let message = locale::fmt("Restart now? Streams and chat will stop. On startup CasterWall will copy and verify your data, including plaintext chat history, switch to the new folder, then remove the originals. System credentials stay on this device.\nFrom {}\nTo {}", &[&self.source.root.display(),&self.target.display()]);
            (locale::tr("Restart and move"), message)
        }
    }

    pub fn restart(&self, response: rfd::MessageDialogResult, program: &Path) -> io::Result<bool> {
        if response != rfd::MessageDialogResult::Ok
            && response != rfd::MessageDialogResult::Custom(self.confirmation().0.into())
        {
            return Ok(false);
        }
        Command::new(program)
            .env(REQUEST, serde_json::to_string(self)?)
            .spawn()?;
        Ok(true)
    }

    pub fn apply(&self, base: &Path, system: &Path) -> io::Result<bool> {
        let selected = if self.switch {
            self.target.as_path()
        } else {
            self.target.parent().ok_or(ErrorKind::InvalidData)?
        };
        let mut checked = Self::prepare(base, selected)?;
        if self.extras.is_empty() {
            checked.leave_extras()
        }
        require(&checked == self)?;
        let pointer = base.join(POINTER);
        let choice = Pointer::Unified {
            root: self.target.clone(),
        };
        if self.switch {
            tempfile::NamedTempFile::new_in(&self.target)?.close()?;
            settings::write(&pointer, &choice)?;
            sync_dir(base)?;
            return Ok(true);
        }
        let cache = cache(base, system, &self.source);
        let parent = self.target.parent().unwrap();
        if cache != self.source.root && cache.exists() {
            directory(&cache)?;
            require(!parent.starts_with(cache.canonicalize()?))?;
        }
        let entries = self.inventory(&cache)?;
        let stage = tempfile::Builder::new()
            .prefix(".CasterWall-")
            .tempdir_in(parent)?;
        for entry in &entries {
            entry.copy(stage.path())?
        }
        archive::prepare_copy(stage.path())?;
        for entry in entries.iter().rev().filter(|e| e.hash.is_none()) {
            sync_dir(&stage.path().join(&entry.relative))?;
        }
        sync_dir(stage.path())?;
        require(self.inventory(&cache)? == entries && resolve(base)? == self.source)?;
        external(base, &self.source, &self.target)?;
        publish(stage.path(), &self.target)?;
        let _ = stage.keep();
        sync_dir(parent)?;
        settings::write(&pointer, &choice)?;
        if sync_dir(base).is_err() || !resolve(base).is_ok_and(|p| p.root == self.target) {
            return Ok(false);
        }
        if archive::verify_folder(&self.target).is_err() {
            return Ok(false);
        }
        let mut clean = true;
        for entry in entries.iter().rev() {
            if directory(&self.target).is_err() || entry.remove().is_err() {
                clean = false;
            }
        }
        if self.source.root != base {
            match fs::remove_dir(&self.source.root) {
                Err(e) if e.kind() != ErrorKind::DirectoryNotEmpty => clean = false,
                _ => {}
            }
        }
        Ok(clean)
    }

    fn inventory(&self, cache: &Path) -> io::Result<Vec<Entry>> {
        let mut entries = Vec::new();
        let root = &self.source.root;
        directory(root)?;
        for row in fs::read_dir(root)? {
            let path = row?.path();
            let name = path
                .file_name()
                .unwrap()
                .to_str()
                .ok_or(ErrorKind::InvalidData)?;
            if name == "logs" {
                require(plain(&path, true)?)?;
                let mut logs = Vec::new();
                for entry in fs::read_dir(&path)? {
                    let entry = entry?;
                    if crate::runtime::owns_log(&entry.path())? {
                        collect(&mut logs, root, &Path::new(name).join(entry.file_name()))?;
                    }
                }
                let app_logs = Path::new(crate::app_log::FOLDER);
                let app_path = root.join(app_logs);
                if plain(&app_path, true)? {
                    let mut app_files = Vec::new();
                    for entry in fs::read_dir(&app_path)? {
                        let entry = entry?;
                        if crate::app_log::owns(&entry.path()) {
                            collect(&mut app_files, root, &app_logs.join(entry.file_name()))?;
                        }
                    }
                    if !app_files.is_empty() {
                        logs.push(Entry {
                            relative: app_logs.to_owned(),
                            source: app_path,
                            hash: None,
                        });
                        logs.extend(app_files);
                    }
                }
                if !logs.is_empty() {
                    entries.push(Entry {
                        relative: PathBuf::from(name),
                        source: path,
                        hash: None,
                    });
                    entries.extend(logs);
                }
                continue;
            }
            if owned(name) {
                require(plain(&path, folder(name))?)?;
            }
            if owned(name) || self.extras.contains(name) {
                collect(&mut entries, root, Path::new(name))?;
            }
        }
        if self.source.shared != *root {
            let shared = &self.source.shared;
            for name in SHARED.iter().copied() {
                if exists(&shared.join(name))? {
                    require(plain(&shared.join(name), false)? && !exists(&root.join(name))?)?;
                    collect(&mut entries, shared, Path::new(name))?;
                }
            }
            if !exists(&root.join("chat-history"))?
                && exists(&archive::store::directory(shared).join(archive::store::FILE))?
            {
                collect(&mut entries, shared, Path::new("chat-history"))?;
            }
        }
        if cache != root && exists(&cache.join("fonts"))? {
            require(plain(&cache.join("fonts"), true)? && !exists(&root.join("fonts"))?)?;
            collect(&mut entries, cache, Path::new("fonts"))?;
        }
        entries.sort_by(|a, b| a.relative.cmp(&b.relative));
        Ok(entries)
    }
}

#[derive(PartialEq)]
struct Entry {
    source: PathBuf,
    relative: PathBuf,
    hash: Option<[u8; 32]>,
}

pub(crate) fn regular(file: &Path) -> io::Result<File> {
    require(plain(file, false)?)?;
    let input = File::open(file)?;
    single_link(&input)?;
    Ok(input)
}

pub(crate) fn single_link(input: &File) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        require(input.metadata()?.nlink() == 1)?;
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
        };
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        if unsafe { GetFileInformationByHandle(input.as_raw_handle(), &mut info) } == 0 {
            return Err(io::Error::last_os_error());
        }
        require(info.nNumberOfLinks == 1)?;
    }
    Ok(())
}

fn digest(file: &Path) -> io::Result<[u8; 32]> {
    let mut hash = Sha256::new();
    let mut input = regular(file)?;
    let mut buffer = [0; 65536];
    loop {
        let n = input.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
    }
    Ok(hash.finalize().into())
}

fn check_tree(path: &Path) -> io::Result<()> {
    if plain(path, true)? {
        for child in fs::read_dir(path)? {
            check_tree(&child?.path())?
        }
        Ok(())
    } else {
        regular(path).map(drop)
    }
}

fn collect(list: &mut Vec<Entry>, root: &Path, relative: &Path) -> io::Result<()> {
    let source = root.join(relative);
    let dir = plain(&source, true)?;
    let hash = if dir { None } else { Some(digest(&source)?) };
    list.push(Entry {
        source: source.clone(),
        relative: relative.to_owned(),
        hash,
    });
    if dir {
        for child in fs::read_dir(source)? {
            collect(list, root, &relative.join(child?.file_name()))?
        }
    }
    Ok(())
}

impl Entry {
    fn copy(&self, stage: &Path) -> io::Result<()> {
        let to = stage.join(&self.relative);
        if let Some(hash) = self.hash {
            let mut output = File::create_new(&to)?;
            #[cfg(unix)]
            if self.relative.starts_with("logs") {
                use std::os::unix::fs::PermissionsExt;
                output.set_permissions(fs::Permissions::from_mode(0o600))?;
            }
            io::copy(&mut regular(&self.source)?, &mut output)?;
            output.sync_all()?;
            require(digest(&to)? == hash)
        } else {
            #[cfg(unix)]
            if self.relative == Path::new("logs")
                || self.relative == Path::new(crate::app_log::FOLDER)
            {
                use std::os::unix::fs::DirBuilderExt;
                return fs::DirBuilder::new().mode(0o700).create(to);
            }
            fs::create_dir(to)
        }
    }

    fn remove(&self) -> io::Result<()> {
        directory(self.source.parent().unwrap())?;
        if let Some(hash) = self.hash {
            require(digest(&self.source)? == hash)?;
            fs::remove_file(&self.source)
        } else {
            require(plain(&self.source, true)?)?;
            match fs::remove_dir(&self.source) {
                Err(err)
                    if (self.relative == Path::new("logs")
                        || self.relative == Path::new(crate::app_log::FOLDER))
                        && err.kind() == ErrorKind::DirectoryNotEmpty =>
                {
                    Ok(())
                }
                result => result,
            }
        }
    }
}

fn sync_dir(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    File::open(path)?.sync_all()?;
    #[cfg(not(unix))]
    directory(path)?;
    Ok(())
}

#[cfg(target_os = "macos")]
fn publish(stage: &Path, target: &Path) -> io::Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    unsafe extern "C" {
        fn renamex_np(
            from: *const std::ffi::c_char,
            to: *const std::ffi::c_char,
            flags: u32,
        ) -> i32;
    }
    const RENAME_EXCL: u32 = 4;
    let from = CString::new(stage.as_os_str().as_bytes())?;
    let to = CString::new(target.as_os_str().as_bytes())?;
    if unsafe { renamex_np(from.as_ptr(), to.as_ptr(), RENAME_EXCL) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(windows)]
fn publish(stage: &Path, target: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    if unsafe {
        windows_sys::Win32::Storage::FileSystem::MoveFileExW(
            wide(stage).as_ptr(),
            wide(target).as_ptr(),
            windows_sys::Win32::Storage::FileSystem::MOVEFILE_WRITE_THROUGH,
        )
    } != 0
    {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
fn publish(stage: &Path, target: &Path) -> io::Result<()> {
    require(!exists(target)?)?;
    fs::rename(stage, target)
}

pub fn plugin_restart(program: &Path) -> Command {
    let mut command = Command::new(program);
    command.env_remove(REQUEST).env(PLUGIN_RESTART, "1");
    command
}

pub fn request() -> Launch {
    let relocation = std::env::var(REQUEST);
    let restart = std::env::var(PLUGIN_RESTART);
    std::env::remove_var(REQUEST);
    std::env::remove_var(PLUGIN_RESTART);
    match relocation {
        Ok(plan) => Launch::Relocate(plan),
        Err(_) if restart.as_deref() == Ok("1") => Launch::PluginRestart,
        Err(_) => Launch::Normal,
    }
}

fn alert(message: &str) {
    rfd::MessageDialog::new()
        .set_title("CasterWall")
        .set_description(message)
        .show();
}

fn leftover(name: &std::ffi::OsStr) -> bool {
    name.to_str()
        .and_then(|name| name.strip_prefix(".tmp"))
        .is_some_and(|rest| {
            rest.len() == 6 && rest.bytes().all(|byte| byte.is_ascii_alphanumeric())
        })
}

pub(crate) fn sweep(dir: &Path) {
    if !fs::symlink_metadata(dir).is_ok_and(|metadata| metadata.file_type().is_dir()) {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if leftover(&entry.file_name()) && entry.file_type().is_ok_and(|kind| kind.is_file()) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

pub fn startup(base: &Path, system: &Path, launch: Launch) -> Result<Paths, StartupError> {
    static LOCK: std::sync::OnceLock<File> = std::sync::OnceLock::new();
    LOCK.set(lock(base, &launch)?)
        .map_err(|_| StartupError::InUse)?;
    let paths = resolve(base)?;
    require(
        paths.root == base
            || paths
                .root
                .file_name()
                .is_some_and(|name| name == "CasterWall"),
    )?;
    for dir in BTreeSet::from([base, paths.root.as_path(), paths.shared.as_path()]) {
        sweep(dir);
        sweep(&dir.join(crate::wall::LARGER_SLOTS_FOLDER));
    }
    if let Launch::Relocate(request) = launch {
        let plan: Plan = serde_json::from_str(&request).map_err(|_| StartupError::DataFolder)?;
        if let Some(language) = settings::read::<String>(&paths.shared.join(locale::FILE))
            .and_then(|s| locale::Locale::parse(&s))
        {
            locale::set(language);
        }
        match plan.apply(base,system) {
            Ok(true) => {}
            Ok(false) => alert(locale::tr("The new folder is active. Some originals may remain. Check both folders before removing any files.")),
            Err(_) => alert(locale::tr("The folder change failed. Original data was kept. Check both locations, permissions, links and free space before trying again.")),
        }
    }
    resolve(base).map_err(Into::into)
}


