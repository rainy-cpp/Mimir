//! Mutually-exclusive in-memory ASR engine slot with RAII in-flight guard and idle TTL eviction.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// 口语模块中 ASR 引擎的两种用途。两者互斥共享同一个内存槽位。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineKind {
    /// 自由对话 / 雅思模考：把用户回答转写为文本交给对话流程。
    Dialogue,
    /// 跟读评分：把用户朗读转写为文本用于音素对比。
    Pronunciation,
}

impl EngineKind {
    /// 日志 / 测试用短名。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dialogue => "dialogue",
            Self::Pronunciation => "pronunciation",
        }
    }
}

/// 默认 ASR 引擎空闲自动释放时长（5 分钟，Phase 1.2）。
pub const ENGINE_IDLE_TTL: Duration = Duration::from_secs(300);

/// RAII 在途推理计数守卫：持有期间空闲巡检不会卸载引擎。
#[derive(Debug)]
pub struct InFlightGuard {
    counter: Arc<AtomicUsize>,
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        self.counter.fetch_sub(1, Ordering::AcqRel);
    }
}

/// 单槽位引擎状态机：`kind` 与 `engine` 永远同时为 `Some` 或同时为 `None`。
///
/// 记录 `last_used_at` 与在途计数 `in_flight`，支持连续空闲超 TTL 后自动 `Drop` 释放内存。
pub struct EngineSlot<T> {
    kind: Option<EngineKind>,
    engine: Option<Arc<T>>,
    last_used_at: Option<Instant>,
    in_flight: Arc<AtomicUsize>,
}

impl<T> Default for EngineSlot<T> {
    fn default() -> Self {
        Self {
            kind: None,
            engine: None,
            last_used_at: None,
            in_flight: Arc::new(AtomicUsize::new(0)),
        }
    }
}

impl<T> EngineSlot<T> {
    pub fn new() -> Self {
        Self::default()
    }

    /// 设置槽位。`engine = None` 等同于卸载并清空 `kind`。
    pub fn set(&mut self, kind: EngineKind, engine: Option<Arc<T>>) {
        match engine {
            Some(engine) => {
                self.engine = Some(engine);
                self.kind = Some(kind);
                self.last_used_at = Some(Instant::now());
            }
            None => self.unload(),
        }
    }

    /// 刷新最近使用时间戳（供缓存命中或推理结束时调用）。
    pub fn touch(&mut self) {
        if self.engine.is_some() {
            self.last_used_at = Some(Instant::now());
        }
    }

    /// 卸载当前引擎（若有）。旧引擎的 `Drop` 在本方法返回前执行。
    pub fn unload(&mut self) {
        self.engine = None;
        self.kind = None;
        self.last_used_at = None;
    }

    /// 若当前已加载引擎、无在途推理且空闲时长 >= `ttl`，自动卸载并返回 `true`。
    pub fn evict_if_idle(&mut self, ttl: Duration) -> bool {
        if self.engine.is_none() {
            return false;
        }
        if self.in_flight.load(Ordering::Acquire) > 0 {
            return false;
        }
        let Some(last) = self.last_used_at else {
            return false;
        };
        if last.elapsed() >= ttl {
            self.unload();
            true
        } else {
            false
        }
    }

    /// 获取一个在途推理守卫（Drop 自动减 1）。
    pub fn acquire_in_flight(&self) -> InFlightGuard {
        self.in_flight.fetch_add(1, Ordering::AcqRel);
        InFlightGuard {
            counter: Arc::clone(&self.in_flight),
        }
    }

    pub fn in_flight_count(&self) -> usize {
        self.in_flight.load(Ordering::Acquire)
    }

    pub fn kind(&self) -> Option<EngineKind> {
        self.kind
    }

    pub fn engine(&self) -> Option<Arc<T>> {
        self.engine.clone()
    }

    pub fn last_used_at(&self) -> Option<Instant> {
        self.last_used_at
    }
}
