//! Mimir 2.0 application bootstrap.
//!
//! Layer direction:
//! `UI -> src/api/*.ts -> commands / features/*/commands -> features/*/service -> mimir-core / infra / repo -> SQLite`.

pub mod bootstrap;
pub mod clock;
pub mod commands;
pub mod core;
pub mod db;
pub mod error;
pub mod features;
pub mod infra;
pub mod models;
pub mod services;
pub mod state;

use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(
            tauri_plugin_log::Builder::new()
                .level(log::LevelFilter::Info)
                .build(),
        )
        .setup(|app| match bootstrap::build_state(app) {
            Ok(state) => {
                app.manage(state);
                if let Some(window) = app.get_webview_window("main") {
                    if let Some(icon) = app.default_window_icon() {
                        let _ = window.set_icon(icon.clone());
                    }
                }
                Ok(())
            }
            Err(err) => {
                log::error!("Mimir 启动初始化失败：{err}");
                Err(err)
            }
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::Destroyed = event {
                let state = window.state::<state::AppState>();
                state.tasks.cancel_all();
                state.lan_sync.stop_all();
                state.translator.unload();
                state.models.unload_all();
                core::local_gec::unload_worker();
                state.db.checkpoint_and_shrink();
            }
        })
        .invoke_handler(tauri::generate_handler![
            // ---- Existing 46 v1.6.0 IPC commands (100% backward compatible) ----
            commands::listening::import_listening_material,
            commands::listening::get_material_sentences,
            commands::listening::list_materials,
            commands::listening::delete_material,
            commands::listening::get_material_progress,
            commands::listening::get_learning_overview,
            commands::listening::get_study_heatmap,
            commands::listening::evaluate_dictation,
            commands::dict::lookup_word,
            commands::dict::get_youdao_config,
            commands::dict::save_youdao_config,
            commands::review::add_mistake_to_fsrs,
            commands::review::get_due_review_cards,
            commands::review::submit_review_rating,
            commands::review::add_review_item,
            commands::review::list_review_cards,
            commands::review::delete_review_card,
            commands::tts::list_voice_profiles,
            commands::tts::save_voice_profile,
            commands::tts::delete_voice_profile,
            commands::tts::synthesize_speech,
            commands::tts::synthesize_random_accent,
            features::sync::commands::start_lan_sync_host,
            features::sync::commands::stop_lan_sync_host,
            features::sync::commands::start_lan_discovery,
            features::sync::commands::stop_lan_discovery,
            features::sync::commands::connect_and_lan_sync,
            features::sync::commands::export_backup_archive_cmd,
            features::sync::commands::import_backup_archive_cmd,
            features::paraphrase::commands::save_paraphrase_pair_cmd,
            features::paraphrase::commands::list_paraphrase_pairs_cmd,
            features::paraphrase::commands::delete_paraphrase_pair_cmd,
            commands::writing::check_local_gec,
            commands::writing::import_writing_materials,
            commands::writing::list_writing_materials,
            commands::writing::parse_essay_file,
            commands::writing::delete_writing_material,
            commands::writing::generate_guided_letter,
            commands::speaking::transcribe_audio_offline,
            commands::speaking::send_free_talk_stream,
            commands::speaking::evaluate_pronunciation_offline,
            commands::speaking::list_local_models,
            commands::speaking::import_local_model,
            commands::speaking::unload_all_models,
            commands::speaking::download_speech_model,
            commands::speaking::download_model_from_url,
            commands::speaking::delete_local_model,
            features::translation::commands::translate_text,
            features::translation::commands::get_translation_status,
            features::translation::commands::save_translation_mode,
            features::translation::commands::clear_translation_cache,
            commands::speaking::list_speaking_sessions,
            commands::speaking::get_speaking_session,
            commands::speaking::delete_speaking_session,
            commands::speaking::add_speaking_mistake,
            commands::ai_coach::list_llm_profiles,
            commands::ai_coach::save_llm_profile,
            commands::ai_coach::delete_llm_profile,
            commands::ai_coach::grade_essay_with_ai,
            commands::ai_coach::grade_sentence_with_ai,
            commands::ai_coach::generate_topic_drills,
            commands::ai_coach::add_writing_mistake,
            commands::ai_coach::query_ai_coach,
            // ---- Mimir 2.0 modular feature IPC commands ----
            features::books::commands::validate_book_pack,
            features::books::commands::import_book_pack,
            features::books::commands::list_books,
            features::books::commands::get_book_detail,
            features::books::commands::delete_book,
            features::listening::commands::mark_listening_intensive,
            features::listening::commands::list_listening_intensive_queue,
            features::listening::commands::complete_listening_intensive,
            features::listening::commands::grade_listening_material,
            features::listening::commands::play_tts_transcript_sentence,
            features::listening::commands::transcribe_raw_audio_draft,
            features::listening::commands::confirm_raw_audio_import,
            features::reading::commands::list_reading_passages_cmd,
            features::reading::commands::get_reading_passage,
            features::reading::commands::save_reading_annotation_cmd,
            features::reading::commands::delete_reading_annotation_cmd,
            features::reading::commands::submit_reading_attempt_cmd,
            features::reading::commands::get_obsidian_vault_dir_cmd,
            features::reading::commands::save_obsidian_vault_dir_cmd,
            features::reading::commands::export_reading_obsidian,
            features::vocab::commands::save_vocab_word_cmd,
            features::vocab::commands::list_vocab_words_cmd,
            features::vocab::commands::delete_vocab_word_cmd,
            features::vocab::commands::import_vocab_passages,
            features::vocab::commands::import_builtin_ielts_vocab_chapters,
            features::vocab::commands::list_vocab_passages,
            features::vocab::commands::get_vocab_passage_detail,
            features::vocab::commands::toggle_passage_target_mastered,
            features::vocab::commands::delete_vocab_passage,
            features::vocab::commands::build_vocab_dictation_queue,
            features::vocab::commands::submit_vocab_dictation,
            features::vocab::commands::get_word_tts_audio,
            features::scratchpad::commands::save_scratchpad_note_cmd,
            features::scratchpad::commands::list_scratchpad_notes_cmd,
            features::scratchpad::commands::delete_scratchpad_note_cmd,
            features::mock::commands::start_mock_exam,
            features::mock::commands::save_mock_exam_draft,
            features::mock::commands::recover_mock_exams,
            features::mock::commands::submit_mock_exam,
            features::mock::commands::list_mock_exams,
            features::mock::commands::get_mock_exam_detail,
            features::review::commands::list_review_cards_by_scope,
            features::review::commands::replay_fsrs_card,
            features::review::commands::get_study_preferences_cmd,
            features::review::commands::save_study_preferences_cmd,
            features::review::commands::generate_daily_study_plan_cmd,
            features::review::commands::apply_catchup_rescue_only_cmd,
            features::review::commands::mark_review_card_known_cmd,
            features::review::commands::record_study_velocity_cmd,
            features::ai_coach::commands::record_telemetry,
            features::ai_coach::commands::get_learning_diagnostics_cmd,
            features::ai_coach::commands::get_mastery_analytics_cmd,
            features::ai_coach::commands::get_copilot_profile_snapshot,
            features::ai_coach::commands::drill_down_wrong_items_cmd,
            features::dev::commands::cancel_task,
            features::dev::commands::run_dev_diagnostics_cmd,
            features::dev::commands::export_dev_diagnostic_bundle,
            features::dev::commands::get_dev_traces,
            features::dev::commands::clear_dev_traces,
            features::dev::commands::record_ipc_trace,
            features::dev::commands::open_data_dir_cmd,
            features::dev::commands::open_logs_dir_cmd,
            features::plugins::commands::get_plugins_dir,
            features::plugins::commands::list_installed_plugins,
            features::plugins::commands::install_plugin_folder,
            features::plugins::commands::toggle_plugin,
            features::plugins::commands::uninstall_plugin_cmd,
            features::plugins::commands::create_sample_plugin,
            features::writing::patterns::import_sentence_patterns,
            features::writing::patterns::import_builtin_sentence_patterns,
            features::writing::patterns::list_sentence_patterns,
            features::writing::patterns::submit_sentence_practice,
            features::syntax::commands::add_and_analyze_sentence,
            features::syntax::commands::list_analyzed_sentences,
            features::syntax::commands::reanalyze_sentence,
            features::syntax::commands::delete_analyzed_sentence,
            features::syntax::commands::get_syntax_engine_status,
        ])
        .run(tauri::generate_context!())
        .unwrap_or_else(|err| {
            log::error!("Mimir 运行时启动失败：{err}");
            std::process::exit(1);
        });
}
