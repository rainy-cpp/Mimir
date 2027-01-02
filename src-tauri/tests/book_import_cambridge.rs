//! Integration tests for Cambridge IELTS Markdown Question Bank import,
//! detail queries, option-prefix grading, and cascade deletion.

use std::collections::HashMap;
use std::path::Path;

use mimir_lib::db::Database;
use mimir_lib::features::books::service::{
    delete_book, get_book_detail_svc, import_book_folder, parse_and_validate_book_folder,
};
use mimir_lib::features::reading::service::{get_reading_passage_detail, submit_reading_attempt};
use uuid::Uuid;

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let dir =
        std::env::temp_dir().join(format!("mimir_book_imp_{tag}_{}", Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn cambridge_ielts_20_folder_validates_imports_and_grades_cleanly() {
    let src_folder = Path::new(r"d:\Cambridge_IELTS_20");
    if !src_folder.is_dir() {
        return;
    }

    let (pack, report) = parse_and_validate_book_folder(src_folder);
    assert!(
        report.ok,
        "Cambridge IELTS 20 dry-run errors: {:?}",
        report.errors
    );
    assert!(pack.is_some());
    assert_eq!(report.book_title.as_deref(), Some("剑桥雅思 20"));
    assert_eq!(report.listening_count, 16);
    assert_eq!(report.reading_count, 12);
    assert_eq!(report.writing_count, 8);
    assert_eq!(report.speaking_count, 4);

    let dir = temp_dir("cam20");
    let db = Database::open(dir.join("mimir.db")).unwrap();
    let books_dir = dir.join("books");
    let materials_dir = dir.join("materials");

    let summary = import_book_folder(
        &db,
        &books_dir,
        &materials_dir,
        src_folder,
        1_700_000_000_000,
    )
    .unwrap();
    assert_eq!(summary.title, "剑桥雅思 20");
    assert_eq!(summary.source_type, "cambridge_ielts");
    assert_eq!(summary.listening_count, 16);
    assert_eq!(summary.reading_count, 12);
    assert_eq!(summary.writing_count, 8);
    assert_eq!(summary.speaking_count, 4);

    let detail = get_book_detail_svc(&db, &summary.id).unwrap();
    assert_eq!(detail.listening.len(), 16);
    assert_eq!(detail.reading.len(), 12);
    assert_eq!(detail.writing_tasks.len(), 8);
    assert_eq!(detail.speaking_sets.len(), 4);

    // Verify all 4 Task 1 writing prompts have copied chart images on disk.
    let task1_with_images: Vec<_> = detail
        .writing_tasks
        .iter()
        .filter(|t| t.task_type == "academic_task1")
        .collect();
    assert_eq!(task1_with_images.len(), 4);
    for t in task1_with_images {
        let img = t
            .image_path
            .as_deref()
            .expect("Task 1 should have chart image");
        assert!(
            Path::new(img).is_file(),
            "copied chart image missing: {img}"
        );
    }

    // Verify speaking sets have Part 1, Part 2 cue card, and Part 3.
    for sp in &detail.speaking_sets {
        assert!(!sp.part1_questions.is_empty());
        assert!(sp.part2_cue_card.as_deref().is_some_and(|s| !s.is_empty()));
        assert!(!sp.part3_questions.is_empty());
    }

    // Verify reading passage detail includes IELTS question numbers, instructions, evidence paragraphs,
    // and grades alternatives + full option text cleanly.
    let first_passage = &detail.reading[0];
    let p_detail = get_reading_passage_detail(&db, &first_passage.id).unwrap();
    assert!(!p_detail.questions.is_empty());
    assert!(p_detail.questions[0].question_number.is_some());
    assert!(p_detail.questions[0].instruction_md.is_some());
    assert!(p_detail.questions[0].evidence_paragraph.is_some());

    let mut answers = HashMap::new();
    for q in &p_detail.questions {
        if q.question_type == "multi_choice" {
            answers.insert(q.id.clone(), q.answers.clone());
        } else {
            answers.insert(q.id.clone(), vec![q.answers[0].clone()]);
        }
    }
    let grade =
        submit_reading_attempt(&db, &first_passage.id, &answers, 600, 1_700_000_100_000).unwrap();
    assert_eq!(grade.correct_count, grade.total_count);
    assert_eq!(grade.score_percent, 100.0);

    // Cascade delete removes DB rows and copied files.
    let deleted = delete_book(&db, &books_dir, &materials_dir, &summary.id).unwrap();
    assert!(deleted);

    drop(db);
    let _ = std::fs::remove_dir_all(dir);
}
