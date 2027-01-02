# -*- coding: utf-8 -*-
r"""Independent audit of the committed demo deliverables and ECDICT-lite DB.

Deliberately does NOT import generate_demo_audio.py or build_ecdict_lite.py:
the expected sentence texts, stable ids, catalogVersion values and manifest
titles below are copied directly from the task specifications, and SRT/MP3/DB
inspection uses only the stdlib + mutagen/Pillow-free tooling. Run:

    set PYTHONPATH=D:\Tools\ielts-toolchain\pydeps
    python scripts\data\verify_assets_independent.py
"""
from __future__ import annotations

import array
import csv
import hashlib
import io
import json
import re
import sqlite3
import subprocess
import sys
import wave
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
DEMO = ROOT / "src-tauri" / "resources" / "demo"
DB = ROOT / "src-tauri" / "resources" / "ecdict_lite.db"
CSV = Path(r"D:\Tools\ielts-toolchain\datasets\ecdict-fast.csv")

EXPECTED = {
    "renting": {
        "id": "mat_4356474dbdaf637ab358f4d6",
        "catalogVersion": 1,
        "title": "租房咨询 · Renting a Flat",
        "audio": "renting.mp3",
        "srt": "renting.srt",
        "duration": (20.0, 70.0),
        "sentences": [
            "Good morning, I'm calling about the two-bedroom apartment on Maple Street.",
            "The rent is eight hundred and fifty pounds a month, including water and internet.",
            "I'm afraid the parking space is not included in the price.",
            "Could you tell me when the accommodation will be available?",
            "It should be ready from the first of September.",
            "You'll need to pay a deposit of one month's rent before you move in.",
            "The nearest supermarket is just a five-minute walk from the building.",
            "That sounds perfect. I'd like to arrange a viewing this weekend.",
        ],
    },
    "campus": {
        "id": "mat_ffe7830d12b2921f6ff3f5fe",
        "catalogVersion": 1,
        "title": "校园图书馆 · Campus Library",
        "audio": "campus.mp3",
        "srt": "campus.srt",
        "duration": (20.0, 70.0),
        "sentences": [
            "Welcome to the university library, one of the busiest study spaces on campus.",
            "The main reading room is open until midnight during the examination period.",
            "You can borrow up to twelve books at a time for three weeks.",
            "Please remember to renew your loans online if you need them for longer.",
            "Group study rooms must be booked at least one day in advance.",
            "Printing and photocopying facilities are available on the ground floor.",
            "Unfortunately, food and drink are not allowed in the quiet study areas.",
            "If you need any help with your research, just ask a member of staff.",
        ],
    },
    "garden": {
        "id": "mat_7a4e9c2b1d6f8035a1c4e9b7",
        "catalogVersion": 2,
        "title": "屋顶社区花园 · Rooftop Community Garden",
        "audio": "garden.mp3",
        "srt": "garden.srt",
        "duration": (40.0, 120.0),
        "sentences": [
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
        ],
    },
}

# v1.2 old-material freeze: renting/campus MP3+SRT must stay byte-identical to
# the task-6 delivery (these are also the expected initial v1.1 hashes).
FROZEN_SHA256 = {
    "renting.mp3": "38c39e3ee0790350352c107049e91d41ae188f93e9a38b25c51db23c707abe62",
    "renting.srt": "fcaf76f826649dd9026b1fc3f2a62694c68fd94e2b6f389e0512fd05fc45277e",
    "campus.mp3": "3f12210994440280697594fc601b13dac88ce317554b12020b4bb7968f52f668",
    "campus.srt": "650cc8882cc81f98416743cd39febf659af09ec1933551b89a4ea5b5089664b5",
}
REQUIRED_WORDS = [
    "accommodation", "available", "deposit", "arrange", "viewing", "apartment",
    "supermarket", "weekend", "nearest", "building", "parking", "included",
    "internet", "rent", "pounds", "phone", "library", "university",
    "examination", "borrow", "renew", "unfortunately", "research", "facilities",
    "printing", "allowed", "quiet", "staff", "midnight", "books", "online",
    "group", "advance", "ground",
]
REQUIRED_PHRASES = ["look forward to", "in advance", "at least"]

TIME_RE = re.compile(r"^(\d{2}):(\d{2}):(\d{2}),(\d{3})$")
ok_all = True


