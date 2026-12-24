"""Generate the corylus-grammar build directories of English and Spanish.

Works from a LanguageTool desktop distribution (unzipped) which contains:
- loose resources under org/languagetool/{rules,resource}/
- POS dictionary jars under libs/

Requires Java (11+) on PATH or via --java to run the DictionaryExporter.

Usage:
    python build/make_build_dirs.py --lt_dir /path/to/LanguageTool-6.9-SNAPSHOT --out_root data/lt69 --langs en es
"""

from argparse import ArgumentParser
from pathlib import Path
from shutil import copyfile
from subprocess import run
from tempfile import TemporaryDirectory
from zipfile import ZipFile
import json
import shutil
import os
import re
import sys
import logging

import lxml.etree as ET

from chunker import write_chunker  # type: ignore

MAX_TABLE_LINES = 10000

# analyzer + synth dict locations: ('loose', filename_stem) or ('jar', jar, entry)
DICT_SOURCES = {
    "en": ("jar", "english-pos-dict.jar", "english"),
    "es": ("jar", "spanish-pos-dict.jar", "es-ES"),
}

def sh(cmd, **kwargs):
    result = run(cmd, capture_output=True, text=True, **kwargs)
    if result.returncode != 0:
        raise RuntimeError(f"Command failed: {cmd}\n{result.stderr[:2000]}")


def canonicalize(src: Path, dest: Path):
    """Parse `src` (resolving external DTD entities like &foo; / %entities;) and
    write the canonicalized XML to `dest`."""
    parser = ET.XMLParser(load_dtd=True, resolve_entities=True, no_network=True, huge_tree=True)
    try:
        et = ET.parse(str(src), parser)
    except ET.XMLSyntaxError:
        et = ET.parse(str(src))
    et.write_c14n(open(dest, "wb"))


def dump_dictionary(java, classpath, dict_path, info_path, out_path):
    sh(
        [
            java,
            "-cp",
            classpath,
            "org.languagetool.tools.DictionaryExporter",
            "-i",
            str(dict_path),
            "-info",
            str(info_path),
            "-o",
            str(out_path),
        ]
    )
    # dumped dictionaries are sometimes not in utf-8; re-encode defensively
    try:
        content = out_path.read_bytes().decode("utf-8")
    except UnicodeDecodeError:
        import chardet

        detection = chardet.detect(out_path.read_bytes()[:2_000_000])
        encoding = detection.get("encoding") or "latin-1"
        content = out_path.read_bytes().decode(encoding, errors="replace")
    out_path.write_text(content, encoding="utf-8")


def extract_dict(jar_path, stem, resource_dir, workdir):
    """Extract {stem}.dict/.info for a language from its jar (or copy if loose)."""
    extracted = {}
    for suffix in (".dict", ".info"):
        name = f"{stem}{suffix}"
        loose = resource_dir / name
        target = workdir / name
        if loose.exists():
            copyfile(loose, target)
        else:
            with ZipFile(jar_path) as zf:
                entry = f"org/languagetool/resource/{resource_dir.name}/{name}"
                try:
                    target.write_bytes(zf.read(entry))
                except KeyError:
                    logging.warning("%s not found in %s", entry, jar_path)
                    continue
        extracted[suffix] = target
    return extracted


def literal_postags(xml_path):
    """All literal POS tags referenced via postag= attributes (ignoring regexes)."""
    if not xml_path.exists():
        return set()
    content = xml_path.read_text(encoding="utf-8", errors="replace")
    tags = set()
    for match in re.finditer(r'postag="([^"]*)"', content):
        tag = match.group(1)
        if tag and not re.search(r"[|?*+()\[\]{}.\\^$]", tag):
            tags.add(tag)
    return tags


def dump_tags(dump_path):
    """All POS tags present in an analyzer dump (3rd column)."""
    tags = set()
    if not dump_path.exists():
        return tags
    with open(dump_path, encoding="utf-8", errors="replace") as f:
        for line in f:
            parts = line.rstrip("\n").split("\t")
            if len(parts) >= 3 and parts[2]:
                tags.add(parts[2])
    return tags



def escape_xml(text: str) -> str:
    return (
        text.replace("&", "&amp;")
        .replace("<", "&lt;")
        .replace(">", "&gt;")
        .replace('"', "&quot;")
    )


