pub(in crate::rpc) fn derive_dpop_htu(ws_url: &str) -> Option<String> {
    let s = ws_url.trim();
    let (raw_scheme, rest) = s.split_once("://")?;
    let scheme = match raw_scheme.to_ascii_lowercase().as_str() {
        "ws" | "http" => "http",
        "wss" | "https" => "https",
        _ => return None,
    };
    let auth_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..auth_end];
    if authority.is_empty()
        || authority.contains('@')
        || authority.bytes().any(|b| b.is_ascii_whitespace())
    {
        return None;
    }
    let (host, port) = if authority.starts_with('[') {
        let close = authority.find(']')?;
        let host_part = &authority[..=close];
        if host_part.len() <= 2 {
            return None;
        }
        let after = &authority[close + 1..];
        let port = if after.is_empty() {
            None
        } else {
            let p_str = after.strip_prefix(':')?;
            if p_str.is_empty() {
                return None;
            }
            Some(p_str.parse::<u16>().ok()?)
        };
        (host_part.to_ascii_lowercase(), port)
    } else if let Some((h, p_str)) = authority.split_once(':') {
        if h.is_empty() || p_str.is_empty() || p_str.contains(':') {
            return None;
        }
        Some(p_str.parse::<u16>().ok()?).map(|p| (h.to_ascii_lowercase(), Some(p)))?
    } else {
        (authority.to_ascii_lowercase(), None)
    };
    let port = match (scheme, port) {
        ("http", Some(80)) | ("https", Some(443)) => None,
        (_, p) => p,
    };
    let path_and_more = &rest[auth_end..];
    let path_end = path_and_more
        .find(['?', '#'])
        .unwrap_or(path_and_more.len());
    let raw_path = &path_and_more[..path_end];
    let path = if raw_path.is_empty() { "/" } else { raw_path };
    if !path.starts_with('/') {
        return None;
    }
    match port {
        Some(p) => Some(format!("{scheme}://{host}:{p}{path}")),
        None => Some(format!("{scheme}://{host}{path}")),
    }
}
