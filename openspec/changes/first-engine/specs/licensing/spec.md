# Spec Delta

## Purpose

Defines the licence files, notices, source offer and release gate for corylus-grammar. The program
and its data derive from LanguageTool (LGPL 2.1 or later) and from nlprule (MIT or Apache-2.0), so
the distributed set must carry their terms. It is offered under the GPL 3, which all of them allow.

## ADDED Requirements

### Requirement: Licence files in the repository
The repository SHALL contain `LICENSE` (the GPL 3 text), `LICENSE-LGPL` (the LGPL 2.1 text, for the LanguageTool parts), `LICENSE-MIT` and `LICENSE-APACHE` (for the original nlprule parts), `NOTICE` (which part of the code has which licence, with the Apache-2.0 attribution of the OpenNLP models) and `THIRD-PARTY.md` (each data source with its licence and the notices it asks to keep). Derived source files SHALL keep their licence headers.

#### Scenario: Files present
- **WHEN** the release package script runs
- **THEN** it fails if any of the six files is missing

### Requirement: Licence field
`corylus-grammar/Cargo.toml` SHALL state `GPL-3.0-only` as the licence of the crate, and the MIT and Apache notices SHALL stay in the files they cover.

#### Scenario: Cargo metadata
- **WHEN** `cargo metadata` runs
- **THEN** the license field is `GPL-3.0-only`

### Requirement: Source offer
Each published program and data file SHALL come with its complete corresponding source: this repository at the tagged commit, the LanguageTool zip that the build used, and the build scripts. The download location of the Corylus module SHALL name where this source is, before the first public release.

#### Scenario: Release notes
- **WHEN** a release is published
- **THEN** its notes name the tag, the source location and the snapshot zip with its SHA-256

### Requirement: No further restrictions
Published files SHALL NOT be encrypted, bound to a device or licence key, or restricted to one application. Their terms SHALL NOT forbid modification or reverse engineering for debugging.

#### Scenario: Terms review
- **WHEN** a release is reviewed before publishing
- **THEN** no file or notice imposes a restriction beyond the licences named in THIRD-PARTY.md

### Requirement: Excluded sources
The build SHALL NOT use CC BY-SA word lists. The `PROPIA_` rules SHALL NOT be in this repository until the owner decides and a separate change adds them as a separate file.

#### Scenario: Word list
- **WHEN** THIRD-PARTY.md is checked against the build inputs
- **THEN** no CC BY-SA source is listed

### Requirement: Release gate
No release SHALL be made while THIRD-PARTY.md has an open point about a licence. The owner accepted the GPL 3 for the program and the data, and the public repository, on 2026-12-25.

#### Scenario: Gate closed
- **WHEN** a source is added whose licence is not known to allow the GPL 3
- **THEN** the release is not made
