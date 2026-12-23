#!/usr/bin/env python3
"""Run a text through both engines with default settings, one paragraph at a time.

    python3 build/parity/chapter.py <es|en> <lt_dir> <text-file>

Needs target/parity/join-<lang>.jsonl (join.py output) to match the rule ids.
"""
import argparse
import json
from pathlib import Path

from compare import LT_LANG, ROOT
from default_mode import list_id, lt_matches, our_matches, start_server


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("lang", choices=LT_LANG)
    parser.add_argument("lt_dir", type=Path)
    parser.add_argument("text", type=Path)
    args = parser.parse_args()

    rules = [json.loads(line) for line in
             (ROOT / f"target/parity/join-{args.lang}.jsonl").read_text().splitlines()]
    known = {r["id"] for r in rules}
    lt_id = {ours: r["id"] for r in rules for ours in r["ours"]}
    texts = [p for p in args.text.read_text(encoding="utf-8").split("\n") if p]

    ours = our_matches(args.lang, texts, lt_id, known)
    server = start_server(args.lt_dir.resolve(), 8875)
    try:
        theirs = [{(list_id(m[0], known), *m[1:]) for m in lt_matches(8875, LT_LANG[args.lang], t)}
                  for t in texts]
    finally:
        server.kill()

    rows = {"both": [], "only LanguageTool": [], "only corylus-grammar": []}
    for text, mine, lt in zip(texts, ours, theirs):
        # offsets are UTF-16, like the server's
        wide = text.encode("utf-16-le")
        mine = {(m[1], m[2]): m for m in mine}
        lt = {(m[1], m[2]): m for m in lt}
        for span in sorted(mine.keys() | lt.keys()):
            side = "both" if span in mine and span in lt else (
                "only corylus-grammar" if span in mine else "only LanguageTool")
            start, end = span
            a, b = mine.get(span), lt.get(span)
            rows[side].append((
                wide[start * 2:end * 2].decode("utf-16-le"),
                a and (a[0], list(a[3])[:3]),
                b and (b[0], list(b[3])[:3]),
                wide[max(0, start - 25) * 2:(end + 15) * 2].decode("utf-16-le", "replace"),
            ))

    for side, found in rows.items():
        print(f"== {side}: {len(found)}")
        for flagged, a, b, context in found:
            if side != "both":
                print(f"  {flagged!r} {a or b}  | {context}")
            elif a[0] != b[0] or a[1][:1] != b[1][:1]:
                print(f"  differs {flagged!r} corylus-grammar={a} LT={b}")
            else:
                print(f"  {flagged!r} -> {a[1][:1]}")


if __name__ == "__main__":
    main()
