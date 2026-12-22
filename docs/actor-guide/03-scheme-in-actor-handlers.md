# 03 — Scheme 作为 Actor 处理语言（`SchemeActor`）

本节展示如何用 R6RS Scheme 编写常驻、有状态的 Parrot Actor 业务逻辑。

## 1. 标准生命周期契约

一个 Scheme Actor 脚本可选定义 3 个顶层过程：
- `(actor-started!)`：Actor 初始化完成后调用一次，可用于加载初始状态或向注册中心注册服务。
- `(handle-message msg)`：每次收到消息时调用；可直接返回纯数据结果，也可显式调用一次 `(actor-reply val)`。
- `(actor-stopped!)`：Actor 停止或 drain 前调用，用于清理资源或发送审计通知。

## 2. 完整示例：有状态计数器 Actor

```scheme
(import (rnrs) (parrot actor))

(define counter 0)

(define (actor-started!)
  (set! counter 10)
  (actor-tell "/user/audit" "counter-started"))

(define (handle-message msg)
  (cond
    ((string=? msg "inc")
     (set! counter (+ counter 1))
     (actor-reply counter))
    ((string=? msg "get")
     counter)
    (else
     (assertion-violation 'counter "unknown command"))))

(define (actor-stopped!)
  (actor-tell "/user/audit" "counter-stopped"))
```

## 3. Rust 侧托管与消息投递

```rust
use parrot_scheme::{
    Datum, LocalActorBackend, SchemeActor, SchemeActorConfig, datum_i64,
};

let backend = LocalActorBackend::new();
backend.register_actor("/user/audit", |_| Ok(Datum::Boolean(true)));

let mut actor = SchemeActor::start(
    SchemeActorConfig {
        path: "/user/counter".into(),
        ..Default::default() // 默认 VmExecutionMode::Shared（~5µs 启动）
    },
    backend,
    "counter.ss",
    script,
).await?;

assert_eq!(actor.deliver(Datum::String("inc".into())).await?, datum_i64(11));
assert_eq!(actor.deliver(Datum::String("get".into())).await?, datum_i64(11));
actor.stop().await;
```

## 4. 安全错误快照（`Failure`）

当 Scheme 抛出未捕获异常时，`Command::Deliver` 返回 `Status::Failed` 并携带只读、无堆句柄的 `Failure` 快照（含 `kind`、`message`、`span`、`raised` 纯 Datum、`call_trace`、`has_host_cause`），绝不泄露 VM 内部堆索引。
