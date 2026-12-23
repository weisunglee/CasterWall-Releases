use chrono::{DateTime, Days, Local, NaiveDate};
use std::{
    fs::{self, File},
    io::{self, ErrorKind, Read, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::mpsc::{self, RecvTimeoutError, SyncSender},
    time::Duration,
};
use tokio::sync::oneshot;

const HEADER: &[u8] = b"# CasterWall plugin log v1\n";
const LIMIT: u64 = 20_000_000;
pub(super) const QUEUE: usize = 256;

pub(super) enum Task {
    Line(u64, String, tokio::sync::OwnedSemaphorePermit),
    Flush(mpsc::Sender<()>),
    Open(oneshot::Sender<bool>),
    Clear {
        exiting: bool,
        reply: oneshot::Sender<bool>,
    },
}

pub(super) fn start(root: PathBuf) -> Option<SyncSender<Task>> {
    let (send, inbox) = mpsc::sync_channel(QUEUE);
    std::thread::Builder::new()
        .name("plugin-log".into())
        .spawn(move || {
            let mut last = None;
            loop {
                let today = Local::now().date_naive();
                if last != Some(today) {
                    let _ = maintain(&root, today, false, &[]);
                    last = Some(today);
                }
                let first = match inbox.recv_timeout(Duration::from_secs(60)) {
                    Ok(task) => task,
                    Err(RecvTimeoutError::Timeout) => continue,
                    Err(RecvTimeoutError::Disconnected) => break,
                };
                let mut batch = Vec::new();
                for task in std::iter::once(first).chain(inbox.try_iter().take(QUEUE)) {
                    match task {
                        Task::Flush(done) => {
                            flush(&root, &mut batch);
                            let _ = done.send(());
                        }
                        Task::Line(at, text, _slot) => batch.push((at, text)),
                        Task::Open(reply) => {
                            flush(&root, &mut batch);
                            let _ = reply.send(show(&root).is_ok());
                        }
                        Task::Clear { exiting, reply } => {
                            batch.clear();
                            let cleared =
                                maintain(&root, Local::now().date_naive(), true, &[]).is_ok();
                            let _ = reply.send(cleared);
                            if exiting && cleared {
                                return;
                            }
                        }
                    }
                }
                flush(&root, &mut batch);
            }
        })
        .ok()?;
    Some(send)
}

fn flush(root: &Path, batch: &mut Vec<(u64, String)>) {
    let mut lines = Vec::new();
    let mut day = None;
    for (at, text) in batch.drain(..) {
        let Some(time) = DateTime::from_timestamp_millis(at as i64) else {
            continue;
        };
        let time = time.with_timezone(&Local);
        let date = time.date_naive();
        if let Some(previous) = day.replace(date).filter(|previous| *previous != date) {
            let _ = maintain(root, previous, false, &lines);
            lines.clear();
        }
        let _ = writeln!(lines, "{} {text}", time.format("%Y-%m-%d %H:%M:%S%.3f %:z"));
    }
    if let Some(day) = day {
        let _ = maintain(root, day, false, &lines);
    }
}

fn show(root: &Path) -> io::Result<()> {
    let folder = Folder::open(root, true)?;
    #[cfg(windows)]
    let mut command = Command::new(
        PathBuf::from(std::env::var_os("SystemRoot").ok_or(ErrorKind::NotFound)?)
            .join("explorer.exe"),
    );
    #[cfg(not(windows))]
    let mut command = Command::new("/usr/bin/open");
    command.arg(&folder.path);
    #[cfg(windows)]
    return command.spawn().map(drop);
    #[cfg(not(windows))]
    if command.status()?.success() {
        Ok(())
    } else {
        Err(ErrorKind::Other.into())
    }
}

fn date(name: &str) -> Option<NaiveDate> {
    let day = name.strip_prefix("plugins-")?.strip_suffix(".log")?;
    let parsed = NaiveDate::parse_from_str(day, "%Y-%m-%d").ok()?;
    (parsed.to_string() == day && day.len() == 10).then_some(parsed)
}

fn marked(file: &mut File) -> io::Result<bool> {
    let mut header = [0; HEADER.len()];
    if file.metadata()?.len() < HEADER.len() as u64 {
        return Ok(false);
    }
    file.read_exact(&mut header)?;
    Ok(header == HEADER)
}

pub(crate) fn owned(path: &Path) -> io::Result<bool> {
    if path
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(date)
        .is_none()
        || !crate::cleanup::plain(path, false)?
    {
        return Ok(false);
    }
    let mut file = crate::storage::regular(path)?;
    marked(&mut file)
}

fn maintain(root: &Path, today: NaiveDate, clear: bool, lines: &[u8]) -> io::Result<()> {
    let folder = match Folder::open(root, !lines.is_empty()) {
        Err(err) if err.kind() == ErrorKind::NotFound && lines.is_empty() => return Ok(()),
        result => result?,
    };
    let first = today
        .checked_sub_days(Days::new(6))
        .ok_or(ErrorKind::InvalidData)?;
    let mut kept = Vec::new();
    let mut total = 0u64;
    for entry in fs::read_dir(&folder.path)? {
        let name = entry?.file_name();
        let Some(name) = name.to_str() else { continue };
        let Some(day) = date(name) else { continue };
        if !crate::cleanup::plain(&folder.path.join(name), false)? {
            continue;
        }
        let mut file = folder.file(name, false, false)?;
        if !marked(&mut file)? {
            continue;
        }
        let size = file.metadata()?.len();
        drop(file);
        if clear || day < first || day > today {
            folder.remove(name)?;
        } else {
            total = total.saturating_add(size);
            kept.push((day, name.to_owned(), size));
        }
    }
    if clear {
        return Ok(());
    }
    kept.sort();
    let mut create = kept.last().is_none_or(|entry| entry.0 != today);
    for (day, name, size) in kept {
        let header = if create && !lines.is_empty() {
            HEADER.len() as u64
        } else {
            0
        };
        if total.saturating_add(header + lines.len() as u64) <= LIMIT {
            break;
        }
        folder.remove(&name)?;
        total -= size;
        create |= day == today;
    }
    if lines.is_empty() {
        return Ok(());
    }
    let mut out = folder.file(&format!("plugins-{today}.log"), true, create)?;
    if create {
        out.write_all(HEADER)?;
    } else if !marked(&mut out)? {
        return Err(ErrorKind::InvalidData.into());
    }
    out.write_all(lines)
}

struct Folder {
    path: PathBuf,
    #[cfg(unix)]
    handle: File,
    #[cfg(windows)]
    _guards: Vec<File>,
}

#[cfg(unix)]
impl Folder {
    fn open(root: &Path, create: bool) -> io::Result<Self> {
        use rustix::fs::{mkdirat, openat, Mode, OFlags};
        crate::storage::directory(root)?;
        let mut parent = File::open("/")?;
        let flags = OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        #[cfg(target_os = "macos")]
        let root = root.strip_prefix("/var").map_or_else(
            |_| root.to_owned(),
            |tail| Path::new("/private/var").join(tail),
        );
        for part in root.iter().skip(1) {
            parent = openat(&parent, part, flags, Mode::empty())?.into();
        }
        if create {
            match mkdirat(&parent, "logs", Mode::RWXU) {
                Ok(()) | Err(rustix::io::Errno::EXIST) => {}
                Err(err) => return Err(err.into()),
            }
        }
        let handle = openat(&parent, "logs", flags, Mode::empty())?.into();
        Ok(Self {
            path: root.join("logs"),
            handle,
        })
    }

    fn file(&self, name: &str, write: bool, create: bool) -> io::Result<File> {
        use rustix::fs::{openat, Mode, OFlags};
        let mut flags = OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
        if write {
            flags |= OFlags::RDWR | OFlags::APPEND;
        }
        if create {
            flags |= OFlags::CREATE | OFlags::EXCL;
        }
        let file: File = openat(&self.handle, name, flags, Mode::RUSR | Mode::WUSR)?.into();
        if !file.metadata()?.is_file() {
            return Err(ErrorKind::InvalidData.into());
        }
        crate::storage::single_link(&file)?;
        Ok(file)
    }

    fn remove(&self, name: &str) -> io::Result<()> {
        use rustix::fs::{unlinkat, AtFlags};
        let mut file = self.file(name, false, false)?;
        if !marked(&mut file)? {
            return Err(ErrorKind::InvalidData.into());
        }
        unlinkat(&self.handle, name, AtFlags::empty())?;
        Ok(())
    }
}

#[cfg(windows)]
impl Folder {
    fn open(root: &Path, create: bool) -> io::Result<Self> {
        use crate::update_cleanup::platform;
        crate::storage::directory(root)?;
        let mut guards = Vec::new();
        for dir in root.ancestors().collect::<Vec<_>>().into_iter().rev() {
            guards.push(platform::open(dir, true, false)?);
        }
        let path = root.join("logs");
        if create {
            match fs::create_dir(&path) {
                Err(err) if err.kind() == ErrorKind::AlreadyExists => {}
                result => result?,
            }
        }
        guards.push(platform::open(&path, true, false)?);
        Ok(Self {
            path,
            _guards: guards,
        })
    }

    fn file(&self, name: &str, write: bool, create: bool) -> io::Result<File> {
        use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT,
        };
        let file = File::options()
            .read(true)
            .append(write)
            .create_new(create)
            .share_mode(0)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(self.path.join(name))?;
        let meta = file.metadata()?;
        if !meta.is_file() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(ErrorKind::InvalidData.into());
        }
        crate::storage::single_link(&file)?;
        Ok(file)
    }

    fn remove(&self, name: &str) -> io::Result<()> {
        use crate::update_cleanup::platform;
        let path = self.path.join(name);
        let mut file = platform::open(&path, false, true)?;
        if !marked(&mut file)? {
            return Err(ErrorKind::InvalidData.into());
        }
        platform::delete(file, &path, false)
    }
}