def check(cond: bool, msg: str) -> None:
    global ok_all
    print(("  PASS  " if cond else "  FAIL  ") + msg)
    if not cond:
        ok_all = False


def to_ms(ts: str) -> int:
    m = TIME_RE.match(ts)
    assert m, ts
    h, mi, s, ms = map(int, m.groups())
    return ((h * 60 + mi) * 60 + s) * 1000 + ms


def parse_endpoints(path: Path) -> list[dict]:
    raw = path.read_bytes()
    assert raw[:3] != b"\xef\xbb\xbf", "BOM present"
    text = raw.decode("utf-8")
    assert "\r" not in text, "CR present"
    blocks = re.split(r"\n\s*\n", text.strip())
    out = []
    for i, b in enumerate(blocks, 1):
        lines = b.split("\n")
        assert len(lines) == 3, (i, lines)
        assert lines[0] == str(i), (i, lines[0])
        assert " --> " in lines[1], lines[1]
        a, z = lines[1].split(" --> ")
        out.append({"i": i, "start": to_ms(a), "end": to_ms(z), "text": lines[2], "a": a, "z": z})
    return out


print("== Demo: manifest ==")
manifest_raw = (DEMO / "manifest.json").read_text(encoding="utf-8")
manifest = json.loads(manifest_raw)
ORDER = ["renting", "campus", "garden"]
expected_manifest = [
    {"id": EXPECTED[k]["id"], "catalogVersion": EXPECTED[k]["catalogVersion"], "title": EXPECTED[k]["title"],
     "audioFile": EXPECTED[k]["audio"], "srtFile": EXPECTED[k]["srt"]}
    for k in ORDER
]
check(manifest == expected_manifest, "manifest has exactly the 3 required entries (renting, campus, garden) in order with id+catalogVersion+title+audioFile+srtFile")
check([list(m.keys()) for m in manifest] == [["id", "catalogVersion", "title", "audioFile", "srtFile"]] * 3,
      "manifest key order is id, catalogVersion, title, audioFile, srtFile for every entry")
check([m.get("id") for m in manifest] == ["mat_4356474dbdaf637ab358f4d6", "mat_ffe7830d12b2921f6ff3f5fe", "mat_7a4e9c2b1d6f8035a1c4e9b7"],
      "manifest stable ids match the contract exactly and in order")
check([m.get("catalogVersion") for m in manifest] == [1, 1, 2],
      "manifest catalogVersion = [1, 1, 2] (old renting/campus = 1, new garden = 2)")
check(all(type(m.get("catalogVersion")) is int for m in manifest), "catalogVersion values are JSON integers")
check(all(set(m) == {"id", "catalogVersion", "title", "audioFile", "srtFile"} for m in manifest),
      "manifest entries keep the 5 agreed fields only (old manifest fields retained + catalogVersion)")
check(all(re.fullmatch(r"mat_[0-9a-f]{24}", m["id"]) for m in manifest), "manifest ids are mat_ + 24 lowercase hex")
check((DEMO / "README.txt").exists() is False, "lead placeholder README.txt removed")

print("\n== Demo: frozen old-material hashes (v1.2 must not rewrite them) ==")
for fname, expected_sha in FROZEN_SHA256.items():
    p = DEMO / fname
    got = hashlib.sha256(p.read_bytes()).hexdigest()
    check(p.is_file() and got == expected_sha, f"{fname} byte-identical to task-6/task-9 freeze ({got[:16]}…, {p.stat().st_size:,} B)")

print("\n== Demo: report + SOURCES cross-check ==")
report = json.loads((ROOT / "scripts" / "data" / "demo_verification.json").read_text(encoding="utf-8"))
check(report.get("manifest") == manifest, "demo_verification.json manifest equals manifest.json")
check(report.get("only") == ["garden"], "report records --only garden run")
check(report.get("force_synth") is True and "ielts-demo-garden-120" in report.get("work_dir", ""),
      "report records fresh garden work-dir + --force-synth")
check(sorted(report.get("existing_untouched_verified", [])) == ["campus.mp3", "campus.srt", "renting.mp3", "renting.srt"],
      "report records the 4 untouched existing files")
