# 01 — 总体架构与核心原理

## 1. 分层与单向依赖铁律

```text
parrot-actor / parrot-remote / parrot-app (纯 Rust，零 Scheme VM 依赖)
                    ▲
                    │ (parrot-api + L0 sexpr.rs)
                    │
        parrot/interop/scheme (parrot-scheme 统一集成层)
                    │
                    ▼
        parrot-scheme-rust (no_std + alloc，零 unsafe)
```

- **纯 Rust 零侵入**：`parrot-actor`、`parrot-remote` 与默认 `parrot-app` 不引入任何 Scheme VM 或大数/Unicode 数据表；Wire 1.0 `+datum` 在 `parrot-remote/src/sexpr.rs` 中以 L0 零依赖解析器直接支撑。
- **双模式兼容**：
  - 嵌入式 / MCU / 严格单堆场景使用 `VmMode::Isolated`（保留 `Vm::new` 原始独立构建路径）。
  - Parrot 服务端与高密度 Actor 场景默认使用 `VmMode::Shared(Arc<VmTemplate>)`。

## 2. `VmTemplate` / `SharedImage` 跨 VM 只读共享与 COW

1. 构造 `VmTemplate` 时，一次性完成 R6RS bootstrap、条件类型、编解码器、`NativeLibrary` 注册与垃圾回收。
2. Freeze 审计器拒绝任何会话态/可变对象（`Port`、`Hashtable`、`Promise`、`Continuation`），将可达对象（含 `PAGE_TAG` 分页对、`Transcoder`、`Enumeration`）重映射到只读 `SharedHeap`（标记 `SHARED_TAG`）与只读函数表（标记 `SHARED_FN_TAG`）。
3. 每个新 VM（`Vm::from_template`）仅分配 **1 个空顶层私有环境** `global = Env { parent: Some(user_root_env), bindings: empty }`：
   - 读操作沿 `parent` 链零拷贝命中只读共享环境；
   - `define` / `set!` 触发 COW 写时提升，仅修改当前 VM 私有 `global`，永不污染兄弟 VM；
   - `%` 内部辅助过程仅位于 `standard` 闭包捕获链中，不对用户顶层暴露；
   - 垃圾回收器自动跳过 `SHARED_TAG` / `SHARED_FN_TAG` / `COMPILED_FN_TAG`。

## 3. 零拷贝 `CompiledProgram` 与惰性端口

- `CompiledCache` 以 `(template_fingerprint, source_sha256)` 为复合键，杜绝跨安全策略或跨库配置缓存击穿。
- 无库初始化器的 `CompiledProgram` 在编译阶段预打 `COMPILED_FN_TAG`，执行时仅一次 `Arc` 引用计数递增，**零 `Function` 克隆、零字节码重定位扫描**。
- `ports::ensure_ports(vm)` 推迟 6 个标准/当前端口对象的分配，纯计算 Actor 零端口分配。

## 4. `CapabilityRegistry` 与非阻塞 Slice 驱动

- 所有跨边界句柄以 `cap:<kind>:<owner>:<gen>:<id>` 不透明令牌暴露给 Scheme，每次访问均校验归属权、类型、代数与存活性；Actor 停止或 drain 时调用 `retire_all()` 一次性作废全部旧句柄。
- 异步原语通过 `PendingToken` 挂起 VM 而不阻塞 OS 线程，宿主 Tokio 事件循环完成 I/O 后回填结果并继续 `vm.run_slice(...)`。
