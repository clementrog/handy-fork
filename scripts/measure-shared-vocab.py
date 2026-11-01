#!/usr/bin/env python3
"""Private corpus driver. Print aggregates only. See the external measurement report.

prepare freezes an audio-content split before any rule selection. freeze reads
only train outputs from the earlier m1 baseline and keeps approved seed rules
with aligned positive train evidence and no unsupported train applications.
score compares all three arms on fixed labels, with no rule selection.
Real text and per-clip results go only inside --scratch (mode 0700).
"""

import argparse
import ast
import collections
import hashlib
import json
import os
from pathlib import Path
import re
import statistics
import shutil
import unicodedata
import wave
from difflib import SequenceMatcher

SEED = "shared-vocab-v1-2026-11-01"


def read(path):
    return json.loads(Path(path).read_text())


def save(path, value):
    # All callers use the checked scratch directory, except the explicitly
    # requested seed-data update in freeze. Never serialize text to stdout.
    with open(path, "w", opener=lambda p, flags: os.open(p, flags, 0o600)) as f:
        json.dump(value, f, ensure_ascii=False, indent=2)
        f.write("\n")


def load_rows(path):
    return [json.loads(line) for line in Path(path).read_text().splitlines() if line]


def token_rows(text):
    return [(m.group(), m.start(), m.end()) for m in re.finditer(r"[^\W_]+(?:['’ʼ][^\W_]+)*", text)]


def normalize(word):
    return "".join(c for c in unicodedata.normalize("NFKD", word.casefold()) if not unicodedata.combining(c)).replace("’", "'").replace("ʼ", "'")


def tokens(text):
    return [normalize(t[0]) for t in token_rows(text)]


def pattern(term):
    return re.compile(r"(?<![\w-])" + re.escape(term).replace("'", "['’ʼ]") + r"(?![\w-])", re.I)


def exact(text, term):
    return bool(pattern(term).search(text))


def distance(a, b):
    if len(a) < len(b):
        a, b = b, a
    prev = list(range(len(b) + 1))
    for i, x in enumerate(a, 1):
        cur = [i]
        for j, y in enumerate(b, 1):
            cur.append(min(prev[j] + 1, cur[-1] + 1, prev[j - 1] + (x != y)))
        prev = cur
    return prev[-1]


def mapped_span(source, target, start, end):
    """Map a character span in source to token indices in target.

    Equal blocks give exact anchors. Changed blocks give a bounded uncertain
    span. Insertions have no evidence and return None.
    """
    src, dst = token_rows(source), token_rows(target)
    indices = [i for i, (_, a, b) in enumerate(src) if a < end and b > start]
    if not indices:
        return None
    lo, hi = min(indices), max(indices) + 1
    mapped = []
    for tag, a, b, c, d in SequenceMatcher(None, tokens(source), tokens(target), autojunk=False).get_opcodes():
        if a >= hi or b <= lo:
            continue
        if tag == "equal":
            mapped.extend(range(c + max(lo, a) - a, c + min(hi, b) - a))
        else:
            mapped.extend(range(c, d))
    if not mapped or max(mapped) - min(mapped) + 1 > hi - lo + 4:
        return None
    return min(mapped), max(mapped) + 1, dst


def aligned_support(reference, hypothesis, start, end, canonical):
    span = mapped_span(hypothesis, reference, start, end)
    if span is None:
        return False
    lo, hi, rows = span
    return exact(reference[rows[lo][1]:rows[hi - 1][2]], canonical)