check(report.get("existing_untouched_sha256") == FROZEN_SHA256, "report untouched snapshots equal the frozen old hashes")
for k, spec in EXPECTED.items():
    r = report["datasets"][k]
    check(r["id"] == spec["id"] and r["catalog_version"] == spec["catalogVersion"], f"report[{k}] id/catalog_version match manifest")
    check(r["audio"]["sha256"] == hashlib.sha256((DEMO / spec["audio"]).read_bytes()).hexdigest(),
          f"report[{k}] audio.sha256 equals actual {spec['audio']}")
    check(r["srt"]["sha256"] == hashlib.sha256((DEMO / spec["srt"]).read_bytes()).hexdigest(),
          f"report[{k}] srt.sha256 equals actual {spec['srt']}")
check(report["datasets"]["garden"].get("generation_mode") == "synthesized_and_encoded", "report marks garden as freshly synthesized+encoded")
check(all(report["datasets"][k].get("generation_mode") == "verified_only_not_rewritten" for k in ("renting", "campus")),
      "report marks renting/campus as read-only verified, not rewritten")

sources_text = (DEMO / "SOURCES.md").read_text(encoding="utf-8")
check("屋顶社区花园 · Rooftop Community Garden" in sources_text and "garden.mp3" in sources_text, "SOURCES.md covers the new 15-sentence garden material")
check("catalogVersion" in sources_text and "mat_7a4e9c2b1d6f8035a1c4e9b7" in sources_text, "SOURCES.md documents catalogVersion and the garden stable id")
check("0.75×–2.0×" in sources_text and "1.0×" in sources_text, "SOURCES.md documents 1.0× natural pace and 0.75×–2.0× player speed")
check("0%" in sources_text, "SOURCES.md documents the 0% natural-rate synthesis")
check("-46%" not in sources_text and "-38%" not in sources_text, "SOURCES.md contains no stale slow-rate wording")
check("15 句" in sources_text and "31/31" in sources_text, "SOURCES.md reflects 15 garden sentences / 31 total")

try:
    from mutagen.mp3 import MP3
except Exception as exc:  # pragma: no cover
    print("mutagen missing:", exc)
    raise
import imageio_ffmpeg  # type: ignore

ffmpeg = imageio_ffmpeg.get_ffmpeg_exe()


def decode_mp3(path: Path) -> array.array:
    p = subprocess.run([ffmpeg, "-v", "error", "-i", str(path), "-f", "s16le", "-ac", "1", "-ar", "44100", "-"],
                       capture_output=True, check=True)
    arr = array.array("h")
    arr.frombytes(p.stdout)
    return arr


def detect_regions(samples: array.array, threshold: int = 300, win_ms: int = 10, merge_ms: int = 250) -> list[tuple[int, int]]:
    sr = 44100
    win = int(sr * win_ms / 1000)
    active = []
    for s in range(0, len(samples), win):
        if max((abs(x) for x in samples[s:s + win]), default=0) > threshold:
            active.append((s, min(s + win, len(samples))))
    merged: list[list[int]] = []
    for a, b in active:
        if merged and a - merged[-1][1] < int(sr * merge_ms / 1000):
            merged[-1][1] = b
        else:
            merged.append([a, b])
    return [(round(a * 1000 / sr), round(b * 1000 / sr)) for a, b in merged if (b - a) * 1000 / sr >= 120]


