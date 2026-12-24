# Spec Delta

## Purpose

Limits the memory a loaded language takes and how fast it answers, so the checker can run next to the
writer's editor and return all its memory when it exits. Figures are the study's measurements on a
Mac with Apple M4 and 24 GB, release build, with the limits set above them.

## ADDED Requirements

### Requirement: Memory after use, Spanish
The process SHALL use at most 110 MB of footprint after checking a 1,000-word text in Spanish. The study measured 48 MB.

#### Scenario: Spanish footprint
- **WHEN** the process has loaded `es.cgd` and checked a 1,000-word text
- **THEN** macOS `footprint` reports at most 110 MB

### Requirement: Memory after use, English
The process SHALL use at most 140 MB of footprint after checking a 1,000-word text in English. The study measured 111 MB.

#### Scenario: English footprint
- **WHEN** the process has loaded `en.cgd` and checked a 1,000-word text
- **THEN** macOS `footprint` reports at most 140 MB

### Requirement: Memory returns at exit
Memory SHALL return to the system when the process exits. Nothing SHALL be kept on disk.

#### Scenario: Language change
- **WHEN** the process ends and a new one starts for the other language
- **THEN** the first process holds no memory after it exits

### Requirement: Load time
Loading a data file SHALL take at most 1 second on the measuring Mac. The study measured 0.20 s for Spanish and 0.15 s for English.

#### Scenario: Cold start
- **WHEN** the hello line is awaited from a fresh process
- **THEN** it arrives within 1 second

### Requirement: Paragraph speed
A paragraph of up to 1,000 characters SHALL be answered in at most 50 ms, and at the median in 10 ms in Spanish and 20 ms in English. Engine 0.2.2 measured a median of 8 ms (es) and 15 ms (en), and a maximum of 31 ms (es) and 42 ms (en).

#### Scenario: Paragraph
- **WHEN** 1,000 paragraphs of 1,000 characters are checked one by one
- **THEN** the median is at most 10 ms in Spanish and 20 ms in English, and the maximum at most 50 ms

### Requirement: Long text speed
A 30,000-character text, split by paragraphs and checked one paragraph at a time, SHALL be answered in at most 2 seconds in each language. The study measured 0.9 to 1.4 s (es) and 1.2 s (en).

#### Scenario: Long text
- **WHEN** a 30,000-character text is checked by paragraphs
- **THEN** the total time is at most 2 seconds

### Requirement: Same limits on Windows
The limits above SHALL also hold on Windows x86_64, measured as the private working set in Process Explorer after the same checks. A miss SHALL block the release.

#### Scenario: Windows measurement
- **WHEN** the Windows release binary runs the Spanish scenario
- **THEN** the private working set is at most 110 MB
