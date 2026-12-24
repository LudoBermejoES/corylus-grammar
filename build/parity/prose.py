#!/usr/bin/env python3
"""Counts the matches of the shipped program and of LanguageTool on correct prose, without spelling.

Usage: prose.py <es|en> <LanguageTool dir> <words per text> <text>...

A text is a UTF-8 file with a blank line between paragraphs; Project Gutenberg's licence text is left out.
Prints counts per rule. Writes the matches of only one engine to target/parity/prose-<lang>.tsv, to read them.
"""
import argparse
import collections
import json
import subprocess
import urllib.parse
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from compare import LT_LANG, ROOT
from default_mode import start_server
from previous import new_engine

PORT = 8876


def paragraphs(path, words):
    text = path.read_text(encoding="utf-8-sig")
    if "*** START" in text:
        text = text.split("*** START")[1].split("\n", 1)[1].split("*** END")[0]
    found = [" ".join(p.split()) for p in text.split("\n\n")]
    # title page, contents and headings are not prose
    found = [p for p in found if len(p.split()) > 8 or p[:1] in "—-\"“"]
    found = found[len(found) // 10:]
    out, count = [], 0
    for paragraph in found:
        if count >= words:
            break
        # as Corylus writes dialogue
        paragraph = paragraph.replace("_", "").replace("--", "—")
        out.append(paragraph)
        count += len(paragraph.split())
    return out


def ask(lang, text):
    # plain "en" as in Corylus: no variant asked for, no spelling rule
    data = {"text": text, "language": lang, "disabledRules": "MORFOLOGIK_RULE_ES"}
    with urllib.request.urlopen(f"http://127.0.0.1:{PORT}/v2/check", urllib.parse.urlencode(data).encode()) as reply:
        return {(m["rule"]["id"], m["offset"], m["offset"] + m["length"]) for m in json.load(reply)["matches"]}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("lang", choices=LT_LANG)
    parser.add_argument("lt_dir", type=Path)
    parser.add_argument("words", type=int)
    parser.add_argument("texts", type=Path, nargs="+")
    args = parser.parse_args()

    texts = [p for path in args.texts for p in paragraphs(path, args.words)]
    words = sum(len(t.split()) for t in texts)
    ours = [{((m[0].split("/") + [m[0]])[1 if m[0].count("/") > 1 else 0], m[1], m[2]) for m in found}
            for found in new_engine(args.lang, texts)]
    server = start_server(args.lt_dir.resolve(), PORT)
    try:
        with ThreadPoolExecutor(4) as pool:
            theirs = list(pool.map(lambda t: ask(args.lang, t), texts))
    finally:
        server.kill()

    counts = collections.defaultdict(collections.Counter)
    with (ROOT / f"target/parity/prose-{args.lang}.tsv").open("w", encoding="utf-8") as out:
        for text, mine, lt in zip(texts, ours, theirs):
            wide = text.encode("utf-16-le")
            cut = lambda a, b: wide[max(0, a) * 2:b * 2].decode("utf-16-le", "replace")
            for side, found in (("both", mine & lt), ("only LanguageTool", lt - mine), ("only corylus-grammar", mine - lt)):
                for rule, start, end in sorted(found):
                    counts[rule][side] += 1
                    if side != "both":
                        print(side, rule, f"{cut(start - 60, start)}[[{cut(start, end)}]]{cut(end, end + 40)}", sep="\t", file=out)
    for name, found in (("corylus-grammar", ours), ("LanguageTool", theirs)):
        total = sum(map(len, found))
        print(f"{args.lang} {name}: {total} matches in {words} words, {1000 * total / words:.2f} per 1,000")
    print("rule\tboth\tonly LanguageTool\tonly corylus-grammar")
    for rule, sides in sorted(counts.items(), key=lambda x: -sum(x[1].values())):
        print(rule, sides["both"], sides["only LanguageTool"], sides["only corylus-grammar"], sep="\t")


if __name__ == "__main__":
    main()
