use super::*;

#[derive(Clone)]
pub struct ProtectedSnapshot {
    pub files: HashMap<String, Option<Vec<u8>>>,
    #[cfg(unix)]
    modes: HashMap<String, u32>,
}

enum ProtectedPathState {
    RegularFile(PathBuf),
    Missing,
    SymlinkViolation(PathBuf),
    TypeViolation(PathBuf),
    Invalid,
}

fn normalized_relative_components(rel: &str) -> Option<Vec<std::ffi::OsString>> {
    if rel.is_empty() || rel.starts_with('/') || rel.contains("..") {
        return None;
    }
    let mut parts = Vec::new();
    for comp in Path::new(rel).components() {
        match comp {
            std::path::Component::CurDir => continue,
            std::path::Component::Normal(p) => parts.push(p.to_os_string()),
            std::path::Component::ParentDir
            | std::path::Component::RootDir
            | std::path::Component::Prefix(_) => return None,
        }
    }
    if parts.is_empty() { None } else { Some(parts) }
}

fn inspect_protected_path(canon_cwd: &Path, rel: &str) -> ProtectedPathState {
    let Some(parts) = normalized_relative_components(rel) else {
        return ProtectedPathState::Invalid;
    };
    let mut cur = canon_cwd.to_path_buf();
    let last_idx = parts.len() - 1;
    for (idx, part) in parts.iter().enumerate() {
        cur.push(part);
        match std::fs::symlink_metadata(&cur) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return ProtectedPathState::SymlinkViolation(cur);
                }
                if idx < last_idx {
                    if !meta.is_dir() {
                        return ProtectedPathState::TypeViolation(cur);
                    }
                } else if !meta.is_file() {
                    return ProtectedPathState::TypeViolation(cur);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return ProtectedPathState::Missing;
            }
            Err(_) => {
                return ProtectedPathState::Invalid;
            }
        }
    }
    match std::fs::canonicalize(&cur) {
        Ok(canon_file) if canon_file.starts_with(canon_cwd) => {
            ProtectedPathState::RegularFile(canon_file)
        }
        _ => ProtectedPathState::Invalid,
    }
}

fn read_regular_nofollow(path: &Path) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW);
    }
    let mut file = opts.open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "not a regular file",
        ));
    }
    let mut buf = Vec::new();
    file.read_to_end(&mut buf)?;
    Ok(buf)
}

fn write_restored_safely(
    canon_cwd: &Path,
    rel: &str,
    bytes: &[u8],
    #[cfg(unix)] mode: Option<u32>,
) -> std::io::Result<()> {
    use std::io::Write;
    let parts = normalized_relative_components(rel).ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "invalid relative path")
    })?;
    let mut parent = canon_cwd.to_path_buf();
    for part in &parts[..parts.len() - 1] {
        parent.push(part);
        if let Ok(meta) = std::fs::symlink_metadata(&parent)
            && (meta.file_type().is_symlink() || !meta.is_dir())
        {
            std::fs::remove_file(&parent)?;
        }
    }
    std::fs::create_dir_all(&parent)?;
    let canon_parent = std::fs::canonicalize(&parent)?;
    if !canon_parent.starts_with(canon_cwd) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "parent directory escapes workspace",
        ));
    }
    let full = canon_parent.join(&parts[parts.len() - 1]);
    if let Ok(meta) = std::fs::symlink_metadata(&full)
        && meta.file_type().is_symlink()
    {
        std::fs::remove_file(&full)?;
    }
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW);
    }
    let mut file = opts.open(&full)?;
    file.write_all(bytes)?;
    #[cfg(unix)]
    if let Some(m) = mode {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&full, std::fs::Permissions::from_mode(m));
    }
    Ok(())
}

