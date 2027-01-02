//! Vertical business feature slices for Mimir 2.0.
//!
//! Strict dependency discipline:
//! `features/*/commands -> features/*/service -> mimir-core / infra / repo`.
//! Cross-feature collaboration ONLY calls another feature's public `service`
//! functions, never its internal `repo`.

pub mod ai_coach;
pub mod books;
pub mod dev;
pub mod listening;
pub mod mock;
pub mod paraphrase;
pub mod plugins;
pub mod reading;
pub mod review;
pub mod scratchpad;
pub mod speaking;
pub mod sync;
pub mod syntax;
pub mod translation;
pub mod vocab;
pub mod writing;