for key, spec in EXPECTED.items():
    print(f"\n== Demo: {key} ==")
    srt_path = DEMO / spec["srt"]
    mp3_path = DEMO / spec["audio"]
    eps = parse_endpoints(srt_path)
    n = len(spec["sentences"])
    check(len(eps) == n, f"SRT has {n} entries (got {len(eps)})")
    check([e["i"] for e in eps] == list(range(1, n + 1)), f"SRT indices 1..{n} consecutive")
    check(all(TIME_RE.match(e["a"]) and TIME_RE.match(e["z"]) for e in eps), "all timestamps use HH:MM:SS,mmm")
    check([e["text"] for e in eps] == spec["sentences"], f"{n}/{n} SRT texts equal the task's sentences verbatim")
    gaps = [b["start"] - a["end"] for a, b in zip(eps, eps[1:])]
    check(all(500 <= g <= 700 for g in gaps), f"inter-entry gaps all within 500..700 ms: {gaps}")
    check(all(0 <= e["start"] < e["end"] for e in eps), "each entry start < end (ms)")
    check(all(eps[i]["end"] < eps[i + 1]["start"] for i in range(n - 1)), "entries strictly ordered, non-overlapping")
    check(not any(re.search(r"^\s*(\[|\(?[A-Z][a-z]+:)", e["text"]) for e in eps), "no speaker labels at line starts")
    check(all(len(e["text"]) > 20 for e in eps), "no empty/short entries")

    raw = mp3_path.read_bytes()
    check(raw[:3] == b"ID3" or (raw[0] == 0xFF and (raw[1] & 0xE0) == 0xE0), f"MP3 magic OK: {raw[:10].hex()}")
    info = MP3(str(mp3_path))
    dur = info.info.length
    check(dur > 20, f"duration > 20s (mutagen: {dur:.3f}s)")
    lo, hi = spec["duration"]
    check(lo <= dur <= hi, f"duration in per-material natural-pace window {lo:.0f}..{hi:.0f}s ({dur:.3f}s)")
    check(len(raw) > 100_000, f"file size > 100KB ({len(raw):,} bytes)")
    check(info.info.sample_rate == 44100 and info.info.channels == 1, f"MPEG parse: {info.info.sample_rate} Hz, {info.info.channels} ch, {info.info.bitrate} bps")
    check(eps[-1]["end"] < dur * 1000, f"last SRT end {eps[-1]['end']} ms < audio duration {dur * 1000:.0f} ms")
    check(eps[0]["start"] >= 0, "first start >= 0")
    # Natural listening-pace guard: words / SRT speech-span minutes must be
    # 150-280 WPM (the retired slow release scored ~108 / ~142 WPM).
    words = len(re.findall(r"[A-Za-z]+(?:'[A-Za-z]+)?", " ".join(spec["sentences"])))
    span_ms = sum(e["end"] - e["start"] for e in eps)
    wpm = words / (span_ms / 1000.0) * 60.0
    check(150.0 <= wpm <= 280.0, f"natural speech pace 150..280 WPM: {wpm:.1f} WPM ({words} words / {span_ms} ms SRT spans)")

    samples = decode_mp3(mp3_path)
    dec_dur = len(samples) / 44100
    check(abs(dec_dur - dur) <= 0.15, f"ffmpeg decode succeeds & duration agrees: {dec_dur:.3f}s vs mutagen {dur:.3f}s")
    peak = max(abs(x) for x in samples)
    rms = (sum(x * x for x in samples[::4]) / len(samples[::4])) ** 0.5
    clipped = sum(1 for x in samples if abs(x) >= 32766)
    check(peak > 3000, f"audio not silent: peak {peak}/32768, RMS {rms:.0f}, clipped samples {clipped}")
    regions = detect_regions(samples)
    # map regions -> entries by containment
    owned: list[list[tuple[int, int]]] = []
    used = [False] * len(regions)
    for e in eps:
        ins = []
        for j, (a, b) in enumerate(regions):
            if not used[j] and a >= e["start"] - 8 and b <= e["end"] + 8:
                ins.append((a, b))
                used[j] = True
        owned.append(ins)
    check(all(owned), f"every SRT entry contains detected speech; active regions per entry: {[len(o) for o in owned]}")
    check(not any(used[j] is False for j in range(len(regions))), f"no speech detected outside SRT entries (regions={len(regions)})")
    sd = [o[0][0] - e["start"] if o else None for o, e in zip(owned, eps)]
    ed = [o[-1][1] - e["end"] if o else None for o, e in zip(owned, eps)]
    check(all(d is not None and abs(d) <= 60 for d in sd), f"onset deviations <= 60 ms: {sd}")
    check(all(d is not None and abs(d) <= 60 for d in ed), f"offset deviations <= 60 ms: {ed}")
    gap_peaks = []
    for a, b in zip(eps, eps[1:]):
        seg = samples[round(a["end"] * 44.1):round(b["start"] * 44.1)]
        gap_peaks.append(max((abs(x) for x in seg), default=0))
    check(all(p <= 60 for p in gap_peaks), f"decoded samples inside SRT gaps are silent (peaks {gap_peaks}/32768)")
    # intro / outro silence lengths
    first_sound = next(i for i, x in enumerate(samples) if abs(x) > 300) / 44.1
    last_sound = (len(samples) - 1 - next(i for i, x in enumerate(reversed(samples)) if abs(x) > 300)) / 44.1
    check(500 <= first_sound <= 1200, f"lead-in silence ~ {first_sound:.0f} ms")
    tail_silence = dec_dur * 1000 - last_sound
    check(1000 <= tail_silence <= 2000, f"tail silence ~ {tail_silence:.0f} ms")
    print(f"  info: {len(raw):,} bytes, {dur:.3f}s, {info.info.bitrate//1000} kbps CBR; SRT {eps[0]['a']} -> {eps[-1]['z']}; gaps {gaps}; internal regions {[(a,b) for a,b in regions]}")

