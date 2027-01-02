use super::*;

pub(super) const MAX_DIFF_FILE_BYTES: usize = 1024 * 1024;
pub(super) const MAX_DIFF_PATCH_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RepoDiffMode {
    #[default]
    Full,
    Summary,
    Patch,
}

impl RepoDiffMode {
    pub fn parse(raw: Option<&str>) -> RpcResult<Self> {
        match raw.map(str::trim).filter(|s| !s.is_empty()) {
            None | Some("full") => Ok(Self::Full),
            Some("summary") => Ok(Self::Summary),
            Some("patch") => Ok(Self::Patch),
            Some(other) => Err(RpcError::invalid(format!(
                "invalid repo.diff mode '{}': expected 'full', 'summary', or 'patch'",
                other
            ))),
        }
    }
}

pub(super) struct ParsedStatusEntry {
    pub(super) path: String,
    pub(super) old_path: Option<String>,
    pub(super) status_label: &'static str,
    pub(super) staged: bool,
    pub(super) unstaged: bool,
    pub(super) is_untracked: bool,
}

pub(super) fn parse_porcelain_z_entries(
    status_out: &str,
    max_entries: usize,
) -> (Vec<ParsedStatusEntry>, bool) {
    let parts: Vec<&str> = status_out.split('\0').collect();
    let status_truncated = parts.len() > 200;
    let mut parsed_entries = Vec::new();
    let mut i = 0usize;
    while i < parts.len() && parsed_entries.len() < max_entries {
        let entry = parts[i];
        i += 1;
        if entry.len() < 4 {
            continue;
        }
        let xy = &entry[..2];
        let path = entry[3..].to_string();
        let mut old_path = None;
        if (xy.starts_with('R') || xy.starts_with('C')) && i < parts.len() {
            old_path = Some(parts[i].to_string());
            i += 1;
        }
        if crate::drivers::has_sensitive_dir_component(Path::new(&path)) {
            continue;
        }
        let xy_bytes = xy.as_bytes();
        let x_ch = xy_bytes.first().copied().unwrap_or(b' ') as char;
        let y_ch = xy_bytes.get(1).copied().unwrap_or(b' ') as char;
        let is_untracked = xy == "??";
        let (staged, unstaged) = if is_untracked {
            (false, true)
        } else {
            (x_ch != ' ' && x_ch != '?', y_ch != ' ')
        };
        let status_label = if is_untracked {
            "added"
        } else if xy.contains('D') {
            "deleted"
        } else if xy.contains('R') {
            "renamed"
        } else if x_ch == 'A' {
            "added"
        } else {
            "modified"
        };
        parsed_entries.push(ParsedStatusEntry {
            path,
            old_path,
            status_label,
            staged,
            unstaged,
            is_untracked,
        });
    }
    (parsed_entries, status_truncated)
}

pub(super) fn parse_numstat_z(raw: &str) -> std::collections::HashMap<String, (i64, i64)> {
    let mut map = std::collections::HashMap::new();
    let parts: Vec<&str> = raw.split('\0').collect();
    let mut i = 0usize;
    while i < parts.len() {
        let rec = parts[i];
        i += 1;
        if rec.is_empty() {
            continue;
        }
        let mut cols = rec.splitn(3, '\t');
        let (Some(add_s), Some(del_s), Some(path_part)) = (cols.next(), cols.next(), cols.next())
        else {
            continue;
        };
        let adds = add_s.parse::<i64>().unwrap_or(0);
        let dels = del_s.parse::<i64>().unwrap_or(0);
        if path_part.is_empty() {
            // Rename/copy format under `-z`: `<adds>\t<dels>\t\0<old_path>\0<new_path>\0`.
            if i + 1 < parts.len() {
                let new_path = parts[i + 1];
                i += 2;
                if !new_path.is_empty() {
                    map.insert(new_path.to_string(), (adds, dels));
                }
            }
        } else {
            map.insert(path_part.to_string(), (adds, dels));
        }
    }
    map
}

pub(super) async fn git_diff_numstat(
    cwd: &Path,
    tracked_diff_paths: &[String],
) -> std::collections::HashMap<String, (i64, i64)> {
    if tracked_diff_paths.is_empty() {
        return std::collections::HashMap::new();
    }
    let mut args: Vec<&str> = Vec::with_capacity(8 + tracked_diff_paths.len());
    args.extend([
        "diff",
        "--numstat",
        "-z",
        "--no-ext-diff",
        "--no-textconv",
        "-M",
        "HEAD",
        "--",
    ]);
    for p in tracked_diff_paths {
        args.push(p.as_str());
    }
    let (dc, out, _) = run_git(cwd, &args, 30_000).await;
    if dc == 0 {
        return parse_numstat_z(&out);
    }
    // Unborn HEAD (empty repo with staged files): fall back to --cached.
    let mut cached_args: Vec<&str> = Vec::with_capacity(8 + tracked_diff_paths.len());
    cached_args.extend([
        "diff",
        "--numstat",
        "-z",
        "--no-ext-diff",
        "--no-textconv",
        "-M",
        "--cached",
        "--",
    ]);
    for p in tracked_diff_paths {
        cached_args.push(p.as_str());
    }
    let (cc, cached_out, _) = run_git(cwd, &cached_args, 30_000).await;
    if cc == 0 {
        parse_numstat_z(&cached_out)
    } else {
        std::collections::HashMap::new()
    }
}

