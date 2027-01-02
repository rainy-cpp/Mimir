//! Vocabulary notebook & dual-mode passage persistence repository.

use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use crate::db::{query_list, query_one, FromRow};
use crate::error::{AppError, AppResult};

// ---------------------------------------------------------------------------
// Existing Vocab Notebook (`vocab_words`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VocabWord {
    pub id: String,
    pub word: String,
    pub phonetic: String,
    pub meaning_snapshot: String,
    pub context_sentence: Option<String>,
    pub source_module: String,
    pub source_ref_id: Option<String>,
    pub tags: Vec<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

impl FromRow for VocabWord {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        let tags_json: String = row.get(7)?;
        let tags: Vec<String> = serde_json::from_str(&tags_json).unwrap_or_default();
        Ok(Self {
            id: row.get(0)?,
            word: row.get(1)?,
            phonetic: row.get(2)?,
            meaning_snapshot: row.get(3)?,
            context_sentence: row.get(4)?,
            source_module: row.get(5)?,
            source_ref_id: row.get(6)?,
            tags,
            created_at: row.get(8)?,
            updated_at: row.get(9)?,
        })
    }
}

pub fn upsert_vocab_word(conn: &Connection, record: &VocabWord) -> AppResult<String> {
    let tags_json = serde_json::to_string(&record.tags)?;
    conn.execute(
        "INSERT INTO vocab_words
            (id, word, phonetic, meaning_snapshot, context_sentence, source_module,
             source_ref_id, tags_json, created_at, updated_at, deleted_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, NULL)
         ON CONFLICT(word) DO UPDATE SET
            phonetic = CASE WHEN excluded.phonetic <> '' THEN excluded.phonetic ELSE vocab_words.phonetic END,
            meaning_snapshot = CASE WHEN excluded.meaning_snapshot <> '' THEN excluded.meaning_snapshot ELSE vocab_words.meaning_snapshot END,
            context_sentence = COALESCE(excluded.context_sentence, vocab_words.context_sentence),
            source_module = excluded.source_module,
            source_ref_id = COALESCE(excluded.source_ref_id, vocab_words.source_ref_id),
            tags_json = excluded.tags_json,
            updated_at = excluded.updated_at,
            deleted_at = NULL",
        params![
            record.id,
            record.word,
            record.phonetic,
            record.meaning_snapshot,
            record.context_sentence,
            record.source_module,
            record.source_ref_id,
            tags_json,
            record.created_at,
            record.updated_at
        ],
    )?;
    let actual_id = query_one::<String, _>(
        conn,
        "SELECT id FROM vocab_words WHERE word = ?1 AND deleted_at IS NULL",
        params![record.word],
    )?
    .ok_or(rusqlite::Error::QueryReturnedNoRows)?;
    Ok(actual_id)
}

pub fn list_vocab_words(
    conn: &Connection,
    query: Option<&str>,
    source_module: Option<&str>,
    limit: i64,
) -> AppResult<Vec<VocabWord>> {
    let capped = limit.clamp(1, 500);
    let q_like = query
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!("%{}%", s.to_ascii_lowercase()));
    let mod_filter = source_module
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    query_list(
        conn,
        "SELECT id, word, phonetic, meaning_snapshot, context_sentence, source_module,
                source_ref_id, tags_json, created_at, updated_at
           FROM vocab_words
          WHERE deleted_at IS NULL
            AND (?1 IS NULL OR LOWER(word) LIKE ?1 OR LOWER(meaning_snapshot) LIKE ?1)
            AND (?2 IS NULL OR source_module = ?2)
          ORDER BY updated_at DESC, word ASC
          LIMIT ?3",
        params![q_like, mod_filter, capped],
    )
}

pub fn delete_vocab_word(conn: &Connection, id: &str) -> AppResult<bool> {
    delete_vocab_word_at(conn, id, crate::clock::now_ms())
}

pub fn delete_vocab_word_at(conn: &Connection, id: &str, now_ms: i64) -> AppResult<bool> {
    let affected = conn.execute(
        "UPDATE vocab_words
            SET deleted_at = ?2,
                updated_at = MAX(updated_at, ?2)
          WHERE id = ?1 AND deleted_at IS NULL",
        params![id, now_ms],
    )?;
    Ok(affected > 0)
}

