use crate::store::Store;
use crate::types::*;
use base64::Engine;
use ed25519_dalek::{Signature, VerifyingKey};
use parking_lot::Mutex;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

const B64_URL: base64::engine::GeneralPurpose = base64::engine::general_purpose::URL_SAFE_NO_PAD;

pub type InviteEntry = (Vec<String>, i64, String);
type VerifiedToken = (Vec<String>, String, Option<String>);

pub struct AuthManager {
    pub store: Store,
    fail_locks: Mutex<HashMap<String, (u32, i64)>>,
    pub invites: Mutex<HashMap<String, InviteEntry>>,
}

impl AuthManager {
    pub fn load_or_init(store: Store, home: &Path) -> Arc<Self> {
        std::fs::create_dir_all(home).ok();
        Arc::new(Self {
            store,
            fail_locks: Mutex::new(HashMap::new()),
            invites: Mutex::new(HashMap::new()),
        })
    }

    pub(crate) fn is_ip_locked(&self, ip: &str) -> bool {
        let map = self.fail_locks.lock();
        map.get(ip)
            .map(|(_, until)| *until > now_ms())
            .unwrap_or(false)
    }

    pub(crate) fn record_auth_failure(&self, ip: &str) {
        let mut map = self.fail_locks.lock();
        let now = now_ms();
        let entry = map.entry(ip.to_string()).or_insert((0, 0));
        if entry.1 > 0 && entry.1 < now {
            entry.0 = 0;
        }
        entry.0 += 1;
        if entry.0 >= 8 {
            entry.1 = now + 60_000;
            entry.0 = 0;
        }
    }

    pub(crate) fn record_auth_success(&self, ip: &str) {
        self.fail_locks.lock().remove(ip);
    }

    pub async fn create_token(
        &self,
        principal_id: &str,
        scopes: Vec<String>,
        ttl_ms: Option<i64>,
        jwk: Option<Value>,
        kind: &str,
    ) -> RpcResult<Value> {
        let mut secret = [0u8; 32];
        rand_core::RngCore::fill_bytes(&mut rand_core::OsRng, &mut secret);
        let token = format!("workstation_{}", B64_URL.encode(secret));
        let token_hash = sha256_hex(token.as_bytes());
        let exp = ttl_ms.map(|t| now_ms() + t);
        let jkt = jwk.as_ref().map(jwk_thumbprint);
        let token_c = token.clone();
        self.store
            .repos
            .auth
            .insert_token(&token_hash, principal_id, scopes.clone(), kind, exp, jkt)
            .await
            .map_err(RpcError::from)?;
        Ok(
            json!({ "token": token_c, "tokenType": if jwk.is_some() { "DPoP" } else { "Bearer" }, "principalId": principal_id, "scopes": scopes, "expiresAt": exp }),
        )
    }

    pub async fn verify_token(&self, token: &str) -> Option<VerifiedToken> {
        let h = sha256_hex(token.as_bytes());
        self.store
            .repos
            .auth
            .verify_token(&h)
            .await
            .ok()
            .flatten()
            .map(|t| (t.scopes, t.principal_id, t.jwk_thumbprint))
    }

