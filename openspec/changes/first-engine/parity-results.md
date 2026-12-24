# Parity with nlprule 04baf06

Engine 0.2.2 without a variant against the `check_server` of 04baf06: the examples of LanguageTool's rules, the probe
sentences and 3,000 of them with a word dropped, repeated or swapped. Command: `build/parity/previous.py`.

| | Sentences | Matches of 04baf06 | Matches of 0.2.2 | Lost | New |
|---|---:|---:|---:|---:|---:|
| es | 9,640 | 6,895 | 6,608 | 376 | 89 |
| en | 26,570 | 17,144 | 14,524 | 2,642 | 22 |

**Lost.** Spanish: 372 of spelling and 4 of the `PROPIA_` rules, both removed. English: 2,510 of spelling and 132 of rules
for American English, which come back with `variant` `en-US`.

**New.** 69 of `GUION_LARGO`, turned on for Spanish. One repeated word ("Ellos Ellos an") that 04baf06 does not flag.
The other 41 had been hidden by a removed match on the same words.

**Mistakes.** `corylus-grammar/tests/errors/` has 30 sentences per language with one common mistake each. The engine finds 22 in
Spanish and 23 in English, the same as LanguageTool 6.6 without spelling. They are not the sentences of the study, which
were not kept, so its minimum of 24 and 20 does not apply to them. Pending, owner Ludo: accept 22 for Spanish.

**Step limit of the regexes.** No search reached it in these 36,210 sentences, nor in 144,184 words of novels.
