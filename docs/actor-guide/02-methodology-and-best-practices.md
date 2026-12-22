# 02 — 使用方法论与最佳实践

## 1. 三种集成形态选型

| 形态 | 适用场景 | 推荐入口 |
| :--- | :--- | :--- |
| **瞬态能力桥接（Host / Context）** | 每次调用隔离、需要严格配额/追踪/超时/循环检测的规则与编排 | `Registry` + `Host` + `Context::run` / `AdmittedModule` |
| **常驻有状态 Actor（`SchemeActor`）** | 百万级长生命周期状态机、会话、工作流 Agent | `SchemeActor::start` / `SchemeComponentHost` |
| **零 Rust 宿主启动（`parrot-scheme-host`）** | 用纯 Scheme 声明并启动完整 Parrot Actor 树 | `SchemeActorLauncher` / `parrot-scheme-host` CLI |

## 2. Mode A vs Mode B

- **Mode A（服务组件化部署）**：通过 `SchemeComponentHost` + L0 `.sexp` / L1 `.ss` 清单把 Scheme 服务挂载到 `/user/<name>`，支持 SHA-256 完整性校验、原子蓝绿热替换与优雅 `drain()`。
- **Mode B（多库内嵌组合）**：通过 `AdmittedLibrarySet` 组合多个互调的 R6RS 库（`.sls`），并注入业务领域 `NativeLibrary`（如 Merak 图引擎、FSM 引擎），以多参 `Registry::procedure_multi` 直接暴露。

## 3. 错误分层原则

- **业务可恢复错误**（`Denied`、`Busy`、`InvalidValue`、`Actor`、`Request`、`Component`）：启用 `recoverable_errors: true` 后通过 `PendingToken::fail` 回到 Scheme，业务可用 `(guard (ex (#t ...)) ...)` 优雅降级。
- **硬边界不可捕获错误**（`security:*`、`Revoked`、`Deadline`、`OutcomeUnknown`、资源超限）：永不可被 Scheme `guard` 吞没，确保平台租户隔离与 SLA。

## 4. 生产检查清单

1. 服务端始终保持默认 `VmExecutionMode::Shared`，禁用 `allow_filesystem`。
2. 外部不可信规则或配置一律通过 `ParrotEvalService`（`/user/parrot-eval`）或 `ConfigLoader::load_l0_sexp` / `load_l1_scheme`。
3. 进程退出前调用 `host.drain(deadline)` 或 `component_host.drain()`，等待在途调用完成并退休全部句柄。