def escape_regex(text: str) -> str:
    out = []
    for c in text:
        if c in "\\.^$|?*+()[]{}":
            out.append("\\")
        out.append(c)
    return "".join(out)


def _simple_word_id(w):
    return re.sub(r"[^\w]", "", w.upper().replace("'", "Q").replace(" ", "_")) or "X"


def _simple_pattern(wrong):
    if " " in wrong:
        return "".join(f"<token>{escape_xml(t)}</token>" for t in wrong.split(" "))
    return f'<token regexp="yes">{escape_xml(re.escape(wrong))}</token>'


# replace*.txt ids: <L2>_SIMPLE_REPLACE with one subrule per word, "SIMPLE_<W>" in es and "<W>" in en
SIMPLE_REPLACE_INFIX = {"es": "SIMPLE_"}


def simple_replace_table_ids(lang, stem):
    """(group_id, infix) of a replace* table."""
    if stem == "replace":
        return f"{lang.upper()}_SIMPLE_REPLACE", SIMPLE_REPLACE_INFIX.get(lang, "")
    return f"{lang.upper()}_SIMPLE_REPLACE_{stem.replace('replace_', '').upper()}", ""

def _cased(pattern, wrong, written):
    """Case-sensitive tokens for a cased entry that also has a lowercase one."""
    if wrong == wrong.lower() or wrong.lower() not in written:
        return pattern
    return pattern.replace("<token", '<token case_sensitive="yes"')

def simple_replace_rules(tables, lang=None):
    """Convierte las tablas SimpleReplaceRule de LT (wrong=correct) en XML:
    una categoría por tabla, ids idénticos a los que LT reporta (ver
    simple_replace_table_ids). Una regla por variante incorrecta (las
    alternativas multi-token no se pueden expresar como secuencia)."""
    parts = []
    for stem, path in tables:
        group, infix = simple_replace_table_ids(lang, stem)
        rules = []
        try:
            content = Path(path).read_text(encoding="utf-8", errors="replace")
        except OSError:
            continue
        if content.count("\n") > MAX_TABLE_LINES:
            logging.warning(
                "%s: table %s has more than %d lines, skipping",
                stem, MAX_TABLE_LINES,
            )
            continue
        # "ESTAN=ESTÁN" beside "estan=están": the cased entry matches only as written
        # and goes first, the lowercase one takes every other casing
        written = {w.strip() for line in content.splitlines() if "=" in line
                   for w in line.split("#")[0].split("=", 1)[0].split("|")}
        for line in sorted(content.splitlines(), key=str.islower):
            line = line.split("#")[0].strip()
            if not line or "=" not in line:
                continue
            wrong, correct = line.split("=", 1)
            correct = correct.split("\t")[0]
            wrongs = [w.strip() for w in wrong.split("|") if w.strip()]
            corrects = [c.strip() for c in correct.split("|") if c.strip()]
            if not wrongs or not corrects:
                continue
            # LT semantics: each alternative is its own <suggestion> element
            # (the engine parses one replacement per element)
            alternative, opening = (" o ", "¿Quería decir ") if lang == "es" else (" or ", "Did you mean ")
            suggestions = alternative.join(
                f"<suggestion>{escape_xml(c)}</suggestion>" for c in corrects
            )
            for w in wrongs:
                rid = f' id="{group}_{infix}{_simple_word_id(w)}"'
                rules.append(
                    f"<rule{rid}>\n"
                    f"<pattern>{_cased(_simple_pattern(w), w, written)}</pattern>\n"
                    f"<message>{opening}{suggestions}?</message>\n"
                    "</rule>"
                )
        if rules:
            parts.append(
                f'<category id="{group}" name="Simple replacements ({escape_xml(stem)})">\n'
                f'<rulegroup id="{group}" name="Simple replacements ({escape_xml(stem)})">\n'
                + "\n".join(rules)
                + "\n</rulegroup>\n</category>"
            )
    return "\n".join(parts)

# this repository's own rules, merged after LanguageTool's
OWN_RULES = {"es": Path(__file__).parent / "es-fiction.xml"}


