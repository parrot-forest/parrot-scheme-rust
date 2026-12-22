# 07 — 零 Rust 宿主启动器与 Rust↔Scheme 双向闭环

## 1. 零 Rust 代码直接启动纯 Scheme Actor（`parrot-scheme-host`）

编写一个标准 Scheme Actor 文件 `app.ss`：

```scheme
(import (rnrs) (parrot actor))

(define (actor-started!)
  (display "actor online\n"))

(define (handle-message x)
  (* x 2))
```

无需编写任何 Rust 代码，直接使用通用启动器运行：

```bash
# 单次投递 S-Expr 1.0 消息并输出结果（默认 Shared 共享模式）
parrot-scheme-host --entry app.ss --mode shared --deliver '21'
# 输出: 42

# 常驻守护模式（Ctrl-C / SIGINT 自动调用 actor-stopped! 并优雅退出）
parrot-scheme-host --entry app.ss --mode shared --security capability

# 通过 L0 .sexp / L1 .ss / JSON 声明式清单启动
parrot-scheme-host --manifest app.sexp --mode shared
```

## 2. Rust↔Scheme 混合宿主双向闭环（`SchemeActorLauncher`）

Rust 宿主可在启动 Scheme 根 Actor 前注册本地 Rust Actor 或自定义 `NativeLibrary`，实现 Rust 调 Scheme + Scheme 回调 Rust 的全链路闭环：

```rust
use parrot_scheme::{
    Datum, LauncherConfig, SchemeActorLauncher, VmExecutionMode, datum_i64,
};

let launcher = SchemeActorLauncher::new(
    LauncherConfig::from_source("hybrid", r#"
        (import (rnrs) (parrot actor))
        (define (handle-message msg)
          (+ (actor-ask "/user/rust-adder" msg) 1))
    "#)
    .with_mode(VmExecutionMode::Shared),
);

launcher.backend().register_actor("/user/rust-adder", |d| {
    if let Datum::Number(n) = d {
        let v = i64::try_from(n.as_integer().unwrap()).unwrap();
        Ok(datum_i64(v + 40))
    } else {
        Err(parrot_scheme::Error::InvalidValue)
    }
});

let answer = launcher.run_once(datum_i64(1)).await?;
assert_eq!(answer, datum_i64(42));
```
