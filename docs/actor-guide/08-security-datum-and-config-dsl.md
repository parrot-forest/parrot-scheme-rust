# 08 — L0–L3 安全沙箱、S-Expr 1.0 数据协议与配置 DSL

## 1. 四道纵深防线（防宏走私）

1. **导入白名单与伞库封禁**：L1 禁止 `(rnrs)` 伞库与任何未授权库，并支持细粒度 `denied_bindings`（如禁 `set!`、`eval`、`call/cc`）。
2. **宏展开隔离**：非 `TrustedHost` 策略下，宏展开子环境自动剥离文件系统、原生宿主与 Host I/O，防止编译期侧信道。
3. **展开后字节码白名单校验器（`OpcodeMask`）**：无论代码经过多少层 `rename` 或 `syntax-rules` 改写，最终生成的字节码指令必须全部落入策略允许的 `OpcodeMask`（例如 L1-EXPR 禁用 `CLOSURE` / `DEFINE` / `SET`）。
4. **不可捕获的 `security:*` 硬边界与纯数据结果校验**：`require_pure_data_result` 拒绝任何闭包/端口/句柄逃逸，且 `guard` 无法吞没 `security:*` 错误。

## 2. L0 `.sexp` / L1 `.ss` / JSON 同构配置 DSL

```rust
let c_json = ConfigLoader::load_json(json_str)?;
let c_l0   = ConfigLoader::load_l0_sexp(sexp_str)?;
let c_l1   = ConfigLoader::load_l1_scheme(scheme_str)?;

// 三种格式产出完全一致的规范树与内容哈希
assert_eq!(c_json.content_sha256, c_l0.content_sha256);
assert_eq!(c_l0.content_sha256, c_l1.content_sha256);
```

- L0 `.sexp` 零 VM 启动，直接经纯数据解析器完成。
- L1 `.ss` 运行在共享 `restricted_pure` 模板上，可安全做算术与列表推导，零文件/网络/宿主访问权限。

## 3. 远程受限求值服务 `/user/parrot-eval`

`ParrotEvalService` 提供受控远程求值能力：
- 强制向下钳制（`clamp_within(&ceiling)`），请求不可提权至 `L2`/`L3`。
- 支持可选 SHA-256 脚本白名单、并发信号量与单次指令/墙钟超时上限。
- 统一返回规范状态码：`200` 成功、`400` 语法/业务错误、`403` 安全策略或白名单拒绝、`408` 超时、`429` 并发或预算耗尽。
