# 05 — Parrot 双向跨节点集成、Mode A 部署与 Mode B 多库组合

## 1. 本地 vs 远端 `parrot://` 路径规则

- 本地 Actor 路径以 `/` 开头（如 `/user/worker`），经由 `actor-lookup` / `actor-tell` / `actor-ask`。
- 跨节点联邦路径以 `parrot://` 开头（如 `parrot://node-b/user/remote-calc`），经由 `parrot-lookup` / `parrot-tell` / `parrot-ask` / `parrot-deliver`（需 `ActorCapabilityMask::PARROT_REMOTE`）。

## 2. Wire 1.0 `+datum` 内容协商与零依赖纯 Rust 互访

`parrot-remote` 内置 L0 零依赖解析器 `sexpr.rs` 与 `DatumEnvelope`：
- 任何带有 `+datum` 后缀的 `TYPE_KEY`（如 `bin:merak.fsm.Fire#v1+datum`）自动经由 `CodecRegistry` 编解码为 `DatumEnvelope`，纯 Rust 节点**无需引入任何 Scheme VM** 即可与 Scheme/JVM/Python/Erlang 节点互通。
- Scheme 侧可使用 `parse_portable_sexpr` / `render_portable_sexpr` 与 `parrot/interop/golden-vectors.sexp` 跨语言黄金向量完全一致地交换数据。

## 3. Mode A：声明式组件部署与蓝绿热升级（`SchemeComponentHost`）

支持从 L0 `.sexp` / L1 `.ss` / JSON 清单加载组件声明，带 SHA-256 校验、就绪探测、原子替换与优雅 `drain()`：

```rust
let loaded = ConfigLoader::load_l0_sexp(manifest_sexp)?;
let spec = SchemeComponentSpec::from_loaded_config(&loaded)?;
let (host, _backend) = SchemeComponentHost::new_local();
host.deploy(spec).await?;
let reply = host.deliver("/user/greeter", Datum::String("alice".into())).await?;
host.drain().await;
```

## 4. Mode B：封闭多库图与领域原生库注入（`AdmittedLibrarySet`）

当业务拆分为多个 R6RS 库（如 `(mathcore (1))` + `(pricing (1))`）并需要调用 Rust 领域引擎（如 Merak / FSM 原生库）时，使用 `AdmittedLibrarySet`：

```rust
let set = AdmittedLibrarySet::admit(
    &[math_spec, pricing_spec],
    &[&["domain", "ext"]],
)?;
let ready = set.initialize(std::slice::from_ref(&domain_lib), deadline).await?;
reg.procedure_multi("pricing.quote/v1", &ready, "pricing", "quote-total", &[])?;
```

`AdmittedLibrarySet::admit` 会静态验证所有成员 SHA-256 及导入图封闭性，阻断任何未授权库导入。
