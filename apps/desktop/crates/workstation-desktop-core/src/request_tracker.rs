/// Issued ticket representing one in-flight asynchronous request scoped to a target key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestTicket<K> {
    pub seq: u64,
    pub key: K,
}

/// Generic monotonic request-token guard (`DSK-06`) that drops stale or out-of-order
/// asynchronous responses when a user switches targets or re-issues requests rapidly.
#[derive(Debug, Clone)]
pub struct RequestTracker<K> {
    next_seq: u64,
    active: Option<RequestTicket<K>>,
}

impl<K> Default for RequestTracker<K> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K> RequestTracker<K> {
    pub fn new() -> Self {
        Self {
            next_seq: 0,
            active: None,
        }
    }

    /// Starts a new request for `key`, invalidating all previously issued tickets.
    pub fn begin(&mut self, key: K) -> RequestTicket<K>
    where
        K: Clone,
    {
        self.next_seq = self.next_seq.wrapping_add(1);
        let ticket = RequestTicket {
            seq: self.next_seq,
            key,
        };
        self.active = Some(ticket.clone());
        ticket
    }

    /// Returns `true` only when `ticket` matches the latest active request and target key.
    pub fn is_current(&self, ticket: &RequestTicket<K>) -> bool
    where
        K: PartialEq,
    {
        self.active.as_ref() == Some(ticket)
    }

    /// Clears the active ticket so every currently in-flight response is ignored.
    pub fn invalidate(&mut self) {
        self.active = None;
    }

    /// Returns the most recently allocated sequence number (0 before any `begin` call).
    pub fn current_seq(&self) -> u64 {
        self.next_seq
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn begin_allocates_monotonic_sequences_and_tracks_latest_ticket() {
        let mut tracker = RequestTracker::new();
        assert_eq!(tracker.current_seq(), 0);

        let t1 = tracker.begin("task-1");
        assert_eq!(t1.seq, 1);
        assert_eq!(tracker.current_seq(), 1);
        assert!(tracker.is_current(&t1));

        let t2 = tracker.begin("task-1");
        assert_eq!(t2.seq, 2);
        assert_eq!(tracker.current_seq(), 2);
        assert!(!tracker.is_current(&t1));
        assert!(tracker.is_current(&t2));
    }

    #[test]
    fn switching_target_key_rejects_stale_out_of_order_responses() {
        let mut tracker = RequestTracker::new();
        let old_a = tracker.begin("file-a.rs".to_string());
        let old_b = tracker.begin("file-b.rs".to_string());
        let latest_a = tracker.begin("file-a.rs".to_string());

        assert!(!tracker.is_current(&old_a));
        assert!(!tracker.is_current(&old_b));
        assert!(tracker.is_current(&latest_a));
    }

    #[test]
    fn invalidate_rejects_all_inflight_tickets_without_resetting_seq() {
        let mut tracker = RequestTracker::new();
        let t1 = tracker.begin(42u64);
        assert!(tracker.is_current(&t1));

        tracker.invalidate();
        assert!(!tracker.is_current(&t1));
        assert_eq!(tracker.current_seq(), 1);

        let t2 = tracker.begin(42u64);
        assert_eq!(t2.seq, 2);
        assert!(tracker.is_current(&t2));
    }
}
