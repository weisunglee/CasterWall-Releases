use crate::{app_log, cleanup};
use std::{
    collections::HashMap,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::SystemTime,
};

const LIMIT: u64 = 50_000_000;

fn safe_path(dir: &Path, file: &Path) -> bool {
    file.starts_with(dir)
        && file
            .ancestors()
            .take_while(|p| p.starts_with(dir))
            .all(|p| match p.symlink_metadata() {
                Ok(_) => cleanup::plain(p, p != file).unwrap_or(false),
                Err(error) => error.kind() == io::ErrorKind::NotFound,
            })
}

#[derive(Default)]
struct Index {
    entries: HashMap<PathBuf, (SystemTime, u64)>,
    bytes: u64,
}

impl Index {
    fn record(&mut self, path: PathBuf, time: SystemTime, size: u64) {
        if let Some((_, old)) = self.entries.insert(path, (time, size)) {
            self.bytes -= old;
        }
        self.bytes += size;
    }

    fn scan(dir: &Path) -> io::Result<Self> {
        let mut index = Self::default();
        cleanup::font_files(dir, |file, meta| {
            index.record(file, meta.modified()?, meta.len());
            Ok(())
        })?;
        Ok(index)
    }

    fn trim(&mut self, dir: &Path, limit: u64) -> io::Result<()> {
        if self.bytes <= limit {
            return Ok(());
        }
        let mut files: Vec<_> = self
            .entries
            .iter()
            .map(|(path, (time, _))| (*time, path.clone()))
            .collect();
        files.sort_unstable();
        let mut evicted = 0;
        for (_, file) in files {
            if self.bytes <= limit {
                break;
            }
            if !safe_path(dir, &file) {
                continue;
            }
            if cleanup::plain(&file, false)? {
                let meta = file.metadata()?;
                let (time, size) = self.entries[&file];
                if meta.len() != size || meta.modified()? != time {
                    continue;
                }
                if !cleanup::valid_font_file(&file)? {
                    self.entries.remove(&file);
                    self.bytes -= size;
                    continue;
                }
                fs::remove_file(&file)?;
                evicted += size;
            }
            if let Some((_, size)) = self.entries.remove(&file) {
                self.bytes -= size;
            }
        }
        if let Some(log) = app_log::active().filter(|_| evicted > 0) {
            log.event(
                app_log::Level::Info,
                "fonts",
                "cache_evicted",
                Some(("bytes", evicted)),
            );
        }
        Ok(())
    }
}

#[derive(Clone)]
pub struct Cache {
    dir: PathBuf,
    index: Arc<Mutex<Option<Index>>>,
}

impl Cache {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            index: Default::default(),
        }
    }
    pub fn join(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }
    pub async fn read(&self, path: PathBuf, limit: u64) -> Option<Vec<u8>> {
        let dir = self.dir.clone();
        tokio::task::spawn_blocking(move || {
            if !safe_path(&dir, &path) || path.metadata().ok()?.len() > limit {
                return None;
            }
            fs::read(path).ok()
        })
        .await
        .ok()
        .flatten()
    }



    pub fn touch(&self, file: PathBuf) {
        let cache = self.clone();
        tokio::task::spawn_blocking(move || {
            let _ = cache.write(Some(file), None);
        });
    }

    pub async fn update(&self, file: Option<PathBuf>, bytes: Option<Vec<u8>>) -> Option<Vec<u8>> {
        let cache = self.clone();
        tokio::task::spawn_blocking(move || {
            let _ = cache.write(file, bytes.as_deref());
            bytes
        })
        .await
        .ok()
        .flatten()
    }
    fn write(&self, file: Option<PathBuf>, bytes: Option<&[u8]>) -> io::Result<()> {
        let mut guard = self.index.lock().unwrap();
        if guard.is_none() {
            *guard = Some(Index::scan(&self.dir)?);
        }
        let index = guard.as_mut().unwrap();
        let blocked = crate::viewer::CACHE_WRITES_BLOCKED.lock().unwrap();
        if *blocked {
            return Ok(());
        }
        if let Some(file) = file {
            if !safe_path(&self.dir, &file) {
                return Ok(());
            }
            if let Some(bytes) = bytes {
                let dir = file.parent().unwrap();
                fs::create_dir_all(dir)?;
                let mut temp = tempfile::NamedTempFile::new_in(dir)?;
                temp.write_all(bytes)?;
                temp.persist(&file)?;
            } else {
                if index
                    .entries
                    .get(&file)
                    .is_some_and(|(used, _)| used.elapsed().is_ok_and(|age| age.as_secs() < 1))
                {
                    return Ok(());
                }
                fs::OpenOptions::new()
                    .write(true)
                    .open(&file)?
                    .set_modified(SystemTime::now())?;
            }
            let meta = file.metadata()?;
            index.record(file, meta.modified()?, meta.len());
        }
        index.trim(&self.dir, LIMIT)
    }
}


