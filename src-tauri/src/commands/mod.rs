//! Tauri IPC boundary. Commands are thin: validate/forward arguments, call a
//! service, and convert errors into `Result<T, String>` for the frontend.

pub mod ai_coach;
pub mod dict;
pub mod listening;
pub mod review;
pub mod speaking;
pub mod tts;
pub mod writing;
