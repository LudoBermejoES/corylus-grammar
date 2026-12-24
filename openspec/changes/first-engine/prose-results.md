# Matches on correct prose

Engine 0.2.2 and LanguageTool 6.6 (2025-03-27) on the same paragraphs, one request per paragraph, `es` and `en` without
a variant, without the spelling rule. About 10,000 words from each of five books of Project Gutenberg, a tenth of the
way in. Command: `build/parity/prose.py`. The texts are not in git.

| | Books | Words | corylus-grammar | LanguageTool 6.6 |
|---|---|---:|---:|---:|
| es | 13507, 14944, 27736, 43017, 58298 | 50,609 | 388, or 7.67 per 1,000 | 384, or 7.59 per 1,000 |
| en | 64317, 1661, 84, 2701, 1342 | 50,581 | 266, or 5.26 per 1,000 | 266, or 5.26 per 1,000 |

English: the same 266 matches. Spanish, all the differences:

| Rule | Only corylus-grammar | Only LanguageTool | Cause |
|---|---:|---:|---|
| `PRONOMBRE_LAISMO_LOISMO` | 3 | 0 | own rule; the three are laísmos. Corylus hides it unless the writer asks for it |
| `COMMA_MARCADOR_DISCURSIVO/7` | 1 | 0 | LanguageTool 6.9, the source of the data, gives it too |
| `COMMA_MARCADOR_DISCURSIVO/4` | 1 | 0 | "—Sin embargo—exclamó": the engine separates the dash from the word |
| `AGREEMENT_POSTPONED_ADJ` | 0 | 1 | "cada vez más débil, más extenuado", which is correct |

Without the laísmo rule, which Corylus hides by default, Spanish has 385 matches against 384.

The books are over 90 years old: their accents ("á", "fué", "sólo") cause most of the Spanish matches, in both programs.

Pending, owner Ludo: accept the Spanish excess of one match in 50,609 words.