print("\n== ECDICT-lite DB ==")
conn = sqlite3.connect(f"file:{DB.as_posix()}?mode=ro", uri=True)
conn.row_factory = sqlite3.Row
expected_sql = ("CREATE TABLE words (word TEXT PRIMARY KEY, phonetic_uk TEXT NOT NULL DEFAULT '', phonetic_us TEXT NOT NULL DEFAULT '', "
                "translation TEXT NOT NULL DEFAULT '', definition TEXT NOT NULL DEFAULT '', tag TEXT NOT NULL DEFAULT '', frequency INTEGER NOT NULL DEFAULT 0)")
got_sql = conn.execute("SELECT sql FROM sqlite_master WHERE name='words'").fetchone()["sql"]
check(got_sql == expected_sql, "CREATE TABLE SQL matches the contract literally")
check([tuple(r) for r in conn.execute("PRAGMA table_info(words)")] == [
    (0, "word", "TEXT", 0, None, 1), (1, "phonetic_uk", "TEXT", 1, "''", 0), (2, "phonetic_us", "TEXT", 1, "''", 0),
    (3, "translation", "TEXT", 1, "''", 0), (4, "definition", "TEXT", 1, "''", 0), (5, "tag", "TEXT", 1, "''", 0),
    (6, "frequency", "INTEGER", 1, "0", 0)], "PRAGMA table_info matches 7 columns/types/notnull/default/PK")
objs = [tuple(r) for r in conn.execute("SELECT type, name FROM sqlite_master ORDER BY type, name")]
check(objs == [("index", "sqlite_autoindex_words_1"), ("table", "words")], f"only words table + implicit PK index: {objs}")
check(conn.execute("PRAGMA integrity_check").fetchone()[0] == "ok", "PRAGMA integrity_check = ok")
check(conn.execute("PRAGMA journal_mode").fetchone()[0] == "delete", "journal_mode=delete (no WAL sidecar expected)")
n = conn.execute("SELECT COUNT(*) FROM words").fetchone()[0]
size = DB.stat().st_size
check(15000 <= n <= 30000, f"word count within 15k..30k: {n:,}")
check(size < 20 * 1024 * 1024, f"DB size < 20 MB: {size:,} bytes ({size/1048576:.2f} MiB)")
check(conn.execute("SELECT COUNT(DISTINCT word) FROM words").fetchone()[0] == n, "words are unique")
check(conn.execute("SELECT COUNT(*) FROM words WHERE word <> lower(trim(word)) OR word=''").fetchone()[0] == 0, "all words lowercase trimmed, non-empty")
check(conn.execute("SELECT COUNT(*) FROM words WHERE translation=''").fetchone()[0] == 0, "no empty translations")
check(all(re.search(r"[\u4e00-\u9fff]", r[0]) for r in conn.execute("SELECT translation FROM words")), "every translation contains Chinese")
check(conn.execute("SELECT COUNT(*) FROM words WHERE translation LIKE '%'||char(92)||'n%' OR definition LIKE '%'||char(92)||'n%'").fetchone()[0] == 0, "no literal \\n escapes remain")
check(all(line.strip() == line and line != "" for (tr,) in conn.execute("SELECT translation FROM words") for line in tr.split("\n")), "translation lines trimmed, no blank lines")
check(conn.execute("SELECT COUNT(*) FROM words WHERE phonetic_uk <> phonetic_us").fetchone()[0] == 0, "phonetic_uk == phonetic_us for every row (documented single ECDICT source)")
check(conn.execute("SELECT COUNT(*) FROM words WHERE frequency < 0").fetchone()[0] == 0, "frequency non-negative")
check(conn.execute("SELECT COUNT(*) FROM words WHERE translation LIKE '%[网络]%' OR translation LIKE '%[计]%'").fetchone()[0] > 0, "translations look like ECDICT content")
for w in REQUIRED_WORDS + REQUIRED_PHRASES:
    r = conn.execute("SELECT word, translation FROM words WHERE word=?", (w,)).fetchone()
    check(r is not None and len(r["translation"]) > 0, f"required '{w}' present" + (f" -> {r['translation'].splitlines()[0][:36]}" if r else ""))

