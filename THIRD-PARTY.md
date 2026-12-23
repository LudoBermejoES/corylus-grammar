# Data sources and their licences

Where the word lists, rules, dictionaries and models of corylus-grammar come from. "The zip" is the LanguageTool
snapshot that [README.md](README.md) names. The licence of each part of the code is in [NOTICE](NOTICE).

No file of the zip that the build reads says that it is under CC BY-SA.

"LGPL" means that no version is stated: the file has no licence note or only says "LGPL", and LanguageTool's `README.md`
puts everything without its own note under "the LGPL, see file COPYING.txt", which is the text of version 2.1. "LGPL 2.1 or
later" is written only where the header of the file says so.

## In the data files (`es.cgd`, `en.cgd`)

`build/make_build_dirs.py` reads all of them from the zip.

| Source | Used in | Licence | Where the zip says so |
|---|---|---|---|
| `rules/es/grammar.xml`, `style.xml`, `replace*.txt`, `confusion_pairs.txt` | es | XML files: LGPL 2.1 or later; lists: LGPL | headers; `README.md` |
| `rules/en/grammar.xml`, `style.xml`, `en-US/grammar.xml`, `en-US/style.xml`, `replace*.txt`, `contractions.txt` | en | XML files: LGPL 2.1 or later; lists: LGPL; part of `grammar.xml` comes from After the Deadline, see "Open points" | headers; `README.md` |
| `resource/es/`: `disambiguation.xml`, `entities.ent`, `added.txt`, `removed.txt`, `multiwords.txt`, `hyphenated_words.txt`, `hunspell/spelling.txt`, `hunspell/ignore.txt` | es | `disambiguation.xml`: LGPL 2.1 or later; others: LGPL | header; `README.md` |
| `resource/en/`: `disambiguation.xml`, `added.txt`, `removed.txt`, `do-not-synthesize.txt`, `multiwords.txt`, `hunspell/spelling.txt`, `spelling_custom.txt`, `spelling_en-US.txt`, `prohibit.txt` | en | LGPL | `README.md` |
| `disambiguation-global.xml`, `spelling_global.txt`, `segment.srx`, in `languagetool-core.jar` | es, en | `disambiguation-global.xml`: LGPL 2.1 or later; others: LGPL | header; `README.md` |
| `spanish-pos-dict.jar` 2.5, by Jaume Ortolà: words, tags, inflected forms and frequencies | es | LGPL 2.1 | its `pom.xml` |
| `english-pos-dict.jar` 0.6: words, tags, inflected forms and frequencies | en; its word list also in es | LGPL 2.1, with the notices below | its `pom.xml`, `resource/en/pos-readme.txt`, `agid-readme.txt`, `12dicts-readme.html` |
| Word frequencies inside those dictionaries, from Mozilla's [Gaia](https://github.com/mozilla-b2g/gaia/), which took them from Spell On It. Changed: reduced to 26 levels | es, en | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) | `README.md`, "Frequency data", which does not name the languages |
| OpenNLP models 1.5: `en-token.bin`, `en-pos-maxent.bin`, `en-chunker.bin` | en | Apache-2.0 | `pom.xml` of the `opennlp-*-models.jar` files |

## In this repository, compiled into the program

Paths are inside `corylus-grammar/`.

