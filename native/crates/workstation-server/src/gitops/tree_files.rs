use super::*;

pub(super) fn read_capped_sync(path: &Path, max: usize) -> String {
    use std::io::Read;
    let Ok(file) = std::fs::File::open(path) else {
        return String::new();
    };
    let mut buf = Vec::new();
    if file
        .take((max.saturating_add(4)) as u64)
        .read_to_end(&mut buf)
        .is_err()
    {
        return String::new();
    }
    truncate_bytes(&String::from_utf8_lossy(&buf), max)
}

pub(super) fn truncate_bytes(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut end = max;
    while !s.is_char_boundary(end) && end > 0 {
        end -= 1;
    }
    s[..end].to_string()
}

pub async fn repo_tree(
    root: &Path,
    subdir: &str,
    limit: i64,
    server_home: &Path,
) -> RpcResult<Value> {
    let root_owned = root.to_path_buf();
    let subdir_owned = subdir.to_string();
    let server_home_owned = server_home.to_path_buf();
    tokio::task::spawn_blocking(move || {
        repo_tree_blocking(&root_owned, &subdir_owned, limit, &server_home_owned)
    })
    .await
    .map_err(RpcError::internal)?
}

pub(super) fn repo_tree_blocking(
    root: &Path,
    subdir: &str,
    limit: i64,
    server_home: &Path,
) -> RpcResult<Value> {
    let root = std::fs::canonicalize(root)
        .map_err(|e| RpcError::not_found(format!("工程目录不存在: {}", e)))?;
    if crate::workspace::is_inside_server_home(&root, server_home) {
        return Err(RpcError::forbidden("不允许访问服务端数据目录"));
    }
    if crate::drivers::has_sensitive_dir_component(&root) {
        return Err(RpcError::forbidden("不允许访问敏感或 .git 目录"));
    }
    let raw_sub = subdir.trim();
    if !raw_sub.is_empty() {
        let sub_path = Path::new(raw_sub);
        if sub_path.is_absolute()
            || sub_path.components().any(|c| {
                matches!(
                    c,
                    std::path::Component::ParentDir
                        | std::path::Component::RootDir
                        | std::path::Component::Prefix(_)
                )
            })
            || crate::drivers::has_sensitive_dir_component(sub_path)
        {
            return Err(RpcError::forbidden("路径越界不允许"));
        }
    }
    let rel = raw_sub.trim_matches('/');
    let target = if rel.is_empty() {
        root.clone()
    } else {
        root.join(rel)
    };
    let canon = std::fs::canonicalize(&target)
        .map_err(|e| RpcError::not_found(format!("目录不存在: {}", e)))?;
    if !canon.starts_with(&root) {
        return Err(RpcError::forbidden("目录越界"));
    }
    if crate::workspace::is_inside_server_home(&canon, server_home) {
        return Err(RpcError::forbidden("不允许访问服务端数据目录"));
    }
    if crate::drivers::has_sensitive_dir_component(&canon) {
        return Err(RpcError::forbidden("不允许访问敏感或 .git 目录"));
    }
    let lim = limit.clamp(1, 500) as usize;
    let mut dirs = Vec::new();
    let mut files = Vec::new();
    let rd = std::fs::read_dir(&canon).map_err(RpcError::internal)?;
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if matches!(
            name.as_str(),
            ".git"
                | ".ssh"
                | ".gnupg"
                | ".aws"
                | ".kube"
                | ".docker"
                | "node_modules"
                | "target"
                | "DerivedData"
                | ".gradle"
                | "Pods"
                | ".build"
        ) {
            continue;
        }
        let ft = match e.file_type() {
            Ok(f) => f,
            Err(_) => continue,
        };
        let p = e.path();
        if crate::workspace::is_inside_server_home(&p, server_home) {
            continue;
        }
        let rel_p = p
            .strip_prefix(&root)
            .unwrap_or(&p)
            .to_string_lossy()
            .replace('\\', "/");
        if ft.is_dir() {
            dirs.push(json!({ "name": name, "path": rel_p, "isDir": true, "size": 0 }));
        } else if ft.is_file() {
            let sz = e.metadata().map(|m| m.len()).unwrap_or(0);
            files.push(json!({ "name": name, "path": rel_p, "isDir": false, "size": sz }));
        }
    }
    dirs.sort_by_key(|d| d["name"].as_str().unwrap_or("").to_lowercase());
    files.sort_by_key(|d| d["name"].as_str().unwrap_or("").to_lowercase());
    dirs.extend(files);
    dirs.truncate(lim);
    let parent: Value = if rel.is_empty() {
        Value::Null
    } else {
        let pdir = std::path::Path::new(rel)
            .parent()
            .map(|x| x.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        json!(pdir)
    };
    Ok(json!({ "cwd": root.to_string_lossy(), "subdir": rel, "parent": parent, "entries": dirs }))
}

pub async fn repo_read_file(root: &Path, rel: &str, server_home: &Path) -> RpcResult<Value> {
    let root_owned = root.to_path_buf();
    let rel_owned = rel.to_string();
    let server_home_owned = server_home.to_path_buf();
    tokio::task::spawn_blocking(move || {
        repo_read_file_blocking(&root_owned, &rel_owned, &server_home_owned)
    })
    .await
    .map_err(RpcError::internal)?
}

pub(super) fn repo_read_file_blocking(
    root: &Path,
    rel: &str,
    server_home: &Path,
) -> RpcResult<Value> {
    let root = std::fs::canonicalize(root)
        .map_err(|e| RpcError::not_found(format!("工程目录不存在: {}", e)))?;
    if crate::workspace::is_inside_server_home(&root, server_home) {
        return Err(RpcError::forbidden("不允许读取服务端数据目录"));
    }
    if crate::drivers::has_sensitive_dir_component(&root) {
        return Err(RpcError::forbidden("不允许读取敏感或 .git 目录"));
    }
    let r = rel.trim();
    if r.is_empty() {
        return Err(RpcError::forbidden("不允许读取该路径"));
    }
    let rel_path = Path::new(r);
    if rel_path.is_absolute()
        || rel_path.components().any(|c| {
            matches!(
                c,
                std::path::Component::RootDir | std::path::Component::Prefix(_)
            )
        })
    {
        return Err(RpcError::forbidden("不允许读取绝对路径"));
    }
    let joined = root.join(rel_path);
    let canon = std::fs::canonicalize(&joined)
        .map_err(|e| RpcError::forbidden(format!("cannot resolve path '{}': {}", r, e)))?;
    if !canon.starts_with(&root) {
        return Err(RpcError::forbidden("路径越界不允许"));
    }
    if crate::workspace::is_inside_server_home(&canon, server_home) {
        return Err(RpcError::forbidden("不允许读取服务端数据目录"));
    }
    if crate::drivers::has_sensitive_dir_component(&canon) {
        return Err(RpcError::forbidden("不允许读取敏感或 .git 目录"));
    }
    let content =
        crate::drivers::read_workspace_file(&root.to_string_lossy(), &canon.to_string_lossy())
            .map_err(RpcError::forbidden)?;
    let total_bytes = content.len();
    let max_chars = 512 * 1024;
    let (text, truncated) = if content.len() > max_chars {
        (truncate_chars(&content, max_chars), true)
    } else {
        (content, false)
    };
    let lines = text.lines().count();
    Ok(
        json!({ "path": r, "content": text, "truncated": truncated, "totalBytes": total_bytes, "lines": lines }),
    )
}
