use std::{
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
};

fn candidate(root: &Path, recorded: &Path, version: &str) -> Option<PathBuf> {
    let directory = recorded.parent()?.file_name()?.to_str()?;
    let prefix = format!("CasterWall-{version}-updater-");
    let nonce = directory.strip_prefix(&prefix)?;
    if !root.is_absolute()
        || root
            .components()
            .any(|part| part == std::path::Component::ParentDir)
        || nonce.len() != 6
        || !nonce.bytes().all(|b| b.is_ascii_alphanumeric())
    {
        return None;
    }
    let path = root
        .join(directory)
        .join(format!("CasterWall-{version}-installer.exe"));
    (recorded.as_os_str() == path.as_os_str()).then_some(path)
}

fn clean(
    root: &Path,
    recorded: &Path,
    version: &str,
    verify: impl FnOnce(&[u8]) -> bool,
) -> io::Result<()> {
    let path = candidate(root, recorded, version).ok_or(io::ErrorKind::InvalidInput)?;
    let parent = path.parent().unwrap();
    let mut guards = Vec::new();
    for dir in parent.ancestors().collect::<Vec<_>>().into_iter().rev() {
        guards.push(platform::open(dir, true, dir == parent)?);
    }
    let file = platform::open(&path, false, true)?;
    const LIMIT: u64 = 256 * 1024 * 1024;
    if !(1..=LIMIT).contains(&file.metadata()?.len()) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = Vec::new();
    (&file).take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT || !verify(&bytes) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    platform::delete(file, &path, false)?;
    let _ = platform::delete(guards.pop().unwrap(), parent, true);
    Ok(())
}

#[cfg(windows)]
pub(crate) mod platform {
    use super::*;
    use std::os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    };
    use windows_sys::Win32::Storage::FileSystem::*;

    pub fn open(path: &Path, directory: bool, remove: bool) -> io::Result<File> {
        let access = if directory {
            FILE_READ_ATTRIBUTES
        } else {
            FILE_GENERIC_READ
        };
        let file = File::options()
            .access_mode(access | if remove { DELETE } else { 0 })
            .share_mode(if directory { FILE_SHARE_READ } else { 0 })
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
            .open(path)?;
        let meta = file.metadata()?;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 || meta.is_dir() != directory
        {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        if !directory {
            let mut info = BY_HANDLE_FILE_INFORMATION::default();
            if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0
                || info.nNumberOfLinks != 1
            {
                return Err(io::ErrorKind::InvalidInput.into());
            }
        }
        Ok(file)
    }

    pub fn delete(file: File, _: &Path, _: bool) -> io::Result<()> {
        let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
        if unsafe {
            SetFileInformationByHandle(
                file.as_raw_handle(),
                FileDispositionInfo,
                (&raw const disposition).cast(),
                size_of_val(&disposition) as u32,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

#[cfg(windows)]
const RECEIPT_KEY: &str = r"Software\HannyaStudio\CasterWall\Update";

#[cfg(windows)]
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

#[cfg(windows)]
fn clear_receipt(path: &Path) {
    use windows_sys::Win32::System::Registry::*;
    if receipt("Installer").as_deref() == Some(path) {
        for name in ["Installer", "Application"] {
            unsafe {
                RegDeleteKeyValueW(
                    HKEY_CURRENT_USER,
                    wide(RECEIPT_KEY).as_ptr(),
                    wide(name).as_ptr(),
                );
            }
        }
    }
}

#[cfg(windows)]
fn receipt(name: &str) -> Option<PathBuf> {
    use windows_sys::Win32::System::Registry::*;
    let mut value = [0u16; 1024];
    let mut len = size_of_val(&value) as u32;
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(RECEIPT_KEY).as_ptr(),
            wide(name).as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            value.as_mut_ptr().cast(),
            &mut len,
        )
    };
    if result != 0 || len < 4 || len % 2 != 0 {
        return None;
    }
    String::from_utf16(&value[..len as usize / 2 - 1])
        .ok()
        .map(PathBuf::from)
}

#[cfg(windows)]
pub fn after_launch(app: tauri::AppHandle) {
    use tauri_plugin_updater::UpdaterExt;
    if cfg!(dev) {
        return;
    }
    let version = env!("CARGO_PKG_VERSION");
    let Some(path) = receipt("Installer") else {
        return;
    };
    let root = std::env::temp_dir();
    if receipt("Application").is_none_or(|app| std::env::current_exe().ok().as_ref() != Some(&app))
        || candidate(&root, &path, version).is_none()
    {
        return;
    }
    tauri::async_runtime::spawn(async move {
        let Ok(updater) = app
            .updater_builder()
            .version_comparator(|current, release| release.version == current)
            .build()
        else {
            return;
        };
        let Ok(Some(update)) = crate::updates::installed_release(&updater, version).await else {
            return;
        };
        for delay in [0, 2, 8] {
            tokio::time::sleep(std::time::Duration::from_secs(delay)).await;
            let (root, path, update) = (root.clone(), path.clone(), update.clone());
            let result = tauri::async_runtime::spawn_blocking(move || {
                let result = clean(&root, &path, version, |bytes| update.verify(bytes).is_ok());
                if result.is_ok()
                    || result
                        .as_ref()
                        .is_err_and(|err| err.kind() == io::ErrorKind::NotFound)
                {
                    clear_receipt(&path);
                }
                result
            })
            .await;
            if !matches!(result, Ok(Err(ref error)) if matches!(error.raw_os_error(), Some(5 | 32 | 33)))
            {
                break;
            }
        }
    });
}




