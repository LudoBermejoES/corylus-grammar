#!/usr/bin/env python3
"""Maps LanguageTool's rule ids to corylus-grammar's and says why the rest are not loaded.

Usage: join.py <lt inventory.jsonl> <check_server --dump-rules output> <compile log>
Writes one JSON line per LanguageTool rule: the inventory row plus "ours" (corylus-grammar
ids, empty if not loaded) and "reason". corylus-grammar ids with no LanguageTool rule are
listed on stderr.
"""
import collections
import json
import re
import sys


def join(lt_rows, dump, log=""):
    ours = [p["source"] for p in dump["pattern"]] + dump["regex"]
    by_name = collections.defaultdict(dict)  # group or rule id -> {n: source}
    by_category = collections.defaultdict(list)
    for source in ours:
        category, name, n = source.split("/")
        by_name[name][int(n)] = source
        by_category[category].append(source)
    # the trailing-whitespace check emits WHITESPACE_RULE without listing it
    builtins = set(dump["builtins"]) | {"WHITESPACE_RULE"}
    lt_per_rule = collections.Counter(r["rule_id"] for r in lt_rows)

    copies = collections.defaultdict(dict)  # group -> {LT sub id - 1: phrase copies}
    for row in lt_rows:
        sub = re.fullmatch(r"(.*)\[(\d+)\]", row["id"])
        if sub:
            copies[sub[1]][int(sub[2]) - 1] = row.get("copies", 1)
    # corylus-grammar numbers every phrase copy, which shifts the sub-rules after it
    shifted = {
        name: spread(group, by_name[name])
        for name, group in copies.items()
        if len(by_name.get(name, {})) > len(group)
    }

    used = set()
    out = []
    for row in lt_rows:
        sub = re.fullmatch(r"(.*)\[(\d+)\]", row["id"])
        name, n = (sub[1], int(sub[2]) - 1) if sub else (row["id"], 0)
        subs = by_name.get(name, {})
        found = []
        if row["id"] in builtins:
            found = [row["id"]]
        elif row["java"]:
            # LT's word-list rules are one Java class; corylus-grammar has a rule per entry
            prefix = row["id"]
            found = by_category.get(prefix) or [
                s for s in ours if (s.split("/")[1] + "_").startswith(prefix + "_")
            ]
        elif lt_per_rule[name] == 1 and len(subs) == 1:
            # a sub-rule with its own id: LT keeps its position, corylus-grammar says 0
            found = list(subs.values())
        elif name in shifted:
            found = shifted[name].get(n, [])
        elif n in subs:
            found = [subs[n]]
        used.update(found)
        reason = None if found else why(row, name, log)
        if not found and name in shifted:
            reason = "sub-rule numbers cannot be aligned"
        out.append({**row, "ours": found, "reason": reason})
    return out, sorted((set(ours) | builtins) - used)


def spread(copies, sources):
    """{sub id - 1: corylus-grammar ids} when phrase copies got numbers of their own."""
    ordered = [sources[n] for n in sorted(sources)]
    if sum(copies.values()) == len(ordered):
        sizes = [copies[n] for n in sorted(copies)]
    elif len(set(copies.values())) == 1 and len(ordered) % len(copies) == 0:
        sizes = [len(ordered) // len(copies)] * len(copies)
    else:
        return {}
    out, start = {}, 0
    for n, size in zip(sorted(copies), sizes):
        out[n] = ordered[start : start + size]
        start += size
    return out


def why(row, name, log):
    error = re.search(rf"^.*[\s\[/:]{re.escape(name)}[\]/].*$", log, re.M)
    if error:
        return "compile: " + error[0].split("] ", 1)[-1].strip()
    source = row["source"] or ""
    if row["java"]:
        return "Java rule with no port"
    if source.endswith("/style.xml") or re.search(r"/[a-z]{2}-[A-Z]{2}/", source):
        return "file not compiled: " + source.split("/rules/")[1]
    return "not in the binaries: " + source.split("/rules/")[-1]


if __name__ == "__main__":
    with open(sys.argv[1], encoding="utf-8") as f:
        rows = [json.loads(line) for line in f]
    with open(sys.argv[2], encoding="utf-8") as f:
        dump = json.load(f)
    with open(sys.argv[3], encoding="utf-8") as f:
        log = f.read()
    joined, extra = join(rows, dump, log)
    for row in joined:
        print(json.dumps(row, ensure_ascii=False))
    print(f"{len(extra)} corylus-grammar ids with no LanguageTool rule", file=sys.stderr)
    for source in extra:
        print(source, file=sys.stderr)
