use super::*;

fn is_sensitive_component(name: &str) -> bool {
    matches!(
        name,
        ".git" | ".ssh" | ".gnupg" | ".aws" | ".kube" | ".docker"
    )
}

fn is_skipped_scan_dir(name: &str) -> bool {
    matches!(
        name,
        ".git"
            | ".ssh"
            | ".gnupg"
            | ".aws"
            | "node_modules"
            | "target"
            | "dist"
            | "build"
            | ".next"
            | ".nuxt"
            | ".venv"
            | "venv"
            | "__pycache__"
    )
}

fn path_has_sensitive_component(rel: &Path) -> bool {
    rel.components().any(|c| match c {
        Component::Normal(os) => is_sensitive_component(&os.to_string_lossy()),
        Component::ParentDir => true,
        _ => false,
    })
}

pub(super) fn read_confined_file(
    base_canon: &Path,
    candidate: &Path,
    max_bytes: usize,
) -> Option<(String, u64, String, bool)> {
    // Reject symlinks explicitly or if canonical path escapes base_canon.
    let sym_meta = std::fs::symlink_metadata(candidate).ok()?;
    if sym_meta.file_type().is_symlink() {
        let canon = std::fs::canonicalize(candidate).ok()?;
        if !canon.starts_with(base_canon) {
            return None;
        }
        return None;
    }
    let canon = std::fs::canonicalize(candidate).ok()?;
    if !canon.starts_with(base_canon) {
        return None;
    }
    let rel = canon.strip_prefix(base_canon).ok()?;
    if path_has_sensitive_component(rel) {
        return None;
    }
    let meta = std::fs::metadata(&canon).ok()?;
    if !meta.is_file() {
        return None;
    }
    let size_bytes = meta.len();
    let raw = std::fs::read(&canon).ok()?;
    let truncated = raw.len() > max_bytes;
    let slice = if truncated { &raw[..max_bytes] } else { &raw };
    let text = String::from_utf8_lossy(slice).into_owned();
    let rel_str = rel.to_string_lossy().replace('\\', "/");
    Some((rel_str, size_bytes, text, truncated))
}

fn redact_omp_mcp_json_preview(raw: &str) -> String {
    let Ok(mut val) = serde_json::from_str::<Value>(raw) else {
        return raw.to_string();
    };
    fn scrub(v: &mut Value) {
        match v {
            Value::Object(map) => {
                for (k, child) in map.iter_mut() {
                    if matches!(k.as_str(), "env" | "headers") {
                        match child {
                            Value::Object(secret_map) => {
                                for sv in secret_map.values_mut() {
                                    *sv = Value::String(REDACTED_SECRET.to_string());
                                }
                            }
                            Value::Array(arr) => {
                                for item in arr.iter_mut() {
                                    if let Some(obj) = item.as_object_mut()
                                        && obj.contains_key("value")
                                    {
                                        obj.insert(
                                            "value".into(),
                                            Value::String(REDACTED_SECRET.to_string()),
                                        );
                                    }
                                }
                            }
                            _ => {}
                        }
                    } else {
                        scrub(child);
                    }
                }
            }
            Value::Array(arr) => {
                for item in arr.iter_mut() {
                    scrub(item);
                }
            }
            _ => {}
        }
    }
    scrub(&mut val);
    serde_json::to_string_pretty(&val).unwrap_or_else(|_| raw.to_string())
}

fn collect_instruction_md_files(
    base_canon: &Path,
    dir: &Path,
    depth: usize,
    out: &mut Vec<(PathBuf, &'static str)>,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for p in paths {
        let Some(fname) = p.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Ok(meta) = std::fs::symlink_metadata(&p) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_file() {
            if fname == "AGENTS.md" {
                out.push((p, "agents_md"));
            } else if fname == "CLAUDE.md" {
                out.push((p, "claude_md"));
            }
        } else if meta.is_dir() && depth < MAX_INSTRUCTION_SCAN_DEPTH {
            if is_skipped_scan_dir(fname) || fname.starts_with('.') {
                continue;
            }
            if let Ok(canon) = std::fs::canonicalize(&p)
                && canon.starts_with(base_canon)
            {
                collect_instruction_md_files(base_canon, &canon, depth + 1, out);
            }
        }
    }
}

/// Discover repository instruction files confined strictly to `effective_cwd`.
pub fn discover_instructions(effective_cwd: &str) -> Vec<InstructionFileEntry> {
    let Ok(base_canon) = std::fs::canonicalize(effective_cwd) else {
        return Vec::new();
    };
    if !base_canon.is_dir() {
        return Vec::new();
    }

    let mut candidates: Vec<(PathBuf, &'static str)> = Vec::new();
    collect_instruction_md_files(&base_canon, &base_canon, 0, &mut candidates);

    // .claude/commands/*.md
    let cmd_dir = base_canon.join(".claude").join("commands");
    if let Ok(meta) = std::fs::symlink_metadata(&cmd_dir)
        && !meta.file_type().is_symlink()
        && meta.is_dir()
        && let Ok(entries) = std::fs::read_dir(&cmd_dir)
    {
        let mut cmd_paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        cmd_paths.sort();
        for p in cmd_paths {
            if p.extension().and_then(|e| e.to_str()) == Some("md") {
                candidates.push((p, "command"));
            }
        }
    }

    // .omp/mcp.json
    let omp_mcp = base_canon.join(".omp").join("mcp.json");
    if omp_mcp.symlink_metadata().is_ok() {
        candidates.push((omp_mcp, "omp_mcp"));
    }

    let mut results = Vec::new();
    let mut seen = HashSet::new();
    let mut total_preview_bytes = 0usize;

    for (path, kind) in candidates {
        let remaining = MAX_TOTAL_PREVIEW_BYTES.saturating_sub(total_preview_bytes);
        let budget = remaining.min(MAX_PREVIEW_BYTES_PER_FILE);
        let Some((rel_path, size_bytes, raw_preview, mut truncated)) =
            read_confined_file(&base_canon, &path, budget.max(1))
        else {
            continue;
        };
        if !seen.insert(rel_path.clone()) {
            continue;
        }
        let preview = if remaining == 0 {
            truncated = true;
            String::new()
        } else if kind == "omp_mcp" && !truncated {
            let redacted = redact_omp_mcp_json_preview(&raw_preview);
            if redacted.len() > budget {
                truncated = true;
                let mut end = budget;
                while end > 0 && !redacted.is_char_boundary(end) {
                    end -= 1;
                }
                redacted[..end].to_string()
            } else {
                redacted
            }
        } else {
            raw_preview
        };
        total_preview_bytes = total_preview_bytes.saturating_add(preview.len());
        results.push(InstructionFileEntry {
            relative_path: rel_path,
            kind: kind.to_string(),
            size_bytes,
            truncated,
            preview,
        });
    }

    results
}
