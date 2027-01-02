use std::collections::VecDeque;
use std::io::{self, BufRead};

/// Bounded line reader that never allocates beyond max_line_bytes even for a multi-hundred-MB single line.
pub(crate) fn read_bounded_line<R: BufRead>(
    reader: &mut R,
    buf: &mut Vec<u8>,
    max_bytes: usize,
) -> io::Result<(bool, bool, u64)> {
    buf.clear();
    let mut consumed_total: u64 = 0;
    let mut found_any = false;
    let mut ended_with_newline = false;
    loop {
        let available = match reader.fill_buf() {
            Ok(a) => a,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if available.is_empty() {
            return Ok((found_any, ended_with_newline, consumed_total));
        }
        let nl_pos = memchr::memchr(b'\n', available);
        let take_end = nl_pos.unwrap_or(available.len());
        let room = max_bytes.saturating_sub(buf.len());
        let append_len = take_end.min(room);
        if append_len > 0 {
            buf.extend_from_slice(&available[..append_len]);
        }
        let consume_len = if let Some(pos) = nl_pos {
            pos + 1
        } else {
            available.len()
        };
        consumed_total += consume_len as u64;
        found_any = true;
        ended_with_newline = nl_pos.is_some();
        reader.consume(consume_len);
        if nl_pos.is_some() {
            return Ok((true, true, consumed_total));
        }
    }
}

pub(super) fn push_ring_reuse(ring: &mut VecDeque<String>, cap: usize, line: &str) {
    if cap == 0 {
        return;
    }
    if ring.len() >= cap
        && let Some(mut recycled) = ring.pop_front()
    {
        recycled.clear();
        recycled.push_str(line);
        ring.push_back(recycled);
        return;
    }
    ring.push_back(line.to_string());
}
