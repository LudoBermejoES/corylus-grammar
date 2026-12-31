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
| `PRONOMBRE_LAISMO_LOISMO/2` la preguntó si, los preguntó si | 0 | 0 | - |
| `PRONOMBRE_LAISMO_LOISMO/3` —la dijo | 42 | 0.020 | 0 |
| `PRONOMBRE_LAISMO_LOISMO/4` la dio un beso | 1 | 0.0005 | 0 |
| `PRONOMBRE_LAISMO_LOISMO/5` la duele | 0 | 0 | - |
| `PRONOMBRE_LEISMO_PLURAL` | 6 | 0.003 | 0 |
| `GUION_LARGO`, of LanguageTool | 12 | 0.006 | 0 |

A rule with no alerts has no known share of false alerts: the books only show that it does not flag their correct sentences. No alert of loísmo appeared. The narrowings below were made on these same books, so the shares are optimistic.

The books do not have the dialogue mistakes, so they were put in by script:

| Mistake put in | Lines | Flagged |
|---|---:|---:|
| Capital in the verb of speech, after words | 2,726 | 2,722 |
| Capital in the verb of speech, after "?", "!" or "..." | 2,007 | 2,002 |
| Space after the dash that opens the line | 4,914 | 4,913 |
| Space after the dash before the verb, in the same lines | 4,914 | 4,904 |
| "- X - dijo" for "—X —dijo": the hyphen that opens the line | 5,624 | 5,609 |

The capital after "?", "!" or "..." can be confused with the line of another speaker. Two hard texts gave no false alert: 5,525 pairs of a line and the next speaker's line, joined by a line break; and the books with a space put before every dash that follows a closing sign and precedes a capital, where the only alert was a real mistake ("—¡Mejor que mejor! —Repuso don Quintín").

The mark of a list must not be taken for a dialogue dash. "- " was put before 39,376 paragraphs and sentences of narration, 17,733 of them with " - " in place of their first comma: 153 were flagged, all with a verb of speech right after a later hyphen ("- Al subir Bautista - le dijo Martín:"). The books have no lists, so "¿" and "¡" after the hyphen could not be measured and are not taken as dialogue.

## Alerts lost and gained from 0.2.0 to 0.2.1
The 25 books have 18,402 alerts with 0.2.0 and 18,400 with 0.2.1; the parity sentences, the same 3,615. None was gained. The two lost were right:

| Book | Rule | Alert | Why it is lost |
|---|---|---|---|
| 49836 | `PRONOMBRE_LEISMO_PLURAL` | "—Entonces, que les busque y les mate." | said aloud, "les" can be "ustedes" |
| 17073 | `PRONOMBRE_LAISMO_LOISMO/3` | "en una carta—que ella rasgó—la juraba ahorcarse" | no dash opens speech, as in "La carta —la contestó ayer— seguía" |

## Independent measurement
90 other books, 7.3 million words, counted before these changes: redundancies stopped removing other alerts, the capital after "?", "!" and "..." was added, and `PRONOMBRE_LAISMO_LOISMO/0`, `/1`, `/2`, `PRONOMBRE_LEISMO_PLURAL` and `GUION_LARGO` were narrowed. They are also from before 0.2.1.

