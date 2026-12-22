# `parrot-scheme-rust` 可运行示例集

以下 5 个独立示例覆盖 `parrot-scheme-rust` 核心语言与 VM 引擎的 5 个主要使用维度（均为纯 Rust、零 `unsafe`、可直接 `cargo run --example ...` 运行）。如需完整的 Parrot Actor / 联邦协议 / Mode A & B / 零 Rust 宿主示例，请参见 `parrot/interop/scheme/examples/`。

| 示例 | 覆盖维度 | 运行命令 |
| :--- | :--- | :--- |
| [01_isolated_embedded.rs](01_isolated_embedded.rs) | 嵌入式 / MCU 友好 `VmMode::Isolated` 最小依赖 + `LibrarySet::only` 裁剪 + 私有堆与内存配额 | `cargo run -p parrot-scheme-rust --example 01_isolated_embedded` |
| [02_shared_template_cache.rs](02_shared_template_cache.rs) | 多线程并发共享 `VmTemplate` + `CompiledCache` LRU 命中 + COW 隔离 + 跨安全策略指纹隔离 | `cargo run -p parrot-scheme-rust --example 02_shared_template_cache` |
| [03_native_library_embedding.rs](03_native_library_embedding.rs) | Rust 宿主注册自定义 `NativeLibrary` + 不可伪造不透明对象 `HostType<Arc<Account>>` 读写 | `cargo run -p parrot-scheme-rust --example 03_native_library_embedding` |
| [04_security_l0_to_l3.rs](04_security_l0_to_l3.rs) | L0 / L1-EXPR / L1-COMPUTE / L2 / L3 全分级安全沙箱、宏走私拦截、不可捕获 `security:*` 与 fail-closed `clamp_within` | `cargo run -p parrot-scheme-rust --example 04_security_l0_to_l3` |
| [05_async_engine_fibers.rs](05_async_engine_fibers.rs) | `Engine` + `EngineConfig::with_template` 协作式 `Fiber` 时间片调度、失控循环 `cancel()` 与多纤程隔离 | `cargo run -p parrot-scheme-rust --example 05_async_engine_fibers` |
