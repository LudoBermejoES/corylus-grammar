"""LanguageTool's answers, kept on disk: the reference release does not change between runs."""
import json
import sqlite3
from pathlib import Path

PATH = Path(__file__).resolve().parents[2] / "target/parity/lt-cache.sqlite"
_db = None


def release(lt_dir):
    jar = (Path(lt_dir) / "languagetool-server.jar").stat()
    return f"{Path(lt_dir).resolve()} {jar.st_size} {jar.st_mtime_ns}"


def _open():
    global _db
    if _db is None:
        PATH.parent.mkdir(parents=True, exist_ok=True)
        _db = sqlite3.connect(PATH, isolation_level=None, timeout=60)
        _db.execute("PRAGMA synchronous=OFF")
        _db.execute("CREATE TABLE IF NOT EXISTS answers"
                    " (release, lang, text, matches, PRIMARY KEY (release, lang, text))")
    return _db


def get(release, lang, text):
    """The stored answer, or None."""
    row = _open().execute(
        "SELECT matches FROM answers WHERE release=? AND lang=? AND text=?", (release, lang, text)).fetchone()
    return row and json.loads(row[0])


def put(release, lang, text, answer):
    _open().execute("INSERT OR REPLACE INTO answers VALUES (?,?,?,?)", (release, lang, text, json.dumps(answer)))