# Recompute expected selection independently from the raw CSV and compare the full word set.
print("\n== ECDICT: independent recomputation from source CSV ==")
CJK = re.compile(r"[\u4e00-\u9fff]")
TAGS = {"ielts", "toefl", "gre", "cet4", "cet6", "ky", "gk", "zk"}
ALLOW = set(REQUIRED_WORDS) | set(REQUIRED_PHRASES) | {"maple", "street", "two-bedroom", "five-minute"}
# task-12: the ECDICT-lite whitelist now covers EVERY word form of all three
# built-in demo texts (renting + campus + garden): both surface tokens that keep
# contractions/possessives and punctuation-split sub-tokens.
for k in ("renting", "campus", "garden"):
    for sentence in EXPECTED[k]["sentences"]:
        low = sentence.lower()
        ALLOW.update(re.findall(r"[a-z]+(?:'[a-z]+)?", low))   # surface: i'd, you'll, month's, o'clock...
        ALLOW.update(re.findall(r"[a-z]+", low))                # split: you/ll, two/bedroom, i/m...


def int_or_zero(v):
    try:
        return max(0, int(v))
    except Exception:
        return 0


expected_words = {}
with open(CSV, "r", encoding="utf-8-sig", newline="") as fh:
    for row in csv.DictReader(fh):
        w = (row["word"] or "").strip().lower()
        tr = row["translation"] or ""
        if not w or not CJK.search(tr):
            continue
        tag = " ".join((row["tag"] or "").split())
        bnc = int_or_zero(row["bnc"])
        frq = int_or_zero(row["frq"])
        collins = int_or_zero(row["collins"])
        oxford = (row["oxford"] or "").strip()
        if (w in ALLOW or (set(tag.split()) & TAGS) or oxford == "1" or collins > 0
                or 0 < bnc <= 8000 or 0 < frq <= 8000):
            expected_words[w] = (tag, min([x for x in (bnc, frq) if x > 0], default=0), tr)

# task-12 local derived entries: absent from upstream ECDICT CSV, added by
# build_ecdict_lite.py.DERIVED_ENTRIES (translation/definition fixed in specs).
DERIVED_EXPECTED = {
    "month's": ("", 0, "n. 月（month 的所有格）"),
    "five-minute": ("", 0, "adj. 五分钟的（five-minute 复合词）"),
}
for _w, _v in DERIVED_EXPECTED.items():
    assert _w not in expected_words, f"derived word unexpectedly exists upstream: {_w}"
    expected_words[_w] = _v

got = {r["word"]: (r["tag"], r["frequency"], r["translation"]) for r in conn.execute("SELECT word, tag, frequency, translation FROM words")}
check(set(got) == set(expected_words), f"DB word set equals independently recomputed selection ({len(got)} vs {len(expected_words)}; missing={sorted(set(expected_words)-set(got))[:5]}, extra={sorted(set(got)-set(expected_words))[:5]})")
check(all(got[w][0] == expected_words[w][0] and got[w][1] == expected_words[w][1] for w in expected_words if w in got), "tag & derived frequency match recomputation for all shared words")
# Translation: compare after independent literal-escape expansion.
mism = 0
for w, (_, _, tr) in expected_words.items():
    clean = tr.replace("\\r\\n", "\n").replace("\\n", "\n").replace("\\r", "\n").replace("\r\n", "\n").replace("\r", "\n")
    clean = "\n".join(x.strip() for x in clean.split("\n") if x.strip())
    if got.get(w, ("", 0, None))[2] != clean:
        mism += 1
check(mism == 0, f"translation equals independently cleaned source for all {len(expected_words)} words (mismatches={mism})")

print("\n== ECDICT: demo token coverage, derived entries & real lookups ==")
for _k, _spec in EXPECTED.items():
    _text = " ".join(_spec["sentences"]).lower()
    _surface = set(re.findall(r"[a-z]+(?:'[a-z]+)?", _text))
    _split = set(re.findall(r"[a-z]+", _text))
    check(not (_surface - set(got)), f"{_k}: all {len(_surface)} surface tokens resolve (missing={sorted(_surface - set(got))})")
    check(not (_split - set(got)), f"{_k}: all {len(_split)} split tokens resolve (missing={sorted(_split - set(got))})")
