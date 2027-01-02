//! Markdown book-pack dry-run validator and single-transaction importer (Phase 3.1).

use std::fs;
use std::path::{Path, PathBuf};

use mimir_core::book_md_parser::{
    parse_book_manifest, parse_listening_md, parse_reading_md, parse_speaking_md,
    parse_writing_md_with_assets, BookManifest, ListeningMdSpec, MdParseError, ReadingMdSpec,
    SpeakingMdSpec, WritingMdSpec,
};
use mimir_core::file_parser::count_words;
use mimir_core::subtitle_parser::{merge_segments_into_sentences, parse_srt};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::db::repo_materials::sentence_id;
use crate::db::Database;
use crate::error::{AppError, AppResult};
use crate::infra::combinators::stream_copy_and_hash;

use super::repo::{
    delete_book_cascade, get_book_detail, list_book_material_ids, list_books, upsert_book,
    BookDetail, BookRecord, BookSummary,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BookDryRunReport {
    pub ok: bool,
    pub book_title: Option<String>,
    pub listening_count: usize,
    pub reading_count: usize,
    pub writing_count: usize,
    pub speaking_count: usize,
    pub errors: Vec<MdParseError>,
}

#[derive(Debug, Clone)]
pub struct ParsedBookPack {
    pub manifest: BookManifest,
    pub listening: Vec<ListeningMdSpec>,
    pub reading: Vec<ReadingMdSpec>,
    pub writing: Vec<WritingMdSpec>,
    pub speaking: Vec<SpeakingMdSpec>,
}

fn collect_md_files(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("md"))
        })
        .collect();
    files.sort();
    files
}

fn safe_relative_asset(root: &Path, rel: &str) -> Option<PathBuf> {
    let trimmed = rel.trim();
    if trimmed.is_empty() || trimmed.contains("..") {
        return None;
    }
    let path = Path::new(trimmed);
    if path.is_absolute() {
        return None;
    }
    Some(root.join(path))
}

/// Resolve a relative media path first against the Markdown file's parent
/// directory (e.g. `listening/./T1_P1.mp3`), falling back to the book root.
fn resolve_asset_from(book_root: &Path, md_dir: &Path, rel: &str) -> Option<PathBuf> {
    if let Some(local) = safe_relative_asset(md_dir, rel) {
        if local.is_file() {
            return Some(local);
        }
    }
    if let Some(root_candidate) = safe_relative_asset(book_root, rel) {
        if root_candidate.is_file() {
            return Some(root_candidate);
        }
    }
    None
}

fn deterministic_id(prefix: &str, seed: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(prefix.as_bytes());
    hasher.update(b"|");
    hasher.update(seed.as_bytes());
    let digest = hex::encode(hasher.finalize());
    format!("{prefix}_{}", &digest[..20])
}