pub(super) fn read_working_tree_file_sync(cwd: &Path, canon_cwd: &Path, rel_path: &str) -> String {
    let full = cwd.join(rel_path);
    if let Ok(canon_full) = std::fs::canonicalize(&full)
        && canon_full.starts_with(canon_cwd)
        && !crate::drivers::has_sensitive_dir_component(&canon_full)
        && std::fs::metadata(&canon_full)
            .map(|m| m.is_file())
            .unwrap_or(false)
    {
        read_capped_sync(&canon_full, MAX_DIFF_FILE_BYTES)
    } else {
        String::new()
    }
}

pub(super) fn count_lines_capped_sync(
    cwd: &Path,
    canon_cwd: &Path,
    rel_path: &str,
    max_bytes: usize,
) -> i64 {
    use std::io::Read;
    let full = cwd.join(rel_path);
    let Ok(canon_full) = std::fs::canonicalize(&full) else {
        return 0;
    };
    if !canon_full.starts_with(canon_cwd)
        || crate::drivers::has_sensitive_dir_component(&canon_full)
        || !std::fs::metadata(&canon_full)
            .map(|m| m.is_file())
            .unwrap_or(false)
    {
        return 0;
    }
    let Ok(file) = std::fs::File::open(&canon_full) else {
        return 0;
    };
    let mut reader = file.take(max_bytes as u64);
    let mut buf = [0u8; 8192];
    let mut lines = 0i64;
    let mut total = 0usize;
    let mut last_byte = b'\n';
    loop {
        match reader.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                total += n;
                last_byte = buf[n - 1];
                lines += buf[..n].iter().filter(|&&b| b == b'\n').count() as i64;
            }
        }
    }
    if total > 0 && last_byte != b'\n' {
        lines += 1;
    }
    lines
}

pub(super) async fn batch_git_cat_file(
    cwd: &Path,
    specs: &[String],
    max_bytes_per_file: usize,
    timeout_ms: u64,
) -> Vec<String> {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

    if specs.is_empty() {
        return Vec::new();
    }
    let mut cmd = build_tokio_git_command(
        cwd,
        &["cat-file", "--batch"],
        &[],
        GitCommandProfile::read_only(),
    );
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);

    let Ok(mut child) = cmd.spawn() else {
        return vec![String::new(); specs.len()];
    };
    let Some(mut stdin) = child.stdin.take() else {
        return vec![String::new(); specs.len()];
    };
    let Some(stdout) = child.stdout.take() else {
        return vec![String::new(); specs.len()];
    };

    let mut input = Vec::with_capacity(specs.iter().map(|s| s.len() + 1).sum());
    for spec in specs {
        input.extend_from_slice(spec.as_bytes());
        input.push(b'\n');
    }
    let expected = specs.len();

    let fut = async move {
        let write_fut = async move {
            let _ = stdin.write_all(&input).await;
            let _ = stdin.shutdown().await;
            drop(stdin);
        };
        let read_fut = async move {
            let mut reader = BufReader::new(stdout);
            let mut out = Vec::with_capacity(expected);
            let mut header = String::new();
            let keep_cap = max_bytes_per_file.saturating_add(4);
            let mut discard_buf = [0u8; 8192];

            for _ in 0..expected {
                header.clear();
                match reader.read_line(&mut header).await {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
                let trimmed = header.trim_end_matches(['\r', '\n']);
                let mut parts = trimmed.split(' ');
                let parsed = match (parts.next(), parts.next(), parts.next(), parts.next()) {
                    (Some(_oid), Some(obj_type), Some(size_str), None)
                        if matches!(obj_type, "blob" | "tree" | "commit" | "tag") =>
                    {
                        size_str.parse::<usize>().ok().map(|sz| (obj_type, sz))
                    }
                    _ => None,
                };
                let Some((obj_type, size)) = parsed else {
                    out.push(String::new());
                    continue;
                };
                let keep_len = size.min(keep_cap);
                let mut buf = vec![0u8; keep_len];
                if keep_len > 0 && reader.read_exact(&mut buf).await.is_err() {
                    break;
                }
                let mut remaining = size - keep_len;
                let mut failed = false;
                while remaining > 0 {
                    let chunk = remaining.min(discard_buf.len());
                    if reader.read_exact(&mut discard_buf[..chunk]).await.is_err() {
                        failed = true;
                        break;
                    }
                    remaining -= chunk;
                }
                if failed {
                    break;
                }
                // Consume the trailing '\n' emitted by `git cat-file --batch`.
                let mut nl = [0u8; 1];
                let _ = reader.read_exact(&mut nl).await;
                if obj_type == "blob" {
                    out.push(truncate_bytes(
                        &String::from_utf8_lossy(&buf),
                        max_bytes_per_file,
                    ));
                } else {
                    out.push(String::new());
                }
            }
            out
        };

        let (_, mut results) = tokio::join!(write_fut, read_fut);
        let _ = child.wait().await;
        results.resize(expected, String::new());
        results
    };

    tokio::time::timeout(std::time::Duration::from_millis(timeout_ms), fut)
        .await
        .unwrap_or_else(|_| vec![String::new(); expected])
}
