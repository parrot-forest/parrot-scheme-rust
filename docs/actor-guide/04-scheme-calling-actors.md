# 04 — Scheme 主动调用与编排 Parrot Actor

## 1. `(parrot actor)` 23 原语速查表

| 类别 | 原语 | 能力位（`ActorCapabilityMask`） | 说明 |
| :--- | :--- | :--- | :--- |
| 消息与上下文 | `current-message`（兼容别名 `request`） | `MESSAGE_READ` | 获取当前入站消息 Datum |
| 消息与上下文 | `message-sender` / `message-reply-to` | `MESSAGE_READ` | 获取发送者与回复目标（无则 `#f`） |
| 消息与上下文 | `actor-self` / `trace-context` | `MESSAGE_READ` | 获取自身能力句柄与因果追踪上下文 |
| 生命周期 | `actor-lookup` / `actor-spawn` / `actor-stop` / `actor-watch` | `LOOKUP` / `SPAWN_STOP` / `WATCH` | 查找、派生、停止与监视 Actor |
| 本地通信 | `actor-tell` / `actor-ask` / `actor-reply` / `actor-forward` | `TELL` / `ASK` / `REPLY` | 异步单向、请求-响应（支持可选毫秒超时）、单次回复与转发 |
| 定时器 | `schedule-once` / `schedule-periodic` / `schedule-cancel` | `SCHEDULE` | 一次性与周期调度及取消 |
| 服务发现 | `receptionist-register` / `receptionist-find` | `RECEPTIONIST` | 服务注册与发现 |
| 远端联邦 | `parrot-lookup` / `parrot-tell` / `parrot-ask` / `parrot-deliver` | `PARROT_REMOTE` | 跨节点 `parrot://` 联邦通信与原始字节投递 |
| 能力内省 | `actor-capabilities` | — | 返回当前授予的能力掩码整数 |

此外 `(parrot component)` 提供 `(component-call key payload)`（需 `COMPONENT_CALL` 能力位）。

## 2. 零样板注册 Rust Typed Actor（`typed_ask` / `typed_tell`）

实现 `ToDatum` / `FromDatum` / `HasSchema` 后，一行代码自动推导 Schema 并绑定：

```rust
let mut reg = Registry::new();
reg.typed_ask("math.double/v1", doubler_ref)?;
let host = reg.build();
let catalog_json = host.export_metadata_json();
```

## 3. 调用异构 Wasm / Dylib / 远端字节组件（`bytes_actor`）

```rust
reg.bytes_actor("wasm.echo/v1", |mut bytes| async move {
    bytes.reverse();
    Ok(bytes)
})?;
```

Scheme 侧以 `#vu8(...)` 直接调用：

```scheme
(import (rnrs) (parrot actor))
(actor-ask "wasm.echo/v1" #vu8(1 2 3 4)) ; => #vu8(4 3 2 1)
```

## 4. 在 Scheme 内捕获可恢复错误

开启 `recoverable_errors: true` 后，下游业务错误可通过 R6RS `(guard ...)` 优雅降级：

```scheme
(guard (ex (#t "fallback-value"))
  (actor-ask "/user/flaky-worker" payload 200))
```
