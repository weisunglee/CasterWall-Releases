use super::package::{self, Manifest, Package};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

pub const FOLDER: &str = "plugins";
const RECEIPT: &str = "package.sha256";
pub const STATE: &str = "plugins.json";
pub const ADOPTED: &str = "plugins-adopted.json";

#[derive(Clone, Copy, Deserialize, Serialize)]
struct Entry {
    enabled: bool,
}

pub struct Installed {
    pub manifest: Manifest,
    pub enabled: bool,
}

fn state(base: &Path) -> BTreeMap<String, Entry> {
    crate::settings::read(&base.join(STATE)).unwrap_or_default()
}

fn folder(base: &Path, id: &str) -> io::Result<PathBuf> {
    if !package::identifier(id) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(base.join(FOLDER).join(id))
}

fn limited(file: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let metadata = file.symlink_metadata()?;
    if !metadata.file_type().is_file() || metadata.len() > limit {
        return Err(io::ErrorKind::InvalidData.into());
    }
    fs::read(file)
}

fn manifest(base: &Path, id: &str) -> Option<Manifest> {
    let data = limited(&folder(base, id).ok()?.join(package::MANIFEST), 64 << 10).ok()?;
    Manifest::parse(&data).ok().filter(|found| found.id == id)
}

pub fn list(base: &Path) -> Vec<Installed> {
    state(base)
        .into_iter()
        .filter_map(|(id, entry)| {
            Some(Installed {
                manifest: manifest(base, &id)?,
                enabled: entry.enabled,
            })
        })
        .collect()
}

pub fn package_sha256(base: &Path, id: &str) -> Option<String> {
    let bytes = limited(&folder(base, id).ok()?.join(RECEIPT), 64).ok()?;
    if bytes.len() != 64
        || !bytes
            .iter()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    {
        return None;
    }
    String::from_utf8(bytes).ok()
}

pub fn module(base: &Path, id: &str) -> io::Result<Vec<u8>> {
    limited(&folder(base, id)?.join(package::MODULE), 16 << 20)
}

pub fn catalog(base: &Path, id: &str, tag: &str) -> BTreeMap<String, String> {
    folder(base, id)
        .and_then(|dir| {
            limited(
                &dir.join(package::CATALOGS).join(format!("{tag}.json")),
                256 << 10,
            )
        })
        .ok()
        .and_then(|data| package::dictionary(&data))
        .unwrap_or_default()
}

pub fn install(base: &Path, package: &Package) -> io::Result<()> {
    install_enabled(base, package, true)
}

pub(super) fn install_enabled(base: &Path, package: &Package, enabled: bool) -> io::Result<()> {
    let target = folder(base, &package.manifest.id)?;
    let parent = base.join(FOLDER);
    fs::create_dir_all(&parent)?;
    let transaction = tempfile::tempdir_in(&parent)?;
    let staged = transaction.path().join("new");
    let previous = transaction.path().join("previous");
    fs::create_dir(&staged)?;
    fs::write(staged.join(RECEIPT), &package.sha256)?;
    fs::write(
        staged.join(package::MANIFEST),
        serde_json::to_vec(&package.manifest)?,
    )?;
    fs::write(staged.join(package::MODULE), &package.module)?;
    if !package.catalogs.is_empty() {
        let catalogs = staged.join(package::CATALOGS);
        fs::create_dir(&catalogs)?;
        for (tag, data) in &package.catalogs {
            fs::write(catalogs.join(format!("{tag}.json")), data)?;
        }
    }
    let mut entries = state(base);
    entries.insert(package.manifest.id.clone(), Entry { enabled });
    let replacing = match fs::rename(&target, &previous) {
        Ok(()) => true,
        Err(error) if error.kind() == io::ErrorKind::NotFound => false,
        Err(error) => return Err(error),
    };
    let result = fs::rename(&staged, &target).and_then(|()| {
        crate::settings::write(&base.join(STATE), &entries).inspect_err(|_| {
            let _ = fs::rename(&target, &staged);
        })
    });
    if result.is_err() && replacing && fs::rename(&previous, &target).is_err() {
        let _ = transaction.keep();
    }
    result
}

