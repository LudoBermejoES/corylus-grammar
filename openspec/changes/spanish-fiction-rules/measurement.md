# Measurement

## Text
25 books of Project Gutenberg, 2,113,410 words. Numbers: 13264, 15206, 17013, 17073, 17223, 17340, 18005, 20011, 26929, 27064, 27295, 28212, 29137, 31637, 40544, 43033, 43432, 44358, 44512, 49836, 52392, 53587, 57781, 58865, 60464. Prepared: licence text removed, lines joined into paragraphs, "--" turned into "—", and a space put before the dash of "Hola—dijo". The texts are not in git.

## Alerts and false alerts
All the alerts were read, not a sample. False: the sentence is correct, or the correction is wrong.

| Rule | Alerts | Per 1,000 words | False |
|---|---:|---:|---:|
| `DIALOGO_ESPACIO_TRAS_RAYA/0`, `/1`, `/2` | 0 | 0 | - |
| `DIALOGO_VERBO_EN_MAYUSCULA` | 0 | 0 | - |
| `REDUNDANCIA_DIRECCION/0` subir, `/1` bajar, `/2` entrar | 0 | 0 | - |
| `REDUNDANCIA_DIRECCION/3` salir | 1 | 0.0005 | 0 |
| `REDUNDANCIA_VOLVER_A_REPETIR` | 2 | 0.0009 | 0 |
| `PRONOMBRE_LAISMO_LOISMO/0` la dije que | 13 | 0.006 | 0 |
| `PRONOMBRE_LAISMO_LOISMO/1` la dijo: | 21 | 0.010 | 0 |
| `PRONOMBRE_LAISMO_LOISMO/2` la preguntó si | 0 | 0 | - |
| `PRONOMBRE_LAISMO_LOISMO/3` —la dijo | 43 | 0.020 | 0 |
| `PRONOMBRE_LAISMO_LOISMO/4` la dio un beso | 1 | 0.0005 | 0 |
| `PRONOMBRE_LAISMO_LOISMO/5` la duele | 0 | 0 | - |
| `PRONOMBRE_LEISMO_PLURAL` | 7 | 0.003 | 0 |
| `GUION_LARGO`, of LanguageTool | 12 | 0.006 | 0 |

A rule with no alerts has no known share of false alerts: the books only show that it does not flag their correct sentences. No alert of loísmo appeared. The narrowings below were made on these same books, so the shares are optimistic.

The books do not have the dialogue mistakes, so they were put in by script:

| Mistake put in | Lines | Flagged |
|---|---:|---:|
| Capital in the verb of speech | 2,726 | 2,722 |
| Space after the dash that opens the line | 4,914 | 4,913 |
| Space after the dash before the verb, in the same lines | 4,914 | 4,904 |

## Rules narrowed or left out

| Rule | Alerts | False | Decision |
|---|---:|---:|---|
| Capital in the verb after a dash without a space before it, or before "que" | 2 | 2 | narrowed |
| "salir fuera" | 2 | 1 | left out; "salir afuera" stays |
| "volver a repetirlo" | 4 | 1 | left out |
| "lo dije que" | 1 | 1 | left out |
| "lo exigía que", an earlier version for more verbs | 1 | 1 | left out |
| "la había exigido si" | 1 | 1 | narrowed: "si" only after "preguntar" |
| "los decía:" | 1 | 1 | narrowed: only "la" and "las" |

## Other alerts
- Spanish parity sentences: 6,640 (the examples of LanguageTool's rules and `build/parity/probes/es.txt`), 3,567 alerts before and 3,621 after. The 54 differences are new alerts of `GUION_LARGO`, listed in [parity-diff.tsv](parity-diff.tsv). No alert was lost.
- The 25 books: 18,302 alerts before and 18,402 after. The 100 differences are those of the first table. No alert was lost.

## Time per paragraph
500 paragraphs of 13264, 18005 and 49836, both versions in turn on each paragraph, best of 7 rounds, Mac with Apple M4, 4 threads.

| | Mean | Median | 95th percentile |
|---|---:|---:|---:|
| Before | 6.55 ms | 4.12 ms | 21.92 ms |
| After | 6.51 ms | 4.06 ms | 22.08 ms |

## Data files
Two builds gave the same bytes.

| | Bytes | SHA-256 |
|---|---:|---|
| `es.cgd` | 118,300,653 | `991388c33e97ba87f4584293f76e51d4d9f0d64fd226893fc735ba6ca5cdd8a0` |
| `en.cgd`, unchanged | 50,065,705 | `55bef5ffe5875d97d2f1f208a0321177d2f81419aa1c4a9cb50464e922aefbda` |
