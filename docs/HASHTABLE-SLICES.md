# 哈希表复制和枚举的调度边界

## Scheme 用法

```scheme
(import (rnrs))
(define t (make-eqv-hashtable))
(hashtable-set! t 1 (list 42))
(define c (hashtable-copy t #t))
(hashtable-delete! c 1)
(hashtable-contains? t 1) ; #t
(hashtable-keys t)        ; #(1)
(call-with-values (lambda () (hashtable-entries t)) list) ; (#(1) #((42)))
```

`hashtable-copy` 默认生成不可变表。传入真值可修改副本，原表的条目不受副本增删影响。键和值保持原对象身份。枚举时，两个向量中相同下标的键和值相配。测试按原表的条目次序复制，不依赖某种排序。

## 调度与所有权

- `hashtable-copy`、`hashtable-keys` 和 `hashtable-entries` 的内部操作 `%table-entries` 共用 [Snapshot](../crates/scheme/src/hashtables/snapshot.rs)。进入时先检查参数和表类型，按条目数一次计费并尝试预留空间。
- 每个原生工作单位复制至多 32 个表项，逐项检查取消。空表和不超过 32 项的表可在首片完成。97 项需要 4 片，满表 65,536 项需要 2,048 片。宿主传入较大调度额度时，一次调用可以包含多个工作单位。
- 暂停期间，源表作为 GC 根持有散列过程、等价过程和所有条目。复制循环不调用用户代码。每次继续先验证源表版本，若版本变化则在读取下一批之前失败。未发布的工作区只包含源表已有的引用。
- 成功时在最后一片提交结果。若枚举多个向量时后续申请被拒绝，已放入堆中的中间对象由正常 GC 回收，剩余工作区交给原生工作回收机制。失败不会向程序返回部分向量，已消耗的预算不退回。
- 工作量和临时空间仍按原合同一次扣除。逻辑空间为 `16 + 24 × 条目数` 字节，另计堆对象发布成本。这个数字不等同于分配器的实际峰值。空间预留、分配器本身和独立的写入、删除路径仍有同步工作，不能据此保证固定的墙钟时延。

## 验收

[调度测试](../crates/scheme/src/hashtables/snapshot_tests.rs)覆盖 10 个规模、源表版本变化、可变性、列配对、暂停间 GC 和 3 个暂停点的取消与重试。[故障注入](../crates/scheme/tests/allocator_recovery.rs)在标准和无默认特性配置分别启动 4 组进程，覆盖一次拒绝、持续拒绝、恢复重试和直接销毁。每个进程对同步路径注入 36 次，对调度路径注入 15 次，共 408 次。

[旧版失败与逐点拒绝记录](progress/evidence/table-snapshot-20261215-r01/report.json)保留原始日志摘要和每种入口的分配点计数。
