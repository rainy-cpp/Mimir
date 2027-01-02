#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Generate the three built-in IELTS-Lite listening demo materials.

Current catalog (v1.2, manifest order): renting (8 sentences, catalogVersion 1),
campus (8 sentences, catalogVersion 1) and garden (15-sentence short passage
"屋顶社区花园 · Rooftop Community Garden", catalogVersion 2, added in v1.2).
Every material uses Edge-TTS natural rate 0% and the same 800 ms lead-in /
650 ms gap / 1500 ms tail / PCM-timeline SRT method.

For each material this script:
  1. Synthesizes every sentence separately with Microsoft Edge neural TTS
     (edge-tts), retrying transient failures; the raw MP3s can be cached.
  2. Decodes each sentence to 44.1 kHz mono PCM with ffmpeg, trims only the
     leading/trailing near-silence (25 ms guard margin kept, 6 ms fades) and
     measures the exact sample count.
  3. Lays the sentences out on one sample-accurate PCM timeline
     (lead-in 800 ms, 650 ms gap between sentences, 1.5 s tail), then writes the
     SRT timestamps directly from those sample positions.
  4. Encodes the master PCM to 128 kbps CBR MP3 (libmp3lame, ID3v2.3 tags).
  5. Verifies everything from the actual deliverables: MP3 parse via mutagen,
     round-trip decode via ffmpeg, speech-segment detection compared with SRT
     timestamps, SRT syntax / text equality / gaps / duration, manifest schema.
  6. Writes manifest.json and SOURCES.md (and optionally a JSON report).

Why PCM-timeline instead of MP3 concatenation? MP3 frames are ~26 ms long and
each file carries encoder delay/padding; slicing by byte offsets drifts and can
clip words. Decoding to PCM first gives exact durations, and LAME writes the
standard Xing/LAME gapless information so compliant decoders reproduce the
timeline without extra padding. The final MP3 is decoded again and compared
with the SRT to prove alignment empirically.

Usage (from the repository root)
--------------------------------
    # one-time deps (edge-tts, imageio-ffmpeg -> ffmpeg binary, mutagen)
    python -m pip install --target D:\\Tools\\ielts-toolchain\\pydeps edge-tts imageio-ffmpeg mutagen

    # v1.2: add/refresh ONLY the garden corpus (existing renting/campus MP3+SRT
    # are verified read-only, never rewritten); use a fresh work-dir:
    python scripts/data/generate_demo_audio.py --only garden --work-dir D:\\Tools\\ielts-toolchain\\tts-work\\ielts-demo-garden-120 --force-synth --report scripts/data/demo_verification.json

    # full regenerate of all three materials + manifest + SOURCES.md + report
    python scripts/data/generate_demo_audio.py --report scripts/data/demo_verification.json

    # fresh natural-pace regeneration (new work-dir + --force-synth: never reuse old slow raws)
    python scripts/data/generate_demo_audio.py --work-dir D:\\Tools\\ielts-toolchain\\tts-work\\ielts-demo-natural-110 --force-synth --report scripts/data/demo_verification.json

Notes
-----
* VPN/proxy: if HTTP(S)_PROXY is set it is used; otherwise the script probes
  http://127.0.0.1:7897 (this workstation's system proxy) and uses it when the
  port accepts connections. Override with --proxy URL or --no-proxy.
* The text is original to this project, the voice is synthetic Edge-TTS
  (en-GB-SoniaNeural / en-GB-RyanNeural). No human recordings or third-party
  audio are bundled. Edge-TTS is an online service: a re-run requires network
  (unless cached raws are supplied) and may produce slightly different timings.
* **Natural listening speed.** All three materials are synthesized
  with Edge-TTS' default rate, ``0%`` (sent on the wire as ``+0%``; edge-tts
  7.4.3 requires an explicit sign and defaults to ``+0%``): 1.0x is natural English listening speed;
  the player can additionally apply 0.75x-2.0x on top. An earlier release
  slowed synthesis to reach a now-retired 55-100 s total-duration target; per
  user feedback that target was replaced by natural pace. Guards enforce a
  per-material natural-pace window (renting/campus 20-70 s, garden 40-120 s)
  and a measured speech pace of 150-280 words/min (from SRT entry spans / word
  count), and ``--rate`` may not go below -10%. SRT inter-sentence gaps stay
  650 ms. All timestamps are measured from PCM samples, never estimated from
  word counts.
* **--only KEY [KEY ...]**: build just the listed material(s); all other
  materials are read-only verified via verify_dataset() and their per-sentence
  timing is reused from the previous report so manifest/SOURCES/report can be
  regenerated with all three sets. A SHA-256 before/after guard asserts that
  non-selected MP3/SRT files were not modified. Manifest order and the stable
  ids / catalogVersion values are fixed: renting (-, 1), campus (-, 1),
  garden ("mat_7a4e9c2b1d6f8035a1c4e9b7", 2).