    pub(crate) async fn dpop_verify(
        &self,
        proof_jwt: &str,
        expected_method: &str,
        expected_htu: &str,
    ) -> Result<Value, String> {
        let parts: Vec<&str> = proof_jwt.split('.').collect();
        if parts.len() != 3 {
            return Err("dpop proof must have 3 segments".into());
        }
        let header_bytes = B64_URL
            .decode(parts[0])
            .map_err(|_| "bad header b64".to_string())?;
        let payload_bytes = B64_URL
            .decode(parts[1])
            .map_err(|_| "bad payload b64".to_string())?;
        let sig_bytes = B64_URL
            .decode(parts[2])
            .map_err(|_| "bad sig b64".to_string())?;
        let header: Value =
            serde_json::from_slice(&header_bytes).map_err(|_| "bad header json".to_string())?;
        if header.get("alg").and_then(Value::as_str) != Some("EdDSA")
            || header.get("typ").and_then(Value::as_str) != Some("dpop+jwt")
        {
            return Err("alg/typ must be EdDSA / dpop+jwt".into());
        }
        let jwk = header.get("jwk").cloned().ok_or("missing jwk")?;
        if jwk.get("kty").and_then(Value::as_str) != Some("OKP")
            || jwk.get("crv").and_then(Value::as_str) != Some("Ed25519")
        {
            return Err("jwk must be OKP Ed25519".into());
        }
        let x_b64 = jwk
            .get("x")
            .and_then(Value::as_str)
            .ok_or("missing jwk.x")?;
        let x_bytes = B64_URL.decode(x_b64).map_err(|_| "bad x b64".to_string())?;
        if x_bytes.len() != 32 {
            return Err("jwk.x must be 32 bytes".into());
        }
        let mut pk = [0u8; 32];
        pk.copy_from_slice(&x_bytes);
        let vk = VerifyingKey::from_bytes(&pk).map_err(|_| "invalid pubkey".to_string())?;
        if sig_bytes.len() != 64 {
            return Err("bad signature length".into());
        }
        let mut sb = [0u8; 64];
        sb.copy_from_slice(&sig_bytes);
        let sig = Signature::from_bytes(&sb);
        let signing_input = format!("{}.{}", parts[0], parts[1]);
        vk.verify_strict(signing_input.as_bytes(), &sig)
            .map_err(|_| "signature verification failed".to_string())?;

        let payload: Value =
            serde_json::from_slice(&payload_bytes).map_err(|_| "bad payload json".to_string())?;
        let htm = payload.get("htm").and_then(Value::as_str).unwrap_or("");
        if !htm.eq_ignore_ascii_case(expected_method) {
            return Err(format!("htm mismatch: {} != {}", htm, expected_method));
        }
        let htu = payload.get("htu").and_then(Value::as_str).unwrap_or("");
        let norm_htu = normalize_htu(htu).ok_or_else(|| format!("invalid htu: {}", htu))?;
        let norm_expected = normalize_htu(expected_htu)
            .ok_or_else(|| format!("invalid expected htu: {}", expected_htu))?;
        if norm_htu != norm_expected {
            return Err(format!("htu mismatch: {} != {}", norm_htu, norm_expected));
        }
        let iat = payload.get("iat").and_then(Value::as_i64).unwrap_or(0);
        let now_s = now_ms() / 1000;
        if (now_s - iat).abs() > 120 {
            return Err("iat outside allowed clock window".into());
        }
        let jti = payload.get("jti").and_then(Value::as_str).unwrap_or("");
        if jti.len() < 8 || jti.len() > 128 {
            return Err("invalid jti".into());
        }

        let inserted = self
            .store
            .repos
            .auth
            .record_dpop_jti(jti)
            .await
            .unwrap_or(false);
        if !inserted {
            return Err("dpop replay detected (jti already seen)".into());
        }
        Ok(jwk)
    }

    pub(crate) async fn verify_totp(&self, secret_hex: &str, code: &str) -> bool {
        let scope_key = sha256_hex(secret_hex.as_bytes());
        let now_counter = (now_ms() / 1000 / 30) as u64;
        self.verify_totp_at(&scope_key, secret_hex, code, now_counter)
            .await
    }

    pub(crate) async fn verify_totp_at(
        &self,
        scope_key: &str,
        secret_hex: &str,
        code: &str,
        now_counter: u64,
    ) -> bool {
        use hmac::{Hmac, KeyInit, Mac};
        type HmacSha1 = Hmac<sha1::Sha1>;
        let code = code.trim();
        if code.len() != 6 || !code.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        let Ok(secret) = hex::decode(secret_hex) else {
            return false;
        };
        let mut matched_counter: Option<u64> = None;
        for offset in [-1i64, 0, 1] {
            let Some(ctr) = now_counter.checked_add_signed(offset) else {
                continue;
            };
            let Ok(mut mac) = HmacSha1::new_from_slice(&secret) else {
                continue;
            };
            mac.update(&ctr.to_be_bytes());
            let digest = mac.finalize().into_bytes();
            let o = (digest[19] & 0x0f) as usize;
            let bin = ((u32::from(digest[o]) & 0x7f) << 24)
                | (u32::from(digest[o + 1]) << 16)
                | (u32::from(digest[o + 2]) << 8)
                | u32::from(digest[o + 3]);
            let otp = bin % 1_000_000;
            let expected = format!("{:06}", otp);
            if constant_time_eq(expected.as_bytes(), code.as_bytes()) {
                matched_counter = Some(ctr);
            }
        }
        if let Some(ctr) = matched_counter {
            let Ok(ctr_i64) = i64::try_from(ctr) else {
                return false;
            };
            return self
                .store
                .repos
                .auth
                .record_totp_counter(scope_key, ctr_i64)
                .await
                .unwrap_or(false);
        }
        false
    }
}

