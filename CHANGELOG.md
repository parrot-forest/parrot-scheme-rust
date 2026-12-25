# Changelog

All notable changes to **parrot-scheme-rust** are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [0.4.1] - 2026-12-25

### Added
- Added `read_one` for parsing exactly one datum without allocating a root result vector.
- Added `Datum::write_to` for streaming printer output into a caller-owned sink.

### Changed
- Kept existing `read` and `Datum::write` behavior unchanged while sharing the same reader limits and printer implementation.

## [0.3.0] - 2026-12-16

### Added
- **Modular Standard Library Profiles**:
  - Added `Vm::with_libraries`, `Engine::with_libraries`, and `SchemeExecutor::with_libraries` (see [docs/LIBRARY-PROFILES.md](docs/LIBRARY-PROFILES.md)), reducing base-library startup peak allocation by ~86.4% (~597 KB vs full library set) and passing strict 1 MiB heap profiles on Cortex-M emulation.
- **Host Metadata & Slicing Runtime**:
  - Added `parrot-scheme-host-metadata` crate exporting read-only JSON signature documents (`HostMetadata::document`) compatible with `no_std + alloc`.
  - Added explicit host execution domains (`docs/NATIVE-EXECUTION-DOMAIN.md`), incremental GC slicing (`collect_garbage_slice`, `docs/GC-SCHEDULING.md`), and pausable long-argument numeric state machines (`docs/NATIVE-WORK.md`).
- **Control-State, Macro & Compilation Budgets**:
  - Enforced workspace and allocation budgets across compilation, macro expansion, continuation capture/restore, `dynamic-wind` handlers, and inspector formatting (`docs/CONTROL-STATE-BUDGET.md`, `docs/COMPILATION-WORKSPACE-BUDGET.md`).
  - Shared immutable macro transformers via `Arc` (`docs/TRANSFORMER-SHARING.md`).

### Fixed
- Fixed call workspace accounting, multi-value bindings, `case-lambda` dispatch, and 19 bytevector argument error-order discrepancies against the R6RS JVM differential suite.
- Migrated continuation and async regression cases and verified 1,095 shared dual-VM differential programs, 2,846 `std` tests, and 2,342 `no_std` tests across Rust 1.85 and 1.93.
- Verified standalone Cortex-M bare-metal emulation (`thumbv7em-none-eabihf`), `wasm32-unknown-unknown`, and `aarch64-unknown-linux-musl` builds (see [docs/MCU-EMULATION.md](docs/MCU-EMULATION.md) and [docs/TESTING.md](docs/TESTING.md)).
