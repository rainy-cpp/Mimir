//! Unified cancellable background-task registry with RAII cleanup guards.
//!
//! Every long-running backend task (SSE speaking stream, TTS sliding-window
//! prefetch, raw-audio VAD + Whisper transcription, model download) registers a
//! [`CancellationToken`] here. When the task finishes, returns early, or unwinds,
//! its [`TaskGuard`] automatically removes the entry from the registry.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use tokio_util::sync::CancellationToken;

#[derive(Debug)]
struct TaskEntry {
    generation: u64,
    token: CancellationToken,
}

/// Shared generation-safe registry of active cancellable tasks stored in `AppState`.
#[derive(Debug, Clone, Default)]
pub struct TaskRegistry {
    inner: Arc<Mutex<(u64, HashMap<String, TaskEntry>)>>,
}

/// RAII cleanup handle returned by [`TaskRegistry::register`].
/// Dropping this guard removes the exact task generation from the registry.
#[derive(Debug)]
pub struct TaskGuard {
    inner: Arc<Mutex<(u64, HashMap<String, TaskEntry>)>>,
    task_id: String,
    generation: u64,
    token: CancellationToken,
}

impl TaskGuard {
    pub fn task_id(&self) -> &str {
        &self.task_id
    }

    pub fn token(&self) -> CancellationToken {
        self.token.clone()
    }

    pub fn is_cancelled(&self) -> bool {
        self.token.is_cancelled()
    }
}

impl Drop for TaskGuard {
    fn drop(&mut self) {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let matches = guard
            .1
            .get(&self.task_id)
            .is_some_and(|entry| entry.generation == self.generation);
        if matches {
            guard.1.remove(&self.task_id);
        }
    }
}

impl TaskRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a new task under `task_id`. If an older task already occupies
    /// the same `task_id`, the older task is cancelled immediately before being
    /// replaced.
    pub fn register(&self, task_id: impl Into<String>) -> TaskGuard {
        let task_id = task_id.into();
        let token = CancellationToken::new();
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.0 = guard.0.saturating_add(1);
        let generation = guard.0;
        let previous = guard.1.insert(
            task_id.clone(),
            TaskEntry {
                generation,
                token: token.clone(),
            },
        );
        drop(guard);
        if let Some(previous) = previous {
            previous.token.cancel();
        }
        TaskGuard {
            inner: Arc::clone(&self.inner),
            task_id,
            generation,
            token,
        }
    }

    /// Cancel an active task by ID. Returns `true` if the task was found.
    pub fn cancel(&self, task_id: &str) -> bool {
        let guard = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(entry) = guard.1.get(task_id) {
            entry.token.cancel();
            true
        } else {
            false
        }
    }

    /// Cancel every currently registered task (e.g. on shutdown).
    pub fn cancel_all(&self) {
        let guard = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        for entry in guard.1.values() {
            entry.token.cancel();
        }
    }

    pub fn active_count(&self) -> usize {
        let guard = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.1.len()
    }

    pub fn active_task_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = {
            let guard = self
                .inner
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard.1.keys().cloned().collect()
        };
        ids.sort();
        ids
    }
}
