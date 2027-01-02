use super::*;

fn extract_command_description(content: &str, fallback_name: &str) -> String {
    let trimmed = content.trim();
    if let Some(rest) = trimmed.strip_prefix("---")
        && let Some(end) = rest.find("\n---")
    {
        let fm = &rest[..end];
        for line in fm.lines() {
            if let Some(desc) = line.trim().strip_prefix("description:") {
                let d = desc.trim().trim_matches('"').trim_matches('\'').trim();
                if !d.is_empty() {
                    return d.to_string();
                }
            }
        }
        let body = rest[end + 4..].trim();
        for line in body.lines() {
            let l = line.trim().trim_start_matches('#').trim();
            if !l.is_empty() {
                return l.chars().take(120).collect();
            }
        }
    }
    for line in trimmed.lines() {
        let l = line.trim().trim_start_matches('#').trim();
        if !l.is_empty() {
            return l.chars().take(120).collect();
        }
    }
    format!("Workspace command /{}", fallback_name)
}

pub fn builtin_slash_commands(_driver_kind: &str) -> Vec<SlashCommandEntry> {
    let items = [
        ("help", "显示可用命令与会话帮助"),
        ("compact", "压缩当前会话上下文以释放 token 预算"),
        ("clear", "清空当前会话上下文重新开始"),
        ("status", "查看当前会话状态、模型与上下文用量"),
        ("model", "查看或切换当前会话使用的模型"),
        ("review", "对当前工作区改动执行代码审查"),
        ("plan", "先制定分步实现计划再修改代码"),
        ("diff", "总结当前仓库的未提交改动"),
        ("cost", "查看当前会话的 token 与费用统计"),
    ];
    items
        .into_iter()
        .map(|(name, desc)| SlashCommandEntry {
            name: name.to_string(),
            command: format!("/{}", name),
            description: desc.to_string(),
            source: "builtin".to_string(),
            relative_path: None,
            template: None,
        })
        .collect()
}

/// Discover built-in and workspace `.claude/commands/*.md` slash commands confined to `effective_cwd`.
pub fn discover_commands(effective_cwd: &str, driver_kind: &str) -> Vec<SlashCommandEntry> {
    let mut commands = Vec::new();
    let mut seen_names = HashSet::new();

    // Workspace commands take precedence when names overlap.
    if let Ok(base_canon) = std::fs::canonicalize(effective_cwd) {
        let cmd_dir = base_canon.join(".claude").join("commands");
        if let Ok(meta) = std::fs::symlink_metadata(&cmd_dir)
            && !meta.file_type().is_symlink()
            && meta.is_dir()
            && let Ok(entries) = std::fs::read_dir(&cmd_dir)
        {
            let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
            paths.sort();
            for p in paths {
                if p.extension().and_then(|e| e.to_str()) != Some("md") {
                    continue;
                }
                let Some(stem) = p
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                else {
                    continue;
                };
                let Some((rel_path, _size, content, _truncated)) =
                    read_confined_file(&base_canon, &p, MAX_COMMAND_TEMPLATE_BYTES)
                else {
                    continue;
                };
                let name = stem.to_string();
                if !seen_names.insert(name.clone()) {
                    continue;
                }
                let description = extract_command_description(&content, &name);
                commands.push(SlashCommandEntry {
                    command: format!("/{}", name),
                    name,
                    description,
                    source: "workspace".to_string(),
                    relative_path: Some(rel_path),
                    template: Some(content),
                });
            }
        }
    }

    for builtin in builtin_slash_commands(driver_kind) {
        if seen_names.insert(builtin.name.clone()) {
            commands.push(builtin);
        }
    }

    commands
}
