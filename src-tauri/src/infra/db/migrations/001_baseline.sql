-- IELTS-Lite schema
-- Source of truth: docs/02_DATA_CONTRACTS.md; extensions: docs/06_IMPLEMENTATION_CONTRACTS.md
-- Speaking & pronunciation (v1.5.0): requirements 07.md §2.1 — additive only.
-- Applied idempotently on every start. Every new migration must also be reflected here.

-- 1. Learning materials (e.g. Cambridge IELTS 18 Test 1 Section 1)
CREATE TABLE IF NOT EXISTS materials (
    id TEXT PRIMARY KEY,
    module_type TEXT NOT NULL DEFAULT 'listening', -- 'listening' | 'reading' | 'speaking' | 'writing'
    title TEXT NOT NULL,
    audio_path TEXT,
    total_sentences INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL
);

-- 2. Sentence segments: the smallest unit for dictation and original-audio review
CREATE TABLE IF NOT EXISTS sentences (
    id TEXT PRIMARY KEY,
    material_id TEXT NOT NULL,
    seq_index INTEGER NOT NULL,
    start_ms INTEGER NOT NULL,
    end_ms INTEGER NOT NULL,
    content TEXT NOT NULL,
    FOREIGN KEY (material_id) REFERENCES materials(id) ON DELETE CASCADE
);

-- 3. Dictation attempts (progress + accuracy analytics)
CREATE TABLE IF NOT EXISTS dictation_logs (
    id TEXT PRIMARY KEY,
    sentence_id TEXT NOT NULL,
    user_input TEXT NOT NULL,
    accuracy REAL NOT NULL,
    created_at INTEGER NOT NULL,
    FOREIGN KEY (sentence_id) REFERENCES sentences(id) ON DELETE CASCADE
);

-- 4. Mistake notebook + FSRS review cards (shared memory core across modules)
CREATE TABLE IF NOT EXISTS fsrs_cards (
    id TEXT PRIMARY KEY,
    module_type TEXT NOT NULL DEFAULT 'listening',
    item_type TEXT NOT NULL DEFAULT 'word',   -- 'word' | 'sentence'
    word TEXT NOT NULL,
    context_sentence_id TEXT,
    context_sentence_text TEXT,               -- standalone example sentence context (from selection/reading)
    error_type TEXT,
    translation TEXT,                         -- Chinese meaning or sentence translation
    note TEXT,                                -- mistake reason, pattern breakdown, or user note
    source_audio_path TEXT,                   -- optional source audio path
    stability REAL NOT NULL DEFAULT 0.0,
    difficulty REAL NOT NULL DEFAULT 0.0,
    elapsed_days INTEGER NOT NULL DEFAULT 0,
    scheduled_days INTEGER NOT NULL DEFAULT 0,
    reps INTEGER NOT NULL DEFAULT 0,
    lapses INTEGER NOT NULL DEFAULT 0,
    state INTEGER NOT NULL DEFAULT 0,
    due_at INTEGER NOT NULL,
    last_review_at INTEGER,
    FOREIGN KEY (context_sentence_id) REFERENCES sentences(id) ON DELETE SET NULL
);

-- 5. Voice model & timbre profiles (docs/05_TTS_PLUGIN_DESIGN.md)
CREATE TABLE IF NOT EXISTS voice_profiles (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    provider_type TEXT NOT NULL,
    accent TEXT NOT NULL DEFAULT 'en-GB',
    config_json TEXT NOT NULL,
    is_default INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL
);

-- 6. Review log (extension: today reviews, streak calendar, audit trail)
CREATE TABLE IF NOT EXISTS review_logs (
    id TEXT PRIMARY KEY,
    card_id TEXT NOT NULL,
    rating INTEGER NOT NULL,
    reviewed_at INTEGER NOT NULL,
    scheduled_days INTEGER NOT NULL DEFAULT 0,
    FOREIGN KEY (card_id) REFERENCES fsrs_cards(id) ON DELETE CASCADE
);

-- 7. Local settings (extension: WebDAV config, lastSyncAt, deviceId, demoSeeded)
CREATE TABLE IF NOT EXISTS app_settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

