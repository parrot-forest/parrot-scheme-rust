# 06 — 常见问题与避坑指南（FAQ）

## 1. 为什么 L1 沙箱中 `(import (rnrs))` 被拒绝？
L1（`restricted_expr` / `restricted_pure`）默认禁止导入伞库 `(rnrs)`（因其包含文件、进程与可变 I/O），必须显式导入纯子库，例如 `(import (rnrs base) (rnrs lists))`。

## 2. 为什么 `(tags . ("fast" "safe"))` 在 Scheme 读入后变成 `(tags "fast" "safe")`？
按 R6RS 规范，点对的 `cdr` 为真列表时等价于真列表。`ConfigLoader::datum_to_canonical` 与 `parrot-remote::sexpr::SExpr::alist_get_owned` 均已自动兼容两种形式，并与 JSON 产出完全相同的 `content_sha256`。

## 3. 为什么复用 `CompiledProgram` 时报 `security:cache-mismatch`？
`CompiledProgram` 绑定了 32 字节 `template_fingerprint`（包含 `EngineSecurityPolicy::policy_digest()`、标准库集合、原生库导出与换行配置）。禁止把高权限模板编译的字节码直接投喂给低权限沙箱 VM。

## 4. 为什么 `(actor-reply v)` 调用两次报错？
单条入站消息只允许回复一次，重复调用 `(actor-reply ...)` 会返回 `State` 错误。如无提前回复需求，直接让 `(handle-message msg)` 返回最终值即可。

## 5. 为什么 `(guard ...)` 捕获不到安全或超时错误？
所有 `security:*` 策略违规、能力撤销（`Revoked`）、超期（`Deadline`）与资源耗尽错误被设计为不可被用户脚本吞没的硬边界。仅当宿主显式开启 `recoverable_errors: true` 时，下游业务错误才会通过 `PendingToken::fail` 交回 Scheme `guard` 处理。

## 6. 嵌入式 `no_std` 与服务端 `Shared` 模式如何切换？
- 嵌入式 / MCU：继续使用 `Vm::new` / `Vm::with_libraries` 或 `VmMode::Isolated(...)`，关闭 `default-features`（`--no-default-features`）即可零 `std`、零 `unsafe` 编译。
- Parrot 服务端：`parrot/interop/scheme` 默认启用 `VmExecutionMode::Shared`（进程级共享 `VmTemplate` + `CompiledCache`），也可通过 `HostOptions::isolated()` 一键回退隔离模式。
