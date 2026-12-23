# Spec Delta

## Purpose

Defines what corylus-grammar reports for Spanish and English text: which rules run, how positions
are counted, when an answer is incomplete, and how false alerts are limited. Corylus shows these
answers as grammar underlines in the editor.

## ADDED Requirements

### Requirement: Spanish and English only
The engine SHALL check Spanish (`es`) and English (`en`) text only. A data file for any other language SHALL be refused at start.

#### Scenario: Other language refused
- **WHEN** the engine starts with a data file whose header names a language other than `es` or `en`
- **THEN** it writes a `bad_data` error and exits 2

### Requirement: No spelling matches
The engine SHALL report no match from a spelling rule. Spelling is checked by Hunspell in Corylus.

#### Scenario: Misspelled word without a grammar error
- **WHEN** the text "Hacía frío en la cassa." is checked
- **THEN** the result has no match on "cassa"

### Requirement: English variants accepted unless one is requested
Without `variant`, the engine SHALL accept both British and American spelling. With `variant` set to `en-US` or `en-GB`, it SHALL flag the spellings of the other variant.

#### Scenario: British word, no variant
- **WHEN** "The harbour is quiet." is checked without `variant`
- **THEN** the result has no match on "harbour"

#### Scenario: British word, American variant
- **WHEN** "The harbour is quiet." is checked with `variant` `en-US`
- **THEN** the result has a match on "harbour"

### Requirement: Positions count UTF-16 code units
Match `start` and `end` SHALL count UTF-16 code units of the text as received, with `end` exclusive. A match SHALL NOT start or end inside a surrogate pair.

#### Scenario: Emoji before a match
- **WHEN** a text gives a match at position p, and the same text with "😀 " (two UTF-16 units and a space) in front gives a match on the same words
- **THEN** the second match has start p+3 and end p+3+(the length of the first match in UTF-16 units)

### Requirement: Time limit gives an incomplete answer
A check SHALL stop before the first rule that starts after `timeLimitMs` has passed, and SHALL answer with the matches found so far and `complete` false with reason `time_limit`. The answer SHALL arrive within `timeLimitMs` plus 250 ms.

#### Scenario: 30,000 characters without punctuation
- **WHEN** a 30,000-character text without sentence-ending punctuation is checked with `timeLimitMs` 1000
- **THEN** the answer arrives within 1250 ms and has `complete` false

#### Scenario: Text that finishes in time
- **WHEN** a 1,000-character paragraph is checked with `timeLimitMs` 3000
- **THEN** the answer has `complete` true

### Requirement: Same errors as the reference except removed rules
Except for the spelling rules and the variant rules that are off, the engine SHALL report the same matches, with the same rule ids, positions, messages and replacements, as nlprule commit 04baf06 on the same text.

#### Scenario: Parity run
- **WHEN** the parity sets of the study (8,077 Spanish and 8,060 English lines, 3,000 of them altered at random) are checked by both versions
- **THEN** the differences consist only of matches of removed rules

### Requirement: Error detection not below LanguageTool 6.6
On the study's 30 Spanish and 30 English sentences with one error each, the engine SHALL detect at least as many errors as LanguageTool 6.6 did: 24 in Spanish and 20 in English.

#### Scenario: Error set
- **WHEN** the 30 sentences of each language are checked
- **THEN** the Spanish count is at least 24 and the English count at least 20

### Requirement: Few false alerts on correct prose
On correct prose, the engine SHALL give no more matches per 1,000 words than LanguageTool 6.6 on the same text, over 50,000 words per language. The study's correct texts (645 Spanish words, 583 English words) SHALL give no spelling or variant match.

#### Scenario: Correct English text
- **WHEN** the 583-word correct English text is checked without `variant`
- **THEN** it has no match on a spelling or variant rule

### Requirement: Empty and unusual text does not crash
The engine SHALL answer every well-formed request. Empty text, text with NUL, emoji, CRLF, Arabic and Chinese characters, and 20,000 letters in a row SHALL give an answer and no panic.

#### Scenario: Empty text
- **WHEN** a request has `text` set to the empty string
- **THEN** the answer is complete with no matches

#### Scenario: Unusual characters
- **WHEN** each of the 24 unusual cases of the test set is checked
- **THEN** each gets a result, and the process does not exit with code 3

### Requirement: Same text, same answer
With the same data file and the same `variant`, the same text SHALL give byte-identical answers across runs.

#### Scenario: Two runs
- **WHEN** a text is checked twice in two processes
- **THEN** the two result lines are equal byte for byte