def enable_dialogue_dash(category):
    """Leave GUION_LARGO out of the picky level that turns off its whole category, and
    the marks of a list out of GUION_LARGO.

    >>> c = ET.fromstring('<category id="ACCURATE_TYPOGRAPHY" tags="picky"><rulegroup id="GUION_LARGO"><rule><pattern><token postag="SENT_START"/></pattern><example>- A</example></rule></rulegroup><rule id="X"/></category>')
    >>> enable_dialogue_dash(c)
    >>> ET.tostring(c).decode()
    '<category id="ACCURATE_TYPOGRAPHY"><rulegroup id="GUION_LARGO"><rule><pattern><token postag="SENT_START"/><token spacebefore="no"/></pattern></rule></rulegroup><rule id="X" tags="picky"/></category>'
    """
    if category.get("id") == "ACCURATE_TYPOGRAPHY" and category.attrib.pop("tags", None):
        for rule in category.iterchildren("rule", "rulegroup"):
            if rule.get("id") != "GUION_LARGO":
                rule.set("tags", "picky")
                continue
            for pattern in rule.iterfind("rule/pattern"):
                # a hyphen that opens the text and has a space after it is the mark of a list
                if pattern[0].get("postag") == "SENT_START":
                    ET.SubElement(pattern, "token", spacebefore="no")
                    for example in pattern.getparent().findall("example"):
                        if re.match(r"\W\s", "".join(example.itertext())):
                            example.getparent().remove(example)


# the service has one code per language; this is the variant it stands for
VARIANTS = {"en": "en-US"}

MULTITOKEN_LISTS = {
    "en": ["en/multiwords.txt"],
    "es": ["es/multiwords.txt", "es/hyphenated_words.txt"],
}

# plain-text word lists added to the speller vocabulary per language
SPELLER_LISTS = {
    "en": [
        "en/hunspell/spelling.txt",
        "en/hunspell/spelling_custom.txt",
        "en/hunspell/spelling_en-US.txt",
        "en/multiwords.txt",
    ],
    "es": ["es/hunspell/spelling.txt", "es/hunspell/ignore.txt", "es/multiwords.txt"],
}


def _speller_lines(lang, text):
    r"""The lines of a word list that LanguageTool gives to its speller
    (`Language.prepareLineForSpeller`): of a line with a tag, some tags only.

    >>> _speller_lines("en", "C++\nSaint Helier\tNNP\nad hoc\tRB\nfoo")
    ['Saint Helier', 'foo']
    >>> _speller_lines("es", "I+D\tNCFS000\nNB\tLOC_ADV\nope;Y\nAC/DC;NPCNO00")
    ['I+D', 'NB', 'AC/DC']
    """
    out = []
    for line in text.splitlines():
        form, *tag = re.split(r"[\t;]" if lang == "es" else r"\t", line.split("#")[0])
        tag = tag[0].strip() if tag else None
        if lang == "en":
            keep = "+" not in line and (tag is None or tag.startswith(("NN", "JJ")))
        else:
            keep = tag is None or tag.startswith("N") or tag in ("_Latin_", "LOC_ADV")
        if keep and form.strip():
            out.append(form.strip())
    return out


def _words_from_lines(text):
    words = set()
    for line in text.splitlines():
        line = line.split("#")[0].strip()
        if not line:
            continue
        # added.txt/removed.txt style "form\tlemma\tpos" or plain word lists;
        # hunspell .dic lines carry affix flags after an unescaped slash
        # ("word/ABC") — strip them (flags are all-uppercase).
        first = line.split("\t")[0].strip()
        if "/" in first:
            stem, _, flags = first.partition("/")
            if flags and flags.strip("\\/") == flags.upper() and flags.isalpha():
                first = stem.strip()
        if first:
            words.add(first)
    return words


# dictionary whose word frequencies rank the speller suggestions: jar, entry, separator
FREQUENCY_DICTS = {
    "en": ("english-pos-dict.jar", "en/hunspell/en_US.dict", b"+"),
    "es": ("spanish-pos-dict.jar", "es/es-ES.dict", b"_"),
}


def append_global_disambiguation(disambiguation, lt_dir):
    """Add the rules LanguageTool runs in every language after the language's own."""
    with ZipFile(lt_dir / "libs" / "languagetool-core.jar") as zf:
        rules = zf.read("org/languagetool/resource/disambiguation-global.xml").decode("utf-8")
    for name, value in re.findall(r'<!ENTITY (\w+) "([^"]*)"', rules):
        rules = rules.replace(f"&{name};", value)
    body = rules[rules.index(">", rules.index("<rules")) + 1 : rules.rindex("</rules>")]
    text = disambiguation.read_text(encoding="utf-8")
    if "GLOBAL_PROPER_NOUNS" not in text:
        end = text.rindex("</rules>")
        disambiguation.write_text(text[:end] + body + text[end:], encoding="utf-8")


