//! Lightweight bounded channel built on `Mutex` + `Condvar`.
//!
//! Avoids monomorphizing `std::sync::mpmc` (`zero`, `list`, `array` channels)
//! for each message type in `weavon-server`.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug)]
pub(crate) enum TrySendError<T> {
    Full(T),
    Disconnected(T),
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum RecvTimeoutError {
    Timeout,
    Disconnected,
}

struct State<T> {
    buf: VecDeque<T>,
    cap: usize,
    senders: usize,
    receiver_alive: bool,
}

struct Inner<T> {
    state: Mutex<State<T>>,
    not_empty: Condvar,
    not_full: Condvar,
}

pub(crate) struct Sender<T> {
    inner: Arc<Inner<T>>,
}

pub(crate) struct Receiver<T> {
    inner: Arc<Inner<T>>,
}

pub(crate) fn bounded<T>(cap: usize) -> (Sender<T>, Receiver<T>) {
    let cap = cap.max(1);
    let inner = Arc::new(Inner {
        state: Mutex::new(State {
            buf: VecDeque::with_capacity(cap.min(16)),
            cap,
            senders: 1,
            receiver_alive: true,
        }),
        not_empty: Condvar::new(),
        not_full: Condvar::new(),
    });
    (
        Sender {
            inner: Arc::clone(&inner),
        },
        Receiver { inner },
    )
}

impl<T> Clone for Sender<T> {
    fn clone(&self) -> Self {
        let mut s = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
        s.senders += 1;
        Self {
            inner: Arc::clone(&self.inner),
        }
    }
}

impl<T> Drop for Sender<T> {
    fn drop(&mut self) {
        let mut s = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
        s.senders = s.senders.saturating_sub(1);
        if s.senders == 0 {
            self.inner.not_empty.notify_all();
        }
    }
}

impl<T> Drop for Receiver<T> {
    fn drop(&mut self) {
        let mut s = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
        s.receiver_alive = false;
        self.inner.not_full.notify_all();
    }
}

impl<T> Sender<T> {
    pub(crate) fn send(&self, value: T) -> Result<(), T> {
        let mut s = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if !s.receiver_alive {
                return Err(value);
            }
            if s.buf.len() < s.cap {
                s.buf.push_back(value);
                self.inner.not_empty.notify_one();
                return Ok(());
            }
            s = self
                .inner
                .not_full
                .wait(s)
                .unwrap_or_else(|e| e.into_inner());
        }
    }

    pub(crate) fn try_send(&self, value: T) -> Result<(), TrySendError<T>> {
        let mut s = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
        if !s.receiver_alive {
            return Err(TrySendError::Disconnected(value));
        }
        if s.buf.len() >= s.cap {
            return Err(TrySendError::Full(value));
        }
        s.buf.push_back(value);
        self.inner.not_empty.notify_one();
        Ok(())
    }
}

impl<T> Receiver<T> {
    pub(crate) fn recv(&self) -> Option<T> {
        let mut s = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(value) = s.buf.pop_front() {
                self.inner.not_full.notify_one();
                return Some(value);
            }
            if s.senders == 0 {
                return None;
            }
            s = self
                .inner
                .not_empty
                .wait(s)
                .unwrap_or_else(|e| e.into_inner());
        }
    }

    pub(crate) fn recv_timeout(&self, timeout: Duration) -> Result<T, RecvTimeoutError> {
        let deadline = Instant::now() + timeout;
        let mut s = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(value) = s.buf.pop_front() {
                self.inner.not_full.notify_one();
                return Ok(value);
            }
            if s.senders == 0 {
                return Err(RecvTimeoutError::Disconnected);
            }
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                return Err(RecvTimeoutError::Timeout);
            };
            if remaining.is_zero() {
                return Err(RecvTimeoutError::Timeout);
            }
            let (guard, wait_res) = self
                .inner
                .not_empty
                .wait_timeout(s, remaining)
                .unwrap_or_else(|e| e.into_inner());
            s = guard;
            if wait_res.timed_out() && s.buf.is_empty() {
                if s.senders == 0 {
                    return Err(RecvTimeoutError::Disconnected);
                }
                return Err(RecvTimeoutError::Timeout);
            }
        }
    }
}
