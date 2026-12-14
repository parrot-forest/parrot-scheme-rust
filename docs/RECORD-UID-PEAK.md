# UID 发布和堆槽扩容的额外内存

## 结果

冻结工作区含 454 项语言输入。使用 [Linux 探针](../tools/record_uid_memory.rs) 调用真实的 `RecordTemporaryProbe`，每次构造 17 字段的记录类型。表中为调用前基线以上的增量，单位为字节。每种配置独立启动三次，申请峰值和返回时净增量在六次观测中一致。可用容量按六次观测的范围报告。

| 预填 UID 数 | 主要行为 | 申请峰值 | 分配器可用容量峰值 | 成功返回时申请净增量 |
| ---: | --- | ---: | ---: | ---: |
| 0 | 首次建页与堆槽增长 | 152240 | 152264 至 156336 | 78520 |
| 63 | 页内插入 | 432 | 432 | 432 |
| 64 | 页中间拆分 | 3032 | 3040 至 3056 | 472 |
| 256 | 页目录增长与堆槽扩容 | 303792 | 307880 | 152240 |
| 4095 | 表头新页与目录增长 | 3504 | 3512 | 2128 |

64 项的第 3、4 笔申请分别是 1280、1320 字节，恰好为 32、33 个条目。两个新页和原页同时存在，提交后原页释放 2560 字节。与 63 项相比，额外峰值增加 2600 字节，返回时只多 40 字节。256 项的第 5 笔申请独占 303104 字节，来源为连续的堆槽数组翻倍。当前测量刻意要求分配新块、复制后释放旧块，覆盖无法原地扩容的情形。

每轮先成功执行，再分别拒绝第 1 到最后一笔申请。五个规模共 21 个拒绝位置。两种配置各三轮，成功 30 次、拒绝 126 次。拒绝后核对资源错误、原对象数与账本、旧 UID 内容和描述符，再在同一 VM 上取消、回收、求值、重试和复用。所有 156 次销毁后，申请与可用容量都回到各自起点。

## 测量方法

在指定远端隔离环境执行以下命令。使用一个新的目标目录。第二种配置加入 `--no-default-features` 并使用另一目录。每个二进制独立运行三次。

```sh
target=.env/uid-probe-std
bash tools/env-run.sh --release cargo build --offline --locked --release -p parrot-scheme-rust --features test-support --target-dir "$target"
bash tools/env-run.sh --release rustc --edition=2024 -Dwarnings -O --extern parrot_scheme_rust="$target/release/libparrot_scheme_rust.rlib" -L dependency="$target/release/deps" tools/record_uid_memory.rs -o "$target/probe"
bash tools/env-run.sh --release "$target/probe"
```

探针只在 GNU/Linux 的单线程下游程序中替换分配器，语言库可关闭默认特性。基线取在所有预填和前置检查后，窗口止于发布调用返回。构造 VM、构造 UID、失败后重试等开销不计入此次峰值。通过 `malloc_usable_size` 获取可用容量，其中包括部分对齐余量。分配器私有元数据、空闲缓存、栈、驻留集和设备实耗仍需单独核算。下步比较堆槽增长策略，复查空闲槽回收、对象编号稳定、交叉借用和故障恢复。
