#!/usr/bin/env python3
"""Writes es.cgd and en.cgd, the data files of the checker, from the pinned LanguageTool zip.

Two runs give the same bytes. The output folder changes only when both languages are ready.
Next to them go the parts that the tests and build/parity/ read: <lang>_rules.bin,
<lang>_tokenizer.bin and <lang>_speller_meta.txt.

Usage (from the repository root, see README.md):
    target/venv/bin/python build/build_data.py --zip data/lt/LanguageTool-20261221-snapshot.zip
"""

import argparse
import hashlib
import json
import os
import shutil
import subprocess
import sys
import zipfile
from pathlib import Path
from tempfile import TemporaryDirectory

ROOT = Path(__file__).resolve().parents[1]
ZIP_SHA256 = "08a8701e96d09262a59a8d786f19282fd1c32895c051f0d23b5c3a9e7e9dbeca"
# version and date of the snapshot, not of the build: a build date would change the bytes
RULES = "6.9-20261221"
FORMAT = 1


def sha256(path):
    with open(path, "rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def write_cgd(out, lang, speller_options, parts):
    """The layout is in openspec/changes/first-engine/design.md, "Data file"."""
    # as bincode writes a string: its length in 8 bytes, little-endian, and the text
    options = speller_options.read_bytes()
    options = len(options).to_bytes(8, "little") + options
    header = {
        "format": FORMAT,
        "language": lang,
        "rules": RULES,
        "payloadBytes": len(options) + sum(part.stat().st_size for part in parts),
    }
    with open(out, "xb") as f:
        f.write(json.dumps(header, separators=(",", ":")).encode() + b"\n" + options)
        for part in parts:
            with open(part, "rb") as source:
                shutil.copyfileobj(source, f)


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--zip", type=Path, required=True)
    parser.add_argument("--out", type=Path, default=ROOT / "storage")
    args = parser.parse_args()

    found = sha256(args.zip)
    if found != ZIP_SHA256:
        sys.exit(f"{args.zip}: SHA-256 is {found}, expected {ZIP_SHA256}")

    def run(*command):
        subprocess.run(list(map(str, command)), check=True)

    run("cargo", "build", "--release", "--locked", "--manifest-path", ROOT / "Cargo.toml",
        "--features", "corylus-grammar/compile,corylus-grammar/bin", "--bin", "compile")
    target = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target"))

    args.out.mkdir(parents=True, exist_ok=True)
    # inside the output folder, so that the renames at the end stay on one disk; always new,
    # because make_build_dirs.py and compile reuse what they find in an old one
    with TemporaryDirectory(dir=args.out, prefix=".build-") as tmp:
        tmp = Path(tmp)
        with zipfile.ZipFile(args.zip) as zf:
            zf.extractall(tmp / "lt")
        (lt_dir,) = (tmp / "lt").iterdir()
        run(sys.executable, ROOT / "build/make_build_dirs.py", "--lt_dir", lt_dir, "--out_root", tmp / "dirs")

        ready = tmp / "ready"
        ready.mkdir()
        for lang in ("es", "en"):
            tokenizer, rules = ready / f"{lang}_tokenizer.bin", ready / f"{lang}_rules.bin"
            run(target / "release/compile", "--build-dir", tmp / "dirs" / lang,
                "--tokenizer-out", tokenizer, "--rules-out", rules)
            write_cgd(ready / f"{lang}.cgd", lang, ready / f"{lang}_speller_meta.txt", [rules, tokenizer])
        for path in sorted(ready.iterdir()):
            os.replace(path, args.out / path.name)

    for lang in ("es", "en"):
        path = args.out / f"{lang}.cgd"
        print(f"{sha256(path)}  {path.stat().st_size}  {path}")


if __name__ == "__main__":
    main()
