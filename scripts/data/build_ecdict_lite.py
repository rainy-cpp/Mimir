#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Build the offline IELTS-Lite dictionary (ECDICT-lite) from the full ECDICT CSV.

Usage (from the repository root, any Python 3.10+ works; only the stdlib is used):

    python scripts/data/build_ecdict_lite.py
    python scripts/data/build_ecdict_lite.py --csv D:\\path\\to\\ecdict-fast.csv
    python scripts/data/build_ecdict_lite.py --out src-tauri/resources/ecdict_lite.db --top-bnc 8000 --top-frq 8000

Input
-----
The full ECDICT release CSV (`ecdict-fast.csv` or `ecdict.csv`, UTF-8 with header
`word,phonetic,definition,translation,pos,collins,oxford,tag,bnc,frq,exchange,detail,audio`).
The script never downloads anything. The source is located in this order:
  1. --csv PATH
  2. $ECDICT_CSV
  3. <repo>/data/ecdict-fast.csv
  4. D:\\Tools\\ielts-toolchain\\datasets\\ecdict-fast.csv (workstation cache)
  5. <script dir>/ecdict-fast.csv ; <script dir>/ecdict.csv

Output
------
A single SQLite table, byte-for-byte the contract from docs/02_DATA_CONTRACTS.md:

    CREATE TABLE words (
        word TEXT PRIMARY KEY,
        phonetic_uk TEXT NOT NULL DEFAULT '',
        phonetic_us TEXT NOT NULL DEFAULT '',
        translation TEXT NOT NULL DEFAULT '',
        definition TEXT NOT NULL DEFAULT '',
        tag TEXT NOT NULL DEFAULT '',
        frequency INTEGER NOT NULL DEFAULT 0
    );

Honest data notes (also in scripts/data/README.md)
--------------------------------------------------
* ECDICT only provides ONE phonetic column (`phonetic`). We copy that same cleaned
  value into BOTH `phonetic_uk` and `phonetic_us`; they are NOT independently
  sourced British/American transcriptions. A future data source could split them.
* Only rows whose `translation` contains at least one CJK ideograph are kept, and
  only rows selected by the vocabulary rule below are written.
* ECDICT stores line breaks in translations as the two characters backslash + n
  (and occasionally backslash + r + backslash + n). We turn those into real
  newlines, strip every line and drop blank lines so there are no extra empty
  lines. Real CR/LF input is normalized the same way.
* `word` is `strip().lower()`-normalized. On the current release this causes no
  extra collisions; if a future source had two headwords differing only by case,
  the more common one (rank / labels) would win deterministically.
* `tag` is the ECDICT tag list whitespace-normalized as-is (e.g. "gk cet4 ky ielts").
* `frequency` is a convenience integer derived by this script, NOT an ECDICT
  column: the best (smallest) positive corpus rank among BNC (`bnc`) and COCA
  frequency (`frq`); 0 when neither corpus ranks the word.

Vocabulary rule (default: ~20.7k entries, 15k-30k target, <20 MB)
-----------------------------------------------------------------
Keep a row if its cleaned `word` is in ESSENTIAL_WORDS, OR:
  * `tag` intersects {ielts, toefl, gre, cet4, cet6, ky, gk, zk}, OR
  * `oxford` == "1" (the Oxford 3000/5000 core list), OR
  * `collins` is a non-zero star rating (Collins COBUILD common-word list), OR
  * 0 < `bnc` <= 8000 (top-8000 BNC ranks), OR
  * 0 < `frq` <= 8000 (top-8000 COCA-frequency ranks).
The thresholds are configurable via --top-bnc / --top-frq.

ESSENTIAL_WORDS (v1.2 / task-12 extension): all required demo words, the three
required phrases, and **every word form of all three built-in demo texts**
(renting 8 + campus 8 + garden 15 = 31 sentences): both surface tokens that keep
contractions/possessives (regex `[a-z]+(?:'[a-z]+)?`, e.g. "i'd", "you'll",
"month's", "o'clock") and punctuation-split sub-tokens (regex `[a-z]+`, e.g.
"two-bedroom" -> two/bedroom, "I'm" -> i/m, "you'll" -> you/ll). This guarantees
that every tappable token in the three built-in SRTs resolves, whichever of the
two tokenization styles the caller uses.

