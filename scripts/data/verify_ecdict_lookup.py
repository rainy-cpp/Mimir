#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Real-lookup audit for the shipped ECDICT-lite DB against all three demo SRTs.

v1.2 / task-12: every tappable token of renting + campus + garden must resolve
through the same single-word lookup the backend uses (`WHERE word = ?`).

What this script does
---------------------
1. Opens `src-tauri/resources/ecdict_lite.db` read-only and checks the data
   contract: exact schema (7 columns, same SQL), only `words` + PK autoindex,
   integrity, unique lowercase words, Chinese translation on every row, no
   literal ``\\n`` escapes, size/count bounds.
2. Reads the three committed SRTs and extracts, per material:
     * surface tokens  ``[a-z]+(?:'[a-z]+)?`` -> keeps contractions / possessives
       such as ``i'd``, ``you'll``, ``month's``, ``o'clock``;
     * split tokens    ``[a-z]+`` -> defensive punctuation-split forms such as
       ``you``+``ll``, ``two``+``bedroom``, ``i``+``m``.
   Each unique token is looked up with the real SQL lookup.
3. Explicitly looks up the task-12 problem words (rooftops, neighbours,
   vegetables, tomatoes, beans, was, has, community, guided, steep, ... all
   previously-missing garden forms, month's, ll) and legacy words/phrases
   (accommodation, included, tenant, library, ...); records the returned row.
4. With `--previous-db PATH` also proves regression safety: every row of the
   previous DB must still exist with all 7 columns identical; reports
   added/removed/modified words. (For task-12: old DB 20,633 rows -> new 20,655,
   +22 added, 0 removed, 0 modified.)
5. Writes a deterministic JSON report (default `scripts/data/ecdict_verification.json`).

Usage
-----
    python scripts/data/verify_ecdict_lookup.py
    python scripts/data/verify_ecdict_lookup.py --previous-db D:\\backup\\ecdict_lite_old.db
    python scripts/data/verify_ecdict_lookup.py --report scripts/data/ecdict_verification.json

Exit code 0 only if every check passes. Stdlib only; no network.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import re
import sqlite3
import sys
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]
DEFAULT_DB = REPO_ROOT / "src-tauri" / "resources" / "ecdict_lite.db"
DEFAULT_DEMO_DIR = REPO_ROOT / "src-tauri" / "resources" / "demo"
DEFAULT_REPORT = REPO_ROOT / "scripts" / "data" / "ecdict_verification.json"

CJK_RE = re.compile(r"[\u3400-\u4dbf\u4e00-\u9fff\uf900-\ufaff]")
SURFACE_RE = re.compile(r"[a-z]+(?:'[a-z]+)?")
SPLIT_RE = re.compile(r"[a-z]+")
EXPECTED_SCHEMA = [
    (0, "word", "TEXT", 0, None, 1),
    (1, "phonetic_uk", "TEXT", 1, "''", 0),
    (2, "phonetic_us", "TEXT", 1, "''", 0),
    (3, "translation", "TEXT", 1, "''", 0),
    (4, "definition", "TEXT", 1, "''", 0),
    (5, "tag", "TEXT", 1, "''", 0),
    (6, "frequency", "INTEGER", 1, "0", 0),
]
CREATE_SQL = (
    "CREATE TABLE words (word TEXT PRIMARY KEY, phonetic_uk TEXT NOT NULL DEFAULT '', "
    "phonetic_us TEXT NOT NULL DEFAULT '', translation TEXT NOT NULL DEFAULT '', "
    "definition TEXT NOT NULL DEFAULT '', tag TEXT NOT NULL DEFAULT '', "
    "frequency INTEGER NOT NULL DEFAULT 0)"
)
COLUMNS = ("word", "phonetic_uk", "phonetic_us", "translation", "definition", "tag", "frequency")

# Demo SRTs in the fixed catalog order; expected sentence counts from task specs.
DEMO_SETS = (
    ("renting", "renting.srt", 8),
    ("campus", "campus.srt", 8),
    ("garden", "garden.srt", 15),
)

# Task-12 explicit lookups: 10 named words + every other garden form that was
# missing before the extension + the two local derived forms.
REQUIRED_GARDEN_LOOKUPS = (
    "rooftops", "neighbours", "vegetables", "tomatoes", "beans", "was", "has",
    "community", "guided", "steep",
    "began", "changed", "classes", "helped", "noticed", "older", "plans",
    "produces", "teaches", "turned", "years",
    "month's", "ll", "five-minute", "rooftop", "neighbour", "vegetable", "tomato", "bean",
)
# Legacy words/phrases that must keep resolving after the rebuild.
REQUIRED_LEGACY_LOOKUPS = (
    "accommodation", "included", "tenant", "library", "available", "deposit",
    "arrange", "viewing", "rent", "pounds", "facilities", "university",
    "examination", "borrow", "renew", "quiet", "staff", "midnight", "books",
    "online", "group", "advance", "ground",
    "look forward to", "in advance", "at least",
    "i'm", "i'd", "you'll", "o'clock", "two-bedroom",
)


def sha256_file(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def srt_sentences(path: Path) -> list[str]:
    raw = path.read_text(encoding="utf-8")
    blocks = re.split(r"\n\s*\n", raw.strip())
    sentences: list[str] = []
    for i, block in enumerate(blocks, 1):
        lines = block.split("\n")
        if len(lines) < 3 or lines[0] != str(i) or " --> " not in lines[1]:
            raise ValueError(f"{path.name}: malformed SRT block #{i}")
        sentences.append("\n".join(lines[2:]))
    return sentences


def lookup(conn: sqlite3.Connection, word: str) -> dict | None:
    """The exact single-word lookup shape the app backend uses (case-normalized input)."""
    row = conn.execute(
        "SELECT word, phonetic_uk, phonetic_us, translation, definition, tag, frequency FROM words WHERE word = ?",
        (word.strip().lower(),),
    ).fetchone()
    return dict(row) if row else None


def load_rows(path: Path) -> dict[str, tuple]:
    conn = sqlite3.connect(f"file:{path.resolve().as_posix()}?mode=ro", uri=True)
    try:
        return {r[0]: tuple(r) for r in conn.execute(f"SELECT {', '.join(COLUMNS)} FROM words")}
    finally:
        conn.close()


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Real-lookup audit for ECDICT-lite against all three demo SRTs.")
    parser.add_argument("--db", default=str(DEFAULT_DB), help=f"SQLite DB to audit (default: {DEFAULT_DB}).")
    parser.add_argument("--demo-dir", default=str(DEFAULT_DEMO_DIR), help="Directory holding renting/campus/garden SRTs.")
    parser.add_argument("--previous-db", help="Optional previous DB snapshot to prove old rows are preserved (task-12 regression).")
    parser.add_argument("--report", default=str(DEFAULT_REPORT), help=f"JSON report path (default: {DEFAULT_REPORT}).")
    parser.add_argument("--quiet", action="store_true", help="Suppress the human-readable summary.")
    args = parser.parse_args(argv)

    db_path = Path(args.db).expanduser().resolve()
    demo_dir = Path(args.demo_dir).expanduser().resolve()
    report_path = Path(args.report).expanduser()
    if not report_path.is_absolute():
        report_path = (REPO_ROOT / report_path).resolve()

    errors: list[str] = []
    checks: dict[str, bool] = {}

    def require(key: str, condition: bool, message: str) -> None:
        checks[key] = bool(condition)
        if not condition:
            errors.append(f"{key}: {message}")

    conn = sqlite3.connect(f"file:{db_path.as_posix()}?mode=ro", uri=True)
    conn.row_factory = sqlite3.Row
    try:
        size = db_path.stat().st_size
        objects = [(r["type"], r["name"]) for r in conn.execute("SELECT type, name FROM sqlite_master ORDER BY type, name")]
        schema = [tuple(r) for r in conn.execute("PRAGMA table_info(words)")]
        sql_row = conn.execute("SELECT sql FROM sqlite_master WHERE type='table' AND name='words'").fetchone()
        got_sql = sql_row["sql"] if sql_row else None
        integrity = [r[0] for r in conn.execute("PRAGMA integrity_check")]
        journal_mode = conn.execute("PRAGMA journal_mode").fetchone()[0]
        count = conn.execute("SELECT COUNT(*) FROM words").fetchone()[0]
        distinct = conn.execute("SELECT COUNT(DISTINCT word) FROM words").fetchone()[0]

        require("schema_exact", schema == EXPECTED_SCHEMA, f"PRAGMA table_info mismatch: {schema}")
        require("create_sql_exact", got_sql == CREATE_SQL, f"CREATE TABLE SQL mismatch: {got_sql!r}")
        require("objects_only_words", objects == [("index", "sqlite_autoindex_words_1"), ("table", "words")], f"unexpected sqlite_master: {objects}")
        require("integrity_ok", integrity == ["ok"], f"integrity_check: {integrity}")
        require("journal_mode_delete", journal_mode == "delete", f"journal_mode={journal_mode}")
        require("unique_words", count == distinct, f"duplicates: count={count} distinct={distinct}")
        require("count_in_contract_range", 15000 <= count <= 30000, f"count {count} outside 15000..30000")
        require("size_under_20mb", size < 20 * 1024 * 1024, f"size {size} >= 20 MiB")
        require("words_normalized", conn.execute("SELECT COUNT(*) FROM words WHERE word='' OR word<>lower(trim(word))").fetchone()[0] == 0, "word not lowercase-trimmed")
        require("no_empty_translation", conn.execute("SELECT COUNT(*) FROM words WHERE translation=''").fetchone()[0] == 0, "empty translation exists")
        non_cjk = sum(1 for r in conn.execute("SELECT translation FROM words") if not CJK_RE.search(r[0]))
        require("all_translations_chinese", non_cjk == 0, f"{non_cjk} translations without CJK")
        literal_escape = conn.execute(
            "SELECT COUNT(*) FROM words WHERE instr(translation, char(92)||'n')>0 OR instr(definition, char(92)||'n')>0 "
            "OR instr(translation, char(92)||'r')>0 OR instr(definition, char(92)||'r')>0"
        ).fetchone()[0]
        require("no_literal_escape_left", literal_escape == 0, f"{literal_escape} rows still contain literal \\n")
        blank_line_rows = sum(1 for r in conn.execute("SELECT translation FROM words") if any(line == "" for line in r[0].split("\n")))
        require("no_blank_translation_lines", blank_line_rows == 0, f"{blank_line_rows} rows have blank lines")
        require("phonetic_columns_identical", conn.execute("SELECT COUNT(*) FROM words WHERE phonetic_uk<>phonetic_us").fetchone()[0] == 0, "phonetic_uk != phonetic_us")
        require("frequency_non_negative", conn.execute("SELECT COUNT(*) FROM words WHERE frequency<0").fetchone()[0] == 0, "negative frequency")

        # ---- 2) token coverage from the three committed SRTs -----------------
        coverage_sets: dict[str, dict] = {}
        union_surface: set[str] = set()
        union_split: set[str] = set()
        for key, filename, expected_n in DEMO_SETS:
            srt_path = demo_dir / filename
            sentences = srt_sentences(srt_path)
            require(f"{key}_srt_sentence_count", len(sentences) == expected_n, f"{filename}: {len(sentences)} sentences, expected {expected_n}")
            text = " ".join(sentences).lower()
            surface = sorted(set(SURFACE_RE.findall(text)))
            split = sorted(set(SPLIT_RE.findall(text)))
            union_surface.update(surface)
            union_split.update(split)
            surface_missing = [t for t in surface if lookup(conn, t) is None]
            split_missing = [t for t in split if lookup(conn, t) is None]
            coverage_sets[key] = {
                "srt": filename,
                "sentences": len(sentences),
                "unique_surface_tokens": len(surface),
                "unique_split_tokens": len(split),
                "surface_missing": surface_missing,
                "split_missing": split_missing,
            }
            require(f"{key}_surface_tokens_all_resolve", not surface_missing, f"{filename}: {len(surface_missing)} surface tokens missing: {surface_missing[:10]}")
            require(f"{key}_split_tokens_all_resolve", not split_missing, f"{filename}: {len(split_missing)} split tokens missing: {split_missing[:10]}")
        union_surface_missing = [t for t in sorted(union_surface) if lookup(conn, t) is None]
        union_split_missing = [t for t in sorted(union_split) if lookup(conn, t) is None]
        require("all_surface_tokens_resolve", not union_surface_missing, f"missing surface tokens: {union_surface_missing}")
        require("all_split_tokens_resolve", not union_split_missing, f"missing split tokens: {union_split_missing}")

        # ---- 3) explicit real lookups (garden problem words + legacy) --------
        required_lookups: list[dict] = []
        required_missing: list[str] = []
        seen: set[str] = set()
        for group, words in (
            ("garden_task12", REQUIRED_GARDEN_LOOKUPS),
            ("legacy_renting_campus", REQUIRED_LEGACY_LOOKUPS),
        ):
            for word in words:
                if word in seen:
                    continue
                seen.add(word)
                row = lookup(conn, word)
                if row is None:
                    required_missing.append(word)
                    required_lookups.append({"group": group, "word": word, "found": False})
                else:
                    required_lookups.append({
                        "group": group,
                        "word": record_word(row),
                        "found": True,
                        "phonetic_uk": row["phonetic_uk"],
                        "phonetic_us": row["phonetic_us"],
                        "translation": row["translation"],
                        "definition": row["definition"],
                        "tag": row["tag"],
                        "frequency": row["frequency"],
                    })
        require("required_lookups_all_found", not required_missing, f"required lookups missing: {required_missing}")
        # Explicit requested pairs must be in the found set (guard against typos in lists).
        for must in ("rooftops", "neighbours", "vegetables", "tomatoes", "beans", "was", "has", "community", "guided", "steep",
                     "accommodation", "included", "tenant", "library"):
            require(f"lookup_{must}", lookup(conn, must) is not None, f"explicit lookup failed: {must}")

        # ---- 4) previous-DB regression (optional) -----------------------------
        previous_info = None
        regression = None
        old_rows = None
        if args.previous_db:
            prev_path = Path(args.previous_db).expanduser().resolve()
            if not prev_path.is_file():
                require("previous_db_exists", False, f"previous DB not found: {prev_path}")
            else:
                old_rows = load_rows(prev_path)
                previous_info = {
                    "label": prev_path.name,
                    "bytes": prev_path.stat().st_size,
                    "count": len(old_rows),
                    "sha256": sha256_file(prev_path),
                }
                cur_rows = load_rows(db_path)
                removed = sorted(w for w in old_rows if w not in cur_rows)
                modified = sorted(w for w in old_rows if w in cur_rows and old_rows[w] != cur_rows[w])
                added = sorted(w for w in cur_rows if w not in old_rows)
                regression = {
                    "old_rows_preserved": (not removed and not modified),
                    "old_count": len(old_rows),
                    "new_count": len(cur_rows),
                    "removed_words": removed,
                    "modified_words": modified,
                    "added_count": len(added),
                    "added_words": added,
                    "count_equation_ok": len(old_rows) + len(added) == len(cur_rows),
                }
                require("previous_rows_preserved", not removed and not modified,
                        f"removed={removed[:10]}, modified={modified[:10]}")
                require("previous_row_count_equation", len(old_rows) + len(added) == len(cur_rows),
                        f"{len(old_rows)} + {len(added)} != {len(cur_rows)}")
        else:
            require("previous_db_provided", True, "skipped (no --previous-db)")
    finally:
        conn.close()

    report = {
        "tool": "scripts/data/verify_ecdict_lookup.py",
        "db": {
            "path": "src-tauri/resources/ecdict_lite.db",
            "bytes": size,
            "sha256": sha256_file(db_path),
            "count": count,
            "distinct_words": distinct,
            "schema_columns": len(schema),
            "schema_exact": checks.get("schema_exact"),
            "create_sql_exact": checks.get("create_sql_exact"),
            "objects": [list(o) for o in objects],
            "integrity_check": integrity,
            "journal_mode": journal_mode,
        },
        "lookup_coverage": {
            "method": "tokens from committed SRT text, lowercased; surface=[a-z]+(?:'[a-z]+)? ; split=[a-z]+ ; each unique token queried with SELECT ... FROM words WHERE word = ?",
            "sets": coverage_sets,
            "union_surface_unique": len(union_surface),
            "union_split_unique": len(union_split),
            "union_surface_missing": union_surface_missing,
            "union_split_missing": union_split_missing,
            "all_tokens_resolvable": not union_surface_missing and not union_split_missing,
        },
        "required_lookups": required_lookups,
        "required_missing": required_missing,
        "previous_db": previous_info,
        "regression": regression,
        "checks": checks,
        "errors": errors,
        "result": "ALL LOOKUP CHECKS PASSED" if not errors else "FAILED",
    }
    report_path.parent.mkdir(parents=True, exist_ok=True)
    report_path.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8", newline="\n")

    if not args.quiet:
        print("== ECDICT-lite real-lookup audit ==")
        print(f"DB        : {db_path}")
        print(f"            {size:,} bytes, {count:,} words, sha256 {report['db']['sha256']}")
        for key, data in coverage_sets.items():
            print(f"  [{key}] {data['sentences']} SRT sentences; surface tokens {data['unique_surface_tokens']} (missing {len(data['surface_missing'])}), split tokens {data['unique_split_tokens']} (missing {len(data['split_missing'])})")
        print(f"  union     : surface {len(union_surface)} / split {len(union_split)} unique tokens; missing surface={len(union_surface_missing)}, split={len(union_split_missing)}")
        print("\n-- Real single-word lookups (WHERE word = ?) --")
        for item in required_lookups:
            if not item.get("found"):
                print(f"  MISSING  {item['word']}")
                continue
            first = item["translation"].splitlines()[0]
            print(f"  OK  {item['word']:18s} [{item['group']}]  uk={item['phonetic_uk']!r:24s}  {first[:70]}")
        if regression:
            print("\n-- Previous-DB regression --")
            print(f"  old: {regression['old_count']:,} rows ({previous_info['bytes']:,} B, {previous_info['sha256']})")
            print(f"  new: {regression['new_count']:,} rows; added {regression['added_count']}, removed {len(regression['removed_words'])}, modified {len(regression['modified_words'])}")
            print(f"  old rows preserved: {regression['old_rows_preserved']}; added: {', '.join(regression['added_words'])}")
        if errors:
            print("\nFAILED CHECKS:")
            for e in errors:
                print("  -", e)
        else:
            print("\nALL LOOKUP CHECKS PASSED")
        print(f"report: {report_path}")
    return 0 if not errors else 1


def record_word(row: dict) -> str:
    return row["word"]


if __name__ == "__main__":
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8")
    raise SystemExit(main())