-- 8. OpenAI-compatible model & prompt profiles (v1.3, docs 06_ai.md §2.1)
CREATE TABLE IF NOT EXISTS llm_profiles (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,                      -- profile name, e.g. "DeepSeek-Chat"
    base_url TEXT NOT NULL,                  -- e.g. "https://api.deepseek.com/v1"
    api_key TEXT NOT NULL,                   -- API key (local SQLite only, never logged/synced)
    model_name TEXT NOT NULL,                -- e.g. "deepseek-chat"
    essay_prompt TEXT,                       -- custom essay-grading prompt (NULL -> built-in default)
    sentence_prompt TEXT,                    -- custom single-sentence prompt (NULL -> built-in default)
    is_default INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL
);

-- 9. Single-sentence writing material library (imitation + topic drill, v1.3)
CREATE TABLE IF NOT EXISTS writing_materials (
    id TEXT PRIMARY KEY,
    mode TEXT NOT NULL,                      -- 'imitation' | 'topic_drill'
    topic TEXT NOT NULL DEFAULT 'general',   -- education / technology / environment ...
    difficulty INTEGER NOT NULL DEFAULT 1,   -- 1: basic 2: advanced 3: band 7+
    example_en TEXT,                         -- imitation: high-band model sentence
    pattern_hint TEXT,                       -- imitation: core pattern skeleton
    prompt_cn TEXT NOT NULL,                 -- Chinese prompt to translate / imitate
    key_vocab_json TEXT,                     -- JSON array of hint words, e.g. ["alleviate","burden"]
    reference_en TEXT NOT NULL,              -- reference English answer
    created_at INTEGER NOT NULL
);

-- 10. Writing submissions and grading reports (single sentence + essay, v1.3)
CREATE TABLE IF NOT EXISTS writing_submissions (
    id TEXT PRIMARY KEY,
    submission_type TEXT NOT NULL,           -- 'sentence' | 'essay'
    material_id TEXT,                        -- linked material id for sentences; NULL for essays
    title TEXT,                              -- essay title or uploaded file name
    source_file_name TEXT,                   -- original uploaded file name, when uploaded
    content TEXT NOT NULL,                   -- learner's English text
    word_count INTEGER NOT NULL DEFAULT 0,
    local_gec_json TEXT,                     -- local GEC result JSON
    ai_feedback_json TEXT,                   -- AI grading result JSON
    overall_band REAL,                       -- estimated IELTS band (essay grading)
    created_at INTEGER NOT NULL
);

-- 11. Long-term writing weaknesses (aggregated by the AI coach, v1.3)
CREATE TABLE IF NOT EXISTS writing_weaknesses (
    id TEXT PRIMARY KEY,
    submission_id TEXT NOT NULL,
    category TEXT NOT NULL,                  -- 'word' | 'pattern'
    label TEXT NOT NULL,                     -- word or grammar/pattern weakness label
    created_at INTEGER NOT NULL,
    FOREIGN KEY (submission_id) REFERENCES writing_submissions(id) ON DELETE CASCADE
);

-- 12. External offline model registry (Speaking & Pronunciation, v1.5.0; requirements 07.md §2.1)
CREATE TABLE IF NOT EXISTS local_models (
    id TEXT PRIMARY KEY,                     -- e.g. 'asr-sensevoice', 'tts-kokoro', 'pron-wav2vec2'
    category TEXT NOT NULL,                  -- 'asr' | 'tts' | 'pron' | 'gec'
    display_name TEXT NOT NULL,
    dir_path TEXT NOT NULL,                  -- path relative to app_data_dir/models/
    sha256 TEXT,                             -- model file checksum hash
    size_bytes INTEGER NOT NULL DEFAULT 0,
    is_active INTEGER NOT NULL DEFAULT 0,
    installed_at INTEGER NOT NULL
);

