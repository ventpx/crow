//! One on-demand Metal drawable per window. Only the blocking acquisition runs
//! off the event loop. Configuration, encoding and presentation stay on it.

use std::sync::mpsc::{self, Receiver, SyncSender};
use std::time::{Duration, Instant};

pub(super) struct Queue<T> {
    request: SyncSender<()>,
    results: Receiver<T>,
    started: Option<Instant>,
    ready: Option<T>,
}

impl<T: Send + 'static> Queue<T> {
    pub(super) fn spawn(
        acquire: impl Fn() -> T + Send + 'static,
        wake: impl Fn() + Send + 'static,
    ) -> Option<Self> {
        let (request, requests) = mpsc::sync_channel(1);
        let (send, results) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("crow-metal-drawable".into())
            .spawn(move || {
                while requests.recv().is_ok() {
                    if send.send(acquire()).is_err() {
                        break;
                    }
                    // Publish first. A synchronous menu draw or resize may already
                    // be consuming this result without processing the wake event.
                    wake();
                }
            })
            .ok()?;
        Some(Self {
            request,
            results,
            started: None,
            ready: None,
        })
    }

    /// Coalesce all changes until the event loop accepts the single result.
    /// A stopped worker falls back to normal synchronous acquisition.
    pub(super) fn prepare(&mut self) -> Option<Duration> {
        if let Some(started) = self.started {
            return self.ready.as_ref().map(|_| started.elapsed());
        }
        let started = Instant::now();
        if self.request.send(()).is_err() {
            return Some(Duration::ZERO);
        }
        self.started = Some(started);
        None
    }

    pub(super) fn pending(&self) -> bool {
        self.started.is_some()
    }

    /// Ignore a late wake after synchronous consumption. If the window went
    /// away, release the drawable instead of holding it throughout suspension.
    pub(super) fn receive(&mut self, visible: bool) -> bool {
        if let Ok(result) = self.results.try_recv() {
            if visible {
                self.ready = Some(result);
                return true;
            }
            self.started = None;
        }
        false
    }

    pub(super) fn take(&mut self) -> Option<T> {
        self.started.take()?;
        self.ready.take().or_else(|| self.results.recv().ok())
    }

    pub(super) fn discard_ready(&mut self) {
        if self.ready.take().is_some() {
            self.started = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waiting_coalesces_redraws_and_a_hidden_window_drops_the_result() {
        let (wake, events) = mpsc::channel();
        let (send, release) = mpsc::channel();
        let mut q = Queue::spawn(
            move || release.recv().unwrap(),
            move || wake.send(()).unwrap(),
        )
        .unwrap();
        assert_eq!(q.prepare(), None);
        // The producer cannot return yet. A new request must never queue a second frame.
        for _ in 0..128 {
            assert_eq!(q.prepare(), None);
        }
        assert!(q.pending());
        assert!(!q.receive(true));
        send.send(42).unwrap();
        events.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(q.receive(true));
        assert!(q.prepare().is_some());
        assert_eq!(q.take(), Some(42));
        assert!(!q.pending());
        assert!(!q.receive(true));

        assert!(q.prepare().is_none());
        send.send(43).unwrap();
        events.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(!q.receive(false));
        assert!(!q.pending());
        assert_eq!(q.take(), None);
    }

    #[test]
    fn synchronous_draw_and_resize_cannot_reuse_the_previous_texture() {
        let (wake, events) = mpsc::channel();
        let mut q = Queue::spawn(|| 7, move || wake.send(()).unwrap()).unwrap();
        assert_eq!(q.prepare(), None);
        assert_eq!(q.take(), Some(7));
        events.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(!q.receive(true));
        assert_eq!(q.prepare(), None);
        events.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(q.receive(true));
        q.discard_ready();
        assert!(!q.pending());
        assert_eq!(q.take(), None);
    }
}
