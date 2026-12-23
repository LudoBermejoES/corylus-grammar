# Spec Delta

## Purpose

Defines the data file of each language: its header, what the engine checks before it uses a file,
how it is built from a pinned LanguageTool snapshot, and what it leaves out. Corylus downloads these
files, so their size and contents affect every install.

## ADDED Requirements

### Requirement: One file per language with a header
Each language SHALL be one file, `es.cgd` or `en.cgd`. Its first line SHALL be a JSON header of at most 4096 bytes with `format` (1), `language` (`es` or `en`), `rules` (1 to 64 characters, `<LanguageTool version>-<YYYYMMDD>`, the date of the snapshot) and `payloadBytes` (the number of bytes after the line).

#### Scenario: Header of a built file
- **WHEN** `es.cgd` is built from the LanguageTool snapshot 6.9 of 2026-12-21
- **THEN** its first line is a JSON object with `"format":1`, `"language":"es"`, `"rules":"6.9-20261221"` and the size of the payload

### Requirement: Refusal with a clear error
The engine SHALL refuse a file whose header or payload fails a check, naming the failed check in the error message. The checks run in this order: header present and within 4096 bytes; `format` 1; `language` `es` or `en`; `rules` length; the payload has `payloadBytes` bytes; the whole payload decodes.

#### Scenario: Format 2
- **WHEN** a file has `"format":2`
- **THEN** the error says format 2 is not supported and the process exits 2

#### Scenario: Old nlprule binary
- **WHEN** `es_rules.bin` from nlprule is given as `--data`
- **THEN** the engine writes `bad_data` and exits 2

### Requirement: Damaged files fail at start
A file with the wrong length or a payload that does not decode SHALL fail at start with `bad_data`, and SHALL NOT crash the engine during checking.

#### Scenario: File cut in half
- **WHEN** `es.cgd` is cut to half its size
- **THEN** the engine writes `bad_data` and exits 2 before any request is read

### Requirement: Files are replaced by renaming
The build and Corylus SHALL replace a data file by writing a new file and renaming it over the old one. A data file SHALL NOT be written in place while an engine may have it open.

#### Scenario: Build writes a file
- **WHEN** the build writes `es.cgd`
- **THEN** it writes the file in a temporary folder inside the output folder and renames it to `es.cgd`

#### Scenario: Build fails
- **WHEN** the build stops with an error
- **THEN** the output folder has the files it had before

### Requirement: Build from a pinned snapshot is reproducible
The build SHALL take a LanguageTool snapshot as one zip with a pinned SHA-256. Two builds from the same zip SHALL produce identical bytes.

#### Scenario: Two builds
- **WHEN** the build runs twice on the same zip
- **THEN** the two `.cgd` files have equal SHA-256 digests

### Requirement: Excluded data
The data files SHALL NOT have spelling rules, the `PROPIA_` rules, or any word list under CC BY-SA. The spelling dictionary stays, because grammar rules use it to choose suggestions.

#### Scenario: Rule dump
- **WHEN** the rules of `es.cgd` and `en.cgd` are listed
- **THEN** no rule id starts with `PROPIA_` and no spelling rule (for example `MORFOLOGIK_RULE_ES`) appears

### Requirement: Size limit per language
Each decompressed `.cgd` file SHALL be at most 150 MB. The study measured 118.4 MB for Spanish and 50.4 MB for English.

#### Scenario: Built sizes
- **WHEN** both files are built
- **THEN** each is at most 150 MB
