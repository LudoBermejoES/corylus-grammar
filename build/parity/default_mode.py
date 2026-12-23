#!/usr/bin/env python3
"""Sends every example sentence to both engines with default settings and lists
the matches only one of them returns.

Usage: default_mode.py <es|en> <LanguageTool dir> <join.py output> [--port N] [--limit N]

Starts its own LanguageTool server. Writes build/parity/default-<lang>.tsv; nothing
is written if either engine fails.
"""
import argparse
import collections
import json
import os
import subprocess
import time
import urllib.parse
import urllib.request
from pathlib import Path

import lt_cache
from compare import LT_LANG, ROOT, hits, run, sentences, to_utf16


_release = None  # which LanguageTool answers, set by start_server


def lt_check(port, lang, text):
    """The server's matches for a text."""
    matches = lt_cache.get(_release, lang, text)
    if matches is None:
        data = urllib.parse.urlencode({"text": text, "language": lang}).encode()
        with urllib.request.urlopen(f"http://127.0.0.1:{port}/v2/check", data, timeout=120) as response:
            matches = json.load(response)["matches"]
        lt_cache.put(_release, lang, text, matches)
    return matches


def lt_matches(port, lang, text):
    """{(rule id, from, to, replacements)} from the server; raises on any failure."""
    matches = lt_check(port, lang, text)
    return {
        (
            m["rule"]["id"] + (f"[{m['rule']['subId']}]" if "subId" in m["rule"] else ""),
            m["offset"],
            m["offset"] + m["length"],
            tuple(r["value"] for r in m["replacements"]),
        )
        for m in matches
    }


def list_id(match_id, known):
    """The server names a word-list match per entry (LIST_WORD); the rule list has LIST."""
    name = match_id
    while name not in known and "_" in name:
        name = name.rsplit("_", 1)[0]
    return name if name in known else match_id


def start_server(lt_dir, port):
    global _release
    _release = lt_cache.release(lt_dir)
    try:
        urllib.request.urlopen(f"http://127.0.0.1:{port}/v2/languages", timeout=2)
    except OSError:
        pass
    else:
        raise RuntimeError(f"port {port} is already serving; stop it or pass --port")
    classpath = os.pathsep.join([f"{lt_dir}/languagetool-server.jar", f"{lt_dir}/libs/*", str(lt_dir)])
    server = subprocess.Popen(
        ["java", "-Xmx2g", "-cp", classpath, "org.languagetool.server.HTTPServer", "--port", str(port)],
        stdout=(ROOT / "target/parity/lt-server.log").open("w"),
        stderr=subprocess.STDOUT,
    )
    for _ in range(120):
        if server.poll() is not None:
            break
        try:
            urllib.request.urlopen(f"http://127.0.0.1:{port}/v2/languages", timeout=2)
            return server
        except OSError:
            time.sleep(1)
    server.kill()
    raise RuntimeError("the LanguageTool server did not start")


def our_matches(lang, texts, lt_id, known):
    checker = [
        str(ROOT / "target/release/check_server"),
        str(ROOT / f"storage/{lang}_tokenizer.bin"),
        str(ROOT / f"storage/{lang}_rules.bin"),
        lang,
    ]
    replies = run(checker, texts, dict(os.environ, CORYLUS_GRAMMAR_FULL_ID="1"))
    out = []
    for text, reply in zip(texts, replies):
        hits = reply["hits"]
        found = to_utf16(text, [h[1:] for h in hits])
        ids = [lt_id.get(h[0]) or list_id(h[0], known) for h in hits]
        out.append({(i, a, b, r) for i, (a, b, r) in zip(ids, [(a, b, tuple(r)) for a, b, r in found])})
    return out


def one_sided(lt, ours):
    """(rule, side) for every match the two engines do not share. The same rule on
    the same span with other replacements is one difference, not two."""
    lt_only, our_only = lt - ours, ours - lt
    both = {m[:3] for m in lt_only} & {m[:3] for m in our_only}
    return (
        [(m[0], "other replacements") for m in lt_only if m[:3] in both]
        + [(m[0], "only LanguageTool") for m in lt_only if m[:3] not in both]
        + [(m[0], "only corylus-grammar") for m in our_only if m[:3] not in both]
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("lang", choices=LT_LANG)
    parser.add_argument("lt_dir", type=Path)
    parser.add_argument("join", type=Path)
    parser.add_argument("--port", type=int, default=8875)
    parser.add_argument("--limit", type=int, help="only the first N sentences, for trying the tool")
    args = parser.parse_args()

    with args.join.open(encoding="utf-8") as f:
        rules = [json.loads(line) for line in f]
    texts = list(dict.fromkeys(t for rule in rules for t in sentences(rule, {})))[: args.limit]
    # several LanguageTool rules can share one corylus-grammar id; the first wins
    lt_id = {}
    for rule in rules:
        for our_id in rule["ours"]:
            lt_id.setdefault(our_id, rule["id"])

    known = {rule["id"] for rule in rules}
    ours = our_matches(args.lang, texts, lt_id, known)
    server = start_server(args.lt_dir, args.port)
    try:
        theirs = [
            {(list_id(m[0], known), *m[1:]) for m in lt_matches(args.port, LT_LANG[args.lang], text)}
            for text in texts
        ]
    finally:
        server.kill()

    only = collections.defaultdict(list)  # (rule, side) -> sentences
    same = 0
    for text, lt, mine in zip(texts, theirs, ours):
        same += len(lt & mine)
        for key in one_sided(lt, mine):
            only[key].append(text)
    out = ROOT / ("target/parity" if args.limit else "build/parity") / f"default-{args.lang}.tsv"
    rows = sorted(only.items(), key=lambda item: (-len(item[1]), item[0]))
    out.write_text(
        "id\tside\tcount\texample\n"
        + "".join(f"{rule}\t{side}\t{len(found)}\t{found[0]}\n" for (rule, side), found in rows),
        encoding="utf-8",
    )
    totals = collections.Counter()
    for (_, side), found in only.items():
        totals[side] += len(found)
    print(f"{len(texts)} sentences, {same} identical matches, {dict(totals)} -> {out}")


if __name__ == "__main__":
    main()
