# 宿主引用的 GC 清扫与取消

## 适用范围

`collect_garbage_slice(NonZeroUsize::MIN)` 指定一个工作单位。旧版清扫一批最多 64 个堆槽，最后一个宿主引用的同步析构可能落在任一槽内。首个析构发出取消时，同一批仍可能执行其他析构。

清扫器现在在处理一个 `Object::HostReference` 槽之后交还调度权。需要继续清理的槽仍由原退休状态机持有。显式分片允许传入大于 1 的预算，一个 API 调用可以执行多个单位。自动收集在单位边界检查取消。单次宿主析构本身、未交给 VM 的对象、外部仍持有的引用及整个 VM 销毁均无抢占保证。耗时的 I/O 或锁等待应由宿主移出同步析构。

## 对照

使用 `tools/host_gc_latency.rs` 在同一远端隔离环境分别链接修改前后的 release 库。每版测 1、16、64、129 个待回收对象，分别不延时或在每次析构中休眠 1000 微秒，每组 5 次。每轮保留一个根，验证导出、根释放、最终计数以及原 VM 求值。每次收集记录最慢的单单位调用，表中各列为 5 轮中位数。

| 129 个对象 | 单位数 | 单位内最多析构数 | 最慢单位 | 整轮 |
| --- | ---: | ---: | ---: | ---: |
| 原实现，无延时 | 140 | 64 | 6.031 微秒 | 95.304 微秒 |
| 分开析构，无延时 | 265 | 1 | 2.940 微秒 | 126.995 微秒 |
| 原实现，休眠 1 毫秒 | 140 | 64 | 67.359 毫秒 | 135.836 毫秒 |
| 分开析构，休眠 1 毫秒 | 265 | 1 | 1.064 毫秒 | 136.049 毫秒 |

无延时、129 个待回收对象时整轮中位数增加约 33%。延时组中，整轮耗时主要来自宿主自身。选择分开析构是为了在相邻的宿主释放之间响应取消。墙钟耗时受系统调度影响，测试只断言次数、所有权及结果，不用实测时间作为硬实时上界。

## 复现

在两个独立源码副本中使用相同 Rust 版本，分别指定各自的 `CARGO_TARGET_DIR`。在指定远端通过 `tools/env-run.sh` 运行下列构建与测量，为两次测量使用不同的输出路径。

```bash
cargo build --offline --locked --release -p parrot-scheme-rust
rustc --edition=2024 -Dwarnings -O \
  --extern "parrot_scheme_rust=$CARGO_TARGET_DIR/release/libparrot_scheme_rust.rlib" \
  -L "dependency=$CARGO_TARGET_DIR/release/deps" tools/host_gc_latency.rs \
  -o "$CARGO_TARGET_DIR/host-gc"
"$CARGO_TARGET_DIR/host-gc"
```

原始 80 行计数、耗时与测量工具摘要见 [分片验收记录](progress/evidence/host-release-20261215-r01/report.json)。原版本由该记录的来源清单和上一批工作区报告标识。正式包、仿真、板测、SDK 长稳和发布方签名分别验收。