"""

from __future__ import annotations

import argparse
import array
import asyncio
import hashlib
import json
import os
import re
import shutil
import socket
import subprocess
import sys
import tempfile
import time
import wave
from dataclasses import dataclass
from pathlib import Path
from typing import Sequence

REPO_ROOT = Path(__file__).resolve().parents[2]
DEFAULT_OUT_DIR = REPO_ROOT / "src-tauri" / "resources" / "demo"
DEFAULT_PYDEPS = Path(r"D:\Tools\ielts-toolchain\pydeps")
DEFAULT_LOCAL_PROXY = "http://127.0.0.1:7897"

SAMPLE_RATE = 44100
MP3_BITRATE = "128k"

# Timeline constants (milliseconds). Gaps stay inside the required 0.5-0.7 s.
LEAD_MS = 800
GAP_MS = 650
TAIL_MS = 1500

# Near-silence trimming: threshold is a raw 16-bit amplitude (~ -40 dBFS) and
# the margins are deliberately kept so speech onsets/offsets are not clipped.
TRIM_THRESHOLD = 300
TRIM_MARGIN_MS = 25
FADE_MS = 6

# Detection threshold for the independent round-trip alignment audit.
DETECT_THRESHOLD = 300
DETECT_WINDOW_MS = 10
DETECT_MERGE_GAP_MS = 250
DETECT_MIN_SPEECH_MS = 120


@dataclass(frozen=True)
class DemoSet:
    key: str
    id: str  # stable material id (must match the backend manifest contract)
    catalog_version: int  # manifest catalogVersion: old sets = 1, v1.2 garden = 2
    title: str
    audio_file: str
    srt_file: str
    voices: tuple[str, ...]  # cycled per sentence: odd sentences use index 0
    rate: str  # Edge-TTS prosody rate; "0%" = natural default speaking speed
    min_duration_s: float  # natural-pace total-duration window for this material
    max_duration_s: float
    sentences: tuple[str, ...]

    def voice_for(self, index: int) -> str:
        return self.voices[index % len(self.voices)]


# Natural listening pace: Edge-TTS default rate (0%). 1.0x is normal English
# listening speed; the app player may offer 0.75x-2.0x on top. Do NOT slow the
# synthesis down to chase a total-duration target: the old 55-100 s constraint
# was retired per user feedback and replaced by the 20-70 s guard + WPM guard in
# verify_dataset(). Changing rates changes every measured timestamp, so the SRT
# is always regenerated from the audio.
RENTING_RATE = "0%"
CAMPUS_RATE = "0%"
GARDEN_RATE = "0%"

# Stable material ids shared with the backend manifest migration contract.
# These are FIXED references for the demo materials, not content hashes:
# re-synthesizing audio/SRT changes file hashes but must keep these ids so that
# existing dictation/review history and cross-device sync stay attached.
RENTING_ID = "mat_4356474dbdaf637ab358f4d6"
CAMPUS_ID = "mat_ffe7830d12b2921f6ff3f5fe"
GARDEN_ID = "mat_7a4e9c2b1d6f8035a1c4e9b7"

DATASETS: tuple[DemoSet, ...] = (
    DemoSet(
        key="renting",
        id=RENTING_ID,
        catalog_version=1,
        title="租房咨询 · Renting a Flat",
        audio_file="renting.mp3",
        srt_file="renting.srt",
        voices=("en-GB-SoniaNeural", "en-GB-RyanNeural"),
        rate=RENTING_RATE,
        min_duration_s=20.0,
        max_duration_s=70.0,
        sentences=(
            "Good morning, I'm calling about the two-bedroom apartment on Maple Street.",
            "The rent is eight hundred and fifty pounds a month, including water and internet.",
            "I'm afraid the parking space is not included in the price.",
            "Could you tell me when the accommodation will be available?",
            "It should be ready from the first of September.",
            "You'll need to pay a deposit of one month's rent before you move in.",
            "The nearest supermarket is just a five-minute walk from the building.",
            "That sounds perfect. I'd like to arrange a viewing this weekend.",
        ),
    ),
    DemoSet(
        key="campus",
        id=CAMPUS_ID,
        catalog_version=1,
        title="校园图书馆 · Campus Library",
        audio_file="campus.mp3",
        srt_file="campus.srt",
        voices=("en-GB-SoniaNeural",),
        rate=CAMPUS_RATE,
        min_duration_s=20.0,
        max_duration_s=70.0,
        sentences=(
            "Welcome to the university library, one of the busiest study spaces on campus.",
            "The main reading room is open until midnight during the examination period.",
            "You can borrow up to twelve books at a time for three weeks.",
            "Please remember to renew your loans online if you need them for longer.",
            "Group study rooms must be booked at least one day in advance.",
            "Printing and photocopying facilities are available on the ground floor.",
            "Unfortunately, food and drink are not allowed in the quiet study areas.",
            "If you need any help with your research, just ask a member of staff.",
        ),
    ),
    DemoSet(
        key="garden",
        id=GARDEN_ID,
        catalog_version=2,
        title="屋顶社区花园 · Rooftop Community Garden",
        audio_file="garden.mp3",
        srt_file="garden.srt",
        voices=("en-GB-RyanNeural",),
        rate=GARDEN_RATE,
        min_duration_s=40.0,
        max_duration_s=120.0,
        sentences=(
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
        ),
    ),
)

SRT_TIME_RE = re.compile(r"^(\d{2}):(\d{2}):(\d{2}),(\d{3})$")
REQUIRED_GAP_MIN_MS = 500
REQUIRED_GAP_MAX_MS = 700
# Natural-pace guards added with the 0% rate release:
#   * measured speech pace in words/min, computed as words / sum(SRT entry spans);
#     the old slow version scored well below this range (renting ~108 WPM,
#     campus ~142 WPM), so this catches accidental regressions to slow synthesis.
#   * --rate override bounds: never more than 10% slower than natural.
MIN_SPEECH_WPM = 150.0
MAX_SPEECH_WPM = 280.0
NATURAL_RATE_MIN_PCT = -10.0
NATURAL_RATE_MAX_PCT = 30.0
REQUIRED_MIN_SIZE_BYTES = 100_000
WORD_RE = re.compile(r"[A-Za-z]+(?:'[A-Za-z]+)?")


def count_words(text: str) -> int:
    """Rough word count for pace auditing (contractions = 1 word, hyphenated parts = 2)."""
    return len(WORD_RE.findall(text))


def parse_rate_percent(rate: str) -> float:
    m = re.fullmatch(r"\s*([+-]?\d+(?:\.\d+)?)\s*%\s*", rate or "")
    if not m:
        raise ValueError(f"invalid Edge-TTS rate {rate!r}; expected e.g. '0%' or '-5%'")
    return float(m.group(1))


def validate_natural_rate(rate: str) -> float:
    """Reject substantially slowed synthesis (natural-pace regression guard)."""
    pct = parse_rate_percent(rate)
    if pct != int(pct):
        raise ValueError(f"rate {rate!r} must be an integer percent; edge-tts accepts only ^[+-]\\d+%$")
    if not (NATURAL_RATE_MIN_PCT <= pct <= NATURAL_RATE_MAX_PCT):
        raise ValueError(
            f"rate {rate!r} ({pct:+.1f}%) is outside the natural-pace guard "
            f"[{NATURAL_RATE_MIN_PCT:+.0f}%, {NATURAL_RATE_MAX_PCT:+.0f}%]. "
            "The demo must use natural listening speed (default 0%); slow-rate synthesis is no longer allowed."
        )
    return pct


def edge_tts_rate(rate: str) -> str:
    """Canonical rate string for edge-tts 7.4.3 (requires a sign; default '+0%')."""
    pct = int(parse_rate_percent(rate))
    return f"{pct:+d}%"


def rate_tag(rate: str) -> str:
    """Filename-safe tag for raw cache names, e.g. '0%' -> 'p0pct', '-5%' -> 'm5pct'."""
    pct = int(parse_rate_percent(rate))
    return f"{'p' if pct >= 0 else 'm'}{abs(pct)}pct"


# ---------------------------------------------------------------------------
# Small utilities
# ---------------------------------------------------------------------------
def ms_to_samples(ms: float, sr: int = SAMPLE_RATE) -> int:
    return int(round(ms * sr / 1000.0))


def samples_to_ms(n_samples: int, sr: int = SAMPLE_RATE) -> int:
    """Round a sample position to the nearest millisecond (error < 0.5 ms)."""
    return int(round(n_samples * 1000.0 / sr))


def ms_to_srt(ms: int) -> str:
    if ms < 0:
        raise ValueError(f"negative timestamp: {ms}")
    hours, rem = divmod(int(ms), 3_600_000)
    minutes, rem = divmod(rem, 60_000)
    seconds, millis = divmod(rem, 1000)
    return f"{hours:02d}:{minutes:02d}:{seconds:02d},{millis:03d}"


def srt_to_ms(value: str) -> int:
    m = SRT_TIME_RE.match(value)
    if not m:
        raise ValueError(f"invalid SRT timestamp: {value!r}")
    hh, mm, ss, ms = (int(g) for g in m.groups())
    if mm >= 60 or ss >= 60:
        raise ValueError(f"out-of-range SRT timestamp: {value!r}")
    return ((hh * 60 + mm) * 60 + ss) * 1000 + ms


def run_capture(cmd: Sequence[str], *, input_bytes: bytes | None = None) -> subprocess.CompletedProcess:
    proc = subprocess.run(list(cmd), input=input_bytes, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    if proc.returncode != 0:
        stderr = proc.stderr.decode("utf-8", errors="replace").strip()
        raise RuntimeError(f"command failed ({proc.returncode}): {' '.join(map(str, cmd))}\n{stderr}")
    return proc


def pcm_from_bytes(raw: bytes) -> array.array:
    samples = array.array("h")
    samples.frombytes(raw)
    if sys.byteorder != "little":
        samples.byteswap()
    return samples


def pcm_to_bytes(samples: array.array) -> bytes:
    if sys.byteorder != "little":
        swapped = array.array("h", samples)
        swapped.byteswap()
        return swapped.tobytes()
    return samples.tobytes()


def trim_and_fade(samples: array.array, sr: int = SAMPLE_RATE) -> array.array:
    """Trim leading/trailing near-silence, keep a 25 ms guard, apply 6 ms fades."""
    peak = max((abs(int(s)) for s in samples), default=0)
    if peak <= TRIM_THRESHOLD:
        raise ValueError("decoded sentence is silent (peak below threshold)")
    first = next(i for i, s in enumerate(samples) if abs(int(s)) > TRIM_THRESHOLD)
    last = len(samples) - 1 - next(i for i, s in enumerate(reversed(samples)) if abs(int(s)) > TRIM_THRESHOLD)
    guard = ms_to_samples(TRIM_MARGIN_MS, sr)
    start = max(0, first - guard)
    end = min(len(samples), last + 1 + guard)
    trimmed = array.array("h", samples[start:end])
    fade = min(ms_to_samples(FADE_MS, sr), len(trimmed) // 2)
    for i in range(fade):
        gain = i / fade
        trimmed[i] = int(trimmed[i] * gain)
        trimmed[-1 - i] = int(trimmed[-1 - i] * gain)
    return trimmed


# ---------------------------------------------------------------------------
# Dependencies / proxy / ffmpeg discovery
# ---------------------------------------------------------------------------
def bootstrap_pydeps(explicit: str | None) -> Path | None:
    """Put the workstation's --target install dir on sys.path when it exists."""
    candidates = []
    if explicit:
        candidates.append(Path(explicit))
    env = os.environ.get("IELTS_PYDEPS")
    if env:
        candidates.append(Path(env))
    candidates.append(DEFAULT_PYDEPS)
    for candidate in candidates:
        if candidate.is_dir():
            resolved = str(candidate.resolve())
            if resolved not in sys.path:
                sys.path.insert(0, resolved)
            return candidate.resolve()
    return None


def resolve_proxy(explicit: str | None, no_proxy: bool) -> str | None:
    if no_proxy:
        return None
    if explicit:
        return explicit
    for key in ("HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"):
        val = os.environ.get(key)
        if val:
            return val
    try:
        with socket.create_connection(("127.0.0.1", 7897), timeout=0.6):
            return DEFAULT_LOCAL_PROXY
    except OSError:
        return None


def resolve_ffmpeg(explicit: str | None) -> str:
    candidates: list[str] = []
    if explicit:
        candidates.append(explicit)
    for key in ("FFMPEG_BIN", "FFMPEG"):
        val = os.environ.get(key)
        if val:
            candidates.append(val)
    try:
        import imageio_ffmpeg  # type: ignore

        candidates.append(imageio_ffmpeg.get_ffmpeg_exe())
    except Exception:
        pass
    found = shutil.which("ffmpeg")
    if found:
        candidates.append(found)
    for candidate in candidates:
        if candidate and Path(candidate).is_file():
            return str(Path(candidate).resolve())
    raise RuntimeError(
        "ffmpeg not found. Install imageio-ffmpeg (`pip install --target D:\\Tools\\ielts-toolchain\\pydeps imageio-ffmpeg`) "
        "or pass --ffmpeg PATH / set FFMPEG_BIN."
    )


def ffmpeg_version(ffmpeg: str) -> str:
    proc = run_capture([ffmpeg, "-version"])
    return proc.stdout.decode("utf-8", errors="replace").splitlines()[0].strip()


# ---------------------------------------------------------------------------
# TTS synthesis
# ---------------------------------------------------------------------------
async def synthesize_sentence(text: str, voice: str, rate: str, proxy: str | None, attempts: int) -> bytes:
    import edge_tts  # type: ignore

    last_error: Exception | None = None
    for attempt in range(1, attempts + 1):
        started = time.time()
        audio = bytearray()
        try:
            kwargs = {"voice": voice, "rate": rate}
            if proxy:
                kwargs["proxy"] = proxy
            communicate = edge_tts.Communicate(text, **kwargs)
            async for chunk in communicate.stream():
                if chunk.get("type") == "audio" and chunk.get("data"):
                    audio.extend(chunk["data"])
            if len(audio) < 1000:
                raise RuntimeError(f"Edge-TTS returned only {len(audio)} audio bytes")
            head = bytes(audio[:4])
            if not (head[:3] == b"ID3" or (head[0] == 0xFF and (head[1] & 0xE0) == 0xE0)):
                raise RuntimeError(f"unexpected Edge-TTS payload header: {head!r}")
            print(f"    [tts] ok attempt {attempt} voice={voice} rate={rate} bytes={len(audio)} elapsed={time.time() - started:.1f}s")
            return bytes(audio)
        except Exception as exc:  # network / websocket / parse errors -> retry
            last_error = exc
            wait = min(2.0 * (2 ** (attempt - 1)), 12.0)
            print(f"    [tts] attempt {attempt}/{attempts} failed after {time.time() - started:.1f}s: {type(exc).__name__}: {exc}", file=sys.stderr)
            if attempt < attempts:
                await asyncio.sleep(wait)
    raise RuntimeError(f"Edge-TTS failed for voice={voice} after {attempts} attempts: {last_error}")