def frequencies(lines, separator):
    """{form: 0..25} from raw entries: the form ends at the first separator and
    the last byte of the entry is the frequency, "A" being the lowest.

    >>> frequencies([b"casa_A_NCFS000P", b"casa_Ar_VMIP3S0C", b"!+A"], b"_")
    {'casa': 15}
    """
    out = {}
    for line in lines:
        form, found, data = line.partition(separator)
        if not found or not data or not b"A" <= data[-1:] <= b"Z":
            continue
        form, rank = form.decode("utf-8"), data[-1] - ord("A")
        out[form] = max(rank, out.get(form, 0))
    return out


def speller_options(info):
    r"""The speller settings of a morfologik .info in the line format the loader reads.

    >>> speller_options("fsa.dict.speller.equivalent-chars=b v\nfsa.dict.speller.replacement-pairs=f ph, ke que")
    'convert_case true\ndiacritics true\neq b v\nrp f ph\nrp ke que\n'
    """
    props = dict(
        line.strip().split("=", 1)
        for line in info.splitlines()
        if "=" in line and not line.startswith("#")
    )
    lines = [
        f"convert_case {props.get('fsa.dict.speller.convert-case', 'true')}",
        f"diacritics {props.get('fsa.dict.speller.ignore-diacritics', 'true')}",
    ]
    for key, tag in (("equivalent-chars", "eq"), ("replacement-pairs", "rp")):
        pairs = props.get(f"fsa.dict.speller.{key}", "").split(",")
        lines += [f"{tag} {pair.strip()}" for pair in pairs if pair.strip()]
    return "".join(f"{line}\n" for line in lines)


def dump_frequencies(lang, lt_dir, work, java, classpath, out_path):
    jar, entry, separator = FREQUENCY_DICTS[lang]
    dictionary = work / Path(entry).name
    with ZipFile(lt_dir / "libs" / jar) as zf:
        dictionary.write_bytes(zf.read("org/languagetool/resource/" + entry))
        info = zf.read("org/languagetool/resource/" + entry.replace(".dict", ".info"))
    (out_path.parent / "speller_meta.txt").write_text(speller_options(info.decode("utf-8")), encoding="utf-8")
    result = run(
        [java, "-cp", classpath, str(Path(__file__).parent / "FsaLines.java"), str(dictionary)],
        capture_output=True,
        check=True,
    )
    ranks = frequencies(result.stdout.splitlines(), separator)
    if not ranks:
        raise RuntimeError(f"no frequencies read from {entry}")
    out_path.write_text("".join(f"{form}\t{rank}\n" for form, rank in sorted(ranks.items())), encoding="utf-8")


