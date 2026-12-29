//! Pending/queued state for switch rows, shared by the settings tabs.
//!
//! One change runs at a time per group; a toggle tapped while one is running
//! is remembered and started as soon as it finishes, so its row can flip
//! optimisticly right away instead of ignoring the tap.

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PendingToggle {
    /// Id of the toggle whose change is running; only its row shows pending.
    pub pending: Option<String>,
    /// A toggle tapped while one was running, waiting its turn. The last tap wins.
    pub queued: Option<(String, bool)>,
}

impl PendingToggle {
    pub fn is_pending(&self, id: &str) -> bool {
        self.pending.as_deref() == Some(id)
    }

    /// Decide whether `id` may start now. When another change is running,
    /// the tap is queued and `None` comes back: the caller still flips its
    /// row so the tap shows, and starts the change from `take_queued`.
    pub fn begin(&mut self, id: String, enabled: bool) -> Option<(String, bool)> {
        if self.pending.is_some() {
            self.queued = Some((id, enabled));
            return None;
        }
        self.pending = Some(id.clone());
        Some((id, enabled))
    }

    /// Finish the running change and hand back the queued one, if any.
    pub fn finish(&mut self) -> Option<(String, bool)> {
        self.pending = None;
        let next = self.queued.take()?;
        self.pending = Some(next.0.clone());
        Some(next)
    }

    pub fn clear(&mut self) {
        self.pending = None;
        self.queued = None;
    }
}
