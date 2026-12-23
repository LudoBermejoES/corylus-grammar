#!/usr/bin/env python3
"""Self-checks for the parity scripts: python3 build/parity/test_parity.py"""
import io
import tempfile
import urllib.request
from pathlib import Path

import default_mode
import lt_cache
from compare import compare, run, to_utf16
from default_mode import list_id, one_sided
from join import join


def row(id, rule_id, java=False, source="/org/languagetool/rules/en/grammar.xml"):
    return {"id": id, "rule_id": rule_id, "java": java, "source": source}


def test_join():
    lt = [
        row("A[2]", "A"),
        row("OWN[49]", "OWN"),
        row("B", "B"),
        row("EN_SIMPLE_REPLACE", "EN_SIMPLE_REPLACE", java=True, source=None),
        row("S[1]", "S", source="/org/languagetool/rules/en/style.xml"),
        row("BAD[1]", "BAD"),
        row("BUILT", "BUILT", java=True, source=None),
    ]
    dump = {
        "pattern": [{"source": s} for s in ["C/A/1", "C/OWN/0", "C/B/0", "EN_SIMPLE_REPLACE/X/0", "C/EXTRA/0"]],
        "regex": [],
        "builtins": ["BUILT"],
    }
    rows, extra = join(lt, dump, "[t WARN x] regex rule C/BAD/0 cannot compile, skipped")
    ours = {r["id"]: r["ours"] for r in rows}
    reasons = {r["id"]: r["reason"] for r in rows}
    assert ours["A[2]"] == ["C/A/1"]
    assert ours["OWN[49]"] == ["C/OWN/0"]
    assert ours["B"] == ["C/B/0"]
    assert ours["EN_SIMPLE_REPLACE"] == ["EN_SIMPLE_REPLACE/X/0"]
    assert ours["BUILT"] == ["BUILT"]
    assert reasons["S[1]"] == "file not compiled: en/style.xml"
    assert reasons["BAD[1]"] == "compile: regex rule C/BAD/0 cannot compile, skipped"
    assert extra == ["C/EXTRA/0", "WHITESPACE_RULE"]


def test_join_phrase_copies():
    lt = [{**row("P[1]", "P"), "copies": 2}, {**row("P[2]", "P"), "copies": 1}]
    lt.append(row("ES_SIMPLE_REPLACE_SIMPLE", "ES_SIMPLE_REPLACE_SIMPLE", java=True, source=None))
    sources = ["C/P/0", "C/P/1", "C/P/2", "ES_SIMPLE_REPLACE/ES_SIMPLE_REPLACE_SIMPLE_AGO/0"]
    rows, extra = join(lt, {"pattern": [{"source": s} for s in sources], "regex": [], "builtins": []})
    assert [r["ours"] for r in rows] == [["C/P/0", "C/P/1"], ["C/P/2"], [sources[3]]]
    assert extra == ["WHITESPACE_RULE"]


def test_default_mode_sides():
    lt = {("A", 0, 1, ("x",)), ("B", 2, 3, ()), ("S", 4, 5, ())}
    ours = {("A", 0, 1, ("y",)), ("C", 2, 3, ()), ("S", 4, 5, ())}
    assert sorted(one_sided(lt, ours)) == [("A", "other replacements"), ("B", "only LanguageTool"), ("C", "only corylus-grammar")]


def test_word_list_ids():
    known = {"ES_SIMPLE_REPLACE_SIMPLE", "A_B"}
    assert list_id("ES_SIMPLE_REPLACE_SIMPLE_MAS_O_MENOS", known) == "ES_SIMPLE_REPLACE_SIMPLE"
    assert list_id("A_B", known) == "A_B"
    assert list_id("OTHER_ID", known) == "OTHER_ID"


def test_every_status():
    rules = [
        {"id": i, "ours": [] if i == "unloaded" else [i], "reason": "why", "incorrect": [{"text": "x"}], "correct": ["ok"]}
        for i in ["match", "differs", "missed", "false positive", "mixed", "silent", "unloaded"]
    ]
    rules.append({"id": "empty", "ours": ["empty"], "reason": None, "incorrect": [], "correct": []})
    hit, other = [0, 1, ["a"]], [0, 1, ["b"]]
    lt = {("match", "x"): [hit], ("differs", "x"): [hit], ("missed", "x"): [hit], ("mixed", "x"): [hit]}
    ours = {("match", "x"): [hit], ("differs", "x"): [other], ("false positive", "ok"): [hit],
            ("mixed", "ok"): [hit]}
    table, _ = compare(rules, {}, lambda reqs: [lt.get(r, []) for r in reqs], lambda reqs: [ours.get(r, []) for r in reqs])
    got = {row[0]: row[1] for row in table}
    assert got == {
        "match": "match", "differs": "differs", "missed": "missed", "false positive": "false positive",
        "mixed": "missed", "silent": "not testable", "unloaded": "not loaded", "empty": "not testable",
    }, got


def test_offsets_are_utf16():
    # "😊 añ": the emoji is 4 bytes and 2 UTF-16 units, ñ is 2 bytes and 1 unit
    assert to_utf16("😊 añ", [(5, 8, ["x"])]) == [(3, 5, ["x"])]


def test_engine_failure_is_not_a_result():
    for command in (["false"], ["true"]):  # non-zero exit, and too few replies
        try:
            run(command, ["request"])
        except RuntimeError:
            continue
        raise AssertionError(f"{command} was accepted")

def test_languagetool_is_asked_once_per_release_and_text():
    calls = []

    def fake(url, data, timeout):
        calls.append(data)
        return io.BytesIO(b'{"matches": []}')

    real, path = urllib.request.urlopen, lt_cache.PATH
    with tempfile.TemporaryDirectory() as tmp:
        urllib.request.urlopen = fake
        lt_cache.PATH, lt_cache._db = Path(tmp) / "c.sqlite", None
        try:
            for release, text in (("a", "x"), ("a", "x"), ("b", "x"), ("a", "y")):
                default_mode._release = release
                assert default_mode.lt_check(0, "es-ES", text) == []
        finally:
            urllib.request.urlopen = real
            lt_cache._db.close()
            lt_cache.PATH, lt_cache._db = path, None
    assert len(calls) == 3, calls


if __name__ == "__main__":
    for name, test in list(globals().items()):
        if name.startswith("test_"):
            test()
    print("ok")