// ---------------------------------------------------------------------------
// Dual-Mode Vocabulary Passages (`vocab_passages` & `vocab_passage_targets`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VocabPassageSummary {
    pub id: i64,
    pub title: String,
    pub chapter: String,
    pub highlight_mode: String,
    pub target_count: i64,
    pub mastered_count: i64,
    pub last_studied_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VocabPassageRow {
    pub summary: VocabPassageSummary,
    pub raw_md: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VocabPassageTarget {
    pub id: i64,
    pub passage_id: i64,
    pub vocab_word_id: Option<String>,
    pub target_key: String,
    pub surface: String,
    pub lemma: Option<String>,
    pub context_sentence: String,
    pub cloze_sentence: String,
    pub phonetic: String,
    pub meaning_snapshot: String,
    pub occurrence_count: i64,
    pub sort_order: i64,
    pub is_mastered: bool,
    pub last_grade: Option<String>,
}

#[derive(Debug, Clone)]
pub struct NewPassageTarget {
    pub target_key: String,
    pub surface: String,
    pub lemma: Option<String>,
    pub context_sentence: String,
    pub cloze_sentence: String,
    pub phonetic: String,
    pub meaning_snapshot: String,
    pub occurrence_count: i64,
    pub sort_order: i64,
}

#[track_caller]
fn map_sql_bug(context: &str, err: rusqlite::Error) -> AppError {
    AppError::bug(
        "BUG_DB_SQL_ERROR",
        format!("{context}失败：{err}"),
        "请检查 SQLite 数据库完整性或重试；若持续出现请在开发者模式复制诊断包",
    )
}

fn map_target_row(row: &Row<'_>) -> rusqlite::Result<VocabPassageTarget> {
    let mastered_raw: i64 = row.get(11)?;
    Ok(VocabPassageTarget {
        id: row.get(0)?,
        passage_id: row.get(1)?,
        vocab_word_id: row.get(2)?,
        target_key: row.get(3)?,
        surface: row.get(4)?,
        lemma: row.get(5)?,
        context_sentence: row.get(6)?,
        cloze_sentence: row.get(7)?,
        phonetic: row.get(8)?,
        meaning_snapshot: row.get(9)?,
        occurrence_count: row.get(10)?,
        sort_order: row.get(12)?,
        is_mastered: mastered_raw != 0,
        last_grade: row.get(13)?,
    })
}

/// Insert or idempotently update one passage and all its deduplicated targets
/// inside the caller-owned SQLite transaction. Preserves existing `is_mastered`,
/// `last_grade`, and `vocab_word_id` when re-importing the same chapter/title.
#[allow(clippy::too_many_arguments)]
pub fn upsert_vocab_passage_and_targets(
    conn: &Connection,
    title: &str,
    chapter: &str,
    highlight_mode: &str,
    raw_md: &str,
    targets: &[NewPassageTarget],
    now_ms: i64,
) -> AppResult<i64> {
    let existing_id: Option<i64> = conn
        .query_row(
            "SELECT id FROM vocab_passages WHERE chapter = ?1 AND title = ?2 LIMIT 1",
            params![chapter, title],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| map_sql_bug("查询已有背单词短文", e))?;

    let target_count = targets.len() as i64;
    let passage_id = if let Some(pid) = existing_id {
        conn.execute(
            "UPDATE vocab_passages
                SET highlight_mode = ?2,
                    raw_md = ?3,
                    target_count = ?4,
                    updated_at = ?5
              WHERE id = ?1",
            params![pid, highlight_mode, raw_md, target_count, now_ms],
        )
        .map_err(|e| map_sql_bug("更新背单词短文", e))?;
        pid
    } else {
        conn.execute(
            "INSERT INTO vocab_passages
                (title, chapter, highlight_mode, raw_md, target_count, last_studied_at, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, NULL, ?6, ?7)",
            params![title, chapter, highlight_mode, raw_md, target_count, now_ms, now_ms],
        )
        .map_err(|e| map_sql_bug("写入背单词短文", e))?;
        conn.last_insert_rowid()
    };

    // Preserve user progress when updating an existing passage; remove targets
    // that no longer appear in the updated markdown.
    let mut upsert_stmt = conn
        .prepare_cached(
            "INSERT INTO vocab_passage_targets
                (passage_id, vocab_word_id, target_key, surface, lemma,
                 context_sentence, cloze_sentence, phonetic, meaning_snapshot,
                 occurrence_count, sort_order, is_mastered, last_grade)
             VALUES (?1, NULL, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 0, NULL)
             ON CONFLICT(passage_id, target_key) DO UPDATE SET
                surface = excluded.surface,
                lemma = COALESCE(excluded.lemma, vocab_passage_targets.lemma),
                context_sentence = excluded.context_sentence,
                cloze_sentence = excluded.cloze_sentence,
                phonetic = CASE WHEN excluded.phonetic <> '' THEN excluded.phonetic ELSE vocab_passage_targets.phonetic END,
                meaning_snapshot = CASE WHEN excluded.meaning_snapshot <> '' THEN excluded.meaning_snapshot ELSE vocab_passage_targets.meaning_snapshot END,
                occurrence_count = excluded.occurrence_count,
                sort_order = excluded.sort_order",
        )
        .map_err(|e| map_sql_bug("准备写入目标词语句", e))?;

    for target in targets {
        upsert_stmt
            .execute(params![
                passage_id,
                target.target_key,
                target.surface,
                target.lemma,
                target.context_sentence,
                target.cloze_sentence,
                target.phonetic,
                target.meaning_snapshot,
                target.occurrence_count,
                target.sort_order,
            ])
            .map_err(|e| map_sql_bug("写入短文目标词", e))?;
    }

    if existing_id.is_some() {
        let mut stale_ids: Vec<i64> = Vec::new();
        {
            let mut stmt = conn
                .prepare_cached(
                    "SELECT id, target_key FROM vocab_passage_targets WHERE passage_id = ?1",
                )
                .map_err(|e| map_sql_bug("查询旧目标词", e))?;
            let rows = stmt
                .query_map(params![passage_id], |r| {
                    Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
                })
                .map_err(|e| map_sql_bug("遍历旧目标词", e))?;
            for pair in rows {
                let (tid, key) = pair.map_err(|e| map_sql_bug("读取旧目标词", e))?;
                if !targets.iter().any(|t| t.target_key == key) {
                    stale_ids.push(tid);
                }
            }
        }
        for stale_id in stale_ids {
            conn.execute(
                "DELETE FROM vocab_passage_targets WHERE id = ?1",
                params![stale_id],
            )
            .map_err(|e| map_sql_bug("清理已移除目标词", e))?;
        }
    }

    Ok(passage_id)
}

pub fn list_vocab_passages(
    conn: &Connection,
    chapter: Option<&str>,
) -> AppResult<Vec<VocabPassageSummary>> {
    let chapter_filter = chapter.map(str::trim).filter(|s| !s.is_empty());
    let mut stmt = conn.prepare_cached(
        "SELECT
            p.id,
            p.title,
            p.chapter,
            p.highlight_mode,
            p.target_count,
            (SELECT COUNT(*) FROM vocab_passage_targets t
              WHERE t.passage_id = p.id AND t.is_mastered = 1),
            p.last_studied_at,
            p.created_at,
            p.updated_at
         FROM vocab_passages p
        WHERE (?1 IS NULL OR p.chapter = ?1)
        ORDER BY
            CASE WHEN p.chapter = '' THEN 1 ELSE 0 END ASC,
            p.chapter ASC,
            p.id ASC",
    )?;
    let rows = stmt.query_map(params![chapter_filter], |r| {
        Ok(VocabPassageSummary {
            id: r.get(0)?,
            title: r.get(1)?,
            chapter: r.get(2)?,
            highlight_mode: r.get(3)?,
            target_count: r.get(4)?,
            mastered_count: r.get(5)?,
            last_studied_at: r.get(6)?,
            created_at: r.get(7)?,
            updated_at: r.get(8)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn get_vocab_passage(conn: &Connection, passage_id: i64) -> AppResult<Option<VocabPassageRow>> {
    let row = conn
        .query_row(
            "SELECT
                p.id,
                p.title,
                p.chapter,
                p.highlight_mode,
                p.target_count,
                (SELECT COUNT(*) FROM vocab_passage_targets t
                  WHERE t.passage_id = p.id AND t.is_mastered = 1),
                p.last_studied_at,
                p.created_at,
                p.updated_at,
                p.raw_md
             FROM vocab_passages p
            WHERE p.id = ?1",
            params![passage_id],
            |r| {
                Ok(VocabPassageRow {
                    summary: VocabPassageSummary {
                        id: r.get(0)?,
                        title: r.get(1)?,
                        chapter: r.get(2)?,
                        highlight_mode: r.get(3)?,
                        target_count: r.get(4)?,
                        mastered_count: r.get(5)?,
                        last_studied_at: r.get(6)?,
                        created_at: r.get(7)?,
                        updated_at: r.get(8)?,
                    },
                    raw_md: r.get(9)?,
                })
            },
        )
        .optional()?;
    Ok(row)
}

pub fn list_passage_targets(
    conn: &Connection,
    passage_id: i64,
) -> AppResult<Vec<VocabPassageTarget>> {
    let mut stmt = conn.prepare_cached(
        "SELECT id, passage_id, vocab_word_id, target_key, surface, lemma,
                context_sentence, cloze_sentence, phonetic, meaning_snapshot,
                occurrence_count, is_mastered, sort_order, last_grade
           FROM vocab_passage_targets
          WHERE passage_id = ?1
          ORDER BY sort_order ASC, id ASC",
    )?;
    let rows = stmt.query_map(params![passage_id], map_target_row)?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn get_passage_target_with_chapter(
    conn: &Connection,
    target_id: i64,
) -> AppResult<Option<(VocabPassageTarget, String)>> {
    let row = conn
        .query_row(
            "SELECT t.id, t.passage_id, t.vocab_word_id, t.target_key, t.surface, t.lemma,
                    t.context_sentence, t.cloze_sentence, t.phonetic, t.meaning_snapshot,
                    t.occurrence_count, t.is_mastered, t.sort_order, t.last_grade,
                    p.chapter
               FROM vocab_passage_targets t
               JOIN vocab_passages p ON p.id = t.passage_id
              WHERE t.id = ?1",
            params![target_id],
            |r| Ok((map_target_row(r)?, r.get::<_, String>(14)?)),
        )
        .optional()?;
    Ok(row)
}

pub fn find_target_by_key(
    conn: &Connection,
    target_key: &str,
    chapter: Option<&str>,
) -> AppResult<Option<(VocabPassageTarget, String)>> {
    let chapter_filter = chapter.map(str::trim).filter(|s| !s.is_empty());
    let row = conn
        .query_row(
            "SELECT t.id, t.passage_id, t.vocab_word_id, t.target_key, t.surface, t.lemma,
                    t.context_sentence, t.cloze_sentence, t.phonetic, t.meaning_snapshot,
                    t.occurrence_count, t.is_mastered, t.sort_order, t.last_grade,
                    p.chapter
               FROM vocab_passage_targets t
               JOIN vocab_passages p ON p.id = t.passage_id
              WHERE t.target_key = ?1
                AND (?2 IS NULL OR p.chapter = ?2)
              ORDER BY p.updated_at DESC, t.id ASC
              LIMIT 1",
            params![target_key, chapter_filter],
            |r| Ok((map_target_row(r)?, r.get::<_, String>(14)?)),
        )
        .optional()?;
    Ok(row)
}

pub fn set_passage_target_mastered(
    conn: &Connection,
    target_id: i64,
    mastered: bool,
) -> AppResult<bool> {
    let affected = conn
        .execute(
            "UPDATE vocab_passage_targets SET is_mastered = ?2 WHERE id = ?1",
            params![target_id, if mastered { 1 } else { 0 }],
        )
        .map_err(|e| map_sql_bug("更新目标词已熟状态", e))?;
    Ok(affected > 0)
}

pub fn update_target_after_dictation(
    conn: &Connection,
    target_id: i64,
    passage_id: i64,
    vocab_word_id: Option<&str>,
    last_grade: &str,
    now_ms: i64,
) -> AppResult<()> {
    conn.execute(
        "UPDATE vocab_passage_targets
            SET last_grade = ?2,
                vocab_word_id = COALESCE(?3, vocab_word_id)
          WHERE id = ?1",
        params![target_id, last_grade, vocab_word_id],
    )
    .map_err(|e| map_sql_bug("更新目标词听写结果", e))?;
    conn.execute(
        "UPDATE vocab_passages
            SET last_studied_at = ?2,
                updated_at = MAX(updated_at, ?2)
          WHERE id = ?1",
        params![passage_id, now_ms],
    )
    .map_err(|e| map_sql_bug("更新短文最近背诵时间", e))?;
    Ok(())
}

pub fn delete_vocab_passage(conn: &Connection, passage_id: i64) -> AppResult<bool> {
    let affected = conn
        .execute(
            "DELETE FROM vocab_passages WHERE id = ?1",
            params![passage_id],
        )
        .map_err(|e| map_sql_bug("删除背单词短文", e))?;
    Ok(affected > 0)
}

pub fn count_vocab_passages(conn: &Connection) -> AppResult<i64> {
    Ok(conn.query_row("SELECT COUNT(*) FROM vocab_passages", [], |r| r.get(0))?)
}