async def synthesize_dataset(demo: DemoSet, work_dir: Path, proxy: str | None, attempts: int, force: bool, rate: str) -> list[Path]:
    raw_paths: list[Path] = []
    wire_rate = edge_tts_rate(rate)  # e.g. logical "0%" -> edge-tts wire default "+0%"
    tag = rate_tag(rate)
    for index, text in enumerate(demo.sentences, start=1):
        voice = demo.voice_for(index - 1)
        raw_path = work_dir / f"{demo.key}_{index:02d}_{voice}_{tag}.mp3"
        raw_paths.append(raw_path)
        if raw_path.is_file() and raw_path.stat().st_size > 1000 and not force:
            head = raw_path.read_bytes()[:4]
            if head[:3] == b"ID3" or (head[0] == 0xFF and (head[1] & 0xE0) == 0xE0):
                print(f"  [{demo.key}] sentence {index}: reuse cached raw ({raw_path.stat().st_size} bytes)")
                continue
        print(f"  [{demo.key}] sentence {index}: synthesize voice={voice} rate={wire_rate} (logical {rate}; Edge-TTS default speed)")
        audio = await synthesize_sentence(text, voice, wire_rate, proxy, attempts)
        tmp = raw_path.with_suffix(".mp3.part")
        tmp.write_bytes(audio)
        os.replace(tmp, raw_path)
        # Be polite to the online service between requests.
        await asyncio.sleep(0.35)
    return raw_paths


# ---------------------------------------------------------------------------
# Audio decode / encode
# ---------------------------------------------------------------------------
def decode_audio_to_pcm(path: Path, ffmpeg: str, sr: int = SAMPLE_RATE) -> array.array:
    proc = run_capture([
        ffmpeg, "-hide_banner", "-loglevel", "error", "-nostdin",
        "-i", str(path), "-vn", "-ac", "1", "-ar", str(sr), "-f", "s16le", "-acodec", "pcm_s16le", "-",
    ])
    samples = pcm_from_bytes(proc.stdout)
    if not samples:
        raise RuntimeError(f"ffmpeg decoded no samples from {path}")
    return samples


def write_wav(path: Path, samples: array.array, sr: int = SAMPLE_RATE) -> None:
    with wave.open(str(path), "wb") as wav:
        wav.setnchannels(1)
        wav.setsampwidth(2)
        wav.setframerate(sr)
        wav.writeframes(pcm_to_bytes(samples))


def read_wav(path: Path) -> tuple[array.array, int]:
    with wave.open(str(path), "rb") as wav:
        channels = wav.getnchannels()
        width = wav.getsampwidth()
        sr = wav.getframerate()
        raw = wav.readframes(wav.getnframes())
    if channels != 1 or width != 2:
        raise RuntimeError(f"unexpected WAV format: channels={channels}, width={width}")
    return pcm_from_bytes(raw), sr


def encode_mp3(master_wav: Path, out_mp3: Path, ffmpeg: str, demo: DemoSet) -> None:
    out_mp3.parent.mkdir(parents=True, exist_ok=True)
    tmp = out_mp3.with_name(out_mp3.name + ".part")
    if tmp.exists():
        tmp.unlink()
    cmd = [
        ffmpeg, "-hide_banner", "-loglevel", "error", "-nostdin", "-y",
        "-i", str(master_wav),
        "-map_metadata", "-1",
        "-c:a", "libmp3lame", "-b:a", MP3_BITRATE, "-ar", str(SAMPLE_RATE), "-ac", "1",
        "-id3v2_version", "3",
        "-metadata", f"title={demo.title}",
        "-metadata", "album=IELTS-Lite Demo",
        "-metadata", "artist=IELTS-Lite (Microsoft Edge-TTS synthetic voice)",
        "-metadata", "comment=Synthetic demo audio; original IELTS-Lite example text",
        "-metadata", "genre=Speech",
        "-f", "mp3", str(tmp),
    ]
    run_capture(cmd)
    if not tmp.is_file() or tmp.stat().st_size == 0:
        raise RuntimeError(f"ffmpeg produced no MP3 for {out_mp3}")
    os.replace(tmp, out_mp3)


# ---------------------------------------------------------------------------
# SRT / detection / verification
# ---------------------------------------------------------------------------
def render_srt(demo: DemoSet, entries: Sequence[dict]) -> str:
    blocks = []
    for index, (entry, sentence) in enumerate(zip(entries, demo.sentences), start=1):
        blocks.append(f"{index}\n{ms_to_srt(entry['start_ms'])} --> {ms_to_srt(entry['end_ms'])}\n{sentence}")
    return "\n\n".join(blocks) + "\n"


def parse_srt(path: Path) -> list[dict]:
    text = path.read_text(encoding="utf-8")
    if text.startswith("\ufeff"):
        raise ValueError(f"{path.name}: unexpected UTF-8 BOM")
    normalized = text.replace("\r\n", "\n").replace("\r", "\n").strip()
    if not normalized:
        raise ValueError(f"{path.name}: empty SRT")
    blocks = re.split(r"\n{2,}", normalized)
    entries: list[dict] = []
    for expected_index, block in enumerate(blocks, start=1):
        lines = block.split("\n")
        if len(lines) < 3:
            raise ValueError(f"{path.name}: block {expected_index} has fewer than 3 lines: {block!r}")
        if lines[0] != str(expected_index):
            raise ValueError(f"{path.name}: block index {lines[0]!r} != expected {expected_index}")
        parts = lines[1].split(" --> ")
        if len(parts) != 2:
            raise ValueError(f"{path.name}: malformed timing line {lines[1]!r}")
        start_ms = srt_to_ms(parts[0])
        end_ms = srt_to_ms(parts[1])
        entries.append({"index": expected_index, "start_ms": start_ms, "end_ms": end_ms, "text": "\n".join(lines[2:])})
    return entries


def detect_speech_segments(samples: array.array, sr: int = SAMPLE_RATE) -> list[tuple[int, int]]:
    """Return [(start_ms, end_ms)] of active regions in decoded PCM.

    A 10 ms window is active when its peak absolute sample exceeds
    DETECT_THRESHOLD. Active windows separated by less than 250 ms are merged
    (intra-sentence pauses are far shorter than the 650 ms sentence gaps).
    """
    window = ms_to_samples(DETECT_WINDOW_MS, sr)
    active: list[tuple[int, int]] = []
    for offset in range(0, len(samples), window):
        chunk = samples[offset:offset + window]
        if not chunk:
            break
        if max(abs(int(v)) for v in chunk) > DETECT_THRESHOLD:
            active.append((offset, min(offset + window, len(samples))))
    merged: list[list[int]] = []
    merge_samples = ms_to_samples(DETECT_MERGE_GAP_MS, sr)
    for start, end in active:
        if merged and start - merged[-1][1] < merge_samples:
            merged[-1][1] = end
        else:
            merged.append([start, end])
    min_samples = ms_to_samples(DETECT_MIN_SPEECH_MS, sr)
    return [(samples_to_ms(a, sr), samples_to_ms(b, sr)) for a, b in merged if b - a >= min_samples]


