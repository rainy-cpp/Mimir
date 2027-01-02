//! Compatibility re-export of the four-tier semantic error type from
//! [`crate::infra::error`].

pub use crate::infra::error::{AppError, AppResult, ErrorCategory, IntoCommandResult};