_must_lookup = ["rooftops", "neighbours", "vegetables", "tomatoes", "beans", "was", "has", "community", "guided", "steep",
                "month's", "ll", "five-minute", "accommodation", "included", "tenant", "library",
                "look forward to", "in advance", "at least"]
for _w in _must_lookup:
    check(_w in got, f"real lookup target '{_w}' present in DB")
_month = conn.execute("SELECT phonetic_uk, phonetic_us FROM words WHERE word='month'").fetchone()
_months = conn.execute("SELECT phonetic_uk, phonetic_us FROM words WHERE word=\"month's\"").fetchone()
check(_months is not None and _month is not None and tuple(_month) == tuple(_months),
      "derived month's copies phonetics from base entry month (no invented IPA)")
_fivemin = conn.execute("SELECT phonetic_uk, phonetic_us, definition FROM words WHERE word='five-minute'").fetchone()
check(_fivemin is not None and _fivemin[0] == "" and _fivemin[1] == "" and _fivemin[2] == "compound adjective: lasting five minutes",
      "derived five-minute keeps phonetics blank (no invented IPA) and documented definition")
_ev_path = ROOT / "scripts" / "data" / "ecdict_verification.json"
if _ev_path.is_file():
    _ev = json.loads(_ev_path.read_text(encoding="utf-8"))
    check(_ev["db"]["sha256"] == hashlib.sha256(DB.read_bytes()).hexdigest() and _ev["db"]["count"] == len(got),
          "ecdict_verification.json db.sha256/count match the shipped DB")
    check(_ev["lookup_coverage"]["all_tokens_resolvable"] is True and _ev["required_missing"] == [],
          "ecdict_verification.json reports zero missing tokens / required lookups")
    _reg = _ev.get("regression") or {}
    check(_reg.get("old_rows_preserved") is True and _reg.get("old_count") == 20633 and _reg.get("added_count") == 22
          and _reg.get("removed_words") == [] and _reg.get("modified_words") == [],
          "ecdict_verification.json proves 20,633 old rows preserved + 22 added + 0 removed/modified")
    check(_ev["db"]["bytes"] == DB.stat().st_size, "ecdict_verification.json db.bytes matches shipped DB size")
else:
    check(False, "scripts/data/ecdict_verification.json missing (run verify_ecdict_lookup.py)")
print("  samples:")
for w in REQUIRED_PHRASES + ["accommodation", "available", "deposit", "arrange", "viewing", "included", "allowed", "rent", "pounds", "facilities"]:
    r = conn.execute("SELECT * FROM words WHERE word=?", (w,)).fetchone()
    print(f"    {w:18s} freq={r['frequency']:<5} tag={r['tag']!r:44s} uk={r['phonetic_uk']!r:24s} tr={r['translation'].splitlines()[0][:50]}")
print("  tag coverage of exam labels:", {t: conn.execute("SELECT COUNT(*) FROM words WHERE (' '||tag||' ') LIKE ?", (f"% {t} %",)).fetchone()[0] for t in sorted(TAGS)})
print("  extra demo words checked:", {w: conn.execute("SELECT 1 FROM words WHERE word=?", (w,)).fetchone() is not None for w in ["maple", "street", "five-minute", "month's", "two-bedroom", "busiest", "photocopying", "booked"]})
conn.close()

print("\n== Legal files ==")
lic = (ROOT / "docs" / "legal" / "ECDICT_LICENSE.txt").read_text(encoding="utf-8")
check("MIT License" in lic and "Copyright (c) 2025 Linwei" in lic, "ECDICT_LICENSE.txt contains MIT License + copyright")
notice = (ROOT / "docs" / "legal" / "ECDICT_NOTICE.md").read_text(encoding="utf-8")
check("raw.githubusercontent.com/skywind3000/ECDICT/master/LICENSE" in notice, "ECDICT_NOTICE.md records upstream license URL")
sources = (DEMO / "SOURCES.md").read_text(encoding="utf-8")
check("合成" in sources and "原创" in sources and "en-GB-SoniaNeural" in sources, "SOURCES.md documents synthetic voice + original text")
print("\nRESULT:", "ALL INDEPENDENT CHECKS PASSED" if ok_all else "SOME CHECKS FAILED")
sys.exit(0 if ok_all else 1)
