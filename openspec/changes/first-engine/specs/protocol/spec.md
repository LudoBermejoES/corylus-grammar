# Spec Delta

## Purpose

Defines the lines that corylus-grammar and Corylus exchange: start, hello, requests, answers, errors,
limits, shutdown, exit codes and version rules. Its exact form is in design.md, "Protocol".

## ADDED Requirements

### Requirement: One JSON object per line
Every message SHALL be one UTF-8 JSON object ending in LF. Readers SHALL strip one trailing CR. The engine SHALL NOT write a line break inside a message.

#### Scenario: Text with line breaks
- **WHEN** a request text contains a line break
- **THEN** the request is one line, with the break written as a JSON escape

### Requirement: Hello before any answer
The engine SHALL write the hello line after the data file has loaded and before it reads its first request.

#### Scenario: Good data file
- **WHEN** the engine starts with a valid `es.cgd`
- **THEN** the first line on stdout is the hello line with protocol 1, format 1 and lang `es`

#### Scenario: Bad data file
- **WHEN** the engine starts with a truncated file
- **THEN** the first and only line on stdout is a `bad_data` error with a null id, and the exit code is 2

### Requirement: One answer per request
Every request with a readable `id` SHALL get exactly one answer, a `result` or an `error`, carrying the same `id`, in the order received.

#### Scenario: Two requests
- **WHEN** requests "1" and "2" are sent one after the other
- **THEN** the answers arrive in the order "1", "2", each with its id

### Requirement: Errors keep the engine running
A `bad_request`, `too_large` or `wrong_language` error SHALL NOT stop the engine. The next valid request SHALL be answered.

#### Scenario: Malformed line, then a valid request
- **WHEN** a line that is not JSON is sent, then a valid request
- **THEN** the first gets a `bad_request` error with a null id, and the second gets its result

### Requirement: Oversized requests are discarded
A request line over 1,048,576 bytes SHALL get a `too_large` error with a null id. The engine SHALL discard its bytes up to the next LF without storing them, and SHALL keep running.

#### Scenario: 2 MiB line
- **WHEN** a 2 MiB line is sent, then a valid request
- **THEN** the first gets `too_large`, and the second is answered normally

### Requirement: Requests carry a time limit and an id
A request SHALL carry `id` (1 to 64 bytes), `lang`, `text` and `timeLimitMs` (100 to 30000). Its `variant`, when present, SHALL be `en-US` or `en-GB` and only with `lang` `en`. Missing fields, out-of-range values and other types SHALL be `bad_request`.

#### Scenario: Time limit out of range
- **WHEN** `timeLimitMs` is 50
- **THEN** the answer is a `bad_request` error with the request's id

### Requirement: Versions are checked, not negotiated
The engine SHALL speak protocol 1 and data format 1 only, and `--version` SHALL report both. Corylus SHALL refuse any other protocol or format.

#### Scenario: Version output
- **WHEN** `corylus-grammar --version` is run
- **THEN** it prints `corylus-grammar <engine version> protocol 1 format 1` and exits 0 without reading stdin

### Requirement: End of input stops the engine
When stdin reaches end of input, the engine SHALL write nothing more and exit 0. A partial line at end of input SHALL be discarded.

#### Scenario: Client closes input
- **WHEN** the client closes stdin with no request pending
- **THEN** the process exits 0 with no further output

#### Scenario: Partial line
- **WHEN** stdin ends in the middle of a line
- **THEN** that line is discarded and the process exits 0

### Requirement: Exit codes
The engine SHALL exit 0 at end of input, 1 when writing to stdout fails, 2 on usage or data errors, and 3 after an `internal` error.

#### Scenario: Panic while checking
- **WHEN** checking panics
- **THEN** the request gets an `internal` error and the process exits 3

### Requirement: Logs never carry text
The engine SHALL write logs to stderr only, and SHALL NOT write request or answer text there.

#### Scenario: Request with a secret phrase
- **WHEN** a request is checked with a unique phrase in its text
- **THEN** the phrase does not appear on stderr