def correction_spans(text, rules, language):
    """Audit original spans with the production Unicode/apostrophe boundaries."""
    apostrophes = "'’ʼ"

    def word(char):
        return char == "_" or unicodedata.category(char)[0] in "LMN"

    def left(start):
        if not start:
            return True
        c = text[start - 1]
        if word(c):
            return False
        if c in apostrophes:
            i = start - 2
            while i >= 0 and word(text[i]):
                i -= 1
            prefix = text[i + 1:start - 1].lower()
            return prefix in ("", "l", "d", "j", "t", "m", "s", "n", "c", "qu")
        return True

    def right(end):
        if end == len(text):
            return True
        c = text[end]
        if word(c):
            return False
        if c in apostrophes:
            i = end + 1
            while i < len(text) and word(text[i]):
                i += 1
            return text[end + 1:i].lower() in ("", "s")
        return True

    found = []
    for index, rule in enumerate(rules):
        if language not in rule["languages"]:
            continue
        expr = "['’ʼ]".join(re.escape(s) for s in re.split("['’ʼ]", rule["heard"]))
        for match in re.finditer(expr, text, re.I):
            if left(match.start()) and right(match.end()):
                found.append((match.start(), match.end(), index, rule["replacement"]))
    cursor, result = 0, []
    for start, end, index, replacement in sorted(found, key=lambda m: (m[0], -(m[1] - m[0]), m[2])):
        if start >= cursor:
            result.append((start, end, replacement))
            cursor = end
    return result


def baseline_policy(m1):
    # Reuse the old scorer's common-word exclusions without copying real names
    # into this repository. Parse constants only, never execute that script.
    tree = ast.parse((m1 / "score.py").read_text())
    common = set()
    for node in tree.body:
        if not isinstance(node, ast.Assign):
            continue
        name = getattr(node.targets[0], "id", "")
        if name == "COMMON":
            common.update(ast.literal_eval(node.value))
        if name == "DISTINCT":
            for child in ast.walk(node.value):
                if isinstance(child, ast.Compare):
                    common.update(c.value for c in child.comparators if isinstance(c, ast.Constant) and isinstance(c.value, str))
    return {s.casefold() for s in common}


def prepare(args):
    p = args.scratch
    manifest = p / "manifest.json"
    if manifest.exists():
        data = read(manifest)
        if data["seed"] != SEED:
            raise ValueError("split already exists with a different seed")
    else:
        rows = []
        for lang in ("fr", "en"):
            for wav in sorted((args.corpus / lang).glob("*.wav")):
                with wave.open(str(wav)) as f:
                    digest = hashlib.sha256(f.readframes(f.getnframes())).hexdigest()
                split = "test" if int(hashlib.sha256((SEED + ":" + digest).encode()).hexdigest()[:16], 16) % 3 == 0 else "train"
                rows.append(dict(file=str(wav), lang=lang, audio_sha256=digest, split=split))
        data = dict(seed=SEED, rule="sha256(seed + colon + sha256(PCM frames)) first 16 hex digits modulo 3: zero test, else train", rows=rows)
        save(manifest, data)
    settings = read(args.settings)["settings"]
    for name, value in (("manual", settings["custom_words"]), ("excluded", settings.get("vocabulary_exclusions", []))):
        path = p / (name + ".json")
        if path.exists() and read(path) != value:
            raise ValueError("manual vocabulary changed after freeze")
        save(path, value)
    home = p / "home/Library/Application Support/Onadit/context/v1"
    home.mkdir(mode=0o700, parents=True, exist_ok=True)
    link = home / "handy-vocabulary.json"
    if not link.exists():
        link.symlink_to(p / "export/handy-vocabulary.json")
    print(json.dumps(dict(split=dict(collections.Counter(r["lang"] + "_" + r["split"] for r in data["rows"])), duplicates=len(data["rows"]) - len({r["audio_sha256"] for r in data["rows"]}))))