Derived local entries (transparent, minimal): upstream ECDICT has no "month's"
headword (possessive form) and no hyphenated "five-minute" compound. Both are
derived at build time so that even a tokenizer that keeps possessives or hyphens
as one token still resolves:
  * "month's": base entry "month" (same phonetics); translation
    "n. 月（month 的所有格）"; definition "possessive form of month".
  * "five-minute": compound of existing "five"+"minute"; phonetics left empty
    (upstream has no single pronunciation; we do not invent IPA); translation
    "adj. 五分钟的（five-minute 复合词）"; definition "compound adjective: lasting
    five minutes".
Both get tag "" and frequency 0. Every other entry, phonetic and definition is
real ECDICT data. `ll` exists upstream as a real (technical) entry and is
included as-is; `m`, `d`, `s`, etc. were already in the DB via frequency rules.

Reproducibility
---------------
No randomness, no timestamps inside the database; the same CSV + options produce
the same logical contents. The target is written to a temp file, VACUUMed, then
atomically replaces the destination. `sqlite_master` contains only the `words`
table (plus SQLite's implicit PK autoindex). The script runs post-build checks.
"""

from __future__ import annotations

import argparse
import csv
import os
import re
import sqlite3
import sys
import tempfile
import time
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]
DEFAULT_OUT = REPO_ROOT / "src-tauri" / "resources" / "ecdict_lite.db"

# ---------------------------------------------------------------------------
# Selection vocabulary
# ---------------------------------------------------------------------------
EXAM_TAGS = frozenset({"ielts", "toefl", "gre", "cet4", "cet6", "ky", "gk", "zk"})

# Required by task-2: every one of these must resolve in the shipped DB. Most are
# already covered by the frequency/tag rules; the whitelist makes the guarantee
# independent of rank cutoffs.
REQUIRED_DEMO_WORDS = (
    "accommodation", "available", "deposit", "arrange", "viewing", "apartment",
    "supermarket", "weekend", "nearest", "building", "parking", "included",
    "internet", "rent", "pounds", "phone", "library", "university",
    "examination", "borrow", "renew", "unfortunately", "research", "facilities",
    "printing", "allowed", "quiet", "staff", "midnight", "books", "online",
    "group", "advance", "ground",
)
REQUIRED_PHRASES = ("look forward to", "in advance", "at least")

# Exact demo sentences for all three built-in materials (kept in sync with
# scripts/data/generate_demo_audio.py DATASETS and the committed SRTs/SOURCES.md).
# Task-2 added the first 16 (renting + campus); task-9 added the 15-passage
# garden corpus; task-12 makes every token of all 31 sentences whitelisted.
DEMO_SENTENCES = (
    "Good morning, I'm calling about the two-bedroom apartment on Maple Street.",
    "The rent is eight hundred and fifty pounds a month, including water and internet.",
    "I'm afraid the parking space is not included in the price.",
    "Could you tell me when the accommodation will be available?",
    "It should be ready from the first of September.",
    "You'll need to pay a deposit of one month's rent before you move in.",
    "The nearest supermarket is just a five-minute walk from the building.",
    "That sounds perfect. I'd like to arrange a viewing this weekend.",
    "Welcome to the university library, one of the busiest study spaces on campus.",
    "The main reading room is open until midnight during the examination period.",
    "You can borrow up to twelve books at a time for three weeks.",
    "Please remember to renew your loans online if you need them for longer.",
    "Group study rooms must be booked at least one day in advance.",
    "Printing and photocopying facilities are available on the ground floor.",
    "Unfortunately, food and drink are not allowed in the quiet study areas.",
    "If you need any help with your research, just ask a member of staff.",
    # --- garden: 屋顶社区花园 · Rooftop Community Garden (v1.2, 15 sentences) ---
    "Good afternoon, everyone, and welcome to our community centre.",
    "Today I'd like to tell you about a project that has changed the way local people think about city rooftops.",
    "Three years ago, a small group of neighbours noticed that the flat roof of our old market building was completely empty.",
    "With help from the city council, they turned it into a garden where anyone can grow vegetables and flowers.",
    "The garden now has more than forty raised beds, and each family is responsible for one of them.",
    "Volunteers meet every Saturday morning to water the plants and collect the rubbish.",
    "In summer, the garden produces enough tomatoes and beans to share with the local primary school.",
    "The roof also has a small wooden shelter, which is used for workshops on cooking and gardening.",
    "One of the most popular classes teaches children how to make simple meals from fresh vegetables.",
    "Older residents often come up for tea in the afternoon, and some of them look after the tools.",
    "Since the project began, the building has used less energy because the plants keep it cool in hot weather.",
    "The neighbours say the garden has also helped them get to know each other much better.",
    "Next month, the group plans to open a second garden on the roof of the library across the road.",
    "If you would like to visit, guided tours are available every Wednesday at two o'clock.",
    "And please remember to wear comfortable shoes, because the stairs are quite steep.",
)

_WORD_RE = re.compile(r"[a-z]+(?:'[a-z]+)?")
_SPLIT_WORD_RE = re.compile(r"[a-z]+")


def _demo_tokens() -> list[str]:
    tokens: list[str] = []
    for sentence in DEMO_SENTENCES:
        tokens.extend(_WORD_RE.findall(sentence.lower()))
    return tokens


def _demo_split_tokens() -> list[str]:
    """Punctuation-split sub-tokens (apostrophes/hyphens removed) of all demo texts."""
    tokens: list[str] = []
    for sentence in DEMO_SENTENCES:
        tokens.extend(_SPLIT_WORD_RE.findall(sentence.lower()))
    return tokens


# Entries required for complete demo-text lookup coverage that are absent from the
# upstream ECDICT CSV. Kept deliberately tiny and documented (see module docstring).
DERIVED_ENTRIES = (
    {
        "word": "month's",
        "base": "month",
        "translation": "n. 月（month 的所有格）",
        "definition": "possessive form of month",
    },
    {
        "word": "five-minute",
        "base": None,
        "translation": "adj. 五分钟的（five-minute 复合词）",
        "definition": "compound adjective: lasting five minutes",
    },
)

ESSENTIAL_WORDS = frozenset(
    set(REQUIRED_DEMO_WORDS)
    | set(REQUIRED_PHRASES)
    | set(_demo_tokens())
    | set(_demo_split_tokens())
    | {"maple", "street", "five-minute", "two-bedroom"}  # compound/hyphenated forms
)

# Explicit real-lookup spot checks (task-12 requested set + legacy words/phrases).
REQUIRED_GARDEN_LOOKUPS = (
    "rooftops", "neighbours", "vegetables", "tomatoes", "beans", "was", "has",
    "community", "guided", "steep",
    # the other garden tokens that were missing before task-12:
    "began", "changed", "classes", "helped", "noticed", "older", "plans",
    "produces", "teaches", "turned", "years",
    # punctuation-split / possessive defensive forms:
    "month's", "ll",
)
REQUIRED_LEGACY_LOOKUPS = (
    "accommodation", "included", "tenant", "library", "available", "deposit",
    "arrange", "viewing", "rent", "pounds", "facilities", "university",
    "examination", "borrow", "renew", "quiet", "staff", "midnight", "books",
    "online", "group", "advance", "ground", "look forward to", "in advance", "at least",
)
REQUIRED_LOOKUP_WORDS = tuple(dict.fromkeys(
    REQUIRED_DEMO_WORDS + REQUIRED_PHRASES + REQUIRED_GARDEN_LOOKUPS + REQUIRED_LEGACY_LOOKUPS
))

# ---------------------------------------------------------------------------
# Cleaning helpers
# ---------------------------------------------------------------------------
CJK_RE = re.compile(r"[\u3400-\u4dbf\u4e00-\u9fff\uf900-\ufaff]")
_LITERAL_BREAKS = (("\\r\\n", "\n"), ("\\n", "\n"), ("\\r", "\n"))


def clean_word(value: str) -> str:
    """Lowercase + trim the headword."""
    return (value or "").strip().lower()


def clean_phonetic(value: str) -> str:
    """Trim and collapse whitespace; ECDICT has no reliable UK/US split."""
    return " ".join((value or "").split())


def clean_multiline(value: str) -> str:
    """Expand ECDICT literal ``\\n`` escapes into real newlines and drop blank lines."""
    if not value:
        return ""
    text = value.replace("\r\n", "\n").replace("\r", "\n")
    for escaped, real in _LITERAL_BREAKS:
        text = text.replace(escaped, real)
    return "\n".join(line.strip() for line in text.split("\n") if line.strip())


def clean_tag(value: str) -> str:
    return " ".join((value or "").split())


def parse_rank(value: str) -> int:
    """Parse an ECDICT bnc/frq rank; blank or non-numeric means 'unranked' (0)."""
    try:
        rank = int(str(value).strip())
    except (TypeError, ValueError):
        return 0
    return rank if rank > 0 else 0


def has_chinese(value: str) -> bool:
    return bool(CJK_RE.search(value or ""))


def best_frequency(bnc: int, frq: int) -> int:
    """Smallest positive rank from either corpus, or 0 when neither ranks it."""
    positives = [r for r in (bnc, frq) if r > 0]
    return min(positives) if positives else 0


def select_row(raw: dict, top_bnc: int, top_frq: int):
    """Return the cleaned output row, or (None, reason) when the row is excluded."""
    word = clean_word(raw.get("word", ""))
    if not word:
        return None, "empty_word"
    translation = clean_multiline(raw.get("translation", ""))
    if not has_chinese(translation):
        return None, "no_chinese_translation"
    definition = clean_multiline(raw.get("definition", ""))
    phonetic = clean_phonetic(raw.get("phonetic", ""))
    tag = clean_tag(raw.get("tag", ""))
    tag_set = set(tag.split())
    bnc = parse_rank(raw.get("bnc", ""))
    frq = parse_rank(raw.get("frq", ""))
    oxford = (raw.get("oxford") or "").strip()
    collins_raw = (raw.get("collins") or "").strip()
    collins = parse_rank(collins_raw)

    keep = (
        word in ESSENTIAL_WORDS
        or bool(tag_set & EXAM_TAGS)
        or oxford == "1"
        or collins > 0
        or (0 < bnc <= top_bnc)
        or (0 < frq <= top_frq)
    )
    if not keep:
        return None, "not_selected"

    # ECDICT has a single `phonetic`; both accent columns intentionally mirror it.
    row = {
        "word": word,
        "phonetic_uk": phonetic,
        "phonetic_us": phonetic,
        "translation": translation,
        "definition": definition,
        "tag": tag,
        "frequency": best_frequency(bnc, frq),
    }
    return row, "selected"


# ---------------------------------------------------------------------------
# Build
# ---------------------------------------------------------------------------
CREATE_SQL = (
    "CREATE TABLE words ("
    "word TEXT PRIMARY KEY, "
    "phonetic_uk TEXT NOT NULL DEFAULT '', "
    "phonetic_us TEXT NOT NULL DEFAULT '', "
    "translation TEXT NOT NULL DEFAULT '', "
    "definition TEXT NOT NULL DEFAULT '', "
    "tag TEXT NOT NULL DEFAULT '', "
    "frequency INTEGER NOT NULL DEFAULT 0)"
)
COLUMNS = ("word", "phonetic_uk", "phonetic_us", "translation", "definition", "tag", "frequency")
INSERT_SQL = f"INSERT INTO words ({', '.join(COLUMNS)}) VALUES ({', '.join('?' for _ in COLUMNS)})"


def locate_csv(explicit: str | None) -> Path:
    candidates: list[Path] = []
    if explicit:
        candidates.append(Path(explicit).expanduser())
    env = os.environ.get("ECDICT_CSV")
    if env:
        candidates.append(Path(env).expanduser())
    candidates += [
        REPO_ROOT / "data" / "ecdict-fast.csv",
        Path(r"D:\Tools\ielts-toolchain\datasets\ecdict-fast.csv"),
        Path(__file__).resolve().parent / "ecdict-fast.csv",
        Path(__file__).resolve().parent / "ecdict.csv",
    ]
    for candidate in candidates:
        if candidate.is_file() and candidate.stat().st_size > 0:
            return candidate.resolve()
    searched = "\n  ".join(str(c) for c in candidates)
    raise FileNotFoundError(f"ECDICT CSV not found (or empty). Pass --csv PATH. Searched:\n  {searched}")


def build(csv_path: Path, out_path: Path, top_bnc: int, top_frq: int, quiet: bool = False) -> dict:
    t0 = time.time()
    stats = {
        "rows_read": 0, "excluded_no_chinese": 0, "excluded_not_selected": 0,
        "excluded_empty_word": 0, "kept": 0, "essential_kept": 0,
        "essential_in_source": 0, "literal_escapes_expanded": 0, "derived_added": [],
    }
    tag_counts: dict[str, int] = {}
    rows: dict[str, dict] = {}
    missing_essential: set[str] = set(ESSENTIAL_WORDS)

    out_path = out_path.resolve()
    out_path.parent.mkdir(parents=True, exist_ok=True)
    fd, tmp_name = tempfile.mkstemp(prefix="ecdict_lite_", suffix=".tmp.db", dir=str(out_path.parent))
    os.close(fd)
    tmp_path = Path(tmp_name)

    try:
        conn = sqlite3.connect(str(tmp_path))
        try:
            conn.execute("PRAGMA journal_mode = OFF")
            conn.execute("PRAGMA synchronous = OFF")
            conn.execute("PRAGMA page_size = 4096")
            conn.execute(CREATE_SQL)

            with open(csv_path, "r", encoding="utf-8-sig", newline="") as fh:
                reader = csv.DictReader(fh)
                required_fields = {"word", "phonetic", "definition", "translation", "tag", "bnc", "frq", "collins", "oxford"}
                missing_fields = required_fields - set(reader.fieldnames or [])
                if missing_fields:
                    raise ValueError(f"CSV is missing expected columns: {sorted(missing_fields)}")
                for raw in reader:
                    stats["rows_read"] += 1
                    word = clean_word(raw.get("word", ""))
                    if word:
                        missing_essential.discard(word)
                        if word in ESSENTIAL_WORDS and has_chinese(raw.get("translation", "")):
                            stats["essential_in_source"] += 1
                    row, reason = select_row(raw, top_bnc, top_frq)
                    if row is None:
                        stats[{"empty_word": "excluded_empty_word",
                               "no_chinese_translation": "excluded_no_chinese",
                               "not_selected": "excluded_not_selected"}[reason]] += 1
                        continue
                    if "\\n" in (raw.get("translation") or "") or "\\r" in (raw.get("translation") or ""):
                        stats["literal_escapes_expanded"] += 1
                    existing = rows.get(row["word"])
                    if existing is not None:
                        # Deterministic collision policy (no collisions on the current
                        # ECDICT release): richer labels / better rank wins.
                        def score(r: dict) -> tuple:
                            return (
                                len(r["tag"].split()) + (1 if r["frequency"] else 0),
                                -r["frequency"] if r["frequency"] else -10**9,
                                len(r["translation"]),
                            )
                        if score(existing) >= score(row):
                            continue
                    rows[row["word"]] = row

            # Locally derived entries for whitelist forms absent from upstream CSV
            # (currently "month's" and "five-minute"). Prefer upstream data whenever
            # it exists; derived rows copy phonetics from a selected base if any.
            for spec in DERIVED_ENTRIES:
                derived_word = spec["word"]
                if derived_word in rows:
                    continue
                base = rows.get(spec["base"]) if spec.get("base") else None
                if spec.get("base") and base is None:
                    raise ValueError(
                        f"derived entry {derived_word!r}: base word {spec['base']!r} is not in the selected rows"
                    )
                rows[derived_word] = {
                    "word": derived_word,
                    "phonetic_uk": base["phonetic_uk"] if base else "",
                    "phonetic_us": base["phonetic_us"] if base else "",
                    "translation": spec["translation"],
                    "definition": spec["definition"],
                    "tag": "",
                    "frequency": 0,
                }
                stats["derived_added"].append(derived_word)

            conn.executemany(INSERT_SQL, [tuple(rows[w][c] for c in COLUMNS) for w in sorted(rows)])
            stats["kept"] = len(rows)
            stats["essential_kept"] = sum(1 for w in ESSENTIAL_WORDS if w in rows)
            stats["essential_missing_from_source"] = sorted(missing_essential)
            stats["essential_missing_after_build"] = sorted(w for w in ESSENTIAL_WORDS if w not in rows)
            for r in rows.values():
                for t in r["tag"].split():
                    tag_counts[t] = tag_counts.get(t, 0) + 1
            conn.commit()
            conn.execute("VACUUM")
            conn.commit()
        finally:
            conn.close()
        os.replace(tmp_path, out_path)
    except BaseException:
        try:
            tmp_path.unlink(missing_ok=True)
        except OSError:
            pass
        raise

    stats["tag_counts"] = dict(sorted(tag_counts.items(), key=lambda kv: -kv[1]))
    stats["elapsed_s"] = round(time.time() - t0, 2)
    stats["out"] = str(out_path)
    stats["csv"] = str(csv_path)
    stats["bytes"] = out_path.stat().st_size
    if not quiet:
        print(f"Source CSV : {csv_path} ({csv_path.stat().st_size:,} bytes)")
        print(f"Output DB  : {out_path} ({stats['bytes']:,} bytes = {stats['bytes'] / 1024 / 1024:.2f} MiB)")
        print(f"Rows read  : {stats['rows_read']:,}")
        print(f"  excluded : empty_word={stats['excluded_empty_word']}, no_chinese_translation={stats['excluded_no_chinese']}, not_selected={stats['excluded_not_selected']}")
        print(f"Kept       : {stats['kept']:,} unique words (literal-escape translations cleaned: {stats['literal_escapes_expanded']:,})")
        print(f"Essential  : {stats['essential_kept']}/{len(ESSENTIAL_WORDS)} whitelist strings in DB; absent from upstream CSV: {stats['essential_missing_from_source']}; locally derived: {stats['derived_added']}; still missing: {stats['essential_missing_after_build']}")
        print(f"Tags       : {stats['tag_counts']}")
        print(f"Elapsed    : {stats['elapsed_s']} s")
    return stats


# ---------------------------------------------------------------------------
# Verification
# ---------------------------------------------------------------------------
def _expected_schema() -> list[tuple]:
    return [
        (0, "word", "TEXT", 0, None, 1),
        (1, "phonetic_uk", "TEXT", 1, "''", 0),
        (2, "phonetic_us", "TEXT", 1, "''", 0),
        (3, "translation", "TEXT", 1, "''", 0),
        (4, "definition", "TEXT", 1, "''", 0),
        (5, "tag", "TEXT", 1, "''", 0),
        (6, "frequency", "INTEGER", 1, "0", 0),
    ]


def verify_db(out_path: Path, required: tuple[str, ...] = REQUIRED_LOOKUP_WORDS,
              sample: tuple[str, ...] = ("rooftops", "neighbours", "vegetables", "tomatoes", "beans", "was", "has",
                                         "community", "guided", "steep", "month's", "five-minute",
                                         "accommodation", "included", "tenant", "library",
                                         "look forward to", "in advance", "at least"),
              quiet: bool = False) -> dict:
    """Open the built DB read-only and assert the data contract. Raises on failure."""
    out_path = out_path.resolve()
    conn = sqlite3.connect(f"file:{out_path.as_posix()}?mode=ro", uri=True)
    errors: list[str] = []
    result: dict = {"path": str(out_path), "bytes": out_path.stat().st_size}
    try:
        conn.row_factory = sqlite3.Row
        objects = [(r["type"], r["name"]) for r in conn.execute("SELECT type, name FROM sqlite_master ORDER BY type, name")]
        result["objects"] = objects
        if ("table", "words") not in objects:
            errors.append("table 'words' missing")
        if any(name != "words" and not name.startswith("sqlite_autoindex_words_") for _, name in objects):
            errors.append(f"unexpected sqlite_master objects: {objects}")
        schema = [tuple(r) for r in conn.execute("PRAGMA table_info(words)")]
        result["schema"] = schema
        if schema != _expected_schema():
            errors.append(f"schema mismatch: {schema}")
        sql_row = conn.execute("SELECT sql FROM sqlite_master WHERE type='table' AND name='words'").fetchone()
        result["create_sql"] = sql_row["sql"] if sql_row else None

        integrity = [r[0] for r in conn.execute("PRAGMA integrity_check")]
        result["integrity_check"] = integrity
        if integrity != ["ok"]:
            errors.append(f"integrity_check: {integrity}")

        result["count"] = conn.execute("SELECT COUNT(*) FROM words").fetchone()[0]
        result["distinct_words"] = conn.execute("SELECT COUNT(DISTINCT word) FROM words").fetchone()[0]
        if result["count"] != result["distinct_words"]:
            errors.append("duplicate words present")
        result["empty_translation"] = conn.execute("SELECT COUNT(*) FROM words WHERE translation = ''").fetchone()[0]
        result["non_chinese_translation"] = sum(1 for r in conn.execute("SELECT translation FROM words") if not has_chinese(r[0]))
        result["bad_word_normalization"] = conn.execute(
            "SELECT COUNT(*) FROM words WHERE word <> lower(trim(word)) OR word = ''").fetchone()[0]
        result["literal_escape_left"] = conn.execute(
            "SELECT COUNT(*) FROM words WHERE translation LIKE '%' || char(92) || 'n%' OR translation LIKE '%' || char(92) || 'r%' "
            "OR definition LIKE '%' || char(92) || 'n%' OR definition LIKE '%' || char(92) || 'r%'").fetchone()[0]
        result["blank_lines_in_translation"] = sum(
            1 for r in conn.execute("SELECT translation FROM words")
            if any(line == "" for line in r[0].split("\n")))
        result["phonetic_mismatch"] = conn.execute(
            "SELECT COUNT(*) FROM words WHERE phonetic_uk <> phonetic_us").fetchone()[0]
        result["phonetic_untrimmed"] = sum(
            1 for r in conn.execute("SELECT phonetic_uk FROM words") if r[0] != r[0].strip())
        result["negative_frequency"] = conn.execute("SELECT COUNT(*) FROM words WHERE frequency < 0").fetchone()[0]
        result["empty_frequency"] = conn.execute("SELECT COUNT(*) FROM words WHERE frequency = 0").fetchone()[0]
        for key in ("empty_translation", "non_chinese_translation", "bad_word_normalization",
                    "literal_escape_left", "blank_lines_in_translation", "phonetic_mismatch",
                    "phonetic_untrimmed", "negative_frequency"):
            if result[key]:
                errors.append(f"{key} = {result[key]}")
        if not (15000 <= result["count"] <= 30000):
            errors.append(f"word count {result['count']} outside 15000..30000")
        if result["bytes"] >= 20 * 1024 * 1024:
            errors.append(f"file too large: {result['bytes']} bytes")

        result["required_missing"] = [w for w in required if conn.execute(
            "SELECT 1 FROM words WHERE word = ?", (w,)).fetchone() is None]
        if result["required_missing"]:
            errors.append(f"required words missing: {result['required_missing']}")

        # v1.2 / task-12: ALL word forms of all three demo texts (31 sentences) must
        # resolve via the same lookup the backend uses (`WHERE word = ?`): both
        # surface tokens (contractions/possessives kept) and punctuation-split tokens.
        demo_tokens = sorted(set(_demo_tokens()))
        split_tokens = sorted(set(_demo_split_tokens()))
        result["demo_tokens"] = demo_tokens
        result["demo_tokens_missing"] = [w for w in demo_tokens if conn.execute(
            "SELECT 1 FROM words WHERE word = ?", (w,)).fetchone() is None]
        result["demo_split_tokens"] = split_tokens
        result["demo_split_tokens_missing"] = [w for w in split_tokens if conn.execute(
            "SELECT 1 FROM words WHERE word = ?", (w,)).fetchone() is None]
        if result["demo_tokens_missing"]:
            errors.append(f"demo surface tokens missing: {result['demo_tokens_missing']}")
        if result["demo_split_tokens_missing"]:
            errors.append(f"demo split tokens missing: {result['demo_split_tokens_missing']}")
        result["derived_entries"] = {}
        for spec in DERIVED_ENTRIES:
            row = conn.execute("SELECT * FROM words WHERE word = ?", (spec["word"],)).fetchone()
            result["derived_entries"][spec["word"]] = dict(row) if row else None
            if row is None:
                errors.append(f"derived entry missing: {spec['word']}")
            elif not has_chinese(row["translation"]):
                errors.append(f"derived entry translation has no Chinese: {spec['word']}")

        result["samples"] = {}
        for w in sample:
            row = conn.execute("SELECT * FROM words WHERE word = ?", (w,)).fetchone()
            result["samples"][w] = dict(row) if row else None
        result["top_frequency"] = [dict(r) for r in conn.execute(
            "SELECT word, frequency, tag FROM words WHERE frequency > 0 ORDER BY frequency ASC, word ASC LIMIT 10")]
        result["tag_distribution"] = {r[0]: r[1] for r in conn.execute(
            "SELECT tag, COUNT(*) c FROM words GROUP BY tag ORDER BY c DESC LIMIT 15")}
        result["multiword_count"] = conn.execute("SELECT COUNT(*) FROM words WHERE word LIKE '% %'").fetchone()[0]
        result["errors"] = errors
    finally:
        conn.close()

    if not quiet:
        print("\n=== Verification ===")
        for k in ("path", "bytes", "count", "distinct_words", "integrity_check", "multiword_count",
                  "empty_translation", "literal_escape_left", "blank_lines_in_translation",
                  "demo_tokens_missing", "demo_split_tokens_missing"):
            print(f"{k:28s}: {result.get(k)}")
        print("objects                     :", result["objects"])
        print("required_missing            :", result["required_missing"])
        print("demo surface token coverage :", f"{len(result['demo_tokens']) - len(result['demo_tokens_missing'])}/{len(result['demo_tokens'])} (3 sets, 31 sentences)")
        print("demo split token coverage   :", f"{len(result['demo_split_tokens']) - len(result['demo_split_tokens_missing'])}/{len(result['demo_split_tokens'])} (punctuation-split defensively)")
        print("derived entries             :", {w: (r or {}).get("translation") for w, r in result["derived_entries"].items()})
        print("tag_distribution (top)      :", result["tag_distribution"])
        print("top_frequency               :", [(r["word"], r["frequency"]) for r in result["top_frequency"]])
        print("\n--- Samples ---")
        for w, row in result["samples"].items():
            if row is None:
                print(f"[{w}] MISSING!")
                continue
            tr = row["translation"].replace("\n", " / ")
            print(f"{w:18s} | phonetic_uk=phonetic_us={row['phonetic_uk']!r} | freq={row['frequency']} | tag={row['tag']!r} | {tr[:88]}")
        if result["demo_tokens_missing"] or result["demo_split_tokens_missing"]:
            print("\nDemo tokens absent from DB:", result["demo_tokens_missing"], result["demo_split_tokens_missing"])
        if errors:
            print("\nFAILED:", errors)
        else:
            print("\nALL CHECKS PASSED")
    if errors:
        raise SystemExit("Verification failed: " + "; ".join(errors))
    return result


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Build the offline ECDICT-lite SQLite dictionary for IELTS-Lite.")
    parser.add_argument("--csv", help="Path to the full ECDICT CSV (default: auto-locate).")
    parser.add_argument("--out", default=str(DEFAULT_OUT), help=f"Output SQLite path (default: {DEFAULT_OUT}).")
    parser.add_argument("--top-bnc", type=int, default=8000, help="Keep words with 0 < bnc <= this rank (default 8000).")
    parser.add_argument("--top-frq", type=int, default=8000, help="Keep words with 0 < frq <= this rank (default 8000).")
    parser.add_argument("--verify-only", action="store_true", help="Only verify an existing DB at --out; do not rebuild.")
    parser.add_argument("--quiet", action="store_true", help="Suppress the human-readable build report.")
    args = parser.parse_args(argv)

    out = Path(args.out).expanduser()
    if not out.is_absolute():
        out = (REPO_ROOT / out)
    if args.verify_only:
        verify_db(out)
        return 0
    if args.top_bnc <= 0 or args.top_frq <= 0:
        parser.error("--top-bnc and --top-frq must be positive integers")
    csv_path = locate_csv(args.csv)
    build(csv_path, out, args.top_bnc, args.top_frq, quiet=args.quiet)
    verify_db(out)
    return 0


if __name__ == "__main__":
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8")
    raise SystemExit(main())