def make_filter_data(lang, lt_dir, resource_dir, dist_rules, out_dir, java, classpath):
    """Create the `filters/` directory with data for the runtime Java filters."""
    filters = out_dir / "filters"
    filters.mkdir(exist_ok=True)
    work = out_dir / ".filter_work"
    work.mkdir(exist_ok=True)

    spelling_global = work / "spelling_global.txt"
    if not spelling_global.exists():
        with ZipFile(lt_dir / "libs" / "languagetool-core.jar") as zf:
            spelling_global.write_bytes(
                zf.read("org/languagetool/resource/spelling_global.txt")
            )

    # multitoken suggestion list
    if lang in MULTITOKEN_LISTS:
        def suggested(path):
            text = path.read_text(encoding="utf-8", errors="replace")
            return "\n".join(_speller_lines(lang, text))

        lines = [suggested(spelling_global)]
        for rel in MULTITOKEN_LISTS[lang]:
            path = lt_dir / "org" / "languagetool" / "resource" / rel
            if path.exists():
                lines.append(suggested(path))
            else:
                logging.warning("multitoken list missing: %s", path)
        (filters / "multitoken.txt").write_text("\n".join(lines), encoding="utf-8")

    # phrases LanguageTool's disambiguator reads from spelling_global.txt
    if (out_dir / "tags").is_dir():
        lines = spelling_global.read_text(encoding="utf-8").splitlines()
        phrases = [line.split("#")[0].strip() for line in lines]
        (out_dir / "tags" / "unspelled.txt").write_text(
            # the Spanish one also tags the single names, as NPCN000
            "\n".join(p for p in phrases if p and (lang == "es" or " " in p)), encoding="utf-8"
        )

    # IsEnglishWordFilter asks the English tagger, whatever the language
    disambiguation = out_dir / "disambiguation.xml"
    if disambiguation.exists() and "IsEnglishWordFilter" in disambiguation.read_text(encoding="utf-8"):
        english = extract_dict(
            lt_dir / "libs" / "english-pos-dict.jar", "english",
            lt_dir / "org" / "languagetool" / "resource" / "en", work,
        )
        dump = work / "english.dump"
        dump_dictionary(java, classpath, english[".dict"], english[".info"], dump)
        forms = {line.split("\t")[0] for line in dump.read_text(encoding="utf-8").splitlines()}
        (filters / "english_words.txt").write_text("\n".join(sorted(forms)), encoding="utf-8")

    # speller vocabulary: tagger dump forms + dumped speller dicts + plain lists
    words = set()
    tagger_dump = out_dir / "tags" / "output.dump"
    # English: LanguageTool spells against en_US.dict and its lists, not the tagger's words
    if lang == "en":
        dump_frequencies(lang, lt_dir, work, java, classpath, filters / "freq.txt")
        with (filters / "freq.txt").open(encoding="utf-8") as f:
            words.update(line.split("\t")[0] for line in f if line.strip())
    elif tagger_dump.exists():
        with tagger_dump.open(encoding="utf-8", errors="replace") as f:
            for line in f:
                form = line.split("\t")[0]
                if form:
                    words.add(form)
    for rel in SPELLER_LISTS.get(lang, []):
        path = lt_dir / "org" / "languagetool" / "resource" / rel
        if path.exists():
            text = path.read_text(encoding="utf-8", errors="replace")
            words |= set(_speller_lines(lang, text))
    text = spelling_global.read_text(encoding="utf-8")
    words |= set(_speller_lines(lang, text))
    if lang == "en":
        prohibit = lt_dir / "org" / "languagetool" / "resource" / "en/hunspell/prohibit.txt"
        words -= _words_from_lines(prohibit.read_text(encoding="utf-8"))
    if words:
        (filters / "speller.txt").write_text(
            "\n".join(sorted(words)) + "\n", encoding="utf-8"
        )

    if lang != "en":
        dump_frequencies(lang, lt_dir, work, java, classpath, filters / "freq.txt")

    # word lists of Java rules that corylus-grammar runs as replace tables
    if lang == "en":
        shutil.copy(dist_rules / "contractions.txt", filters / "contractions.txt")

    # confusion pairs
    if lang == "es" and (dist_rules / "confusion_pairs.txt").exists():
        shutil.copy(dist_rules / "confusion_pairs.txt", filters / "confusion_pairs.txt")

    logging.info("%s: filter data written to %s", lang, filters)