| File | Source | Licence |
|---|---|---|
| `src/builtin_data/en/`: `coherency.txt`, `compounds.txt`, `det_a.txt`, `det_an.txt`, `diacritics.txt`, `en-US-GB.txt`, `specific_case.txt`, `wrong_word_in_context.txt`; `replace_us.txt` (`en-US/replace.txt` in the zip) | LanguageTool, identical to the zip | LGPL; `diacritics.txt` says "Based on After the Deadline", see "Open points" |
| `src/builtin_data/es/`: `compounds.txt`, `wrong_word_in_context.txt` | LanguageTool, identical to the zip | LGPL |
| `src/builtin_data/en/speller_curated.txt` | LanguageTool, from the code of `AbstractEnglishSpellerRule`, by its header | LGPL |
| `configs/en/det_a.txt`, `det_an.txt` | LanguageTool, a version with a few words less than the zip | LGPL |
| `src/speller_data/es/ignore.txt`, `prohibit.txt`; `src/speller_data/en/prohibit_custom.txt`, `spelling_custom.txt` | LanguageTool, identical to the zip | LGPL |
| `src/speller_data/es/spelling.txt`; `src/speller_data/en/ignore.txt`, `prohibit.txt`, `spelling.txt`, `spelling_en-US.txt` | LanguageTool, by their headers and contents, but not identical to the zip; the version is not recorded. 8 entries of `en/ignore.txt` and 23 of `en/spelling.txt` are nowhere in the zip | LGPL |
| `src/speller_data/*/replace_words.txt` | words of LanguageTool's `replace*.txt` and `contractions.txt` | LGPL |

## Notices to keep

`en.cgd` and `es.cgd` contain words of LanguageTool's English dictionary. Its sources ask that these notices go with every
copy. This is the text of `resource/en/agid-readme.txt` in the zip:

```text
The final product is under the following copyright, as well as any
copyrights mentioned below.

  Copyright 2000-2003 by Kevin Atkinson

  Permission to use, copy, modify, distribute and sell this database,
  the associated scripts, the output created form the scripts and its
  documentation for any purpose is hereby granted without fee,
  provided that the above copyright notice appears in all copies and
  that both that copyright notice and this permission notice appear in
  supporting documentation. Kevin Atkinson makes no representations
  about the suitability of this array for any purpose. It is provided
  "as is" without express or implied warranty.

The part-of-speech database is taken from Alan Beale 2of12id
and the WordNet database which is under the following copyright:

    This software and database is being provided to you, the LICENSEE, by
    Princeton University under the following license.  By obtaining, using
    and/or copying this software and database, you agree that you have
    read, understood, and will comply with these terms and conditions.:

    Permission to use, copy, modify and distribute this software and
    database and its documentation for any purpose and without fee or
    royalty is hereby granted, provided that you agree to comply with
    the following copyright notice and statements, including the disclaimer,
    and that the same appear on ALL copies of the software, database and
    documentation, including modifications that you make for internal
    use or for distribution.

    WordNet 1.6 Copyright 1997 by Princeton University.  All rights reserved.

    THIS SOFTWARE AND DATABASE IS PROVIDED "AS IS" AND PRINCETON
    UNIVERSITY MAKES NO REPRESENTATIONS OR WARRANTIES, EXPRESS OR
    IMPLIED.  BY WAY OF EXAMPLE, BUT NOT LIMITATION, PRINCETON
    UNIVERSITY MAKES NO REPRESENTATIONS OR WARRANTIES OF MERCHANT-
    ABILITY OR FITNESS FOR ANY PARTICULAR PURPOSE OR THAT THE USE
    OF THE LICENSED SOFTWARE, DATABASE OR DOCUMENTATION WILL NOT
    INFRINGE ANY THIRD PARTY PATENTS, COPYRIGHTS, TRADEMARKS OR
    OTHER RIGHTS.

    The name of Princeton University or Princeton may not be used in
    advertising or publicity pertaining to distribution of the software
    and/or database.  Title to copyright in this software, database and
    any associated documentation shall at all times remain with
    Princeton University and LICENSEE agrees to preserve same.

Alan Beale 2of12id.txt is indirectly derived from the Moby part-of-speech
database and the WordNet database.  The Moby part-of-speech is in the
public domain:

    The Moby lexicon project is complete and has
    been place into the public domain. Use, sell,
    rework, excerpt and use in any way on any platform.

    Placing this material on internal or public servers is
    also encouraged. The compiler is not aware of any
    export restrictions so freely distribute world-wide.

    You can verify the public domain status by contacting

    Grady Ward
    3449 Martha Ct.
    Arcata, CA  95521-4884

    grady@netcom.com
    grady@northcoast.com


The word list used is a combination of several word list:

1) The ENABLE2K word lists which is in the public domain:

     The ENABLE master word list, WORD.LST, is herewith formally
     released into the Public Domain. Anyone is free to use it or
     distribute it in any manner they see fit. No fee or registration
     is required for its use nor are "contributions" solicited (if you
     feel you absolutely must contribute something for your own peace
     of mind, the authors of the ENABLE list ask that you make a
     donation on their behalf to your favorite charity). This word
     list is our gift to the Scrabble community, as an alternate to
     "official" word lists. Game designers may feel free to
     incorporate the WORD.LST into their games. Please mention the
     source and credit us as originators of the list. Note that if
     you, as a game designer, use the WORD.LST in your product, you
     may still copyright and protect your product, but you may *not*
     legally copyright or in any way restrict redistribution of the
     WORD.LST portion of your product. This *may* under law restrict
     your rights to restrict your users' rights, but that is only
     fair.

2) All of the word lists except ABLE.LST in the ENABLE2K Supplemnt
   which consists of:

     2DICTS.LST  ALSO.LST   LETTERS.LST  OSPDADD.LST  UCACR.LST
     LCACR.LST  NOPOS.LST    PLURALS.LST  UPPER.LST

   All of these word lists are also in the public domain.

3) The list of signature words from the YAWL package which is in the
   public domain.

4) The UK Advanced Cryptics Dictionary which in under the following
   copyright:

     Copyright (c) J Ross Beresford 1993-1999. All Rights Reserved.

     The following restriction is placed on the use of this
     publication: if The UK Advanced Cryptics Dictionary is used
     in a software package or redistributed in any form, the
     copyright notice must be prominently displayed and the text
     of this document must be included verbatim.

     There are no other restrictions: I would like to see the
     list distributed as widely as possible.

5) Some extra words found in the Part-Of-Speech database that was not
   found in any of the above word lists.

6) Words found in the Jargon File Word List package, available at
   http://aspell.sourceforge.net/wl/, which is in the Public Domain.

7) Words in 2of12id.txt not in any of the word lists above.  2of12id is
   indirectly derived from all the above sources and most of the word
   lists from the Moby Words package:

     10196pla.ces 113809of.fic 21986na.mes 256772co.mpo 354984si.ngl
     3897male.nam 4160offi.cia 4946fema.len 6213acro.nym 74550com.mon

   The Moby Word package, like the Part-Of-Speech database is in the
   public domain.

8) And finally some extra words that I added myself.  These words can be
   found in the file "extra-words"
```