def verify_dataset(demo: DemoSet, out_dir: Path, raw_paths: Sequence[Path] | None = None,
                   sr: int = SAMPLE_RATE) -> dict:
    """Validate the committed deliverables for one material; raise on contract breach."""
    from mutagen.mp3 import MP3  # type: ignore

    mp3_path = out_dir / demo.audio_file
    srt_path = out_dir / demo.srt_file
    problems: list[str] = []

    def require(condition: bool, message: str) -> None:
        if not condition:
            problems.append(message)

    require(mp3_path.is_file(), f"missing {mp3_path.name}")
    require(srt_path.is_file(), f"missing {srt_path.name}")
    if problems:
        raise AssertionError("; ".join(problems))

    data = mp3_path.read_bytes()
    file_size = len(data)
    head = data[:4]
    has_id3 = data[:3] == b"ID3"
    has_mpeg_sync = len(data) > 2 and data[0] == 0xFF and (data[1] & 0xE0) == 0xE0
    require(has_id3 or has_mpeg_sync, f"MP3 header not ID3/MPEG sync: {head!r}")
    require(file_size >= REQUIRED_MIN_SIZE_BYTES, f"MP3 too small: {file_size} bytes")

    audio = MP3(str(mp3_path))
    duration_s = float(audio.info.length)
    bitrate = int(getattr(audio.info, "bitrate", 0))
    audio_sr = int(getattr(audio.info, "sample_rate", 0))
    channels = int(getattr(audio.info, "channels", 0))
    require(bitrate > 0 and audio_sr == SAMPLE_RATE and channels == 1, f"unexpected MP3 params: sr={audio_sr} ch={channels} br={bitrate}")
    require(15.0 < duration_s < 180.0, f"duration {duration_s:.3f}s outside sane range")
    require(demo.min_duration_s <= duration_s <= demo.max_duration_s,
            f"duration {duration_s:.3f}s outside natural-pace window {demo.min_duration_s:.0f}-{demo.max_duration_s:.0f}s")
    tags = {
        "title": str(audio.tags.get("TIT2", "")) if audio.tags else "",
        "artist": str(audio.tags.get("TPE1", "")) if audio.tags else "",
        "album": str(audio.tags.get("TALB", "")) if audio.tags else "",
    }

    # --- SRT parsing & text fidelity -------------------------------------
    entries = parse_srt(srt_path)
    require(len(entries) == len(demo.sentences), f"SRT has {len(entries)} entries, expected {len(demo.sentences)}")
    for entry, expected in zip(entries, demo.sentences):
        require(entry["text"] == expected, f"SRT #{entry['index']} text differs from source sentence: {entry['text']!r}")
        require(entry["end_ms"] > entry["start_ms"], f"SRT #{entry['index']} end <= start")
        # No speaker labels or markup were inserted; text equality already guarantees this.
    for prev, curr in zip(entries, entries[1:]):
        gap = curr["start_ms"] - prev["end_ms"]
        require(REQUIRED_GAP_MIN_MS <= gap <= REQUIRED_GAP_MAX_MS,
                f"SRT gap after #{prev['index']} is {gap} ms (required {REQUIRED_GAP_MIN_MS}-{REQUIRED_GAP_MAX_MS})")
        require(curr["start_ms"] > prev["start_ms"] and curr["end_ms"] > prev["end_ms"], "SRT timestamps not strictly increasing")

    # --- Natural listening-pace audit (slow-rate regression guard) ----------
    # Words per minute measured over the actual SRT speech spans (entry starts
    # to ends, including natural intra-sentence pauses, excluding the 650 ms
    # inter-entry gaps). The retired slow release scored ~108 WPM (renting) and
    # ~142 WPM (campus); natural Edge-TTS 0% speech is expected around 190-230.
    speech_span_ms = sum(e["end_ms"] - e["start_ms"] for e in entries)
    word_count = count_words(" ".join(demo.sentences))
    speech_wpm = word_count / (speech_span_ms / 1000.0) * 60.0 if speech_span_ms > 0 else 0.0
    require(MIN_SPEECH_WPM <= speech_wpm <= MAX_SPEECH_WPM,
            f"measured speech pace {speech_wpm:.1f} WPM ({word_count} words / {speech_span_ms} ms) is outside natural "
            f"{MIN_SPEECH_WPM:.0f}-{MAX_SPEECH_WPM:.0f} WPM (slow-rate regression guard)")

    duration_ms = int(round(duration_s * 1000))
    require(entries[0]["start_ms"] >= 0 and entries[-1]["end_ms"] <= duration_ms + 5,
            f"SRT last end {entries[-1]['end_ms']} ms exceeds audio duration {duration_ms} ms")

    # --- Round-trip audit: decode final MP3, detect speech, compare with SRT ---
    # The MP3 is decoded again and active speech regions are detected purely from
    # the waveform. A listed "sentence" may contain an internal grammatical pause
    # (e.g. "That sounds perfect. I'd like to arrange a viewing this weekend." is
    # ONE SRT entry), so each SRT entry may own several detected active regions:
    #   * the FIRST active region in the entry must begin when the entry begins;
    #   * the LAST active region in the entry must end when the entry ends;
    #   * no active region may fall outside an entry (i.e. speech leaking into a
    #     650 ms gap would be caught immediately);
    #   * the decoded gap samples must stay below a strict peak threshold.
    decoded = decode_audio_to_pcm(mp3_path, resolve_ffmpeg_cached())
    decoded_duration_s = len(decoded) / sr
    segments = detect_speech_segments(decoded, sr)
    tolerance_ms = 8  # allow rounded-ms SRT timestamps vs 10 ms detection windows
    assigned: list[list[tuple[int, int]]] = []
    used = [False] * len(segments)
    for entry in entries:
        inside: list[tuple[int, int]] = []
        for j, (det_start, det_end) in enumerate(segments):
            if not used[j] and det_start >= entry["start_ms"] - tolerance_ms and det_end <= entry["end_ms"] + tolerance_ms:
                inside.append((det_start, det_end))
                used[j] = True
        assigned.append(inside)
    stray_segments = [seg for j, seg in enumerate(segments) if not used[j]]
    require(not stray_segments, f"speech detected outside SRT entries or crossing an entry boundary: {stray_segments}")

    deviations_start: list[float] = []
    deviations_end: list[float] = []
    for entry, inside in zip(entries, assigned):
        require(bool(inside), f"no active speech detected inside SRT #{entry['index']} ({entry['start_ms']}-{entry['end_ms']} ms)")
        if not inside:
            deviations_start.append(9999.0)
            deviations_end.append(9999.0)
            continue
        deviations_start.append(float(inside[0][0] - entry["start_ms"]))
        deviations_end.append(float(inside[-1][1] - entry["end_ms"]))
    max_dev_start = max((abs(v) for v in deviations_start), default=0.0)
    max_dev_end = max((abs(v) for v in deviations_end), default=0.0)
    require(max_dev_start <= 120, f"max speech-onset deviation {max_dev_start:.0f} ms vs SRT > 120 ms")
    require(max_dev_end <= 120, f"max speech-offset deviation {max_dev_end:.0f} ms vs SRT > 120 ms")
    require(abs(decoded_duration_s - duration_s) <= 0.15,
            f"ffmpeg-decoded duration {decoded_duration_s:.3f}s vs mutagen {duration_s:.3f}s differ > 0.15s")

    gap_peaks: list[int] = []
    for prev, curr in zip(entries, entries[1:]):
        a = ms_to_samples(prev["end_ms"], sr)
        b = ms_to_samples(curr["start_ms"], sr)
        gap = decoded[a:b]
        peak = max((abs(int(v)) for v in gap), default=0)
        gap_peaks.append(peak)
        require(peak <= 150, f"gap {prev['index']}->{curr['index']} is not silent after MP3 round-trip: peak {peak}/32768")
    require(len(segments) >= len(entries), f"only {len(segments)} active speech regions detected for {len(entries)} entries")

    srt_gaps = [b["start_ms"] - a["end_ms"] for a, b in zip(entries, entries[1:])]
    report = {
        "key": demo.key,
        "id": demo.id,
        "catalog_version": demo.catalog_version,
        "title": demo.title,
        "audio_file": demo.audio_file,
        "srt_file": demo.srt_file,
        "voices": list(demo.voices),
        "voice_assignment": [demo.voice_for(i) for i in range(len(demo.sentences))],
        "rate": demo.rate,
        "edge_tts_rate": edge_tts_rate(demo.rate),
        "pace_audit": {
            "word_count": word_count,
            "speech_span_ms": speech_span_ms,
            "speech_wpm": round(speech_wpm, 1),
            "min_speech_wpm": MIN_SPEECH_WPM,
            "max_speech_wpm": MAX_SPEECH_WPM,
            "required_duration_range_s": [demo.min_duration_s, demo.max_duration_s],
            "natural_rate_guard_pct": [NATURAL_RATE_MIN_PCT, NATURAL_RATE_MAX_PCT],
            "note": "WPM = word_count / sum(SRT entry spans) * 60; natural 0% rate target, slow synthesis rejected",
        },
        "audio": {
            "bytes": file_size,
            "sha256": hashlib.sha256(data).hexdigest(),
            "header": "ID3" if has_id3 else "MPEG sync",
            "first_bytes_hex": head.hex(),
            "duration_s": round(duration_s, 3),
            "duration_ms": duration_ms,
            "bitrate_bps": bitrate,
            "sample_rate": audio_sr,
            "channels": channels,
            "tags": tags,
            "ffmpeg_decoded_duration_s": round(decoded_duration_s, 3),
            "ffmpeg_decoded_samples": len(decoded),
        },
        "srt": {
            "bytes": srt_path.stat().st_size,
            "sha256": hashlib.sha256(srt_path.read_bytes()).hexdigest(),
            "entries": len(entries),
            "first_start_ms": entries[0]["start_ms"],
            "last_end_ms": entries[-1]["end_ms"],
            "gaps_ms": srt_gaps,
            "timestamps": [{"index": e["index"], "start_ms": e["start_ms"], "end_ms": e["end_ms"],
                            "start_srt": ms_to_srt(e["start_ms"]), "end_srt": ms_to_srt(e["end_ms"])} for e in entries],
        },
        "alignment_audit": {
            "method": "ffmpeg decode final MP3 -> 44.1k mono PCM; a 10 ms window is active if its peak sample > 300/32768; adjacent active windows separated by < 250 ms are merged. Each SRT entry may own several active regions only because a listed sentence can contain an internal grammatical pause; the first region's onset and the last region's end are compared against the entry timestamps, and no active region may fall outside an entry. Gap samples between entries are also checked for peak amplitude.",
            "detected_segments_ms": [{"start_ms": a, "end_ms": b} for a, b in segments],
            "active_regions_per_entry": [len(inside) for inside in assigned],
            "gap_peak_abs_samples": gap_peaks,
            "gap_peak_limit": 150,
            "start_deviation_ms": deviations_start,
            "end_deviation_ms": deviations_end,
            "max_abs_start_deviation_ms": max_dev_start,
            "max_abs_end_deviation_ms": max_dev_end,
        },
        "checks": {"passed": not problems, "problems": problems},
    }
    if problems:
        raise AssertionError(f"{demo.key} verification failed:\n  - " + "\n  - ".join(problems))
    return report


_FFMPEG_CACHE: str | None = None


def resolve_ffmpeg_cached() -> str:
    global _FFMPEG_CACHE
    if _FFMPEG_CACHE is None:
        _FFMPEG_CACHE = resolve_ffmpeg(None)
    return _FFMPEG_CACHE


