# SDK 分配边界复核

在指定远端隔离目录生成 SDK 的双配置 MIR 调用索引后执行。参数 `--report` 指向 `tools/audit_allocation_calls.py` 的原始 JSON 报告。报告中的压缩索引路径相对于项目根目录。

```sh
bash tools/env-run.sh --release python3 tools/test_allocation_boundaries.py
bash tools/env-run.sh --release python3 tools/check_allocation_boundaries.py --candidate "$SDK" --report "$REPORT" --output "$OUTPUT"
```

`SDK` 为解包后的源码目录，`REPORT` 和 `OUTPUT` 分别为原始报告路径和新的结果文件路径。输出文件必须尚未存在。复核程序会重读压缩索引，比对源码、索引摘要和每种配置的类别总数。对照清单 `tools/allocation-boundaries.json` 记录 41 条重点调用与 12 个实现或调用文件的摘要。调用位置、数量、类型或相关文件变更时，需要复核变更内容并保留原有证据。

| 直接调用 | 两配置合计 | 复核口径 |
| --- | ---: | --- |
| 自定义预留 | 28 | 逐项核对文件句柄、宏复制工作区、GC、记录 UID、宿主根和空闲代码槽的预留逻辑。 |
| 零大小错误标记 | 7 | 装箱参数是无字段标记，检查对应类型声明与源码摘要。 |
| 兼容取消令牌入口 | 6 | 两种配置各有 3 条。默认构造和首次导出共享标志仍可能申请内存。低内存宿主采用 `Cancellation::try_new` 和 `signal_handle`。 |

若出现新的直接收集、间接装箱、未识别的容量申请或共享对象构造，工具报告源码位置并返回失败。该检查只覆盖索引实际记录的调用。编译器生成的隐式复制、间接调用、依赖内部、平台库、宿主回调及容器增长仍须独立验证。完整的分配失败恢复结论不能由这份报告单独给出。

[早期分配清单与验证方法](ALLOCATION-INVENTORY.md) · [内存失败恢复](MEMORY-FAILURE-RECOVERY.md) · [启动栈复测](VM-STACK.md)