pub(crate) fn snapshot_protected(cwd: &Path, paths: &[String]) -> ProtectedSnapshot {
    let mut files = HashMap::new();
    #[cfg(unix)]
    let mut modes = HashMap::new();
    let Ok(canon_cwd) = std::fs::canonicalize(cwd) else {
        return ProtectedSnapshot {
            files,
            #[cfg(unix)]
            modes,
        };
    };
    for rel in paths {
        match inspect_protected_path(&canon_cwd, rel) {
            ProtectedPathState::RegularFile(full) => {
                #[cfg(unix)]
                if let Ok(meta) = std::fs::symlink_metadata(&full) {
                    use std::os::unix::fs::PermissionsExt;
                    modes.insert(rel.clone(), meta.permissions().mode());
                }
                let content = read_regular_nofollow(&full).ok();
                files.insert(rel.clone(), content);
            }
            ProtectedPathState::Missing
            | ProtectedPathState::SymlinkViolation(_)
            | ProtectedPathState::TypeViolation(_) => {
                files.insert(rel.clone(), None);
            }
            ProtectedPathState::Invalid => continue,
        }
    }
    ProtectedSnapshot {
        files,
        #[cfg(unix)]
        modes,
    }
}

pub(crate) fn check_and_restore_protected(cwd: &Path, snap: &ProtectedSnapshot) -> Vec<String> {
    let mut violations = Vec::new();
    let Ok(canon_cwd) = std::fs::canonicalize(cwd) else {
        return violations;
    };
    for (rel, original) in &snap.files {
        match inspect_protected_path(&canon_cwd, rel) {
            ProtectedPathState::RegularFile(full) => {
                let now = read_regular_nofollow(&full).ok();
                if &now != original {
                    violations.push(rel.clone());
                    match original {
                        Some(bytes) => {
                            let _ = write_restored_safely(
                                &canon_cwd,
                                rel,
                                bytes,
                                #[cfg(unix)]
                                snap.modes.get(rel).copied(),
                            );
                        }
                        None => {
                            let _ = std::fs::remove_file(&full);
                        }
                    }
                }
            }
            ProtectedPathState::Missing => {
                if let Some(bytes) = original {
                    violations.push(rel.clone());
                    let _ = write_restored_safely(
                        &canon_cwd,
                        rel,
                        bytes,
                        #[cfg(unix)]
                        snap.modes.get(rel).copied(),
                    );
                }
            }
            ProtectedPathState::SymlinkViolation(sym_path) => {
                violations.push(rel.clone());
                if sym_path.starts_with(&canon_cwd) {
                    let _ = std::fs::remove_file(&sym_path);
                }
                if let Some(bytes) = original {
                    let _ = write_restored_safely(
                        &canon_cwd,
                        rel,
                        bytes,
                        #[cfg(unix)]
                        snap.modes.get(rel).copied(),
                    );
                }
            }
            ProtectedPathState::TypeViolation(bad_path) => {
                violations.push(rel.clone());
                if bad_path.starts_with(&canon_cwd)
                    && let Ok(meta) = std::fs::symlink_metadata(&bad_path)
                    && !meta.file_type().is_symlink()
                {
                    if meta.is_dir() {
                        let _ = std::fs::remove_dir_all(&bad_path);
                    } else {
                        let _ = std::fs::remove_file(&bad_path);
                    }
                }
                if let Some(bytes) = original {
                    let _ = write_restored_safely(
                        &canon_cwd,
                        rel,
                        bytes,
                        #[cfg(unix)]
                        snap.modes.get(rel).copied(),
                    );
                }
            }
            ProtectedPathState::Invalid => {}
        }
    }
    violations.sort();
    violations
}

pub async fn snapshot_protected_async(cwd: &Path, paths: &[String]) -> ProtectedSnapshot {
    let cwd_owned = cwd.to_path_buf();
    let paths_owned = paths.to_vec();
    tokio::task::spawn_blocking(move || snapshot_protected(&cwd_owned, &paths_owned))
        .await
        .unwrap_or_else(|_| ProtectedSnapshot {
            files: HashMap::new(),
            #[cfg(unix)]
            modes: HashMap::new(),
        })
}

pub(crate) async fn check_and_restore_protected_async(
    cwd: &Path,
    snap: &ProtectedSnapshot,
) -> Vec<String> {
    let cwd_owned = cwd.to_path_buf();
    let snap_owned = snap.clone();
    tokio::task::spawn_blocking(move || check_and_restore_protected(&cwd_owned, &snap_owned))
        .await
        .unwrap_or_default()
}
