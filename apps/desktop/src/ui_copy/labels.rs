use crate::rpc::RpcError;

pub fn mr_state_label(state: &str) -> String {
    match state.trim().to_ascii_lowercase().as_str() {
        "opened" | "open" => "进行中".to_string(),
        "merged" => "已合并".to_string(),
        "closed" => "已关闭".to_string(),
        "locked" => "已锁定".to_string(),
        "" => "未知状态".to_string(),
        other => other.to_string(),
    }
}

pub fn mr_state_tone(state: &str) -> &'static str {
    match state.trim().to_ascii_lowercase().as_str() {
        "opened" | "open" => "ok",
        "merged" => "accent",
        "closed" => "bad",
        "locked" => "warn",
        _ => "muted",
    }
}

pub fn policy_add_rule_error_message(reason_code: &str, raw_message: &str) -> String {
    match reason_code.trim() {
        "policy_prefix_bare_program" => {
            "命令前缀需包含子命令，例如 cargo test 或 pnpm lint".to_string()
        }
        "policy_prefix_flag_only" => {
            "命令前缀不能仅包含参数标志，需包含子命令，例如 git status 或 cargo test".to_string()
        }
        "policy_prefix_empty" => "请输入命令前缀，例如 cargo test 或 pnpm lint".to_string(),
        "policy_prefix_compound" => {
            "单条规则仅支持单条命令前缀，不支持 &&、|、; 等组合语法".to_string()
        }
        "policy_prefix_unsafe_signal" => {
            "该命令包含高风险或危险参数，无法加入自动放行白名单".to_string()
        }
        _ => {
            let trimmed = raw_message.trim();
            if trimmed.is_empty() {
                "添加规则失败，请检查命令前缀格式".to_string()
            } else {
                format!("添加规则失败: {trimmed}")
            }
        }
    }
}

pub fn gitlab_token_source_label(source: &str) -> String {
    match source.trim().to_ascii_lowercase().as_str() {
        "db" | "database" | "sqlite" | "store" | "config" => "本机已保存配置".to_string(),
        "env" | "environment" => "环境变量".to_string(),
        "keychain" => "系统钥匙串".to_string(),
        "none" | "" => "未配置".to_string(),
        other => other.to_string(),
    }
}

pub fn format_verify_run_notice(status: &str, summary: &str) -> (String, &'static str) {
    let short = crate::timeline::truncate_chars(summary.trim(), 90);
    match status.trim().to_ascii_lowercase().as_str() {
        "passed" => (
            if short.is_empty() {
                "验证已通过".to_string()
            } else {
                format!("验证已通过：{short}")
            },
            "ok",
        ),
        "none_configured" => ("未配置独立验证命令".to_string(), "warn"),
        "cancelled" | "canceled" => (
            if short.is_empty() {
                "验证已取消".to_string()
            } else {
                format!("验证已取消：{short}")
            },
            "warn",
        ),
        "failed" => (
            if short.is_empty() {
                "验证未通过".to_string()
            } else {
                format!("验证未通过：{short}")
            },
            "bad",
        ),
        _ => (
            if short.is_empty() {
                "验证未通过（未知结果）".to_string()
            } else {
                format!("验证未通过：{short}")
            },
            "bad",
        ),
    }
}

pub fn transport_kind_label(kind: &str) -> &'static str {
    match kind {
        "uds" => "本地 UDS",
        "wss" => "远程 WSS",
        _ => "未知连接",
    }
}

pub fn format_connection_error(raw: &str) -> String {
    if raw == "TLS_KEY_CONFIG_ERROR" {
        return "TLS/DPoP 密钥配置错误（敏感内容已隐藏）".to_string();
    }
    if raw == "UDS_DISCONNECTED" {
        return "UDS 连接已断开".to_string();
    }
    if raw == "CLIENT_CLOSED" {
        return "客户端已关闭".to_string();
    }
    if let Some(rest) = raw.strip_prefix("UDS_CONNECT_FAILED ") {
        return format!("UDS 连接失败 {rest}");
    }
    if let Some(rest) = raw.strip_prefix("CA_PEM_PARSE_ERROR: ") {
        return format!("解析 CA PEM 失败: {rest}");
    }
    if let Some(rest) = raw.strip_prefix("INVALID_CA_CERT: ") {
        return format!("无效 CA 证书: {rest}");
    }
    raw.to_string()
}

pub fn format_rpc_error(err: &RpcError) -> String {
    let method = err
        .details
        .get("method")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("");
    let detail_err = err
        .details
        .get("error")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("");
    let socket = err
        .details
        .get("socket")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("");

    match (err.code.as_str(), err.reason_code.as_str()) {
        ("DECODE_ERROR", "RESPONSE_DECODE_FAILED") if !method.is_empty() => {
            format!("{method} 响应解析失败: {detail_err}")
        }
        ("BRIDGE_EXIT", "CONNECTION_CLOSED") => "连接已断开".to_string(),
        ("CLOSED", "CLIENT_CLOSED") if !method.is_empty() => format!("{method}: 客户端已关闭"),
        ("CLOSED", "CLIENT_CLOSED") => "客户端已关闭".to_string(),
        ("CLOSED", "WSS_WORKER_EXITED") => "WSS 工作线程已退出".to_string(),
        ("BRIDGE_UNAVAILABLE", "UDS_NOT_CONNECTED") if !socket.is_empty() => {
            format!("无法连接 Core Server ({socket})")
        }
        ("BRIDGE_UNAVAILABLE", "SERVER_NOT_CONNECTED") => "未连接到 Server".to_string(),
        ("BRIDGE_UNAVAILABLE", "WSS_RECONNECTING") if !method.is_empty() => {
            format!("{method}: WSS 尚未连接或正在重连")
        }
        ("BRIDGE_UNAVAILABLE", "WSS_NOT_AUTHENTICATED") if !method.is_empty() => {
            format!("{method}: WSS 尚未连接或未完成鉴权")
        }
        ("BRIDGE_UNAVAILABLE", "WSS_AUTHENTICATING") if !method.is_empty() => {
            format!("{method}: WSS 鉴权中")
        }
        ("TIMEOUT", "REQUEST_TIMEOUT") if !method.is_empty() => {
            format!("请求 {method} 超时")
        }
        ("TIMEOUT", "WSS_TIMEOUT_OR_DISCONNECTED") if !method.is_empty() => {
            format!("{method} 请求超时或未连接")
        }
        ("INVALID_URL", "INVALID_WS_SCHEME") => "地址必须以 wss:// 或 ws:// 开头".to_string(),
        ("INVALID_URL", "INVALID_DPOP_HTU") => "无法从连接地址推导合法的 DPoP htu".to_string(),
        ("STEP_UP_FAILED", "EMPTY_STEP_UP_TOKEN") => "auth.stepUp 返回空 token".to_string(),
        ("BRIDGE_WRITE_FAILED", "WSS_SEND_FAILED") => "WSS 发送失败".to_string(),
        ("DISCONNECTED", "WSS_DISCONNECTED") => "WSS 连接已断开".to_string(),
        ("UNKNOWN_ERROR", _) if err.message.is_empty() => "未知错误".to_string(),
        _ => {
            if !err.message.is_empty() {
                err.message.clone()
            } else if !err.code.is_empty() {
                err.code.clone()
            } else {
                "未知错误".to_string()
            }
        }
    }
}
