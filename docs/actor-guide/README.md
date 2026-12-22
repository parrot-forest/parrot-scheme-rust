# Parrot × `parrot-scheme-rust` 双向集成实战指南（Actor Guide）

> 对标 `parrot-scheme-jvm/docs/actor-guide/` 的 Rust 侧全套实战手册，系统覆盖 **Scheme 作为 Actor 处理语言**、**Scheme 主动调用与编排 Parrot Actor**、**双向跨节点 `+datum` 与 Mode A/B 部署**、**零 Rust 启动纯 Scheme Actor 树** 以及 **L0–L3 安全沙箱与配置 DSL**。

---

## 章节导航

| 章节 | 核心主题 | 适用角色 |
| :--- | :--- | :--- |
| [01-architecture-and-principles.md](01-architecture-and-principles.md) | 总体原理：双模式 VM（`Isolated`/`Shared`）、`SharedImage` COW、零拷贝 `CompiledProgram`、`CapabilityRegistry` | 架构师 / 引擎开发者 |
| [02-methodology-and-best-practices.md](02-methodology-and-best-practices.md) | 方法论与选型：Mode A vs Mode B、常驻 Actor vs 瞬态桥接、错误处理与生产边界 | 业务研发 |
| [03-scheme-in-actor-handlers.md](03-scheme-in-actor-handlers.md) | **【Scheme 作为 Actor 处理语言】** `SchemeActor` 生命周期钩子、`handle-message`、`actor-reply` 与安全 `Failure` 快照 | 业务研发 |
| [04-scheme-calling-actors.md](04-scheme-calling-actors.md) | **【Scheme 调用与编排 Actor】** `(parrot actor)` 全 23 原语、`typed_ask`、`bytes_actor` 与 `guard` 容错 | 编排 / 业务研发 |
| [05-parrot-bidirectional-and-deployment.md](05-parrot-bidirectional-and-deployment.md) | **【双向跨节点与 Mode A/B 部署】** `parrot://` 远端原语、`+datum` 协议、`AdmittedLibrarySet` 与 `SchemeComponentHost` | 平台 / 运维 |
| [06-faq-and-troubleshooting.md](06-faq-and-troubleshooting.md) | 常见问题与避坑指南（缓存指纹、`+datum` 列表归约、句柄撤销、`no_std` 开关等） | 全员 |
| [07-launcher-and-rust-interop.md](07-launcher-and-rust-interop.md) | **【Scheme 作为宿主（零 Rust）+ Rust↔Scheme 闭环】** `parrot-scheme-host` CLI、`SchemeActorLauncher` 与混合宿主 | 应用开发者 |
| [08-security-datum-and-config-dsl.md](08-security-datum-and-config-dsl.md) | **【安全沙箱、S-Expr 1.0 与配置 DSL】** L0–L3 防宏走私、L0 `.sexp`/L1 `.ss` 同构配置与 `/user/parrot-eval` | 安全 / 平台研发 |

---

## 关联设计文档与性能报告

- [PARROT-RUST-BIDIRECTIONAL-AND-SHARED-VM-DESIGN.md](../PARROT-RUST-BIDIRECTIONAL-AND-SHARED-VM-DESIGN.md)
- [ENGINE-SECURITY-AND-DATUM-PROTOCOL.md](../ENGINE-SECURITY-AND-DATUM-PROTOCOL.md)
- [PERFORMANCE-REPORT-SHARED-VM-SCALE.md](../PERFORMANCE-REPORT-SHARED-VM-SCALE.md)
- [RUST-SDK.md](../RUST-SDK.md)
