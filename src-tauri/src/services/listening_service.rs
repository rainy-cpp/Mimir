//! Dictation evaluation + attempt logging.

use uuid::Uuid;

use crate::core::diff_engine::{evaluate_dictation as evaluate_core, DiffResult};
use crate::db::repo_dictation::insert_log;
use crate::db::repo_materials::sentence_exists;
use crate::db::Database;
use crate::error::{AppError, AppResult};

/// Evaluate expected vs actual words (pure core). When `sentence_id` is
/// provided the attempt is persisted atomically and feeds progress/overview.
pub fn evaluate_dictation(
    db: &Database,
    expected: &str,
    actual: &str,
    sentence_id: Option<&str>,
    now_ms: i64,
) -> AppResult<DiffResult> {
    let result = evaluate_core(expected, actual);
    let Some(sentence_id) = sentence_id.filter(|id| !id.trim().is_empty()) else {
        return Ok(result);
    };
    if now_ms <= 0 {
        return Err(AppError::validation("记录时间无效"));
    }
    let log_id = format!("dict_{}", Uuid::new_v4().simple());
    db.transaction(|tx| {
        if !sentence_exists(tx, sentence_id)? {
            return Err(AppError::not_found(format!(
                "句子 `{sentence_id}` 不存在，无法记录本次听写"
            )));
        }
        insert_log(tx, &log_id, sentence_id, actual, result.accuracy, now_ms)?;
        Ok(())
    })?;
    Ok(result)
}