# ---------------------------------------------------------------------------
# Per-dataset build
# ---------------------------------------------------------------------------
async def build_dataset(demo: DemoSet, out_dir: Path, work_dir: Path, ffmpeg: str,
                        proxy: str | None, attempts: int, force: bool, rate: str) -> dict:
    validate_natural_rate(rate)
    print(f"\n=== {demo.key}: {demo.title} ({len(demo.sentences)} sentences, rate {rate}) ===")
    out_dir.mkdir(parents=True, exist_ok=True)
    dataset_work = work_dir / demo.key
    dataset_work.mkdir(parents=True, exist_ok=True)

    raw_paths = await synthesize_dataset(demo, dataset_work, proxy, attempts, force, rate)

    timing: list[dict] = []
    trimmed_pcms: list[array.array] = []
    for index, (text, raw_path) in enumerate(zip(demo.sentences, raw_paths), start=1):
        decoded = decode_audio_to_pcm(raw_path, ffmpeg)
        trimmed = trim_and_fade(decoded)
        trimmed_pcms.append(trimmed)
        voice = demo.voice_for(index - 1)
        timing.append({
            "index": index,
            "voice": voice,
            "raw_decoded_ms": round(len(decoded) * 1000 / SAMPLE_RATE, 1),
            "speech_ms": round(len(trimmed) * 1000 / SAMPLE_RATE, 1),
            "speech_samples": len(trimmed),
        })
        print(f"  [{demo.key}] sentence {index}: decoded {len(decoded) / SAMPLE_RATE:.3f}s -> trimmed speech {len(trimmed) / SAMPLE_RATE:.3f}s ({voice})")

    # Sample-accurate PCM timeline.
    silence_sample = b"\x00\x00"
    timeline = bytearray()
    timeline += silence_sample * ms_to_samples(LEAD_MS)
    entries: list[dict] = []
    for index, pcm in enumerate(trimmed_pcms):
        start_sample = len(timeline) // 2
        timeline += pcm_to_bytes(pcm)
        end_sample = len(timeline) // 2
        entries.append({
            "index": index + 1,
            "start_sample": start_sample,
            "end_sample": end_sample,
            "start_ms": samples_to_ms(start_sample),
            "end_ms": samples_to_ms(end_sample),
        })
        if index < len(trimmed_pcms) - 1:
            timeline += silence_sample * ms_to_samples(GAP_MS)
    timeline += silence_sample * ms_to_samples(TAIL_MS)
    master_samples = len(timeline) // 2
    master_duration_s = master_samples / SAMPLE_RATE

    master_wav = dataset_work / f"{demo.key}_master.wav"
    with wave.open(str(master_wav), "wb") as wav:
        wav.setnchannels(1)
        wav.setsampwidth(2)
        wav.setframerate(SAMPLE_RATE)
        wav.writeframes(bytes(timeline))

    # SRT is written straight from the PCM sample positions.
    srt_path = out_dir / demo.srt_file
    srt_text = render_srt(demo, entries)
    srt_path.write_text(srt_text, encoding="utf-8", newline="\n")

    mp3_path = out_dir / demo.audio_file
    encode_mp3(master_wav, mp3_path, ffmpeg, demo)

    report = verify_dataset(demo, out_dir)
    report["rate"] = rate
    report["edge_tts_rate"] = edge_tts_rate(rate)
    report["pace_audit"]["rate"] = rate
    report["pace_audit"]["edge_tts_rate"] = edge_tts_rate(rate)
    report["pace_audit"]["rate_pct"] = parse_rate_percent(rate)
    report["timing"] = {
        "lead_ms": LEAD_MS,
        "gap_ms": GAP_MS,
        "tail_ms": TAIL_MS,
        "master_pcm_samples": master_samples,
        "master_pcm_duration_s": round(master_duration_s, 3),
        "sentences": timing,
        "srt_entries_ms": [{"index": e["index"], "start_ms": e["start_ms"], "end_ms": e["end_ms"]} for e in entries],
    }
    print(f"  [{demo.key}] wrote {mp3_path.name}: {report['audio']['bytes']:,} bytes, {report['audio']['duration_s']:.3f}s, "
          f"{report['audio']['bitrate_bps'] // 1000} kbps, {report['audio']['sample_rate']} Hz, {report['audio']['channels']} ch")
    print(f"  [{demo.key}] wrote {srt_path.name}: {report['srt']['entries']} entries, first {ms_to_srt(report['srt']['first_start_ms'])} -> last {ms_to_srt(report['srt']['last_end_ms'])}, gaps {report['srt']['gaps_ms']} ms")
    print(f"  [{demo.key}] alignment audit: max |onset dev|={report['alignment_audit']['max_abs_start_deviation_ms']} ms, max |offset dev|={report['alignment_audit']['max_abs_end_deviation_ms']} ms")
    print(f"  [{demo.key}] pace audit: {report['pace_audit']['speech_wpm']} WPM ({report['pace_audit']['word_count']} words / {report['pace_audit']['speech_span_ms']} ms speech spans), rate {rate}")
    return report


# ---------------------------------------------------------------------------
# Manifest / SOURCES.md / report
# ---------------------------------------------------------------------------
def write_manifest(out_dir: Path) -> list[dict]:
    manifest = [
        {
            "id": demo.id,
            "catalogVersion": demo.catalog_version,
            "title": demo.title,
            "audioFile": demo.audio_file,
            "srtFile": demo.srt_file,
        }
        for demo in DATASETS
    ]
    text = json.dumps(manifest, ensure_ascii=False, indent=2) + "\n"
    (out_dir / "manifest.json").write_text(text, encoding="utf-8", newline="\n")
    return manifest


def describe_internal_pauses(reports: dict[str, dict]) -> str:
    """Summarize detected intra-entry pauses (>= 250 ms) from the alignment audit."""
    parts: list[str] = []
    for demo in DATASETS:
        key = demo.key
        r = reports[key]
        segs = r["alignment_audit"]["detected_segments_ms"]
        counts = r["alignment_audit"]["active_regions_per_entry"]
        idx = 0
        items: list[str] = []
        for ts, count in zip(r["srt"]["timestamps"], counts):
            chunk = segs[idx:idx + count]
            idx += count
            for left, right in zip(chunk, chunk[1:]):
                gap_ms = right["start_ms"] - left["end_ms"]
                items.append(f"第 {ts['index']} 句内部约 {gap_ms / 1000:.2f} s")
        if items:
            parts.append(f"`{key}` " + "、".join(items))
    return "；".join(parts) if parts else "本次合成未检测到 ≥250 ms 的句内停顿"


def merge_existing_report(report: dict, demo: DemoSet, previous: dict | None) -> dict:
    """Attach previous per-sentence timing/rate metadata to a freshly verified,
    non-rewritten material (used by --only so SOURCES/report can cover all sets).

    The SRT timestamps must match the previous report exactly; otherwise the
    material changed outside this run and a full rebuild is required.
    """
    prev = (previous or {}).get("datasets", {}).get(demo.key)
    if not prev:
        raise ValueError(
            f"--only: previous report has no entry for '{demo.key}'. "
            "Run a full build once (or pass --previous-report pointing to a complete demo_verification.json)."
        )
    # Older reports (pre-v1.2) have no catalog_version; id + byte-exact SRT
    # timestamp equality below are sufficient to trust their timing block.
    if prev.get("id") != demo.id or prev.get("catalog_version") not in (None, demo.catalog_version):
        raise ValueError(f"--only: previous report metadata for '{demo.key}' does not match id/catalogVersion")
    old_ts = [(t["start_ms"], t["end_ms"]) for t in prev.get("srt", {}).get("timestamps", [])]
    cur_ts = [(t["start_ms"], t["end_ms"]) for t in report["srt"]["timestamps"]]
    if old_ts != cur_ts:
        raise ValueError(f"--only: existing SRT for '{demo.key}' differs from previous report; refusing to reuse stale timing")
    if not prev.get("timing", {}).get("sentences"):
        raise ValueError(f"--only: previous report lacks per-sentence timing for '{demo.key}'")
    report["timing"] = prev["timing"]
    report["rate"] = prev.get("rate", demo.rate)
    report["edge_tts_rate"] = prev.get("edge_tts_rate", edge_tts_rate(report["rate"]))
    for k in ("rate", "rate_pct", "edge_tts_rate"):
        if k in prev.get("pace_audit", {}):
            report["pace_audit"][k] = prev["pace_audit"][k]
    report["generation_mode"] = "verified_only_not_rewritten"
    return report


def _voice_description(demo: DemoSet) -> str:
    if demo.key == "renting":
        return "单数句 `en-GB-SoniaNeural`（女声）/ 双数句 `en-GB-RyanNeural`（男声），男女交替"
    if demo.key == "campus":
        return "全部 8 句 `en-GB-SoniaNeural`（女声）"
    if demo.key == "garden":
        return "全部 15 句 `en-GB-RyanNeural`（男声，同一人）"
    return f"全部 {len(demo.sentences)} 句 " + " / ".join(f"`{v}`" for v in demo.voices)