/// Perform full dry-run validation of a Markdown book folder without touching
/// the database or copying any files.
pub fn parse_and_validate_book_folder(folder: &Path) -> (Option<ParsedBookPack>, BookDryRunReport) {
    let mut errors: Vec<MdParseError> = Vec::new();
    if !folder.is_dir() {
        errors.push(MdParseError::new(
            folder.display().to_string(),
            "folder",
            "书本文件夹不存在或不是目录",
        ));
        return (
            None,
            BookDryRunReport {
                ok: false,
                book_title: None,
                listening_count: 0,
                reading_count: 0,
                writing_count: 0,
                speaking_count: 0,
                errors,
            },
        );
    }

    let root_asset_exists =
        |rel: &str| -> bool { resolve_asset_from(folder, folder, rel).is_some() };

    let book_md_path = folder.join("book.md");
    let manifest = match fs::read_to_string(&book_md_path) {
        Ok(raw) => match parse_book_manifest("book.md", &raw, root_asset_exists) {
            Ok(m) => Some(m),
            Err(err) => {
                errors.push(err);
                None
            }
        },
        Err(err) => {
            errors.push(MdParseError::new(
                "book.md",
                "file",
                format!("缺少或无法读取 book.md：{err}"),
            ));
            None
        }
    };

    let listening_dir = folder.join("listening");
    let listening_asset_exists =
        |rel: &str| -> bool { resolve_asset_from(folder, &listening_dir, rel).is_some() };
    let mut listening = Vec::new();
    for path in collect_md_files(&listening_dir) {
        let rel = format!(
            "listening/{}",
            path.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("unknown.md")
        );
        match fs::read_to_string(&path) {
            Ok(raw) => match parse_listening_md(&rel, &raw, listening_asset_exists) {
                Ok(spec) => {
                    if spec.audio_source == "local_audio_srt" {
                        if let Some(srt_rel) = &spec.srt_rel_path {
                            if let Some(srt_abs) =
                                resolve_asset_from(folder, &listening_dir, srt_rel)
                            {
                                match fs::read_to_string(&srt_abs) {
                                    Ok(srt_raw) => match parse_srt(&srt_raw) {
                                        Ok(segs) if !segs.is_empty() => listening.push(spec),
                                        Ok(_) => errors.push(MdParseError::new(
                                            &rel,
                                            "srt",
                                            "SRT 字幕不包含任何有效句子",
                                        )),
                                        Err(err) => errors.push(MdParseError::new(
                                            &rel,
                                            "srt",
                                            format!("SRT 字幕解析失败：{err}"),
                                        )),
                                    },
                                    Err(err) => errors.push(MdParseError::new(
                                        &rel,
                                        "srt",
                                        format!("无法读取字幕文件：{err}"),
                                    )),
                                }
                            }
                        }
                    } else {
                        listening.push(spec);
                    }
                }
                Err(err) => errors.push(err),
            },
            Err(err) => errors.push(MdParseError::new(&rel, "file", format!("读取失败：{err}"))),
        }
    }

    let reading_dir = folder.join("reading");
    let reading_asset_exists =
        |rel: &str| -> bool { resolve_asset_from(folder, &reading_dir, rel).is_some() };
    let mut reading = Vec::new();
    for path in collect_md_files(&reading_dir) {
        let rel = format!(
            "reading/{}",
            path.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("unknown.md")
        );
        match fs::read_to_string(&path) {
            Ok(raw) => match parse_reading_md(&rel, &raw, reading_asset_exists) {
                Ok(spec) => reading.push(spec),
                Err(err) => errors.push(err),
            },
            Err(err) => errors.push(MdParseError::new(&rel, "file", format!("读取失败：{err}"))),
        }
    }

    let writing_dir = folder.join("writing");
    let writing_asset_exists =
        |rel: &str| -> bool { resolve_asset_from(folder, &writing_dir, rel).is_some() };
    let mut writing = Vec::new();
    for path in collect_md_files(&writing_dir) {
        let rel = format!(
            "writing/{}",
            path.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("unknown.md")
        );
        match fs::read_to_string(&path) {
            Ok(raw) => match parse_writing_md_with_assets(&rel, &raw, writing_asset_exists) {
                Ok(spec) => writing.push(spec),
                Err(err) => errors.push(err),
            },
            Err(err) => errors.push(MdParseError::new(&rel, "file", format!("读取失败：{err}"))),
        }
    }

    let mut speaking = Vec::new();
    for path in collect_md_files(&folder.join("speaking")) {
        let rel = format!(
            "speaking/{}",
            path.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("unknown.md")
        );
        match fs::read_to_string(&path) {
            Ok(raw) => match parse_speaking_md(&rel, &raw) {
                Ok(spec) => speaking.push(spec),
                Err(err) => errors.push(err),
            },
            Err(err) => errors.push(MdParseError::new(&rel, "file", format!("读取失败：{err}"))),
        }
    }

    let report = BookDryRunReport {
        ok: errors.is_empty() && manifest.is_some(),
        book_title: manifest.as_ref().map(|m| m.title.clone()),
        listening_count: listening.len(),
        reading_count: reading.len(),
        writing_count: writing.len(),
        speaking_count: speaking.len(),
        errors,
    };

    let pack = if report.ok {
        manifest.map(|m| ParsedBookPack {
            manifest: m,
            listening,
            reading,
            writing,
            speaking,
        })
    } else {
        None
    };

    (pack, report)
}

