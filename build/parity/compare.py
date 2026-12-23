#!/usr/bin/env python3
"""Runs every rule alone on both engines and gives it one status.

Usage: compare.py <es|en> <LanguageTool dir> <join.py output> [--probes FILE] [--limit N] [--failing]

Writes build/parity/results-<lang>.tsv (one line per LanguageTool rule) and
target/parity/raw-<lang>.jsonl (both outputs per sentence). Nothing is written
if either engine fails.
"""
import argparse
import bisect
import collections
import json
import os
import subprocess
import sys
from pathlib import Path

import lt_cache

ROOT = Path(__file__).resolve().parents[2]

LT_LANG = {"es": "es", "en": "en-US"}
# worst first: a rule takes the first status any of its sentences has
PRECEDENCE = ["missed", "false positive", "differs", "match"]


def offset_tables(text):
    """For each code point of `text`, plus the end: its UTF-8 byte offset and its UTF-16 offset."""
    bytes_, utf16 = [0], [0]
    for ch in text:
        bytes_.append(bytes_[-1] + len(ch.encode("utf-8")))
        utf16.append(utf16[-1] + (2 if ord(ch) > 0xFFFF else 1))
    return bytes_, utf16


def run(command, lines, env=None):
    """One reply line per request line, or an error."""
    result = subprocess.run(
        command,
        input="".join(line + "\n" for line in lines),
        capture_output=True,
        text=True,
        encoding="utf-8",
        env=env,
        timeout=6 * 3600,
    )
    replies = result.stdout.splitlines()
    if result.returncode != 0 or len(replies) != len(lines):
        raise RuntimeError(
            f"{command[0]} exited {result.returncode} with {len(replies)} of {len(lines)} replies:\n"
            + result.stderr[-2000:]
        )
    return [json.loads(reply) for reply in replies]


def hits(raw):
    """Comparable form: sorted unique (from, to, replacements)."""
    return sorted({(a, b, tuple(r)) for a, b, r in raw})


def to_utf16(text, byte_hits):
    byte_offsets, u16_offsets = offset_tables(text)
    return [
        (u16_offsets[bisect.bisect_left(byte_offsets, a)], u16_offsets[bisect.bisect_left(byte_offsets, b)], r)
        for a, b, r in byte_hits
    ]


def outcome(lt, ours):
    if lt == ours:
        return "match" if lt else None  # neither flags it: says nothing about parity
    if not ours:
        return "missed"
    if not lt:
        return "false positive"
    return "differs"


def status(rule, outcomes):
    if not rule["ours"]:
        return "not loaded", rule["reason"]
    if not outcomes:
        return "not testable", "no example or probe sentence"
    for name in PRECEDENCE:
        if name in outcomes:
            return name, ""
    return "not testable", "LanguageTool flags none of its sentences"


def sentences(rule, probes):
    texts = [e["text"] for e in rule["incorrect"]] + rule["correct"] + probes.get(rule["id"], [])
    # both engines read one sentence per line
    return list(dict.fromkeys(t.replace("\r", " ").replace("\n", " ").replace("\t", " ") for t in texts if t.strip()))


def read_probes(path):
    """<LanguageTool rule id><TAB><sentence>; lines starting with # are comments."""
    probes = collections.defaultdict(list)
    if path and Path(path).exists():
        for line in Path(path).read_text(encoding="utf-8").splitlines():
            if line.strip() and not line.startswith("#"):
                rule_id, text = line.split("\t", 1)
                probes[rule_id].append(text)
    return probes