def render_sources_md(reports: dict[str, dict], edge_tts_version: str, ffmpeg_ver: str,
                      mutagen_version: str, proxy_note: str, manifest_bytes: int | None = None,
                      manifest: list[dict] | None = None, run_note: str = "") -> str:
    if manifest is None:
        manifest = [
            {"id": demo.id, "catalogVersion": demo.catalog_version, "title": demo.title,
             "audioFile": demo.audio_file, "srtFile": demo.srt_file}
            for demo in DATASETS
        ]
    labels = {"renting": "租房咨询 `renting`", "campus": "校园图书馆 `campus`", "garden": "屋顶社区花园 `garden`"}
    total_sentences = sum(len(d.sentences) for d in DATASETS)
    lines: list[str] = []
    a = lines.append
    a("# Demo Audio Sources / 内置演示音频来源与生成说明")
    a("")
    a("本目录下有三套精听演示材料（`renting.*`、`campus.*`、`garden.*`），用于 IELTS-Lite 离线体验、精听/Diff 验收及右侧边栏多材料自由选择：")
    a("")
    a("- `renting`（租房咨询，8 句对话）与 `campus`（校园图书馆，8 句独白）：v1.0/v1.1 起内置的 8 句材料，`catalogVersion = 1`。")
    a("- `garden`（屋顶社区花园 · Rooftop Community Garden，15 句原创短文）：**v1.2 新增的本地语料**，用于“本地语料库导入一个十几句的短文试试”与材料列表扩展，`catalogVersion = 2`。")
    a("")
    a("## 1. 来源与权利说明")
    a("")
    a(f"- **文本**：三套合计 {total_sentences} 句（8 + 8 + 15）均为本项目原创的英语听力风格示例文本，不是剑桥雅思或任何已出版试题的原文，也不包含第三方版权文本。文本与 `scripts/data/generate_demo_audio.py` 中的 `DATASETS` 常量逐字一致。")
    a("- **音频**：100% 合成语音，不含真人录音、音乐或环境音效。使用 Microsoft Edge 在线神经语音（通过开源客户端 `edge-tts` 调用），英语英音（en-GB）音色：`en-GB-SoniaNeural`（女声）、`en-GB-RyanNeural`（男声）。")
    a("- **使用范围**：合成语音仅作为本项目的离线演示资产随包提供；Microsoft Edge-TTS 的语音输出受 Microsoft 适用条款约束，不等同于 ECDICT 的 MIT 许可。若将来用于商业再分发，请自行评估/替换为自建 TTS。")
    a("- **生成方式**：`scripts/data/generate_demo_audio.py`（本目录所有 MP3 / SRT / manifest / 本文件均可由该脚本重建；`--only KEY` 可只重建指定材料而不改写其它材料）。")
    a("- **稳定材料 ID**：`manifest.json` 每条记录带固定 `id`：renting `mat_4356474dbdaf637ab358f4d6`、campus `mat_ffe7830d12b2921f6ff3f5fe`、garden `mat_7a4e9c2b1d6f8035a1c4e9b7`。它们是固定引用，**不是**音频/SRT 内容哈希：重新合成后文件哈希改变仍沿用同一 ID，用于既有用户数据升级与跨设备同步、保留用户听写/复习历史并与旧版本兼容（数据迁移由后端处理）。")
    a("- **catalogVersion 与顺序**：`catalogVersion` 标识材料目录代际——`renting`/`campus` 为 `1`（初始内置材料），`garden` 为 `2`（v1.2 新增语料）；它不是音频内容版本号，用于后端判断目录版本/旧库升级。manifest 顺序固定为 **renting → campus → garden**，每条字段为 `id`、`catalogVersion`、`title`、`audioFile`、`srtFile`。")
    a("")
    a("## 2. 文件清单")
    a("")
    a("| 文件 | 大小 (bytes) | 时长 (s) | 格式 | 说明 |")
    a("| :--- | ---: | ---: | :--- | :--- |")
    for demo in DATASETS:
        r = reports[demo.key]
        au = r["audio"]
        a(f"| `{demo.audio_file}` | {au['bytes']:,} | {au['duration_s']:.3f} | MP3, 44.1 kHz mono, {au['bitrate_bps'] // 1000} kbps CBR, ID3v2.3 | {r['title']}（{len(demo.sentences)} 句，{len(set(r['voice_assignment']))} 种音色，catalogVersion {demo.catalog_version}） |")
        a(f"| `{demo.srt_file}` | {r['srt']['bytes']:,} | — | UTF-8 (无 BOM), LF | {r['srt']['entries']} 条字幕，起止见下表 |")
    a(f"| `manifest.json` | {(f'{manifest_bytes:,}' if manifest_bytes is not None else '—')} | — | UTF-8 JSON 数组 | 稳定 `id` + `catalogVersion` + 标题/顺序（`id` / `catalogVersion` / `title` / `audioFile` / `srtFile`） |")
    a("| `SOURCES.md` | — | — | Markdown | 本来源说明 |")
    a("")
    a("`manifest.json` 原样内容：")
    a("")
    a("```json")
    for line in json.dumps(manifest, ensure_ascii=False, indent=2).splitlines():
        a(line)
    a("```")
    a("")
    a("## 3. 语音与生成参数")
    a("")
    a("| 材料 | 音色分配（按句） | 语速 (Edge-TTS rate) | 语音引擎 | 编码 |")
    a("| :--- | :--- | :--- | :--- | :--- |")
    for demo in DATASETS:
        r = reports[demo.key]
        a(f"| {labels[demo.key]} | {_voice_description(demo)} | `{r['rate']}`（Edge-TTS 线上参数 `{r['edge_tts_rate']}`，默认/自然听力语速） | Edge-TTS（`edge-tts` {edge_tts_version}） | ffmpeg/libmp3lame, 44.1 kHz mono, 128 kbps CBR, ID3v2.3, Xing/LAME 无缝头 |")
    a("")
    a(f"- 工具链：`{ffmpeg_ver}`；`mutagen` {mutagen_version}（仅用于校验）；Python 3.12。")
    a("- **语速定位**：三套材料均按 Edge-TTS 默认语速合成（逻辑值 `0%`，Edge-TTS 7.4.3 线上参数 `+0%`——该库要求显式正负号，默认值即 `+0%`）——**1.0× 即自然英语听力语速**，不再为凑时长预先减速。IELTS-Lite 播放器支持 0.75×–2.0× 变速，需要更慢或更快时由播放器变速，本文件的 SRT 时间轴对应 1.0× 原速。旧版 55–100 s 总时长约束已按用户反馈取消，改为每套自然语速窗口（renting/campus 20–70 s；15 句短文 garden 40–120 s）+ 实测语速守卫（150–280 词/分钟），防止回归到刻意放慢的合成参数；`--rate` 覆盖也不允许低于 -10%。")
    a("- 实测语速（SRT 句跨度口径：词数 ÷ 各条 SRT 起止跨度之和）：" + "；".join(
        f"`{d.key}` {reports[d.key]['pace_audit']['speech_wpm']:.1f} 词/分钟（{reports[d.key]['pace_audit']['word_count']} 词）" for d in DATASETS
    ) + "。实际时长完全由合成结果逐句测量，不用字数估算。")
    a("")
    a("## 4. 时间轴与 SRT 对齐方法")
    a("")
    a(f"- 逐句合成 → ffmpeg 解码为 44.1 kHz 单声道 PCM → 仅裁掉首尾近静音（阈值 300/32768，约 -40 dBFS；保留 {TRIM_MARGIN_MS} ms 保护边距，并加 {FADE_MS} ms 淡入淡出，不裁掉语音）。")
    a(f"- 在 PCM 采样域拼成整段：开头静音 {LEAD_MS} ms → 第 1 句 → 句间静音 {GAP_MS} ms → 第 2 句 → … → 第 N 句 → 结尾静音 {TAIL_MS} ms（三套分别 N=8、8、15；三套的 lead/gap/tail 常量完全一致）。")
    a("- SRT 的每条 `start_ms/end_ms` 直接由该句在 PCM 时间轴上的起止采样点换算（四舍五入到 ms，误差 < 0.5 ms）；因此每套内部相邻 SRT 句间空隙精确为 650 ms，落在 0.5–0.7 s 内。")
    a("- SRT 由脚本按固定模板生成：UTF-8（无 BOM）、LF；序号从 1 连续（8 / 8 / 15 条）；时间格式 `HH:MM:SS,mmm`；正文与该句原文逐字相等（无说话人标签、无增删词、无标点改动）。")
    a("- 最终 MP3 经 ffmpeg 重新解码为 PCM，再用 10 ms 窗峰值阈值独立检测语音段，并与 SRT 起止比较；同时用 mutagen 解析 MP3 帧计算时长。下表为实测值：")
    a(f"- **句内停顿 vs 条目间隙**：Edge-TTS 会在逗号、句号处自然停顿。本次 0% 语速合成中检测到 ≥250 ms 的句内停顿：{describe_internal_pauses(reports)}。这些属于同一条 SRT 字幕（例如 `renting` 第 8 句本身包含两个句号），不是条目之间的空隙；相邻 SRT 条目之间严格只有 650 ms 静音。机器报告中 `active_regions_per_entry` 与 `detected_segments_ms` 记录了这些句内停顿的实测位置。")
    a("")
    a("| 材料 | catalogVersion | SRT 条数 | 首句开始 | 末句结束 | 音频总时长 (mutagen) | 实测语速 | 最大起始偏差 | 最大结束偏差 | 文件头 |")
    a("| :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | :--- |")
    for demo in DATASETS:
        r = reports[demo.key]
        au = r["audio"]
        al = r["alignment_audit"]
        a(f"| `{demo.key}` | {demo.catalog_version} | {r['srt']['entries']} | {ms_to_srt(r['srt']['first_start_ms'])} | {ms_to_srt(r['srt']['last_end_ms'])} | {au['duration_s']:.3f} s | {r['pace_audit']['speech_wpm']:.1f} WPM | {al['max_abs_start_deviation_ms']:.0f} ms | {al['max_abs_end_deviation_ms']:.0f} ms | {au['header']} (`{au['first_bytes_hex']}`) |")
    a("")
    a("逐句时间轴（单位 ms，SRT 原文见对应 `.srt`）：")
    a("")
    for demo in DATASETS:
        r = reports[demo.key]
        a(f"### {r['title']}（`{demo.key}`，`id={demo.id}`，`catalogVersion={demo.catalog_version}`）")
        a("")
        a("| # | 音色 | 语音时长 (开始→结束 ms) | SRT 起始 | SRT 结束 | 与下句空隙 (ms) |")
        a("| ---: | :--- | ---: | ---: | ---: | ---: |")
        gaps = r["srt"]["gaps_ms"]
        for i, (e, t) in enumerate(zip(r["srt"]["timestamps"], r["timing"]["sentences"])):
            gap = f"{gaps[i]}" if i < len(gaps) else "—"
            a(f"| {e['index']} | `{t['voice']}` | {t['speech_ms']:.1f} ms（{e['start_ms']} → {e['end_ms']}） | {e['start_srt']} | {e['end_srt']} | {gap} |")
        a("")
    a("## 5. 复现命令")
    a("")
    a("```powershell")
    a("# 1) 安装生成/校验依赖（本机可装到便携目录，脚本会自动加入 sys.path）")
    a(r"python -m pip install --target D:\Tools\ielts-toolchain\pydeps edge-tts imageio-ffmpeg mutagen")
    a("")
    a("# 2) v1.2 只新增第 3 套 garden：仅合成/编码 garden；--only 不会重写 renting/campus 的 MP3/SRT")
    a(r"python scripts\data\generate_demo_audio.py --only garden --work-dir D:\Tools\ielts-toolchain\tts-work\ielts-demo-garden-120 --force-synth --report scripts\data\demo_verification.json")
    a("")
    a("# 3) 全量重新生成三套（会重新合成/编码所有材料；仅当确实要重建全部时使用）")
    a(r"python scripts\data\generate_demo_audio.py --work-dir D:\Tools\ielts-toolchain\tts-work\ielts-demo-all-fresh --force-synth --report scripts\data\demo_verification.json")
    a("")
    a("# 4) 只做校验（不联网、不重编码；校验三套 MP3/SRT + manifest + catalogVersion）")
    a(r"python scripts\data\generate_demo_audio.py --verify-only")
    a("```")
    a("")
    a("- 脚本自动依次识别代理：`--proxy` 参数 → `HTTPS_PROXY/HTTP_PROXY` 环境变量 → 探测本机 `127.0.0.1:7897`（本工作站系统代理）→ 直连；也可显式 `--no-proxy`。")
    a(f"- 本次生成记录：{run_note or '见 scripts/data/demo_verification.json'} 网络路径：{proxy_note}。")
    a("- `--only` 行为：只对选中材料合成/编码并写其 MP3/SRT；未选材料只读校验，且对其 MP3/SRT 做生成前后 SHA-256 快照比对（必须一致），其逐句 timing 复用既有 `demo_verification.json`（并校验 SRT 时间戳一致）；manifest / SOURCES.md / demo_verification.json 始终按三套完整重写。不提供 `--work-dir` 时逐句 raw 放系统临时目录并自动清理；逐句 raw 文件名含数据集、句序、音色与 rate（本次 garden 为 `garden_01_en-GB-RyanNeural_p0pct.mp3` 等，`p0pct` = 0% 自然语速）。")
    a("- Edge-TTS 为在线服务，重新合成时口音/音色不变但具体语流可能略有变化，因此脚本每次都会重新测量并重写该套时间轴；若只需完全一致地复现已提交版本，保留/复用同批原始逐句 MP3 即可。")
    a("")
    a("## 6. 自检结论")
    a("")
    a(f"- {total_sentences}/{total_sentences} 条 SRT 文本与原文逐字相等（8 + 8 + 15）；各套序号从 1 连续递增，时间为标准 `HH:MM:SS,mmm`，严格递增，首尾均在音频时长内。")
    a("- 三套材料均为真实可解析的 MP3（ID3 头 + 有效 MPEG 帧，mutagen 可读出时长；ffmpeg 可完整解码），均为 Edge-TTS 自然语速（逻辑 `0%`，线上 `+0%`）重合成；时长均在各自自然语速窗口内（renting/campus 20–70 s，garden 40–120 s），体积均 > 100 KB。")
    a("- 语速守卫：" + "、".join(f"`{d.key}` 实测 {reports[d.key]['pace_audit']['speech_wpm']:.1f} WPM" for d in DATASETS) + f"，均在 {MIN_SPEECH_WPM:.0f}–{MAX_SPEECH_WPM:.0f} WPM 内；合成逻辑 rate 均为 `0%`（线上 `+0%`，1.0× = 自然听力语速，播放器可再变速 0.75×–2.0×）。")
    a("- 各套相邻 SRT 句间空隙均为 650 ms；最终 MP3 解码后的语音段与 SRT 最大偏差见上表（要求 ≤ 120 ms），条目间隙内解码峰值均为静音级。")
    a("- `manifest.json` 3 条均含后端约定的稳定 `id` 与 `catalogVersion`（renting 1 → campus 1 → garden 2，顺序固定）；`SOURCES.md`、`demo_verification.json` 与当前三套 MP3/SRT 一一对应。")
    a("- **v1.2 旧材料保护**：renting/campus 的 MP3/SRT 为既有文件，本次未重新合成/编码，字节与 SHA-256 与 task-6 交付完全一致（renting.mp3 `38c39e3e…`、campus.mp3 `3f122109…`）；仅新增 garden.* 并更新 manifest/SOURCES/校验。可用 `verify_assets_independent.py` 与 `demo_verification.json` 中的 `audio.sha256` / `srt.sha256` 复核。")
    a("- 详细机器可读证据见 `scripts/data/demo_verification.json`（本次生成报告）与脚本 `--verify-only` 的重跑结果。")
    a("")
    return "\n".join(lines)