def freeze(args):
    p = args.scratch
    if (p / "selection.json").exists():
        raise ValueError("selection already frozen")
    if read(p / "manual.json") != read(args.baseline_dir / "data/custom_words.json"):
        raise ValueError("prior baseline used a different manual vocabulary")
    manifest = read(p / "manifest.json")
    train = {(r["lang"], Path(r["file"]).name) for r in manifest["rows"] if r["split"] == "train"}
    seed_rules = read(args.rules)
    selected, evidence, observed = [], [], []
    for lang in ("fr", "en"):
        for row in load_rows(args.baseline_dir / f"out/whisper_{lang}.jsonl"):
            key = (lang, Path(row["file"]).name)
            if key not in train:
                continue
            side = read(args.corpus / lang / (key[1][:-4] + ".json"))
            reference = side.get("transcript_processed") or side.get("transcript_raw") or ""
            observed.append((lang, row["text"], reference))
    for index, rule in enumerate(seed_rules):
        counts = collections.defaultdict(collections.Counter)
        for lang, text, reference in observed:
            if lang not in rule["languages"]:
                continue
            for match in pattern(rule["heard"]).finditer(text):
                support = aligned_support(reference, text, match.start(), match.end(), rule["replacement"])
                counts[lang]["support" if support else "unsupported"] += 1
        languages = [lang for lang in rule["languages"] if counts[lang]["support"] and not counts[lang]["unsupported"]]
        if languages:
            selected.append({**rule, "languages": languages})
        evidence.append(dict(index=index, counts=dict(counts), selected_languages=languages))
    save(p / "selection.json", dict(seed=SEED, policy="Only pre-approved seed pairs, train aligned support >= 1 and unsupported == 0 per language. No test observations. No novel pairs auto-approved.", source_rules=seed_rules, evidence=evidence, selected=selected))
    save(p / "rules-selected.json", selected)
    if args.update_rules:
        save(args.rules, selected)
    print(json.dumps(dict(train_clips=len(train), input_rules=len(seed_rules), selected_rules=len(selected), selected_language_scopes=sum(len(r["languages"]) for r in selected), train_support=sum(c["support"] for e in evidence for c in e["counts"].values()), unsupported_train=sum(c["unsupported"] for e in evidence for c in e["counts"].values()))))


def position_span(reference, start, end, baseline):
    """Conservative position estimate from aligned segment timestamps.

    A span crossing 30 s, deleted without anchors, or lacking a timed segment
    stays unknown. Never infer position from a fraction of the clip duration.
    """
    span = mapped_span(reference, baseline["text"], start, end)
    if span is None:
        return "unknown"
    lo, hi, rows = span
    start, end = rows[lo][1], rows[hi - 1][2]
    segments, offset = [], 0
    full_tokens = tokens(baseline["text"])
    for segment in baseline["segments"]:
        part = tokens(segment["text"])
        at = next((i for i in range(offset, len(full_tokens) - len(part) + 1) if full_tokens[i:i + len(part)] == part), None) if part else None
        if at is None:
            continue
        stop = at + len(part)
        if rows[at][1] < end and rows[stop - 1][2] > start:
            segments.append(segment)
        offset = stop
    if not segments:
        return "unknown"
    earliest = min(s["start_ms"] for s in segments)
    latest = max(s["end_ms"] for s in segments)
    if earliest >= 30000:
        return "later"
    if latest <= 30000:
        return "first"
    return "unknown"


def position(reference, term, baseline):
    hit = pattern(term).search(reference)
    return position_span(reference, hit.start(), hit.end(), baseline) if hit else "unknown"