def make_build_dir(lang, lt_dir, out_root, java, classpath, keep_going):
    dist_rules = lt_dir / "org" / "languagetool" / "rules" / lang
    resource_dir = lt_dir / "org" / "languagetool" / "resource" / lang

    out_dir = out_root / lang
    if out_dir.exists() and (out_dir / "lang_code.txt").exists() and not keep_going:
        logging.info("%s: build dir exists, skipping", lang)
        return True
    out_dir.mkdir(parents=True, exist_ok=True)
    tag_dir = out_dir / "tags"
    tag_dir.mkdir(exist_ok=True)

    # grammar.xml
    grammar = out_dir / "grammar.xml"
    merged_grammar = False
    if dist_rules.exists() and (dist_rules / "grammar.xml").exists():
        # some languages (uk, sk) split rules over several grammar-*.xml files
        # which LT loads by convention; merge them into one file
        extra_grammars = sorted(
            g
            for g in dist_rules.glob("grammar-*.xml")
            if "-l2-" not in g.name  # L2 variants (e.g. English for German speakers) are separate languages
        )
        # LanguageTool also loads style.xml, and the default variant's files
        variant = dist_rules / VARIANTS.get(lang, "")
        extra_grammars += [
            f
            for f in [dist_rules / "style.xml"]
            + ([variant / "grammar.xml", variant / "style.xml"] if lang in VARIANTS else [])
            if f.exists()
        ] + ([OWN_RULES[lang]] if lang in OWN_RULES else [])

        if extra_grammars:
            merged = [
                '<?xml version="1.0" encoding="UTF-8"?>',
                '<rules lang="%s">' % lang,
            ]
            dtd_parser = ET.XMLParser(
                load_dtd=True, resolve_entities=True, no_network=True, huge_tree=True
            )

            def children_of(path):
                try:
                    root = ET.parse(str(path), dtd_parser).getroot()
                except ET.XMLSyntaxError:
                    content = path.read_bytes()
                    try:
                        root = ET.fromstring(content)
                    except ET.XMLSyntaxError:
                        # fragment without a root element: wrap it
                        root = ET.fromstring(b"<rules>" + content + b"</rules>")
                for child in root:
                    if isinstance(child.tag, str):
                        enable_dialogue_dash(child)
                        yield ET.tostring(child, encoding="unicode")

            merged.extend(children_of(dist_rules / "grammar.xml"))
            for extra in extra_grammars:
                merged.extend(children_of(extra))
            merged.append("</rules>")
            grammar.write_text("\n".join(merged), encoding="utf-8")
            merged_grammar = True
        else:
            copyfile(dist_rules / "grammar.xml", grammar)
            merged_grammar = False
    else:
        logging.warning("%s: no grammar.xml", lang)

    # disambiguation.xml
    disambig = out_dir / "disambiguation.xml"
    if (resource_dir / "disambiguation.xml").exists():
        copyfile(resource_dir / "disambiguation.xml", disambig)
    if not disambig.exists():
        disambig.write_text("<?xml version='1.0' encoding='UTF-8'?>\n<rules/>\n")

    for name, dest in [
        ("added.txt", "added.txt"),
        ("removed.txt", "removed.txt"),
        ("multiwords.txt", "multiwords.txt"),
        ("do-not-synthesize.txt", "do-not-synthesize.txt"),
    ]:
        if (resource_dir / name).exists():
            copyfile(resource_dir / name, tag_dir / dest)

    # segment.srx from the core jar
    srx = out_dir / "segment.srx"
    if not srx.exists():
        with ZipFile(lt_dir / "libs" / "languagetool-core.jar") as zf:
            srx.write_bytes(zf.read("org/languagetool/resource/segment.srx"))

    # dictionaries
    output_dump = tag_dir / "output.dump"
    synth_dump = tag_dir / "synth.dump"
    source = DICT_SOURCES.get(lang)

    with TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        if source is None:
            logging.warning("%s: no POS dictionary known; using empty dump", lang)
            output_dump.write_text("")
        else:
            if source[0] == "loose":
                extracted = extract_dict(None, source[1], resource_dir, tmp)
            else:
                jar_path = lt_dir / "libs" / source[1]
                extracted = extract_dict(jar_path, source[2], resource_dir, tmp)

            if ".dict" in extracted and ".info" in extracted:
                if not output_dump.exists():
                    dump_dictionary(java, classpath, extracted[".dict"], extracted[".info"], output_dump)
                synth_dict, synth_info = extracted.get(".dict"), extracted.get(".info")
                # synth dict is a separate {stem}_synth.dict
                synth_pair = {}
                for suffix in (".dict", ".info"):
                    name = f"{source[1] if source[0] == 'loose' else source[2]}_synth{suffix}"
                    loose = resource_dir / name
                    target = tmp / name
                    if loose.exists():
                        copyfile(loose, target)
                        synth_pair[suffix] = target
                    elif source[0] == "jar":
                        with ZipFile(lt_dir / "libs" / source[1]) as zf:
                            entry = f"org/languagetool/resource/{resource_dir.name}/{name}"
                            try:
                                target.write_bytes(zf.read(entry))
                                synth_pair[suffix] = target
                            except KeyError:
                                pass
                if ".dict" in synth_pair and ".info" in synth_pair and not synth_dump.exists():
                    dump_dictionary(java, classpath, synth_pair[".dict"], synth_pair[".info"], synth_dump)
                    # sort by key (column 1) so the FST can be built streaming;
                    # large dumps must not be loaded into memory at once
                    sh(
                        ["sort", "-t", "\t", "-k1,1", "-o", str(synth_dump), str(synth_dump)],
                        env={**os.environ, "LC_ALL": "C"},
                    )
            else:
                output_dump.write_text("")

    if grammar.exists() and not merged_grammar:
        dist_grammar = dist_rules / "grammar.xml"
        canonicalize(dist_grammar if dist_grammar.exists() else grammar, grammar)

    # expand <phraseref idref="..."/> with the matching <phrase> body
    # (comment-aware: commented-out rules keep their <phraseref> verbatim —
    # splicing a phrase body (which may contain <!-- ... --> comments) into a
    # comment region produces nested comments = illegal XML; hit on pt 6.6)
    if grammar.exists():
        content = grammar.read_text(encoding="utf-8", errors="replace")
        m = re.search(r"<phrases>(.*?)</phrases>", content, re.S)
        if m:
            defs = dict(re.findall(r'<phrase id="([^"]+)">(.*?)</phrase>', m.group(1), re.S))
            total = 0
            # split into (comment, live) segments; substitute only in live ones
            segments = re.split(r"(<!--.*?-->)", content, flags=re.S)
            for i, seg in enumerate(segments):
                if i % 2 == 1:  # comment segment (capture group)
                    segments[i] = seg
                    continue
                seg, n = re.subn(
                    r'<phraseref idref="([^"]+)"\s*/>\s*|<phraseref idref="([^"]+)">\s*</phraseref>',
                    lambda mm: defs.get(mm.group(1) or mm.group(2), "").strip(),
                    seg,
                )
                segments[i] = seg
                total += n
            content = "".join(segments)
            if total:
                grammar.write_text(content, encoding="utf-8")
                logging.info("%s: expanded %d phraserefs", lang, total)

    # convert LT SimpleReplaceRule data tables into XML rules
    if grammar.exists():
        tables = []
        if dist_rules.exists():
            for table in sorted(dist_rules.glob("replace*.txt")):
                tables.append((table.stem, table))
        extra = simple_replace_rules(tables, lang=lang)
        if extra:
            content = grammar.read_text(encoding="utf-8", errors="replace")
            content = content.replace("</rules>", extra + "\n</rules>")
            grammar.write_text(content, encoding="utf-8")
            logging.info("%s: appended simple-replace rules from %d tables", lang, len(tables))

    dist_disambig = resource_dir / "disambiguation.xml"
    canonicalize(
        dist_disambig if dist_disambig.exists() else disambig,
        disambig,
    )
    # after canonicalize, which writes the file again from the distribution
    append_global_disambiguation(disambig, lt_dir)

    make_filter_data(lang, lt_dir, resource_dir, dist_rules, out_dir, java, classpath)

    # LT ships the OpenNLP models its English chunker uses
    if lang == "en":
        with TemporaryDirectory() as tmp:
            models = []
            for kind, entry in [("tokenize", "en-token.bin"), ("postag", "en-pos-maxent.bin"), ("chunk", "en-chunker.bin")]:
                with ZipFile(lt_dir / "libs" / f"opennlp-{kind}-models.jar") as zf:
                    models.append(Path(zf.extract(entry, tmp)))
            write_chunker(out_dir / "chunker.json", *models)

    (out_dir / "lang_code.txt").write_text(lang)
    logging.info("%s: done", lang)
    return True


def main():
    logging.basicConfig(level=logging.INFO, format="%(levelname)s %(message)s")
    parser = ArgumentParser()
    parser.add_argument("--lt_dir", type=Path, required=True)
    parser.add_argument("--out_root", type=Path, required=True)
    parser.add_argument("--java", default="java")
    parser.add_argument("--langs", nargs="*", default=None)
    parser.add_argument("--keep-going", action="store_true")
    args = parser.parse_args()

    lt_dir = args.lt_dir.resolve()
    out_root = args.out_root.resolve()
    out_root.mkdir(parents=True, exist_ok=True)

    classpath = os.pathsep.join([str(lt_dir / "libs" / "*")])

    langs = args.langs or sorted(DICT_SOURCES)
    failures = []
    for lang in langs:
        try:
            make_build_dir(lang, lt_dir, out_root, args.java, classpath, args.keep_going)
        except Exception as e:  # noqa: BLE001
            logging.exception("%s failed: %s", lang, e)
            failures.append(lang)

    if failures:
        sys.exit(f"failed languages: {failures}")
    print(f"Done. {len(langs) - len(failures)}/{len(langs)} languages.")


if __name__ == "__main__":
    main()