12dicts, compiled by Alan Beale, is in the public domain, except that its list 2of12inf depends on AGID, whose terms are
above. He asks to be acknowledged.

## Open points

Each one blocks the public release, not the work on the program.

| Point | Owner |
|---|---|
| The header of `rules/en/grammar.xml` says that "portions of rules are converted from After The Deadline grammar checker [...] licensed under GNU GPL", and does not say which rules. They are in `en.cgd`. `diacritics.txt` says "Based on After the Deadline" and is in the program. Decide whether they can be published under the LGPL or must be taken out. | Ludo |
| The contributions of the nlprule branch `pr-92` are in the imported code. Their author's licence is not recorded, nor is there a list of the lines. | Ludo |
| The `pom.xml` of both dictionaries says LGPL 2.1 without "or later", and the word lists state no version. Decide whether the program and the data files can be offered under "2.1 or later" or only under 2.1. | Ludo |
| LanguageTool's `README.md` names `README_es_ES.txt` and `README.txt` as the sources of its Spanish dictionaries. Neither is in the zip, so their notices are not checked. | Ludo |

## History

corylus-grammar-ruler, the fork this project comes from, used the word list of wordfreq (CC BY-SA). It is not in this
repository and the build does not use it: the frequencies are those of LanguageTool's dictionaries.