def score(args):
    p = args.scratch
    baseline = {r["file"]: r for r in load_rows(p / "rows-baseline.jsonl")}
    shared = {r["file"]: r for r in load_rows(p / "rows-shared.jsonl")}
    manifest = read(p / "manifest.json")["rows"]
    if set(baseline) != set(shared) or len(baseline) != len(manifest):
        raise ValueError("incomplete replay")
    excluded = baseline_policy(args.baseline_dir)
    words = read(p / "manual.json") + [e["canonical"] for e in read(p / "export/handy-vocabulary.json")["entries"]]
    words = list({w.casefold(): w for w in words if w.casefold() not in excluded}.values())
    legacy = collections.defaultdict(set)
    for r in load_rows(args.baseline_dir / "out/term_rows.jsonl"):
        if r["spoken"]:
            legacy[(r["lang"], r["clip"])].add(r["term"].casefold())
    rules = read(p / "rules-selected.json")
    summary, private_rows = {}, []
    for split in ("train", "test", "all"):
        summary[split] = {}
        for lang in ("fr", "en"):
            rows = [r for r in manifest if r["lang"] == lang and (split == "all" or r["split"] == split)]
            totals = collections.Counter(clips=len(rows))
            timing = collections.defaultdict(list)
            windows = {arm: {w: collections.Counter(opportunities=0, misses=0) for w in ("first", "later", "unknown")} for arm in ("baseline", "shared", "corrected")}
            occurrences = {arm: {w: collections.Counter(opportunities=0, misses=0) for w in ("first", "later", "unknown")} for arm in ("baseline", "shared", "corrected")}
            for row in rows:
                file = row["file"]
                b, s = baseline[file], shared[file]
                side = read(Path(file).with_suffix(".json"))
                ref = side.get("transcript_processed") or side.get("transcript_raw") or ""
                stored = (side.get("transcript_raw") or "") + "\n" + (side.get("transcript_processed") or "")
                texts = dict(baseline=b["text"], shared=s["text"], corrected=s["corrected"])
                ref_tokens = tokens(ref)
                totals["empty_reference_clips"] += not ref_tokens
                totals["reference_words"] += len(ref_tokens)
                for arm, text in texts.items():
                    totals[arm + "_reference_edits"] += distance(ref_tokens, tokens(text))
                totals["shared_baseline_edits"] += distance(tokens(b["text"]), tokens(s["text"]))
                totals["corrected_baseline_edits"] += distance(tokens(b["text"]), tokens(s["corrected"]))
                totals["baseline_words"] += len(tokens(b["text"]))
                totals["correction_changed_clips"] += s["text"] != s["corrected"]
                spans = correction_spans(s["text"], rules, s["language"])
                reconstructed, cursor = [], 0
                for start, end, replacement in spans:
                    reconstructed.extend((s["text"][cursor:start], replacement))
                    cursor = end
                    if s["text"][start:end] != replacement:
                        totals["correction_applications"] += 1
                        supported = aligned_support(ref, s["text"], start, end, replacement)
                        totals["supported_corrections" if supported else "unsupported_corrections"] += 1
                reconstructed.append(s["text"][cursor:])
                if "".join(reconstructed) != s["corrected"]:
                    raise ValueError("correction audit does not reproduce production output")
                positives = []
                for term in words:
                    present = exact(stored, term) or term.casefold() in legacy[(lang, Path(file).name)]
                    hits = {arm: exact(text, term) for arm, text in texts.items()}
                    if present:
                        totals["term_clips"] += 1
                        pos = position(ref, term, b)
                        positives.append(term)
                        for arm, hit in hits.items():
                            totals[arm + "_name_hits"] += hit
                            windows[arm][pos]["opportunities"] += 1
                            windows[arm][pos]["misses"] += not hit
                        matches = list(pattern(term).finditer(ref))
                        totals["unlocatable_term_clips"] += not matches
                        for match in matches:
                            pos = position_span(ref, match.start(), match.end(), b)
                            for arm, text in texts.items():
                                hit = aligned_support(text, ref, match.start(), match.end(), term)
                                occurrences[arm][pos]["opportunities"] += 1
                                occurrences[arm][pos]["misses"] += not hit
                    else:
                        for arm, hit in hits.items():
                            totals[arm + "_unsupported_name_insertions"] += hit
                for arm, r in (("baseline", b), ("shared", s)):
                    for metric in ("recording_start_us", "prompt_us", "ms", "prompt_tokens"):
                        timing[arm + "_" + metric].append(r[metric])
                private_rows.append(dict(file=file, split=split, lang=lang, positive_terms=positives))
            times = {}
            for name, values in timing.items():
                values = sorted(v for v in values if v is not None)
                times[name] = dict(median=round(statistics.median(values), 3), p95=round(values[min(len(values) - 1, int(len(values) * .95))], 3), maximum=round(max(values), 3))
            summary[split][lang] = dict(totals=totals, timings=times, windows=windows, occurrence_windows=occurrences)
    # Freeze this decision rule before viewing counts: late clustering requires
    # both more late misses and a higher late miss rate than in the first window.
    trigger = {}
    for lang in ("fr", "en"):
        w = summary["all"][lang]["occurrence_windows"]["shared"]
        a, b = w["first"], w["later"]
        trigger[lang] = bool(a["opportunities"] and b["opportunities"] and b["misses"] > a["misses"] and b["misses"] * a["opportunities"] > a["misses"] * b["opportunities"])
    summary["late_cluster_trigger"] = trigger
    summary["cohort"] = dict(distinctive_terms=len(words), selected_rules=len(rules), manifest_clips=len(manifest))
    save(p / "score-private-rows.json", private_rows)
    save(p / "summary.json", summary)
    print(json.dumps(summary, indent=2))


