# Spanish rules for fiction

## Why
LanguageTool's Spanish rules miss mistakes that are common in fiction: "subió arriba", "la dije que viniera", "—Hola —Dijo Ana". The group that asks for a dash instead of a hyphen (`GUION_LARGO`) exists but is off.

## What Changes
- Own rules in Spanish, in three categories: dialogue punctuation, redundancies, and pronoun usage (leísmo, laísmo, loísmo).
- `GUION_LARGO` is on.
- A measurement of alerts per 1,000 words of public-domain prose decides which rules stay.

## Capabilities

### New Capabilities
- `spanish-fiction-rules`: the own Spanish rules and their precision.

### Modified Capabilities
None.

## Impact
A rules file in the repository, `build/`, `es.cgd` and its digest, `THIRD-PARTY.md`. Protocol and format do not change. `en.cgd` keeps its bytes.

## Non-goals
- Changes of verb tense: a sentence rule cannot judge them.
- English rules.
- Publishing the data: owner Ludo.