| Rule | Alerts | False |
|---|---:|---:|
| `PRONOMBRE_LAISMO_LOISMO/0` | 53 | 2 |
| `PRONOMBRE_LAISMO_LOISMO/1` | 58 | 0 |
| `PRONOMBRE_LAISMO_LOISMO/2` | 2 | 0 |
| `PRONOMBRE_LAISMO_LOISMO/3` | 105 | 0 |
| `PRONOMBRE_LAISMO_LOISMO/4` | 14 | 0 |
| `PRONOMBRE_LAISMO_LOISMO/5` | 15 | 0 |
| `PRONOMBRE_LEISMO_PLURAL` | 25 | 1 |
| `REDUNDANCIA_VOLVER_A_REPETIR` | 11 | 0 |
| `REDUNDANCIA_DIRECCION/2` entrar | 3 | 0 |
| `REDUNDANCIA_DIRECCION/3` salir | 6 | 0 |
| `GUION_LARGO` | 60 | 2 |
| `DIALOGO_ESPACIO_TRAS_RAYA` | 1,254, of which 1,240 in one book | 6 found |
| `DIALOGO_VERBO_EN_MAYUSCULA`, `REDUNDANCIA_DIRECCION/0` subir, `/1` bajar | 0 | not proven |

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
- Spanish parity sentences: 6,640 (the examples of LanguageTool's rules and `build/parity/probes/es.txt`), 3,567 alerts before and 3,615 after. The 48 differences are new alerts of `GUION_LARGO`, listed in [parity-diff.tsv](parity-diff.tsv). No alert was lost.
- The 25 books: 18,302 alerts before and 18,400 after. The 98 differences are those of the first table. No alert was lost.

## Time per paragraph
500 paragraphs of 13264, 18005 and 49836, both versions in turn on each paragraph, best of 7 rounds, Mac with Apple M4 with other work running, 4 threads. The gap is noise: the new version does not cost time. The table compares 0.1.0 with 0.2.0; from 0.2.0 to 0.2.1 the mean goes from 4.69 to 4.78 ms.

| | Mean | Median | 95th percentile |
|---|---:|---:|---:|
| Before | 5.98 ms | 3.49 ms | 19.18 ms |
| After | 5.60 ms | 3.35 ms | 16.79 ms |

## Data files
Two builds gave the same bytes.

| | Bytes | SHA-256 |
|---|---:|---|
| `es.cgd` | 118,323,923 | `d709e045130497532229a7858d03d1336eadb4fe205a028cb3440f55866524dd` |
| `en.cgd`, unchanged | 50,065,705 | `55bef5ffe5875d97d2f1f208a0321177d2f81419aa1c4a9cb50464e922aefbda` |

## Capital at the start of a line of dialogue
`UPPERCASE_SENTENCE_START` also reads the word after the dash that opens a line. In the 12,047 lines that open with a dash in books 2000, 16625, 17013, 17073, 49836 and 61851 it gives 2 alerts, both false: a comment of the narrator in its own paragraph ("—preguntó con vivo interés"), and a section number with a leftover tag ("—ii<sc/>-").

## Dashes around the narrator's comment
5,937 lines with a comment from the books that put the punctuation after the closing dash: 2000, 13264, 17013, 17340, 49836, 57781, 60464 and 61851. Books with ".—" follow an older norm and are left out. The space that these editions omit before the opening dash was put in by script, so `DIALOGO_ESPACIO_ANTES_DE_RAYA` is measured only with the mistakes put in.

| Rule | Alerts | Read | False |
|---|---:|---:|---:|
| `DIALOGO_INCISO_SIN_VERBO_DE_HABLA` | 48 | 30 | 0 |
| `DIALOGO_PUNTUACION_TRAS_INCISO` | 35 | 26 | 2 |
| `DIALOGO_RAYA_DE_CIERRE` | 4 | 4 | 0 |
| `DIALOGO_ESPACIO_ANTES_DE_RAYA` | 2 | 2 | 0 |
| `DIALOGO_PUNTO_ANTES_DE_INCISO` | 1 | 1 | 0 |

False: a name that is also a common word ("—respondió el cura— Ruy Pérez"), and speakers joined in one paragraph. The rules were narrowed on these same books, so the shares are optimistic.

| Mistake put in | Lines | Flagged |
|---|---:|---:|
| No full stop after the closing dash | 1,274 | 1,200 |
| Punctuation before the closing dash | 3,008 | 2,997 |
| Space before the closing dash | 3,008 | 3,003 |
| No space before the comment | 2,369 | 2,369 |
| Full stop before the verb of speech | 2,299 | 2,148 |

## "Todo era los que" for "lo que"
`LOS_QUE_LO_QUE` gives no alert in 6,000 paragraphs taken at random from 12 novels, and the other alerts are the same with and without it. A text search of its words over the same novels, 1.75 million words, finds no correct sentence that it would flag.

## Two finite verbs in a row
`DOS_VERBOS_SEGUIDOS`, over all the paragraphs of 12 novels, 1,321,612 words without licence text. All the alerts were read. The narrowings were chosen on the first six.

| Novel | Words | Alerts | False |
|---|---:|---:|---:|
| 13264 | 44,493 | 1 | 0 |
| 17013 | 393,060 | 2 | 2 |
| 17223 | 56,810 | 0 | 0 |
| 18005 | 83,416 | 0 | 0 |
| 26929 | 32,038 | 0 | 0 |
| 28212 | 8,401 | 0 | 0 |
| **The six used to choose** | **618,218** | **3** | **2** |
| 15206 | 62,210 | 0 | 0 |
| 17073 | 306,469 | 0 | 0 |
| 17340 | 50,537 | 0 | 0 |
| 20011 | 142,108 | 1 | 1 |
| 27064 | 85,096 | 1 | 0 |
| 49836 | 56,974 | 0 | 0 |
| **The other six** | **703,394** | **2** | **1** |

That is 0.23 false alerts per 100,000 words. Before the last narrowings the other six gave 8 alerts, 7 false: 1.0 per 100,000 words. Five of the 7 were an adjective before "ser" or "estar" ("preciso era", "despierto estoy", "cuan larga era"), which is now left out, so the figure of the other six is optimistic too.

| Alert | Kind | False |
|---|---|---|
| "no soló consoló a la muchacha" | typing mistake, "sólo" | no |
| "cayó es un abismo" | typing mistake, "en" | no |
| "lo mismo me da monea metálica" | "moneda", as a character says it | yes |
| "se trata ahorra de buscarr el sitio" | "ahora", as a character says it | yes |
| "El refrán de el buen paño en el arca se vende era verdad" | a saying used as a noun | yes |

The mistake put in by script: one paragraph, one verb, and next to it another verb of the same person taken at random from the novels. It shows which sentences the rule reaches, not the share of real mistakes that it finds.

| | Paragraphs | Flagged |
|---|---:|---:|
| The six used to choose | 10,227 | 4,020 (39.3%) |
| The other six | 13,434 | 5,309 (39.5%) |

Of the 8,125 not flagged in the other six, 4,389 have a word such as "que" or "cuando" before the verbs, 1,133 start with a capital, 590 start with "haber" and 375 come after "y", "o" or "ni".

- Forms that are also a noun or an adjective, 1,683 of them in 25,342 made-up frames, not all of them correct ("Juan bebe vino", "El vino llegó tarde"): 8 forms are flagged, "acepta", "acepto", "dan", "era", "habla", "refleja", "son" and "ve", most of them in frames that are not Spanish.
- An adjective before the verb, 498 forms in 17,928 made-up frames ("Muy corta tenía", "Ayer, despierta quedó"): 5 forms are flagged, "acepta", "acepto", "refleja", "solido" and "valida".
- Other alerts: 14,313 in the novels and 3,682 in the 6,812 example sentences of LanguageTool's rules. None is lost; the 5 and the 4 new ones are of this rule.
- `es.cgd`: from 118,327,156 to 118,399,740 bytes, SHA-256 `215d1f348d1f9d8d49e9f514ea64f3ff94c2321d6fceb384f30ec171c273e55e`. Memory after 1,500 paragraphs: 59 to 60 MB before, 59 MB after.