/// Validate and atomically import a Markdown book folder in a single SQLite
/// transaction. Any validation error leaves the database completely untouched.
pub fn import_book_folder(
    db: &Database,
    books_root: &Path,
    materials_root: &Path,
    folder: &Path,
    now_ms: i64,
) -> AppResult<BookSummary> {
    let (pack_opt, report) = parse_and_validate_book_folder(folder);
    let Some(pack) = pack_opt else {
        let detail = report
            .errors
            .iter()
            .take(5)
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("；");
        return Err(AppError::asset(
            "ASSET_MD_INVALID_SCHEMA",
            format!("书本包校验未通过（数据库零写入）：{detail}"),
            "请修正报错的 Markdown 文件或相对媒体路径后重新导入",
        ));
    };

    let book_id = pack
        .manifest
        .id
        .clone()
        .unwrap_or_else(|| deterministic_id("book", &pack.manifest.title));
    let book_dir = books_root.join(&book_id);
    fs::create_dir_all(&book_dir)?;

    let mut copied_dirs: Vec<PathBuf> = vec![book_dir.clone()];

    let cover_path = match &pack.manifest.cover_rel_path {
        Some(rel) => {
            let src = resolve_asset_from(folder, folder, rel).ok_or_else(|| {
                AppError::asset(
                    "ASSET_MD_INVALID_SCHEMA",
                    format!("非法的封面路径 `{rel}`"),
                    "封面必须为书本包内的相对路径",
                )
            })?;
            let ext = src.extension().and_then(|e| e.to_str()).unwrap_or("png");
            let dst = book_dir.join(format!("cover.{ext}"));
            stream_copy_and_hash(&src, &dst)?;
            Some(dst.to_string_lossy().into_owned())
        }
        None => None,
    };

    let listening_dir = folder.join("listening");
    let writing_dir = folder.join("writing");

    struct PreparedListening {
        mat_id: String,
        spec: ListeningMdSpec,
        stored_audio_path: String,
        segments: Vec<(i64, i64, String)>,
    }
    struct PreparedWritingExam {
        task_id: String,
        spec: WritingMdSpec,
        stored_image_path: Option<String>,
    }
    let mut prepared_listening: Vec<PreparedListening> = Vec::with_capacity(pack.listening.len());
    let mut prepared_writing_exams: Vec<PreparedWritingExam> = Vec::new();
    let mut legacy_writing: Vec<WritingMdSpec> = Vec::new();

    let prep_result = (|| -> AppResult<()> {
        for spec in &pack.listening {
            let mat_id = deterministic_id("mat", &format!("{book_id}|{}", spec.source_file));
            let mat_dir = materials_root.join(&mat_id);
            fs::create_dir_all(&mat_dir)?;
            copied_dirs.push(mat_dir.clone());

            let stored_audio_path = if let Some(audio_rel) = &spec.audio_rel_path {
                let src =
                    resolve_asset_from(folder, &listening_dir, audio_rel).ok_or_else(|| {
                        AppError::asset(
                            "ASSET_MD_INVALID_SCHEMA",
                            format!("非法音频路径 `{audio_rel}`"),
                            "请检查 listening 文件中的 audio 字段",
                        )
                    })?;
                let ext = src.extension().and_then(|e| e.to_str()).unwrap_or("mp3");
                let dst = mat_dir.join(format!("audio.{ext}"));
                stream_copy_and_hash(&src, &dst)?;
                dst.to_string_lossy().into_owned()
            } else {
                format!("tts://{mat_id}")
            };

            let segments: Vec<(i64, i64, String)> = if spec.audio_source == "local_audio_srt" {
                let srt_rel = spec.srt_rel_path.as_deref().unwrap_or("");
                let srt_src =
                    resolve_asset_from(folder, &listening_dir, srt_rel).ok_or_else(|| {
                        AppError::asset(
                            "ASSET_MD_INVALID_SCHEMA",
                            format!("非法字幕路径 `{srt_rel}`"),
                            "请检查 listening 文件中的 srt/subtitle 字段",
                        )
                    })?;
                let srt_raw = fs::read_to_string(&srt_src)?;
                let parsed = parse_srt(&srt_raw)
                    .map_err(|err| AppError::coded("SUBTITLE_ERROR", err.to_string()))?;
                merge_segments_into_sentences(parsed)
                    .into_iter()
                    .map(|seg| (seg.start_ms, seg.end_ms, seg.content))
                    .collect()
            } else {
                spec.transcript
                    .iter()
                    .enumerate()
                    .map(|(i, turn)| {
                        let start = (i as i64) * 3_000;
                        let end = start + 2_500 + i64::from(turn.pause_after_ms);
                        (start, end, turn.text.clone())
                    })
                    .collect()
            };

            let mut spec_owned = spec.clone();
            if !spec_owned.questions.is_empty() {
                let listening_img_dir = book_dir.join("listening_images");
                for q in &mut spec_owned.questions {
                    if let Some(img_rel) = q.image_rel_path.clone() {
                        if let Some(src) = resolve_asset_from(folder, &listening_dir, &img_rel) {
                            fs::create_dir_all(&listening_img_dir)?;
                            let ext = src.extension().and_then(|e| e.to_str()).unwrap_or("png");
                            let dst = listening_img_dir
                                .join(format!("{mat_id}_q{:03}.{ext}", q.seq_index + 1));
                            stream_copy_and_hash(&src, &dst)?;
                            q.image_rel_path = Some(dst.to_string_lossy().into_owned());
                        }
                    }
                }
            }

            prepared_listening.push(PreparedListening {
                mat_id,
                spec: spec_owned,
                stored_audio_path,
                segments,
            });
        }

        let writing_img_dir = book_dir.join("writing_images");
        for spec in &pack.writing {
            if spec.is_exam_task() {
                let task_id = deterministic_id("wt", &format!("{book_id}|{}", spec.source_file));
                let stored_image_path = match &spec.image_rel_path {
                    Some(img_rel) => {
                        let src =
                            resolve_asset_from(folder, &writing_dir, img_rel).ok_or_else(|| {
                                AppError::asset(
                                    "ASSET_MD_INVALID_SCHEMA",
                                    format!("非法写作配图路径 `{img_rel}`"),
                                    "请检查 writing 文件中的图表路径",
                                )
                            })?;
                        fs::create_dir_all(&writing_img_dir)?;
                        let ext = src.extension().and_then(|e| e.to_str()).unwrap_or("png");
                        let dst = writing_img_dir.join(format!("{task_id}.{ext}"));
                        stream_copy_and_hash(&src, &dst)?;
                        Some(dst.to_string_lossy().into_owned())
                    }
                    None => None,
                };
                prepared_writing_exams.push(PreparedWritingExam {
                    task_id,
                    spec: spec.clone(),
                    stored_image_path,
                });
            } else {
                legacy_writing.push(spec.clone());
            }
        }
        Ok(())
    })();

    if let Err(err) = prep_result {
        for dir in copied_dirs {
            let _ = fs::remove_dir_all(dir);
        }
        return Err(err);
    }

    let source_type = pack
        .manifest
        .source_type
        .clone()
        .unwrap_or_else(|| "markdown_folder".to_string());

    let db_result = db.transaction(|tx| {
        let book_record = BookRecord {
            id: book_id.clone(),
            title: pack.manifest.title.clone(),
            description: pack.manifest.description.clone(),
            cover_path: cover_path.clone(),
            source_type,
            created_at: now_ms,
            updated_at: now_ms,
        };
        upsert_book(tx, &book_record)?;

        // 1. Listening materials + sentences
        for (idx, item) in prepared_listening.iter().enumerate() {
            let transcript_json = if item.spec.transcript.is_empty() {
                None
            } else {
                Some(serde_json::to_string(&item.spec.transcript)?)
            };
            let questions_json = if item.spec.questions.is_empty() {
                None
            } else {
                Some(serde_json::to_string(&item.spec.questions)?)
            };
            let display_title = if item.spec.unit_label.is_empty() {
                item.spec.title.clone()
            } else {
                format!("{} · {}", item.spec.unit_label, item.spec.title)
            };
            tx.execute(
                "INSERT INTO materials
                    (id, module_type, title, audio_path, total_sentences, created_at,
                     book_id, unit_label, audio_source, transcript_json, questions_json)
                 VALUES (?1, 'listening', ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                 ON CONFLICT(id) DO UPDATE SET
                    title = excluded.title,
                    audio_path = excluded.audio_path,
                    total_sentences = excluded.total_sentences,
                    book_id = excluded.book_id,
                    unit_label = excluded.unit_label,
                    audio_source = excluded.audio_source,
                    transcript_json = excluded.transcript_json,
                    questions_json = excluded.questions_json",
                params![
                    item.mat_id,
                    display_title,
                    item.stored_audio_path,
                    item.segments.len() as i64,
                    now_ms + idx as i64,
                    book_id,
                    item.spec.unit_label,
                    item.spec.audio_source,
                    transcript_json,
                    questions_json
                ],
            )?;
            let mut sent_stmt = tx.prepare_cached(
                "INSERT INTO sentences (id, material_id, seq_index, start_ms, end_ms, content)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(id) DO UPDATE SET
                    seq_index = excluded.seq_index,
                    start_ms = excluded.start_ms,
                    end_ms = excluded.end_ms,
                    content = excluded.content",
            )?;
            for (seq, (start_ms, end_ms, content)) in item.segments.iter().enumerate() {
                sent_stmt.execute(params![
                    sentence_id(&item.mat_id, seq),
                    item.mat_id,
                    seq as i64,
                    start_ms,
                    end_ms,
                    content
                ])?;
            }
            tx.execute(
                "DELETE FROM sentences WHERE material_id = ?1 AND seq_index >= ?2",
                params![item.mat_id, item.segments.len() as i64],
            )?;
        }

        // 2. Reading passages + questions
        for (idx, spec) in pack.reading.iter().enumerate() {
            let passage_id = deterministic_id("rd", &format!("{book_id}|{}", spec.source_file));
            let wc = count_words(&spec.content_md) as i64;
            tx.execute(
                "INSERT INTO reading_passages
                    (id, book_id, unit_label, title, content_md, word_count, time_limit_sec, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(id) DO UPDATE SET
                    unit_label = excluded.unit_label,
                    title = excluded.title,
                    content_md = excluded.content_md,
                    word_count = excluded.word_count,
                    time_limit_sec = excluded.time_limit_sec",
                params![
                    passage_id,
                    book_id,
                    spec.unit_label,
                    spec.title,
                    spec.content_md,
                    wc,
                    spec.time_limit_sec,
                    now_ms + idx as i64
                ],
            )?;
            tx.execute(
                "DELETE FROM reading_questions WHERE passage_id = ?1",
                params![passage_id],
            )?;
            let mut q_stmt = tx.prepare_cached(
                "INSERT INTO reading_questions
                    (id, passage_id, seq_index, question_type, prompt_md, options_json,
                     answer_json, explanation_md, question_number, instruction_md, evidence_paragraph)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            )?;
            for q in &spec.questions {
                let q_id = format!("{passage_id}_q{:03}", q.seq_index + 1);
                let options_json = if q.options.is_empty() {
                    None
                } else {
                    Some(serde_json::to_string(&q.options)?)
                };
                let answer_json = serde_json::to_string(&q.answers)?;
                q_stmt.execute(params![
                    q_id,
                    passage_id,
                    q.seq_index as i64,
                    q.question_type.as_str(),
                    q.prompt_md,
                    options_json,
                    answer_json,
                    q.explanation_md,
                    q.question_number,
                    q.instruction_md,
                    q.evidence_paragraph
                ])?;
            }
        }

        // 3a. IELTS Exam Writing tasks (Task 1 / Task 2)
        for (idx, item) in prepared_writing_exams.iter().enumerate() {
            let title = item
                .spec
                .title
                .clone()
                .unwrap_or_else(|| item.spec.topic.clone());
            let sample_md = if item.spec.reference_en.trim().is_empty() {
                None
            } else {
                Some(item.spec.reference_en.clone())
            };
            tx.execute(
                "INSERT INTO book_writing_tasks
                    (id, book_id, unit_label, task_type, title, prompt_md, image_path, sample_md, notes_md, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                 ON CONFLICT(id) DO UPDATE SET
                    unit_label = excluded.unit_label,
                    task_type = excluded.task_type,
                    title = excluded.title,
                    prompt_md = excluded.prompt_md,
                    image_path = excluded.image_path,
                    sample_md = excluded.sample_md,
                    notes_md = excluded.notes_md",
                params![
                    item.task_id,
                    book_id,
                    item.spec.unit_label,
                    item.spec.mode,
                    title,
                    item.spec.prompt_cn,
                    item.stored_image_path,
                    sample_md,
                    item.spec.notes_md,
                    now_ms + idx as i64
                ],
            )?;
        }

        // 3b. Legacy sentence-drill writing materials
        for (idx, spec) in legacy_writing.iter().enumerate() {
            let wm_id = deterministic_id("wm", &format!("{book_id}|{}", spec.source_file));
            let vocab_json = serde_json::to_string(&spec.key_vocab)?;
            tx.execute(
                "INSERT INTO writing_materials
                    (id, mode, topic, difficulty, example_en, pattern_hint, prompt_cn,
                     key_vocab_json, reference_en, created_at, book_id, unit_label)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
                 ON CONFLICT(id) DO UPDATE SET
                    mode = excluded.mode,
                    topic = excluded.topic,
                    difficulty = excluded.difficulty,
                    example_en = excluded.example_en,
                    pattern_hint = excluded.pattern_hint,
                    prompt_cn = excluded.prompt_cn,
                    key_vocab_json = excluded.key_vocab_json,
                    reference_en = excluded.reference_en,
                    book_id = excluded.book_id,
                    unit_label = excluded.unit_label",
                params![
                    wm_id,
                    spec.mode,
                    spec.topic,
                    spec.difficulty,
                    spec.example_en,
                    spec.pattern_hint,
                    spec.prompt_cn,
                    vocab_json,
                    spec.reference_en,
                    now_ms + idx as i64,
                    book_id,
                    spec.unit_label
                ],
            )?;
        }

        // 4. Speaking test sets
        for (idx, spec) in pack.speaking.iter().enumerate() {
            let sp_id = deterministic_id("sp", &format!("{book_id}|{}", spec.source_file));
            let p1_list = if !spec.part1_questions.is_empty() {
                &spec.part1_questions
            } else if spec.part == "ielts_part1" {
                &spec.questions
            } else {
                &Vec::new()
            };
            let p3_list = if !spec.part3_questions.is_empty() {
                &spec.part3_questions
            } else if spec.part == "ielts_part3" {
                &spec.questions
            } else {
                &Vec::new()
            };
            let part1_json = serde_json::to_string(p1_list)?;
            let part3_json = serde_json::to_string(p3_list)?;
            tx.execute(
                "INSERT INTO book_speaking_sets
                    (id, book_id, unit_label, title, part1_json, part2_cue_card, part3_json, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(id) DO UPDATE SET
                    unit_label = excluded.unit_label,
                    title = excluded.title,
                    part1_json = excluded.part1_json,
                    part2_cue_card = excluded.part2_cue_card,
                    part3_json = excluded.part3_json",
                params![
                    sp_id,
                    book_id,
                    spec.unit_label,
                    spec.topic,
                    part1_json,
                    spec.cue_card,
                    part3_json,
                    now_ms + idx as i64
                ],
            )?;
        }

        Ok(())
    });

    if let Err(err) = db_result {
        for dir in copied_dirs {
            let _ = fs::remove_dir_all(dir);
        }
        return Err(err);
    }

    let books = db.with_read(list_books)?;
    books.into_iter().find(|b| b.id == book_id).ok_or_else(|| {
        AppError::asset(
            "ASSET_BOOK_NOT_IMPORTED",
            "书本导入完成但读取记录失败",
            "请刷新书架列表重试",
        )
    })
}

pub fn list_all_books(db: &Database) -> AppResult<Vec<BookSummary>> {
    db.with_read(list_books)
}

pub fn get_book_detail_svc(db: &Database, book_id: &str) -> AppResult<BookDetail> {
    let trimmed = book_id.trim();
    if trimmed.is_empty() {
        return Err(AppError::validation("书本 ID 不能为空"));
    }
    db.with_read(|conn| get_book_detail(conn, trimmed))?
        .ok_or_else(|| AppError::not_found(format!("题库书本 `{trimmed}` 不存在")))
}

pub fn delete_book(
    db: &Database,
    books_root: &Path,
    materials_root: &Path,
    book_id: &str,
) -> AppResult<bool> {
    let trimmed = book_id.trim();
    if trimmed.is_empty() {
        return Err(AppError::validation("书本 ID 不能为空"));
    }
    let material_ids = db.with_read(|conn| list_book_material_ids(conn, trimmed))?;
    let deleted = db.transaction(|tx| delete_book_cascade(tx, trimmed))?;
    if deleted {
        let dir = books_root.join(trimmed);
        if dir.is_dir() {
            let _ = fs::remove_dir_all(dir);
        }
        for mat_id in material_ids {
            let mat_dir = materials_root.join(&mat_id);
            if mat_dir.is_dir() {
                let _ = fs::remove_dir_all(mat_dir);
            }
        }
    }
    Ok(deleted)
}
