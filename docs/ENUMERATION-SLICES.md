# 枚举集合跨全集查找

## 语义

```scheme
(import (rnrs))
(define a (make-enumeration '(a b c)))
(define b (make-enumeration '(c x b a)))
(define p ((enum-set-constructor a) '(a c)))
(define q ((enum-set-constructor b) '(c a)))
(enum-set-subset? p q)                     ; #t
(enum-set-subset? q p)                     ; #f
(enum-set=? p q)                          ; #f
(enum-set->list (enum-set-projection p b)) ; (c a)
```

子集判断要求左侧全集包含的每个符号都在右侧全集中，即使某个符号不属于当前集合。上例中 `q` 所属全集有 `x`，左侧换成 `q` 时判断失败。投影按目标全集的次序输出。

## 暂停与恢复

[查找状态](../crates/scheme/src/enumerations/search.rs)保留两个输入集合、外层位置、内层查找位置和当前符号的字节偏移。两个集合始终属于待执行工作的根。相同全集可按下标直接访问，跨全集查找时每次最多处理 64 个比较片段，每片段至多比较 32 字节。只在首次进入外层和首次比较某一符号时扣对应的工作量。投影的布尔数组一次预留，只有完成后才发布。

[定向测试](../crates/scheme/src/enumerations/search_tests.rs)核对反序全集、空全集、投影顺序、4097 字节符号、暂停间 GC、9 个取消位置与同 VM 重试。两个独立的长符号需要 131 个工作单位，给 130 个时应失败。

## 远端复测

[测量入口](../tools/run_collection_slices.py)在指定构建机上用离线 SDK 编译[独立消费者](../tools/probes/collection_slices.rs)。传入 `--sdk` 指向原始 SDK 收据，`--batch` 指定未使用的批次。工具核对实际依赖路径、归档和源码的摘要。每次调用 `run_slice(1)`，按 VM 指令计数是否改变区分两个样本组。这里报告指令计数改变的调用中，每轮峰值的中位数，并列出所有调度调用的累计耗时中位数。时间单位为毫秒。

| 2048 项反序输入 | 旧版峰值 | 候选峰值 | 旧版累计 | 候选累计 | 候选最慢单步 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 子集判断 | 84.894 | 0.017 | 85.590 | 93.233 | 3.024 |
| 投影 | 82.732 | 0.075 | 83.475 | 93.697 | 3.032 |

[基线](progress/evidence/sdk-collection-slices-20261215-r01/report.json)与[交替测量](progress/evidence/enum-search-20261215-r01/report.json)保留原始值。交替测量使用同一探针和锁文件，旧版来自 SDK 797b3065，新版链接 462 项候选。旧新、新旧、旧新三轮，每轮每组预热一次，测五次，两个版本合计 600 次有效样本。单步峰值下降，累计调度耗时中位数分别增加 8.9% 和 12.2%。仍为嵌套查找，总比较次数最坏为两个全集长度的乘积。主机数据不能用作设备硬实时保证。
