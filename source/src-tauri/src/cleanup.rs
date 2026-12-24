use crate::{emfont, saved};
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

pub(crate) fn plain(path: &Path, directory: bool) -> io::Result<bool> {
    let meta = match path.symlink_metadata() {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return Ok(false);
        }
    }
    Ok(if directory {
        meta.is_dir()
    } else {
        meta.is_file()
    })
}

fn entries(dir: &Path) -> io::Result<Vec<PathBuf>> {
    if !plain(dir, true)? {
        return Ok(Vec::new());
    }
    fs::read_dir(dir)?
        .map(|item| item.map(|entry| entry.path()))
        .collect()
}

fn name(path: &Path) -> &str {
    path.file_name().and_then(|v| v.to_str()).unwrap_or("")
}

pub(crate) fn valid_font_file(path: &Path) -> io::Result<bool> {
    let data = fs::read(path)?;
    Ok(match name(path) {
        "jf-openhuninn-2.1.ttf" => Sha256::digest(&data)[..] == crate::viewer::FONT_HASH,
        "style.css" => {
            let parent = path.parent().unwrap();
            let family = parent.parent().unwrap();
            if name(family) == "google" {
                crate::fonts::google_faces(&data, name(parent)).is_some()
            } else {
                emfont::weight(name(family))
                    .is_some_and(|weight| emfont::stylesheet(&data, name(family), weight).is_some())
            }
        }
        _ => emfont::valid_woff2(&data),
    })
}

fn fonts(root: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
    if !plain(root, true)? {
        return Ok(());
    }
    font_files(&root.join("fonts"), |path, _| {
        if valid_font_file(&path)? {
            files.push(path);
        }
        Ok(())
    })
}

pub(crate) fn font_files(
    dir: &Path,
    mut visit: impl FnMut(PathBuf, fs::Metadata) -> io::Result<()>,
) -> io::Result<()> {
    let mut cached = |path: PathBuf, limit: u64| -> io::Result<()> {
        if plain(&path, false)? {
            let meta = path.metadata()?;
            if meta.len() <= limit {
                visit(path, meta)?;
            }
        }
        Ok(())
    };
    if !plain(dir, true)? {
        return Ok(());
    }
    cached(dir.join("jf-openhuninn-2.1.ttf"), 24 << 20)?;
    for family in entries(&dir.join("google"))? {
        let id = name(&family);
        if crate::fonts::google_url(id).is_none() {
            continue;
        }
        for path in entries(&family)? {
            if name(&path) == "style.css" {
                cached(path, 2 << 20)?;
            } else if name(&path)
                .strip_suffix(".woff2")
                .is_some_and(|key| key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit()))
            {
                cached(path, 8 << 20)?;
            }
        }
    }
    for family in entries(&dir.join("emfont"))? {
        let id = name(&family);
        let Some(weight) = emfont::weight(id) else {
            continue;
        };
        if !plain(&family, true)? {
            continue;
        }
        for path in entries(&family.join(weight.to_string()))? {
            if name(&path) == "style.css" {
                cached(path, 2 << 20)?;
            } else if plain(&path, true)? {
                for file in entries(&path)? {
                    if emfont::shard(&format!("{weight}/{}/{}", name(&path), name(&file)), weight)
                        .is_some()
                    {
                        cached(file, 8 << 20)?;
                    }
                }
            }
        }
    }
    Ok(())
}

pub fn clear(base: &Path, current: &Path, cache: &Path) -> io::Result<()> {
    let mut files = Vec::new();
    if current != base && (name(current) != "CasterWall" || !plain(current, true)?) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    for dir in [base, current] {
        if !plain(dir, true)? {
            continue;
        }
        crate::wall::clear_larger_slots(dir)?;
        for entry in saved::FILES.iter().filter(|entry| entry.cleared) {
            let file = dir.join(entry.name);
            let removable = match entry.valid {
                Some(valid) => plain(&file, false)? && valid(&file),
                None => {
                    dir == base
                        && entry.home == saved::Home::Shared
                        && entry.kind == saved::Kind::File
                        && entry.name != crate::archive::policy::FILE
                        && plain(&file, false)?
                }
            };
            if removable {
                files.push(file);
            }
        }
    }
    crate::archive::policy::remove(base)?;
    crate::whispers::clear_all(base)?;
    fonts(cache, &mut files)?;
    files.sort();
    files.dedup();
    for file in files {
        fs::remove_file(file)?;
    }
    Ok(())
}