fn discard(target: &Path) -> io::Result<()> {
    match target.symlink_metadata() {
        Ok(metadata) if metadata.file_type().is_dir() => fs::remove_dir_all(target),
        Ok(_) => fs::remove_file(target),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn secured(dir: &Path) -> io::Result<()> {
    #[cfg(unix)]
    fs::File::open(dir)?.sync_all()?;
    #[cfg(not(unix))]
    dir.symlink_metadata()?;
    Ok(())
}

fn duplicate(source: &Path, target: &Path, limit: u64) -> io::Result<()> {
    use io::Write;
    let data = limited(source, limit)?;
    let mut output = fs::File::create_new(target)?;
    output.write_all(&data)?;
    output.sync_all()?;
    drop(output);
    if limited(target, limit)? != limited(source, limit)? {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(())
}

fn copy(source: &Path, target: &Path) -> io::Result<()> {
    fs::create_dir_all(target)?;
    duplicate(
        &source.join(package::MANIFEST),
        &target.join(package::MANIFEST),
        64 << 10,
    )?;
    duplicate(
        &source.join(package::MODULE),
        &target.join(package::MODULE),
        16 << 20,
    )?;
    if limited(&source.join(RECEIPT), 64).is_ok() {
        duplicate(&source.join(RECEIPT), &target.join(RECEIPT), 64)?;
    }
    let catalogs = source.join(package::CATALOGS);
    if catalogs
        .symlink_metadata()
        .is_ok_and(|found| found.is_dir())
    {
        let folder = target.join(package::CATALOGS);
        fs::create_dir(&folder)?;
        for entry in fs::read_dir(&catalogs)? {
            let name = entry?.file_name();
            let known = name
                .to_str()
                .and_then(|name| name.strip_suffix(".json"))
                .is_some_and(|tag| crate::locale::Locale::parse(tag).is_some());
            if known && limited(&catalogs.join(&name), 256 << 10).is_ok() {
                duplicate(&catalogs.join(&name), &folder.join(&name), 256 << 10)?;
            }
        }
        secured(&folder)?;
    }
    secured(target)
}

pub fn adopt(base: &Path, from: &Path) -> io::Result<()> {
    let record = base.join(ADOPTED);
    if record.symlink_metadata().is_ok() {
        return Ok(());
    }
    let moved = if from == base {
        BTreeMap::new()
    } else {
        state(from)
    };
    let mut adopted = Vec::new();
    if !moved.is_empty() {
        let parent = base.join(FOLDER);
        fs::create_dir_all(&parent)?;
        let transaction = tempfile::tempdir_in(&parent)?;
        let (staging, replaced) = (
            transaction.path().join("new"),
            transaction.path().join("previous"),
        );
        fs::create_dir(&staging)?;
        fs::create_dir(&replaced)?;
        let mut entries = state(base);
        let mut staged = Vec::new();
        for (id, entry) in &moved {
            let (Some(found), Ok(source), Ok(target)) =
                (manifest(from, id), folder(from, id), folder(base, id))
            else {
                continue;
            };
            let newer = entries.contains_key(id)
                && manifest(base, id).is_some_and(|kept| {
                    package::release(&kept.version) > package::release(&found.version)
                });
            if newer || copy(&source, &staging.join(id)).is_err() {
                continue;
            }
            staged.push((id, target, *entry));
        }
        secured(&staging)?;
        for (id, target, entry) in staged {
            let previous = replaced.join(id);
            let replacing = match fs::rename(&target, &previous) {
                Ok(()) => true,
                Err(error) if error.kind() == io::ErrorKind::NotFound => false,
                Err(_) => continue,
            };
            if fs::rename(staging.join(id), &target).is_err() {
                if replacing && fs::rename(&previous, &target).is_err() {
                    let _ = transaction.keep();
                    return Err(io::ErrorKind::Other.into());
                }
                continue;
            }
            entries.insert(id.clone(), entry);
            adopted.push(id.clone());
        }
        if !adopted.is_empty() {
            secured(&parent)?;
            crate::settings::write(&base.join(STATE), &entries)?;
        }
    }
    crate::settings::write(
        &record,
        &serde_json::json!({"folder": from.to_string_lossy(), "plugins": adopted}),
    )?;
    let _ = secured(base);
    if adopted.is_empty() {
        return Ok(());
    }
    let left: BTreeMap<_, _> = moved
        .iter()
        .filter(|(id, _)| !adopted.contains(id))
        .collect();
    let listed = if left.is_empty() {
        fs::remove_file(from.join(STATE))
    } else {
        crate::settings::write(&from.join(STATE), &left)
    };
    if listed.is_ok() {
        for id in &adopted {
            if let Ok(source) = folder(from, id) {
                let _ = discard(&source);
            }
        }
        let _ = fs::remove_dir(from.join(FOLDER));
    }
    Ok(())
}

pub fn enable(base: &Path, id: &str, enabled: bool) -> io::Result<()> {
    let mut entries = state(base);
    let entry = entries.get_mut(id).ok_or(io::ErrorKind::NotFound)?;
    entry.enabled = enabled;
    crate::settings::write(&base.join(STATE), &entries)
}

pub fn remove(base: &Path, id: &str) -> io::Result<()> {
    let target = folder(base, id)?;
    let mut entries = state(base);
    entries.remove(id).ok_or(io::ErrorKind::NotFound)?;
    crate::settings::write(&base.join(STATE), &entries)?;
    discard(&target)
}


