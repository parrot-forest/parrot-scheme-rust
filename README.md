<p align="center">
  <img src="assets/logo.jpg" alt="parrot-scheme-rust Logo" width="220" />
</p>

<h1 align="center">parrot-scheme-rust</h1>

<p align="center">
  <strong>Embeddable, Slice-Scheduled Rust R6RS Scheme Bytecode VM (<code>no_std + alloc</code>) for Embedded & Edge Systems</strong>
</p>

<p align="center">
  <a href="LICENSE-APACHE"><img src="https://img.shields.io/badge/License-MIT%20OR%20Apache--2.0-green.svg" alt="License: MIT OR Apache-2.0" /></a>
  <img src="https://img.shields.io/badge/Rust-1.85%2B%20(Edition%202024)-dea584.svg" alt="Rust 1.85+" />
  <img src="https://img.shields.io/badge/no__std-alloc-blue.svg" alt="no_std + alloc" />
  <a href="CHANGELOG.md"><img src="https://img.shields.io/badge/Version-0.3.0-informational.svg" alt="Version 0.3.0" /></a>
</p>

<p align="center">
  <strong>English</strong> | <a href="README_CN.md">简体中文</a>
</p>

---

## Overview

**parrot-scheme-rust** is a native Rust R6RS Scheme bytecode VM engineered for embedded devices, edge gateways, and resource-constrained hosts. Its core runs on `no_std + alloc`, executes cooperatively in instruction slices (`run_slice`), performs incremental tracing GC, supports modular standard-library trimming, and enforces end-to-end resource budgets and cancellation. It can be embedded directly in Rust applications or hosted inside [Parrot](https://github.com/parrot-forest/parrot) Actors.

### Key Features

- **Comprehensive R6RS Subsystem**: Closures, explicit call frames with proper tail calls (TCO), multiple values and multi-shot continuations (`call/cc`), `dynamic-wind`, hygienic macros (`syntax-rules` / `syntax-case` / `quasisyntax`), library modules, records, enumerations, conditions, hashtables, streaming UTF-8/16/32 ports, and full numeric tower (arbitrary-precision integers, rationals, IEEE 754 floats, complex numbers, bitwise ops).
- **`no_std + alloc` & Modular Library Profiles**: Defaults to `std` for desktop/Linux convenience while supporting `no_std + alloc` via `--no-default-features`. `Vm::with_libraries` trims unused standard libraries, cutting startup peak allocation by ~86% for base profiles (see [docs/LIBRARY-PROFILES.md](docs/LIBRARY-PROFILES.md)).
- **Deterministic Slice Scheduling & Incremental GC**: `vm.run_slice(budget)` and `collect_garbage_slice` let host schedulers bound both bytecode dispatch and GC maintenance per tick, with cooperative cancellation across reading, macro expansion, compilation, bytecode verification, and evaluation.
- **Type-Safe Rust Embedding API**: Inject synchronous or asynchronous host capabilities via `NativeLibrary`, `HostType<T>`, `Root` handles, and `PendingToken`; run multi-fiber `Engine` instances or dedicated `SchemeExecutor` workers, and export read-only JSON host signatures via `parrot-scheme-host-metadata`.
- **Cross-Target Verification**: Continuously validated across Linux (`x86_64` / `aarch64-unknown-linux-musl`), WebAssembly (`wasm32-unknown-unknown`), and Cortex-M bare-metal emulation (`thumbv7em-none-eabihf`), alongside dual-VM differential testing against `parrot-scheme-jvm`.

---

## Workspace Layout

| Crate / Path | Description |
|---|---|
| `crates/scheme` (`parrot-scheme-rust`) | Core R6RS bytecode VM (`no_std + alloc` / `std`), tracing GC, library profiles, and embedding API |
| `crates/host-metadata` (`parrot-scheme-host-metadata`) | Exports read-only JSON metadata documents for registered `NativeLibrary` APIs (`no_std + alloc`) |
| `crates/cli` (`parrot-scheme-rust-cli`) | Command-line runner (`parrot-scheme-rust`), REPL, and diagnostic probe (`scheme-probe`) |
| `examples/` | Shared Scheme programs, Rust embedding/security examples, and Cortex-M QEMU emulation (`examples/mcu-qemu/`) |

> **Parrot Actor Integration**: The legacy `adapters/parrot` crate has been removed and unified into `parrot/interop/scheme` (`parrot-scheme`) in the Parrot repository (see [docs/actor-guide/README.md](docs/actor-guide/README.md)).

---

## Quick Start

### Requirements

- **Rust 1.85+** (Edition 2024)

### Add Dependency (`crates.io`)

```sh
cargo add parrot-scheme-rust
# Or for no_std + alloc embedded targets:
cargo add parrot-scheme-rust --no-default-features
```

### Run CLI & Built-in Examples

```sh
# Execute a Scheme script
cargo run --bin parrot-scheme-rust -- examples/tail-sum-display.ss

# Evaluate an arbitrary-precision expression
cargo run --bin parrot-scheme-rust -- -e '(+ 9223372036854775807 1)'

# Run the slice-scheduled embedded Actor example
cargo run -p parrot-scheme-rust --example embedded_actor
```

### Embed Slice-Scheduled VM in Rust

```rust
use parrot_scheme_rust::{Limits, RunState, Vm};

fn main() -> Result<(), parrot_scheme_rust::Error> {
    let mut vm = Vm::new(Limits::default())?;
    vm.start("(let loop ((n 10000)) (if (= n 0) 42 (loop (- n 1))))")?;

    loop {
        match vm.run_slice(128)? {
            RunState::Yielded => {
                // Yield back to the host scheduler and resume on the next tick
            }
            RunState::Complete(result) => {
                assert_eq!(result.values, vec!["42"]);
                break;
            }
            RunState::Waiting { .. } => {
                // Complete async host capability via PendingToken, then continue
            }
        }
    }
    Ok(())
}
```

### Embedding & Resource Boundaries

- **Host Extensions**: Use `Vm::register` for lightweight synchronous callbacks, or `NativeLibrary` + `HostFunctionSpec` for typed production bindings (`PendingToken` for async ops; cancellation and cleanup always execute on the owner thread). Export tool schemas via `parrot-scheme-host-metadata::HostMetadata::document(&library)`.
- **GC & Cyclic Values**: `run_slice(n)` budgets cover both bytecode instructions and incremental GC maintenance blocks. Use `Evaluation::printed_values()` when formatting external text to preserve cyclic-data printing diagnostics (see [docs/GC-SCHEDULING.md](docs/GC-SCHEDULING.md) and [docs/RELEASE.md](docs/RELEASE.md)).
- **Embedded Scope**: `no_std` still requires `alloc`; cross-compilation does not imply heapless or hard real-time guarantees. Use trimmed library profiles and target-board memory profiling for small-RAM MCUs (see [docs/MCU-EMULATION.md](docs/MCU-EMULATION.md)).

---

## Building & Testing

```sh
# Run full workspace test suite (std)
cargo test --workspace

# Test no_std + alloc core
cargo test -p parrot-scheme-rust --no-default-features

# Full multi-target verification (requires thumbv7em-none-eabihf / wasm32-unknown-unknown / aarch64-unknown-linux-musl)
python3 tools/verify.py
```

---

## Documentation

- **Architecture & Language**: [Architecture & Embedding](docs/ARCHITECTURE.md) · [Language & Compatibility](docs/LANGUAGE.md) · [Host API Contract](docs/HOST-API-CONTRACT.md)
- **Budgets & Embedded**: [Library Profiles](docs/LIBRARY-PROFILES.md) · [GC Scheduling](docs/GC-SCHEDULING.md) · [Control-State Budgets](docs/CONTROL-STATE-BUDGET.md) · [Pausable Numeric Work](docs/NATIVE-WORK.md) · [MCU Emulation](docs/MCU-EMULATION.md)
- **Testing, Release & Licensing**: [Testing & Targets](docs/TESTING.md) · [Release & API Boundaries](docs/RELEASE.md) · [Parrot Adapter Licensing](docs/PARROT-LICENSE.md)
- **Embedding Sample**: [`crates/scheme/examples/embedded_actor.rs`](crates/scheme/examples/embedded_actor.rs)

---

## Parrot Forest Ecosystem

| Project | Description |
|---|---|
| **[parrot](https://github.com/parrot-forest/parrot)** | Multi-engine Rust Actor framework & Wire 1.0 polyglot runtime |
| **[merak](https://github.com/parrot-forest/merak)** | In-process & clustered Java task-graph, durable workflow & Agent runtime |
| **[merak-fsm](https://github.com/parrot-forest/merak-fsm)** | Deterministic Java 17 finite state machine library with Spring, Scheme & Parrot adapters |
| **[parrot-scheme-jvm](https://github.com/parrot-forest/parrot-scheme-jvm)** | R6RS Scheme VM for the JVM with tiered bytecode security & 1M+ Actor runtime |
| **[parrot-scheme-rust](https://github.com/parrot-forest/parrot-scheme-rust)** | Embeddable `no_std + alloc` Rust R6RS Scheme bytecode VM with slice scheduling *(this repo)* |

---

## Changelog & License

- **Changelog**: See [CHANGELOG.md](CHANGELOG.md) for release notes and dual-VM verification summaries.
- **License**: Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE) (third-party notices in [NOTICE](NOTICE)).