def compare(rules, probes, lt_check, our_check):
    """lt_check([(lt_id, text)]) and our_check([(our_id, text)]) return hit lists."""
    lt_requests, our_requests = [], []
    for rule in rules:
        if rule["ours"]:
            for text in sentences(rule, probes):
                lt_requests.append((rule["id"], text))
                our_requests += [(our_id, text) for our_id in rule["ours"]]
    lt = dict(zip(lt_requests, lt_check(lt_requests)))
    ours = dict(zip(our_requests, our_check(our_requests)))

    table, raw = [], []
    for rule in rules:
        outcomes = collections.Counter()
        for text in sentences(rule, probes) if rule["ours"] else []:
            theirs = hits(lt[(rule["id"], text)])
            mine = hits(h for our_id in rule["ours"] for h in ours[(our_id, text)])
            result = outcome(theirs, mine)
            if result:
                outcomes[result] += 1
            raw.append({"id": rule["id"], "text": text, "outcome": result, "lt": theirs, "ours": mine})
        name, reason = status(rule, outcomes)
        table.append((rule["id"], name, reason or "", " ".join(f"{k}={v}" for k, v in sorted(outcomes.items()))))
    return table, raw


def engines(lang, lt_dir):
    classpath = os.pathsep.join([f"{lt_dir}/languagetool-server.jar", f"{lt_dir}/libs/*", str(lt_dir)])
    harness = ["java", "-cp", classpath, str(ROOT / "build/parity/LtHarness.java"), "check", LT_LANG[lang]]
    checker = [
        str(ROOT / "target/release/check_server"),
        str(ROOT / f"storage/{lang}_tokenizer.bin"),
        str(ROOT / f"storage/{lang}_rules.bin"),
        lang,
    ]

    def lt_check(requests):
        release = lt_cache.release(lt_dir)
        keys = [(release, f"{LT_LANG[lang]} {i}", t) for i, t in requests]
        missing = [n for n, key in enumerate(keys) if lt_cache.get(*key) is None]
        if missing:
            lines = [json.dumps({"id": i, "text": t}, ensure_ascii=False) for i, t in (requests[n] for n in missing)]
            for n, reply in zip(missing, run(harness, lines)):
                lt_cache.put(*keys[n], reply["hits"])
        return [lt_cache.get(*key) for key in keys]

    def our_check(requests):
        env = dict(os.environ, CORYLUS_GRAMMAR_ONLY="1", CORYLUS_GRAMMAR_FULL_ID="1")
        replies = run(checker, [f"{i}\t{t}" for i, t in requests], env)
        return [to_utf16(t, [h[1:] for h in reply["hits"]]) for (_, t), reply in zip(requests, replies)]

    return lt_check, our_check


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("lang", choices=LT_LANG)
    parser.add_argument("lt_dir", type=Path)
    parser.add_argument("join", type=Path)
    parser.add_argument("--probes", type=Path)
    parser.add_argument("--limit", type=int, help="only the first N rules, for trying the tool")
    parser.add_argument("--failing", action="store_true",
                        help="only the rules that results-<lang>.tsv does not list as match")
    args = parser.parse_args()

    with args.join.open(encoding="utf-8") as f:
        rules = [json.loads(line) for line in f][: args.limit]
    if args.failing:
        rows = (ROOT / f"build/parity/results-{args.lang}.tsv").read_text(encoding="utf-8").splitlines()
        passing = {row.split("\t")[0] for row in rows if row.split("\t")[1] == "match"}
        rules = [rule for rule in rules if rule["id"] not in passing]
    probes = read_probes(args.probes or ROOT / f"build/parity/probes/{args.lang}.txt")
    table, raw = compare(rules, probes, *engines(args.lang, args.lt_dir))

    # a partial run must not overwrite the committed results
    partial = "partial-" if args.limit or args.failing else ""
    out = ROOT / ("target/parity" if partial else "build/parity") / f"results-{args.lang}.tsv"
    out.write_text(
        "id\tstatus\treason\tsentences\n" + "".join("\t".join(row) + "\n" for row in table), encoding="utf-8"
    )
    with (ROOT / f"target/parity/{partial}raw-{args.lang}.jsonl").open("w", encoding="utf-8") as f:
        for row in raw:
            f.write(json.dumps(row, ensure_ascii=False) + "\n")
    for name, count in collections.Counter(row[1] for row in table).most_common():
        print(f"{count:6} {name}")
    print(f"{len(table):6} rules -> {out}")


if __name__ == "__main__":
    main()