pub(crate) fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub(crate) fn jwk_thumbprint(jwk: &Value) -> String {
    let canon = json!({
        "crv": jwk.get("crv").and_then(Value::as_str).unwrap_or("Ed25519"),
        "kty": "OKP",
        "x": jwk.get("x").and_then(Value::as_str).unwrap_or("")
    });
    B64_URL.encode(sha256_hex(crate::types::canonical_json(&canon).as_bytes()).as_bytes())
}

/// Canonicalize a DPoP `htu` URI per RFC 9449:
/// - maps `wss://` -> `https://` and `ws://` -> `http://`
/// - lowercases scheme and host
/// - handles IPv6 bracketed hosts (e.g. `[::1]:8443`)
/// - omits default ports (`80` for `http`, `443` for `https`)
/// - strips query and fragment components
/// - rejects relative or malformed URIs
pub(crate) fn normalize_htu(u: &str) -> Option<String> {
    let s = u.trim();
    let (raw_scheme, rest) = s.split_once("://")?;
    let scheme = match raw_scheme.to_ascii_lowercase().as_str() {
        "http" | "ws" => "http",
        "https" | "wss" => "https",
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
        let port = p_str.parse::<u16>().ok()?;
        (h.to_ascii_lowercase(), Some(port))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_htu_preserves_host_port_and_path() {
        assert_eq!(
            normalize_htu("wss://Example.COM:443/workstation?foo=1#frag").as_deref(),
            Some("https://example.com/workstation")
        );
        assert_eq!(
            normalize_htu("ws://127.0.0.1:80/ws").as_deref(),
            Some("http://127.0.0.1/ws")
        );
        assert_eq!(
            normalize_htu("ws://127.0.0.1:8787").as_deref(),
            Some("http://127.0.0.1:8787/")
        );
        assert_eq!(
            normalize_htu("wss://[::1]:8443/workstation?x=1").as_deref(),
            Some("https://[::1]:8443/workstation")
        );
        assert_eq!(
            normalize_htu("wss://[::1]:443/workstation").as_deref(),
            Some("https://[::1]/workstation")
        );
        assert_eq!(
            normalize_htu("https://[2001:DB8::1]/ws").as_deref(),
            Some("https://[2001:db8::1]/ws")
        );
        assert_ne!(
            normalize_htu("https://unrelated.invalid:4444/ws"),
            normalize_htu("http://127.0.0.1:8787/ws")
        );
        assert_ne!(
            normalize_htu("http://127.0.0.1:8788/ws"),
            normalize_htu("http://127.0.0.1:8787/ws")
        );
        assert_eq!(normalize_htu("/workstation"), None);
        assert_eq!(normalize_htu("ftp://example.com/ws"), None);
        assert_eq!(normalize_htu("http://user@example.com/ws"), None);
    }

    #[tokio::test]
    async fn verify_totp_at_rejects_replay_and_older_steps_but_allows_next_step() {
        use hmac::{Hmac, KeyInit, Mac};
        type HmacSha1 = Hmac<sha1::Sha1>;

        let tmp = tempfile::tempdir().unwrap();
        let db = crate::db::Db::open(&tmp.path().join("auth.db"))
            .await
            .unwrap();
        let hub = Arc::new(crate::hub::Hub::new());
        let store = Store::new(db, hub);
        let auth = AuthManager::load_or_init(store, tmp.path());

        let secret_hex = "3132333435363738393031323334353637383930";
        let secret = hex::decode(secret_hex).unwrap();
        let gen_code = |ctr: u64| -> String {
            let mut mac = HmacSha1::new_from_slice(&secret).unwrap();
            mac.update(&ctr.to_be_bytes());
            let d = mac.finalize().into_bytes();
            let o = (d[19] & 0x0f) as usize;
            let bin = ((u32::from(d[o]) & 0x7f) << 24)
                | (u32::from(d[o + 1]) << 16)
                | (u32::from(d[o + 2]) << 8)
                | u32::from(d[o + 3]);
            format!("{:06}", bin % 1_000_000)
        };

        let c_prev = gen_code(999);
        let c_curr = gen_code(1000);
        let c_next = gen_code(1001);

        assert!(auth.verify_totp_at("k1", secret_hex, &c_curr, 1000).await);
        // Same-step replay rejected
        assert!(!auth.verify_totp_at("k1", secret_hex, &c_curr, 1000).await);
        // Older step (-1) downgrade rejected
        assert!(!auth.verify_totp_at("k1", secret_hex, &c_prev, 1000).await);
        // Next step (+1) accepted
        assert!(auth.verify_totp_at("k1", secret_hex, &c_next, 1000).await);
        // Replay of +1 rejected
        assert!(!auth.verify_totp_at("k1", secret_hex, &c_next, 1001).await);
    }

    fn gen_test_totp_code(secret_hex: &str, ctr: u64) -> String {
        use hmac::{Hmac, KeyInit, Mac};
        type HmacSha1 = Hmac<sha1::Sha1>;

        let secret = hex::decode(secret_hex).unwrap();
        let mut mac = HmacSha1::new_from_slice(&secret).unwrap();
        mac.update(&ctr.to_be_bytes());
        let d = mac.finalize().into_bytes();
        let o = (d[19] & 0x0f) as usize;
        let bin = ((u32::from(d[o]) & 0x7f) << 24)
            | (u32::from(d[o + 1]) << 16)
            | (u32::from(d[o + 2]) << 8)
            | u32::from(d[o + 3]);
        format!("{:06}", bin % 1_000_000)
    }

    #[tokio::test]
    async fn verify_totp_at_rejects_replay_after_restart() {
        let tmp = tempfile::tempdir().unwrap();
        let db_path = tmp.path().join("auth.db");
        let secret_hex = "3132333435363738393031323334353637383930";

        let c_prev = gen_test_totp_code(secret_hex, 1999);
        let c_curr = gen_test_totp_code(secret_hex, 2000);
        let c_next = gen_test_totp_code(secret_hex, 2001);

        {
            let db = crate::db::Db::open(&db_path).await.unwrap();
            let store = Store::new(db.clone(), Arc::new(crate::hub::Hub::new()));
            let auth = AuthManager::load_or_init(store, tmp.path());
            assert!(auth.verify_totp_at("k1", secret_hex, &c_curr, 2000).await);
            drop(auth);
            db.close().await;
        }

        // Simulate server restart by opening the same SQLite DB and constructing a new AuthManager.
        let db = crate::db::Db::open(&db_path).await.unwrap();
        let store = Store::new(db, Arc::new(crate::hub::Hub::new()));
        let restarted_auth = AuthManager::load_or_init(store, tmp.path());

        // Replaying the previously accepted code or an older step must fail.
        assert!(
            !restarted_auth
                .verify_totp_at("k1", secret_hex, &c_curr, 2000)
                .await
        );
        assert!(
            !restarted_auth
                .verify_totp_at("k1", secret_hex, &c_prev, 2000)
                .await
        );
        // The next strictly greater step is still accepted.
        assert!(
            restarted_auth
                .verify_totp_at("k1", secret_hex, &c_next, 2000)
                .await
        );
    }

    #[tokio::test]
    async fn verify_totp_at_allows_at_most_one_concurrent_request() {
        let tmp = tempfile::tempdir().unwrap();
        let db = crate::db::Db::open(&tmp.path().join("auth.db"))
            .await
            .unwrap();
        let store = Store::new(db, Arc::new(crate::hub::Hub::new()));
        let auth = AuthManager::load_or_init(store, tmp.path());

        let secret_hex = "3132333435363738393031323334353637383930";
        let code = gen_test_totp_code(secret_hex, 3000);

        let mut handles = Vec::new();
        for _ in 0..8 {
            let auth = Arc::clone(&auth);
            let code = code.clone();
            handles.push(tokio::spawn(async move {
                auth.verify_totp_at("k1", secret_hex, &code, 3000).await
            }));
        }

        let mut accepted = 0usize;
        for h in handles {
            if h.await.unwrap() {
                accepted += 1;
            }
        }
        assert_eq!(accepted, 1);
    }

    #[tokio::test]
    async fn verify_totp_at_fails_closed_on_db_error_or_counter_overflow() {
        let tmp = tempfile::tempdir().unwrap();
        let db = crate::db::Db::open(&tmp.path().join("auth.db"))
            .await
            .unwrap();
        let store = Store::new(db.clone(), Arc::new(crate::hub::Hub::new()));
        let auth = AuthManager::load_or_init(store, tmp.path());

        let secret_hex = "3132333435363738393031323334353637383930";

        // Counter beyond i64::MAX must fail closed.
        let overflow_ctr = (i64::MAX as u64) + 1;
        let overflow_code = gen_test_totp_code(secret_hex, overflow_ctr);
        assert!(
            !auth
                .verify_totp_at("k1", secret_hex, &overflow_code, overflow_ctr)
                .await
        );

        // Database error (closed database) must fail closed.
        db.close().await;
        let valid_code = gen_test_totp_code(secret_hex, 4000);
        assert!(
            !auth
                .verify_totp_at("k1", secret_hex, &valid_code, 4000)
                .await
        );
    }
}
