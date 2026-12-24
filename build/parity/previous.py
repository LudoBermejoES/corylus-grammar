#!/usr/bin/env python3
"""Compares the shipped program with the check_server of the project it comes from (nlprule 04baf06).

Usage: previous.py <es|en> <old check_server> <old storage dir> [--altered N]

Reads target/parity/join-<lang>.jsonl (join.py). Sends every example and probe sentence, and N of them with one
word dropped, repeated or swapped with the next. Prints the differences per rule and writes them to
target/parity/previous-<lang>.tsv.
"""
import argparse
import collections
import json
import os
import random
import subprocess
from concurrent.futures import ThreadPoolExecutor

from compare import LT_LANG, ROOT, read_probes, run, sentences, to_utf16

PROCESSES = 4


def altered(texts, count):
    """The same sentences with one mistake, always the same ones."""
    chance = random.Random(0)
    out = []
    for text in chance.sample([t for t in texts if t.count(" ") > 2], count):
        words = text.split(" ")
        at = chance.randrange(len(words) - 1)
        change = chance.randrange(3)
        if change == 0:
            del words[at]
        elif change == 1:
            words.insert(at, words[at])
        else:
            words[at], words[at + 1] = words[at + 1], words[at]
        out.append(" ".join(words))
    return out


def new_engine(lang, texts):
    requests = "".join(
        json.dumps({"id": str(n), "lang": lang, "text": t, "timeLimitMs": 30000}, ensure_ascii=False) + "\n"
        for n, t in enumerate(texts))
    result = subprocess.run(
        [str(ROOT / "target/release/corylus-grammar"), "--data", str(ROOT / f"storage/{lang}.cgd")],
        input=requests, capture_output=True, text=True, encoding="utf-8", check=True)
    answers = [json.loads(line) for line in result.stdout.split("\n")[1:] if line]
    assert [a["id"] for a in answers] == [str(n) for n in range(len(texts))]
    assert all(a["complete"] for a in answers)
    return [{(m["rule"], m["start"], m["end"], tuple(m["replacements"])) for m in a["matches"]} for a in answers]


def old_engine(command, texts):
    env = dict(os.environ, CORYLUS_GRAMMAR_RULER_FULL_ID="1")
    out = []
    for text, reply in zip(texts, run(command, texts, env)):
        spans = to_utf16(text, [(a, b, tuple(r)) for _, a, b, r in reply["hits"]])
        out.append({(hit[0], *span) for hit, span in zip(reply["hits"], spans)})
    return out


def in_parts(check, texts):
    size = -(-len(texts) // PROCESSES)
    with ThreadPoolExecutor(PROCESSES) as pool:
        parts = pool.map(check, [texts[n:n + size] for n in range(0, len(texts), size)])
        return [answer for part in parts for answer in part]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("lang", choices=LT_LANG)
    parser.add_argument("checker")
    parser.add_argument("storage")
    parser.add_argument("--altered", type=int, default=3000)
    args = parser.parse_args()
    lang = args.lang

    probes = read_probes(ROOT / f"build/parity/probes/{lang}.txt")
    rules = [json.loads(line) for line in (ROOT / f"target/parity/join-{lang}.jsonl").open(encoding="utf-8")]
    texts = list(dict.fromkeys(text for rule in rules for text in sentences(rule, probes)))
    texts += altered(texts, args.altered)
    command = [args.checker, f"{args.storage}/{lang}_tokenizer.bin", f"{args.storage}/{lang}_rules.bin", lang]
    old = in_parts(lambda part: old_engine(command, part), texts)
    new = in_parts(lambda part: new_engine(lang, part), texts)

    counts = collections.defaultdict(collections.Counter)
    with (ROOT / f"target/parity/previous-{lang}.tsv").open("w", encoding="utf-8") as out:
        for text, before, after in zip(texts, old, new):
            for side, found in (("lost", before - after), ("new", after - before)):
                for rule, start, end, replacements in sorted(found):
                    counts[rule][side] += 1
                    print(side, rule, start, end, "|".join(replacements), text, sep="\t", file=out)
    print(f"{lang}: {len(texts)} sentences, {args.altered} altered; "
          f"{sum(map(len, old))} matches before, {sum(map(len, new))} now")
    for rule, sides in sorted(counts.items()):
        print(f"{rule}\tlost {sides['lost']}\tnew {sides['new']}")


if __name__ == "__main__":
    main()