def setup_all_segments(args):
    """Create a standalone harness with a private two-field binding override.

    No app dependency, Cargo config, registry source or app lockfile is changed.
    Only languages meeting the predeclared late-cluster rule are replayed.
    """
    p = args.scratch
    triggers = read(p / "summary.json")["late_cluster_trigger"]
    languages = {lang for lang, triggered in triggers.items() if triggered}
    if not languages:
        raise ValueError("no late clustering, experiment is not warranted")
    root = Path(__file__).resolve().parents[1]
    destination = p / "all-segments"
    destination.mkdir(mode=0o700)
    source = args.crate_source.resolve(strict=True)
    if read_toml_version(source / "Cargo.toml") != "0.2.0":
        raise ValueError("experiment requires the measured 0.2.0 binding")
    vendor = destination / "binding"
    shutil.copytree(source, vendor)
    family = vendor / "src/family.rs"
    original = family.read_text()
    anchor = "                Ok(RunExtRaw::Whisper {"
    if original.count(anchor) != 1:
        raise ValueError("binding layout changed")
    family.write_text(original.replace(anchor, "                ext.prompt_condition = sys::transcribe_whisper_prompt_condition::TRANSCRIBE_WHISPER_PROMPT_ALL_SEGMENTS;\n                ext.condition_on_prev_tokens = true;\n" + anchor))
    harness = destination / "harness"
    harness.mkdir(mode=0o700)
    example = (root / "src-tauri/examples/shared_vocab_compare.rs").read_text()
    module = json.dumps(str(root / "src-tauri/src/vocabulary/mod.rs"))
    (harness / "main.rs").write_text(example.replace('"../src/vocabulary/mod.rs"', module))
    (harness / "Cargo.toml").write_text('[package]\nname = "shared-vocab-all-segments"\nversion = "0.0.0"\nedition = "2021"\n[[bin]]\nname = "shared-vocab-all-segments"\npath = "main.rs"\n[dependencies]\nhound = "3.5.1"\nserde = { version = "1", features = ["derive"] }\nserde_json = "1"\nregex = "1"\nreqwest = { version = "0.12", default-features = false }\ntranscribe-cpp = { path = "../binding", default-features = false, features = ["metal"] }\n')
    shutil.copyfile(root / "src-tauri/Cargo.lock", harness / "Cargo.lock")
    manifest = read(p / "manifest.json")
    manifest["rows"] = [r for r in manifest["rows"] if r["lang"] in languages]
    save(destination / "manifest.json", manifest)
    for file in ("manual.json", "excluded.json", "rules-selected.json", "selection.json"):
        shutil.copyfile(p / file, destination / file)
    shutil.copytree(p / "export", destination / "export")
    home = destination / "home/Library/Application Support/Onadit/context/v1"
    home.mkdir(mode=0o700, parents=True)
    (home / "handy-vocabulary.json").symlink_to(destination / "export/handy-vocabulary.json")
    rows = [r for r in load_rows(p / "rows-shared.jsonl") if r["lang"] in languages]
    with (destination / "rows-baseline.jsonl").open("w") as file:
        for row in rows:
            file.write(json.dumps(row, ensure_ascii=False) + "\n")
    print(json.dumps(dict(experiment_clips=len(rows), binding_fields_overridden=2)))


def read_toml_version(path):
    import tomllib
    return tomllib.loads(path.read_text())["package"]["version"]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("prepare", "freeze", "score", "setup-all-segments"))
    parser.add_argument("--scratch", type=Path, required=True)
    parser.add_argument("--corpus", type=Path, required=True)
    parser.add_argument("--baseline-dir", type=Path, required=True)
    parser.add_argument("--settings", type=Path)
    parser.add_argument("--rules", type=Path)
    parser.add_argument("--update-rules", action="store_true")
    parser.add_argument("--crate-source", type=Path)
    args = parser.parse_args()
    args.scratch = args.scratch.resolve(strict=True)
    if args.scratch.stat().st_mode & 0o077:
        parser.error("scratch must have mode 0700")
    try:
        globals()[args.action.replace("-", "_")](args)
    except Exception:
        # JSON/schema/path errors can include private values. Keep them local.
        print('{"failed":true}')
        raise SystemExit(1) from None


if __name__ == "__main__":
    main()