# ---------------------------------------------------------------------------
# Entry points
# ---------------------------------------------------------------------------
async def async_main(args: argparse.Namespace) -> int:
    bootstrap_pydeps(args.pydeps)
    try:
        import edge_tts  # type: ignore
        import mutagen  # type: ignore
    except ImportError as exc:
        print(f"Missing Python dependency: {exc}. Install edge-tts, imageio-ffmpeg and mutagen (see module docstring).", file=sys.stderr)
        return 2

    edge_tts_version = getattr(edge_tts, "__version__", "unknown")
    if edge_tts_version == "unknown":
        try:
            from importlib.metadata import version
            edge_tts_version = version("edge-tts")
        except Exception:
            pass
    mutagen_version = getattr(mutagen, "version_string", "unknown")

    out_dir = Path(args.out_dir).resolve()
    out_dir.mkdir(parents=True, exist_ok=True)
    all_keys = [demo.key for demo in DATASETS]
    selected = list(dict.fromkeys(args.only)) if args.only else list(all_keys)
    selected_set = set(selected)

    if args.verify_only:
        results = {}
        for demo in DATASETS:
            validate_natural_rate(demo.rate)
            report = verify_dataset(demo, out_dir)
            results[demo.key] = report
            print(f"[verify] {demo.key} ({demo.id}): OK — {report['audio']['duration_s']:.3f}s, {report['audio']['bytes']:,} bytes, {report['srt']['entries']} SRT entries, "
                  f"{report['pace_audit']['speech_wpm']:.1f} WPM ({demo.rate} rate), "
                  f"max deviations start/end {report['alignment_audit']['max_abs_start_deviation_ms']:.0f}/{report['alignment_audit']['max_abs_end_deviation_ms']:.0f} ms")
        verify_manifest(out_dir)
        print("[verify] manifest.json: OK")
        return 0

    ffmpeg = resolve_ffmpeg(args.ffmpeg)
    global _FFMPEG_CACHE
    _FFMPEG_CACHE = ffmpeg
    ffmpeg_ver = ffmpeg_version(ffmpeg)
    proxy = resolve_proxy(args.proxy, args.no_proxy)
    proxy_note = (f"代理 `{proxy}`（本机默认代理自动探测）" if proxy == DEFAULT_LOCAL_PROXY
                  else (f"显式代理 `{proxy}`" if proxy else "直连（未使用代理）"))
    effective_rates = {demo.key: (args.rate if args.rate is not None else demo.rate) for demo in DATASETS}
    for key, rate in effective_rates.items():
        pct = validate_natural_rate(rate)
        print(f"rate[{key}] = {rate} ({pct:+.1f}% vs Edge-TTS default; natural-pace guard OK)")
    print(f"ffmpeg: {ffmpeg}\n  {ffmpeg_ver}")
    print(f"edge-tts {edge_tts_version}, mutagen {mutagen_version}")
    print(f"proxy: {proxy or '(direct)'}")
    print(f"out dir: {out_dir}")

    temp_ctx = None
    if args.work_dir:
        work_dir = Path(args.work_dir).resolve()
        work_dir.mkdir(parents=True, exist_ok=True)
    else:
        temp_ctx = tempfile.TemporaryDirectory(prefix="ielts_demo_tts_")
        work_dir = Path(temp_ctx.name)

    # Make sure edge-tts' aiohttp session also sees the proxy via env (some
    # versions only honour trust_env); explicit proxy is passed as well.
    if proxy:
        os.environ.setdefault("HTTPS_PROXY", proxy)
        os.environ.setdefault("HTTP_PROXY", proxy)

    # --only: snapshot every non-selected deliverable so we can prove it was not
    # rewritten, and load the previous report for its per-sentence timing.
    unselected = [demo for demo in DATASETS if demo.key not in selected_set]
    snapshot_before: dict[str, str] = {}
    previous: dict | None = None
    if unselected:
        prev_path = Path(args.previous_report).expanduser()
        if not prev_path.is_absolute():
            prev_path = (REPO_ROOT / prev_path).resolve()
        if not prev_path.is_file():
            raise ValueError(f"--only needs a previous report for unselected materials, but {prev_path} does not exist; run a full build first")
        previous = json.loads(prev_path.read_text(encoding="utf-8"))
        for demo in unselected:
            for fname in (demo.audio_file, demo.srt_file):
                p = out_dir / fname
                if not p.is_file():
                    raise ValueError(f"--only: existing deliverable is missing: {p}")
                snapshot_before[fname] = hashlib.sha256(p.read_bytes()).hexdigest()
        print(f"--only {selected}: preserving {len(unselected)} unselected material(s); will verify {len(snapshot_before)} existing file SHA-256 snapshots")

    try:
        reports: dict[str, dict] = {}
        for demo in DATASETS:
            if demo.key in selected_set:
                report = await build_dataset(
                    demo, out_dir, work_dir, ffmpeg, proxy, args.attempts,
                    force=args.force_synth, rate=effective_rates[demo.key],
                )
                report["generation_mode"] = "synthesized_and_encoded"
            else:
                report = verify_dataset(demo, out_dir)
                report = merge_existing_report(report, demo, previous)
            reports[demo.key] = report
    finally:
        if temp_ctx is not None:
            temp_ctx.cleanup()

    # Hard guard: no unselected deliverable byte may have changed during --only.
    for fname, before_hash in snapshot_before.items():
        after_hash = hashlib.sha256((out_dir / fname).read_bytes()).hexdigest()
        if after_hash != before_hash:
            raise AssertionError(f"--only guard FAILED: existing file was modified: {fname} ({before_hash} -> {after_hash})")
    if snapshot_before:
        print(f"--only guard OK: {len(snapshot_before)} existing file(s) byte-identical: {', '.join(sorted(snapshot_before))}")

    if unselected:
        sel_txt = "、".join(f"`{k}`" for k in selected)
        unsel_txt = "、".join(f"`{d.key}`" for d in unselected)
        mode_txt = "`--force-synth` 强制忽略缓存重新联网调用 Edge-TTS" if args.force_synth else "允许复用 work-dir 中同成本句缓存"
        run_note = (
            f"仅重合成/编码 {sel_txt}（work-dir `{work_dir.name}`，{mode_txt}；Edge-TTS 在线合成，未使用离线 atempo 加速）；"
            f"{unsel_txt} 的 MP3/SRT 未被重写或重合成，生成前后 SHA-256 快照一致（{len(snapshot_before)} 个文件），其逐句 timing 复用既有 `demo_verification.json`。"
        )
    else:
        mode_txt = "`--force-synth` 强制忽略缓存重新联网调用 Edge-TTS" if args.force_synth else "允许复用 work-dir 缓存"
        run_note = f"全量重合成/编码三套材料（work-dir `{work_dir.name}`，{mode_txt}）。"

    manifest = write_manifest(out_dir)
    print(f"\nmanifest.json: {len(manifest)} entries written")

    # verify manifest against files/datasets
    verify_manifest(out_dir)

    # Formula for runtime duration (also used in the report).
    manifest_bytes = (out_dir / "manifest.json").stat().st_size
    sources = render_sources_md(reports, edge_tts_version, ffmpeg_ver, mutagen_version, proxy_note,
                                manifest_bytes=manifest_bytes, manifest=manifest, run_note=run_note)
    (out_dir / "SOURCES.md").write_text(sources, encoding="utf-8", newline="\n")
    print(f"SOURCES.md written ({len(sources)} chars)")

    if args.report:
        report_path = Path(args.report)
        if not report_path.is_absolute():
            report_path = (REPO_ROOT / report_path).resolve()
        report_path.parent.mkdir(parents=True, exist_ok=True)
        payload = {
            "tool": "scripts/data/generate_demo_audio.py",
            "python": sys.version.split()[0],
            "edge_tts_version": edge_tts_version,
            "mutagen_version": mutagen_version,
            "ffmpeg_version": ffmpeg_ver,
            "proxy_used": proxy,
            "only": selected,
            "force_synth": bool(args.force_synth),
            "work_dir": str(work_dir),
            "existing_untouched_verified": sorted(snapshot_before),
            "existing_untouched_sha256": snapshot_before,
            "timeline_constants_ms": {"lead": LEAD_MS, "gap": GAP_MS, "tail": TAIL_MS},
            "datasets": reports,
            "manifest": manifest,
        }
        report_path.write_text(json.dumps(payload, ensure_ascii=False, indent=2) + "\n", encoding="utf-8", newline="\n")
        print(f"report written: {report_path}")

    print("\nALL DEMO ASSETS GENERATED AND VERIFIED")
    return 0


