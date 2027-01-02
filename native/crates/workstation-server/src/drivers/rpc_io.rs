use super::*;

pub(super) fn internal_err<E: std::fmt::Display>(e: E) -> RpcError {
    RpcError::internal(e)
}

pub(super) const STDERR_TAIL_MAX_BYTES: usize = 16 * 1024;

pub(super) fn spawn_stderr_tail_reader<R>(stderr: R) -> Arc<Mutex<TailBuffer>>
where
    R: AsyncRead + Unpin + Send + 'static,
{
    let stderr_tail = Arc::new(Mutex::new(TailBuffer::new(STDERR_TAIL_MAX_BYTES)));
    let st = stderr_tail.clone();
    tokio::spawn(async move {
        let mut reader = BufReader::new(stderr);
        let mut line = String::new();
        loop {
            line.clear();
            match reader.read_line(&mut line).await {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    let mut s = st.lock().await;
                    s.push_str(&line);
                }
            }
        }
    });
    stderr_tail
}

pub(super) type PendingMap = Arc<Mutex<HashMap<String, oneshot::Sender<Value>>>>;
pub(super) type StdinShared<W> = Arc<tokio::sync::Mutex<W>>;

pub(super) async fn write_line_stdin<W>(stdin: &StdinShared<W>, v: &Value) -> RpcResult<()>
where
    W: AsyncWrite + Unpin,
{
    let mut guard = stdin.lock().await;
    crate::ndjson::write_json_line(&mut *guard, v)
        .await
        .map_err(|e| {
            if e.is::<serde_json::Error>() {
                internal_err(e)
            } else {
                RpcError::new("DRIVER_EXITED", format!("stdin write failed: {}", e))
            }
        })
}

pub(super) async fn call_rpc<W>(
    stdin: &StdinShared<W>,
    pending: &PendingMap,
    mut frame: Value,
    timeout_ms: u64,
) -> RpcResult<Value>
where
    W: AsyncWrite + Unpin,
{
    let key = frame
        .get("id")
        .and_then(Value::as_str)
        .map(|s| s.to_string())
        .unwrap_or_else(new_id_fallback);
    fn new_id_fallback() -> String {
        new_id("rpc")
    }
    if frame.get("id").and_then(Value::as_str).is_none()
        && let Some(obj) = frame.as_object_mut()
    {
        obj.insert("id".into(), Value::String(key.clone()));
    }
    let (tx, rx) = oneshot::channel();
    pending.lock().await.insert(key.clone(), tx);
    if let Err(e) = write_line_stdin(stdin, &frame).await {
        pending.lock().await.remove(&key);
        return Err(e);
    }
    match tokio::time::timeout(std::time::Duration::from_millis(timeout_ms), rx).await {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(_)) => Err(RpcError::new("DRIVER_EXITED", "rpc reply channel closed")),
        Err(_) => {
            pending.lock().await.remove(&key);
            Err(RpcError::new("TIMEOUT", "agent rpc request timed out"))
        }
    }
}
