# Spec Delta

## Purpose

Defines the platforms corylus-grammar is built for, what the shipped program must contain and must
not contain, and how its releases are built. Corylus ships the program on macOS (Apple silicon) and
Windows (x86_64) only.

## ADDED Requirements

### Requirement: Two release targets
The release build SHALL succeed and pass `cargo test --release` on macOS Apple silicon (`aarch64-apple-darwin`) and on Windows x86_64 with the MSVC toolchain (`x86_64-pc-windows-msvc`).

#### Scenario: Windows build
- **WHEN** the release build runs on Windows x86_64
- **THEN** the link succeeds and the tests pass; no `dlopen` symbol is required

### Requirement: No network, Java or Python in the program
The shipped program SHALL NOT depend on an HTTP client or server, Java, or Python. Its dependency tree SHALL NOT contain `tokio`, `hyper`, `reqwest`, `jni` or `pyo3`.

#### Scenario: Dependency tree
- **WHEN** `cargo tree` runs for the release package features
- **THEN** none of those crates appears

### Requirement: Shipped features only
The shipped program SHALL be built without the `compile`, `bin`, `zh` and `ja` features. The data build is a separate step.

#### Scenario: Feature list
- **WHEN** the release package script runs
- **THEN** it fails if one of these features is enabled

### Requirement: Size limit
Each shipped program SHALL be at most 8 MB uncompressed. The study measured about 5 MB.

#### Scenario: Binary size
- **WHEN** the release binary is built
- **THEN** its size is at most 8 MB

### Requirement: Apple silicon binary is signed
The macOS binary SHALL carry a code signature (ad hoc is enough), because Apple silicon does not run unsigned programs.

#### Scenario: Signature check
- **WHEN** `codesign --verify` runs on the binary
- **THEN** it succeeds

### Requirement: Releases are built on the developer's machines
Release binaries and data files SHALL be built and tested on the two target machines by hand, not in a hosted CI service. The release package script SHALL print the SHA-256 of each file it packages.

#### Scenario: Release package
- **WHEN** the package script runs on each machine
- **THEN** it prints the program's and each data file's SHA-256, for the pins in Corylus