def verify_manifest(out_dir: Path) -> list[dict]:
    manifest_path = out_dir / "manifest.json"
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    expected = [
        {
            "id": demo.id,
            "catalogVersion": demo.catalog_version,
            "title": demo.title,
            "audioFile": demo.audio_file,
            "srtFile": demo.srt_file,
        }
        for demo in DATASETS
    ]
    if manifest != expected:
        raise AssertionError(f"manifest.json does not match expected schema/content: {manifest!r}")
    if [item["id"] for item in manifest] != [RENTING_ID, CAMPUS_ID, GARDEN_ID]:
        raise AssertionError(f"manifest stable ids drifted: {[item.get('id') for item in manifest]!r}")
    if [item["catalogVersion"] for item in manifest] != [1, 1, 2]:
        raise AssertionError(f"manifest catalogVersion must be [1, 1, 2] (renting, campus, garden): {[item.get('catalogVersion') for item in manifest]!r}")
    if [item["title"] for item in manifest] != [demo.title for demo in DATASETS]:
        raise AssertionError("manifest titles drifted")
    if [item["audioFile"] for item in manifest] != ["renting.mp3", "campus.mp3", "garden.mp3"]:
        raise AssertionError("manifest audioFile order drifted")
    if [item["srtFile"] for item in manifest] != ["renting.srt", "campus.srt", "garden.srt"]:
        raise AssertionError("manifest srtFile order drifted")
    for item in manifest:
        if set(item) != {"id", "catalogVersion", "title", "audioFile", "srtFile"}:
            raise AssertionError(f"manifest entry has unexpected fields: {sorted(item)}")
        if not isinstance(item["catalogVersion"], int) or isinstance(item["catalogVersion"], bool):
            raise AssertionError(f"catalogVersion must be an integer: {item['catalogVersion']!r}")
        if not re.fullmatch(r"mat_[0-9a-f]{24}", item["id"]):
            raise AssertionError(f"malformed stable material id: {item['id']!r}")
    for item in manifest:
        for field in ("audioFile", "srtFile"):
            p = out_dir / item[field]
            if not p.is_file() or p.stat().st_size == 0:
                raise AssertionError(f"manifest references missing/empty file: {p}")
    return manifest


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Generate/verify IELTS-Lite demo audio, SRT, manifest and SOURCES.md.")
    parser.add_argument("--out-dir", default=str(DEFAULT_OUT_DIR), help=f"Deliverable directory (default: {DEFAULT_OUT_DIR}).")
    parser.add_argument("--work-dir", help="Keep raw per-sentence MP3s and intermediate WAVs here (also reused as synthesis cache). Default: temp dir.")
    parser.add_argument("--pydeps", help=f"Directory containing edge-tts/imageio-ffmpeg/mutagen (default fallback: {DEFAULT_PYDEPS}).")
    parser.add_argument("--ffmpeg", help="Path to ffmpeg executable (default: FFMPEG_BIN, imageio-ffmpeg binary, PATH).")
    parser.add_argument("--proxy", help="HTTP proxy URL for Edge-TTS (default: env HTTPS_PROXY/HTTP_PROXY, then probe 127.0.0.1:7897).")
    parser.add_argument("--no-proxy", action="store_true", help="Do not use any proxy for Edge-TTS.")
    parser.add_argument("--attempts", type=int, default=5, help="Synthesis attempts per sentence (default 5).")
    parser.add_argument("--only", nargs="+", choices=[demo.key for demo in DATASETS], metavar="KEY",
                        help="Only synthesize/encode the listed material(s), e.g. '--only garden'. Non-selected materials are verified read-only with a SHA-256 untouched guard and their timing is reused from the previous report; manifest/SOURCES/report are still rewritten for all three materials.")
    parser.add_argument("--previous-report", default=str(REPO_ROOT / "scripts" / "data" / "demo_verification.json"),
                        help="Complete report used for --only timing reuse of non-selected materials (default: scripts/data/demo_verification.json).")
    parser.add_argument("--force-synth", action="store_true", help="Ignore cached raw sentence MP3s in --work-dir and call Edge-TTS again (use with a fresh --work-dir when changing rate or adding a material).")
    parser.add_argument("--rate", help="Override Edge-TTS rate for all selected materials; default is natural '0%%'. Natural-pace guard allows only -10%%..+30%%.")
    parser.add_argument("--report", help="Write a machine-readable JSON verification report to this path.")
    parser.add_argument("--verify-only", action="store_true", help="Do not synthesize/encode; only verify existing deliverables and manifest in --out-dir.")
    args = parser.parse_args(argv)
    try:
        return asyncio.run(async_main(args))
    except ValueError as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 2
    except KeyboardInterrupt:
        print("\nInterrupted.", file=sys.stderr)
        return 130


if __name__ == "__main__":
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8")
    if hasattr(sys.stderr, "reconfigure"):
        sys.stderr.reconfigure(encoding="utf-8")
    raise SystemExit(main())