-- 13. Speaking practice sessions (free talk + IELTS mock exam)
CREATE TABLE IF NOT EXISTS speaking_sessions (
    id TEXT PRIMARY KEY,
    mode TEXT NOT NULL,                      -- 'free_talk' | 'ielts_part1' | 'ielts_part2' | 'ielts_part3'
    role_preset TEXT NOT NULL,               -- 'friend' | 'examiner' | 'grammar_partner'
    topic TEXT,
    avg_wpm REAL,                            -- average speaking rate (words per minute)
    ai_review_json TEXT,                     -- optional end-of-session IELTS review JSON
    created_at INTEGER NOT NULL
);

-- 14. Speaking turns inside a session (user utterance or assistant reply)
CREATE TABLE IF NOT EXISTS speaking_turns (
    id TEXT PRIMARY KEY,
    session_id TEXT NOT NULL,
    speaker TEXT NOT NULL,                   -- 'user' | 'assistant'
    transcript TEXT NOT NULL,                -- ASR text or assistant reply text
    audio_path TEXT,                         -- local recording / cached audio path
    metrics_json TEXT,                       -- SpeechMetrics JSON for user turns
    created_at INTEGER NOT NULL,
    FOREIGN KEY (session_id) REFERENCES speaking_sessions(id) ON DELETE CASCADE
);

-- 15. Offline pronunciation drill history (feeds AI coach aggregation)
CREATE TABLE IF NOT EXISTS pronunciation_logs (
    id TEXT PRIMARY KEY,
    target_text TEXT NOT NULL,               -- target word or sentence
    expected_ipa TEXT NOT NULL,              -- standard IPA
    actual_ipa TEXT NOT NULL,                -- recognised / actual IPA
    score REAL NOT NULL,                     -- 0.0 ~ 100.0 phoneme match score
    error_tags_json TEXT,                    -- JSON array, e.g. ["th_s_confusion"]
    created_at INTEGER NOT NULL
);

-- 16. Local dictionary cache (Youdao online lookup + cached UK/US pronunciation audio paths)
CREATE TABLE IF NOT EXISTS dict_cache (
    word TEXT PRIMARY KEY,
    phonetic_uk TEXT NOT NULL DEFAULT '',
    phonetic_us TEXT NOT NULL DEFAULT '',
    translation TEXT NOT NULL DEFAULT '',
    uk_audio_path TEXT,
    us_audio_path TEXT,
    source TEXT NOT NULL DEFAULT 'youdao_web',
    updated_at INTEGER NOT NULL
);

-- Indexes
CREATE INDEX IF NOT EXISTS idx_sentences_material ON sentences(material_id, seq_index);
CREATE INDEX IF NOT EXISTS idx_fsrs_due ON fsrs_cards(due_at);
CREATE UNIQUE INDEX IF NOT EXISTS idx_fsrs_word ON fsrs_cards(module_type, word);
CREATE INDEX IF NOT EXISTS idx_dictation_logs_sentence ON dictation_logs(sentence_id);
CREATE INDEX IF NOT EXISTS idx_dictation_logs_time ON dictation_logs(created_at);
CREATE INDEX IF NOT EXISTS idx_review_logs_time ON review_logs(reviewed_at);
CREATE INDEX IF NOT EXISTS idx_review_logs_card ON review_logs(card_id);
CREATE INDEX IF NOT EXISTS idx_llm_profiles_default ON llm_profiles(is_default, created_at);
CREATE INDEX IF NOT EXISTS idx_writing_materials_mode_topic ON writing_materials(mode, topic);
CREATE INDEX IF NOT EXISTS idx_writing_submissions_created ON writing_submissions(created_at);
CREATE INDEX IF NOT EXISTS idx_writing_submissions_material ON writing_submissions(material_id);
CREATE INDEX IF NOT EXISTS idx_writing_weaknesses_cat ON writing_weaknesses(category, label);
CREATE INDEX IF NOT EXISTS idx_writing_weaknesses_submission ON writing_weaknesses(submission_id);
CREATE INDEX IF NOT EXISTS idx_writing_weaknesses_created ON writing_weaknesses(created_at);
CREATE INDEX IF NOT EXISTS idx_speaking_turns_session ON speaking_turns(session_id, created_at);
CREATE INDEX IF NOT EXISTS idx_pron_logs_created ON pronunciation_logs(created_at);
