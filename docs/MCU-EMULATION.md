# Cortex-M 无OS固件验证

## 在独立环境恢复固定模拟器

系统索引移除旧版本时，在指定远端根目录使用已冻结的 2026 年 11 月 24 日 Ubuntu 快照。
每次创建新的批次名，保留旧批次的失败记录。

```sh
bash tools/env-run.sh --release python3 tools/provision_mcu_emulator.py --frozen --id "$batch" --report "docs/evidence/$batch-setup.json"
```

固定模式先从 `.env/downloads` 复制包，缺失时只从指定快照下载。包名、版本或
SHA-256 不符即失败。校验后使用 `dpkg-deb --extract` 解包到项目私有目录，
不运行系统包管理器的安装脚本。2026 年 12 月 14 日复验使用了 3 个 QEMU 包和 3 个依赖包。
这些包及运行库的实际摘要保存在远端清单中。

同轮 Cortex-M7 仿真的基础和完整配置观察到栈分别使用 55,440 和 67,152 字节，
堆请求峰值分别为 377,520 和 3,179,742 字节。两份固件的栈保护区均完整，
销毁后活跃请求为零。独立内存耗尽固件实际拒绝 1,024 字节，运行时文本显示 0，
返回码为 1。该批只包括固件内建场景，未重放共享语料。

## 1 MiB 堆上选择 VM 构造器

在 Cortex-M7 的 1 MiB 固定堆仿真中，完整库配置初始化到 Reader 时遇到内存不足。`Vm::default()` 在初始化错误时调用 `expect`，固件随即 panic。在相同配置下，`Vm::new(Limits::default())` 返回 `ErrorKind::Resource`，释放错误对象后的活跃堆为零。需要处理启动失败的宿主可以匹配这个返回值。[默认构造器的执行记录](progress/evidence/jvm-library-phases-worktree-r01-compiler-m7-default-limit/report.json)

随后使用 `Vm::with_libraries` 创建交互会话。顶层宏、局部宏、递归宏与库导入使用 `LibrarySet::only(&[])` 选取基础库，枚举场景使用 `LibrarySet::only(&["enums"])`。五组场景都保留了已经定义的宏，每次销毁 VM 后活跃堆均为零。各场景的堆峰值为 351,881 至 353,003 字节，整次固件运行观察到的栈用量为 30,192 字节。[Cortex-M7 仿真记录](progress/evidence/jvm-library-phases-worktree-r01-compiler-shared-m7/report.json)

在对标 JVM `e97107c7` 的模板修订上，1 MiB 堆配置使用 `LibrarySet::only(&["syntax-case"])`。对长形参、标识符模板、点对模板和局部宏的 39 个实际分配点分别施加单次与持续拒绝，78 次均返回资源错误。每次重试得到 42，销毁 VM 后活跃堆为零。整次固件运行的分配峰值为 373,866 字节，栈用量为 36,816 字节。在 16 MiB 堆上加载完整库重放这 78 次，分配峰值为 2,242,165 字节，栈用量为 39,896 字节。这些数据包含库初始化、编译、执行和重试。[1 MiB 仿真](progress/evidence/power-strict-e97107c-r01-syntax-clone-m7-small/report.json) · [16 MiB 仿真](progress/evidence/power-strict-e97107c-r01-syntax-clone-m7-full/report.json)

同一份 1 MiB 固件中连续三次调用 `Vm::new(Limits::default())` 加载完整库，三次均收到 `ErrorKind::Resource`。释放错误对象、改用上面的语法库配置后，宏正常求值得到 42。完整库启动失败与后续 VM 销毁时均核对了活跃堆归零。[启动恢复记录](progress/evidence/power-strict-e97107c-r01-syntax-clone-m7-fallback/report.json)

## 百万节点列表的 Cortex-M7 验收

对标 JVM `81ebf8c` 的原样程序先构造 1,048,577 个 pair，再用 `guard` 捕获 `list->vector` 的实现限制。处理程序调用 `length`，输出 `1048577`。分页版本已在 Cortex-M7 完整固件上通过 27 个基础场景和 1,282 个共享程序，峰值分配 14,069,308 字节，释放后为 0。该固件启用了 16 MiB 外部堆和片内空余 SRAM。物理板卡的 RAM 与时延仍需实测。[完整固件验收](progress/evidence/jvm-pause-product-81ebf8c-r01-pair-final-mcu-full/report.json)

仅启用 16 MiB 外部堆时，最终源码也通过了 27 个基础场景和百万节点定向程序，峰值分配 14,069,308 字节，VM 销毁后为 0。离线仿真包另行解包重放基础、完整和 OOM 三份 ELF，串口输出与退出状态均符合各自的预期。[外部堆定向报告](progress/evidence/jvm-pause-product-81ebf8c-r01-pair-final-mcu-external/report.json) · [离线包报告](progress/evidence/jvm-pause-product-81ebf8c-r01-pair-final-cortex-m7-qemu/report.json)

长度达到 256 的序列转换为列表时使用分页节点。每页最多容纳 256 个具有独立身份的 pair。相邻节点共享初始 car 时，页中只保存一份值，连续 cdr 由节点下标计算。不同的 car、后续写入和源码位置记在对应节点上。GC 按节点跟踪可达边，对普通槽与页内节点使用同一次标记。验证覆盖共享尾部、形成和解除环、宿主修改、源码位置额度拒绝与中断后重新收集。[分页实现](../crates/scheme/src/heap/pair_pages.rs) · [源码位置恢复](progress/evidence/jvm-pause-product-81ebf8c-r01-pair-source-atomic/report.json)

## 早期普通堆槽的容量记录

提交 `7edc610` 增加了一个公开程序。它构造 1,048,577 个元素的正规表，要求 `list->vector` 触发可捕获的实现限制，再用 `length` 读取原表长度。在 Cortex-M7 上，仅用 16 MiB 外部堆，以及额外启用片内空余 SRAM 的两种配置都跑完了 1,273 个共享程序。每种配置通过 1,272 个。唯一失败发生在构造输入列表时，管理堆申请槽位返回了宿主资源错误。[仅外部堆](evidence/jvm-intrinsic-limits-7edc610-r01-mcu-external.json) · [加片内堆](evidence/jvm-intrinsic-limits-7edc610-r01-mcu-full.json)

`thumbv7em-none-eabihf` 的调试及优化构建均测得 `heap::Value` 占 12 字节，`heap::Object` 占 160 字节，`heap::Slot` 占 176 字节。该版本的每个活跃 pair 占一个槽位。这一输入仅槽位就需要 184,549,552 字节，向量、库和分配器还需要额外空间。调高 VM 的逻辑上限无法改变固件的可用物理堆。这一失败作为后续分页实现的复现基线保留。[ARM32 布局证据](evidence/jvm-intrinsic-limits-7edc610-r01-mcu-layout.json)

## 分片预算与恢复

2026 年 11 月 30 日的固件在 Cortex-M7 仿真下以 `run_slice(7)` 执行无限尾递归。每次让出后检查同一个工作量计数器严格递增。该程序让出 246 次，在耗尽 2,000 单位时返回资源错误。随后用同一台 VM 执行 `42`，新求值消耗 37 单位。1 MiB 堆的基础配置通过 11 项，堆峰值 322,500 字节，观察到的栈用量为 31,128 字节。[基础固件报告](evidence/base-mcu-resource-ledger-20261130-r01.json)

完整配置启用扩展堆，通过 19 个固件场景与全部 1,095 个共享 Scheme 程序。堆峰值 15,561,526 字节，观察到的栈用量 158,124 字节，释放后的活跃请求增量为 0。分配器终止策略在独立固件中验证。以上数值对应报告中固定的 ELF 和 QEMU 配置，MCU 和 RK3576 的实际 RAM、栈及运行时延仍待板测。[完整固件报告](evidence/full-mcu-resource-ledger-20261130-r01.json) · [分配失败报告](evidence/oom-mcu-resource-ledger-20261130-r01.json)

## 历次配置与验证

2026-11-25新增基础库配置：`mcu-base-profile-20261125-r01`在严格1MiB外部堆、没有片内
扩展堆时运行十项基础程序全部通过，峰值请求322260字节、销毁归零、栈观察28944字节。
这依赖`LibrarySet::only(&[])`的驻留裁剪，另保留1MiB栈，不能称为1MiB总RAM或完整库全共享。
新语言候选的默认全回归正在执行，下文1086项属于前一语言候选，不继承给本轮。

当前正式软件批次`mcu-shared-emulation-20261124-r08`全部1086项通过：18项基础及
1068个完整共享程序，所有输出、值束、错误类别、退出状态匹配固定JVM参考。
本批显式启用`internal-heap`，除16MiB外部PSRAM外，使用片内空余SRAM约3MiB，
保留1MiB栈；分配请求峰值15637699字节，每个共享VM销毁后的活跃请求增量均0。
该配置与默认16MiB堆不同，后者在同一大输出场景的失败原件全部保留。

新增栈测量候选：启动汇编在进入首个Rust栈帧之前，给链接脚本明确保留的1MiB栈填充
固定哨兵；全部用例结束后扫描连续未触碰区域，记录观察使用量和剩余量，并要求底部256字节
保护区完整。启动自测实际修改首字、确认检测失败、恢复哨兵，防止把未工作扫描当成功。
驱动要求唯一且一致的栈记录，缺失、重复、非法数值、错误总量或保护区受损均拒绝；15组
接受/拒绝回归已通过。首轮`mcu-stack-shared-20261124-r01`全部1086项通过，观察栈使用
159468字节、未触碰889108字节、底部256字节完整；峰值堆请求仍为15637699字节。
后续增加独立OOM探针并格式化固件后，再用r02固定当前示例的完整复验，不回填r08。
最终r02完整1086项及默认堆18项均通过，完整共享栈观察仍为159468/889108字节；
OOM终止与两配置冷启动的同源三阶段报告全部通过，5项静态质量及20包许可也已固定。
这是本次运行的观察值；哨兵不能证明所有输入的最坏栈深、ISR安全、MPU隔离或绝无栈溢出。

本流程在指定远端私有环境运行QEMU系统模拟器，补充原有thumb交叉检查与ARM64
用户态验证。2026-11-24用户确认暂无真机，T05-04继续受外部条件阻塞。
仿真可以验证启动、链接、allocator和32位实际执行，不能代替设备板测。

## OOM终止与冷启动

`oom-fail-stop`只属于独立固件的故障注入feature，语言核心不依赖它。VM完成初始化后
先输出ARMED标记，再让全局分配器持续拒绝后续请求，实际执行一个不可失败接口的
1024字节Vec申请。验收要求实际分配器拒绝记录、panic诊断及semihosting退出1，且不能
出现后续用例或成功完成标记。该策略是终止当前固件实例，不能报告成Resource或原VM恢复。

`mcu-oom-fail-stop-20261124-r01`已终止但诊断匹配失败，原件保留。实际allocator记录
1024字节、对齐1，而本工具链默认panic正文显示`memory allocation of 0 bytes failed`，
且源码位置和正文跨行。修订验收将真实申请与运行时诊断分别记录；r02通过，
`runtime_reported_bytes=0`及`diagnostic_size_matches_request=false`明确保留。
不修改Rust工具链或用诊断中的0覆盖真实请求，也不把该现象推断为语言端口的Resource行为。

栈与终止记录合计27组正反例通过，独立固件格式及四feature组合Clippy共5项通过；
首轮格式失败保留。终止后以新的QEMU进程先启动默认16MiB堆的18项基础固件，再启动
显式片内堆的完整1086项，逐阶段核对语言、固件和驱动摘要。它只证明仿真进程冷启动，
不代表硅片复位、watchdog、掉电恢复或生产设备故障恢复。真正板级接入还须配置故障
日志的固定缓冲、复位原因寄存器、watchdog以及启动循环保护，当前无设备，保持未验收。

## 固件与隔离

独立workspace位于`examples/mcu-qemu`，不向语言核心加入裸机或模拟器依赖。
目标为`thumbv7em-none-eabihf`，模拟MPS2 AN500 Cortex-M7；运行时无OS、无libc、
无主机JVM。启动向量、FPU启用、data复制、BSS清零、链接脚本及semihosting日志由
独立固件提供。语言核心继续禁止unsafe，启动和allocator适配所需unsafe局限在示例。

代码映射到0x00000000起的4MiB SSRAM1，栈与静态数据使用0x20000000起的4MiB
SSRAM2/3，堆使用0x60000000起的16MiB PSRAM。它是带外部内存的模拟配置，不能
描述成已适配几十或几百KiB RAM的普通MCU。

复用已有的`spin`锁。首版使用`linked_list_allocator 0.10.5`，其默认realloc路径
搬迁时必须另找完整连续块；大输出夹具暴露碎片与临时空间问题后，独立固件候选改用
`talc 4.4.3`，启用其原地grow/shrink路径，默认features关闭。两者均为已有allocator
库，语言核心的全域OOM合同不会因更换宿主allocator自动完成。中断在测试期间关闭，
不声称allocator或Root锁可在ISR中使用。

系统模拟器准备工具只读取APT元数据，将固定SHA256的Ubuntu包解压到.env，并把
实际解析的动态库复制到该目录，逐个记录SHA256。显式调用私有动态加载器和库目录；
不安装系统包、不运行包维护脚本、不注册binfmt。

## 已有结果

`mcu-emulator-provision-20261124-r02`确认QEMU8.2.2与AN500可用。首轮Python下载
收到HTTP403的原报告保留，后续使用curl和明确镜像来源、仍核对APT提供的SHA256。

`mcu-emulation-20261124-r02`的18项实际固件用例全部通过，覆盖大整数、有理数、
尾调用、卫生宏、syntax-case、多值、dynamic-wind、续延、异常、记录、Unicode、
哈希表、字节向量、内存端口、显式R6RS程序、Root及GC、取消恢复和宿主扩展。
该首版allocator候选峰值请求3354396字节，VM销毁后新增活跃请求为0。
首轮退出0但semihosting句柄未开启、没有用例日志的报告未通过；改用SYS_WRITE0
后才取得完整用例及终结记录，不以退出0代替断言执行。

## 全部共享程序的扩展验收

工具可直接使用固定JVM差分原件的全部1068个程序，生成Rust静态语料并编入固件。
每个程序使用新的VM，按原报告比较输出、值束、错误类别及退出状态，随后销毁VM并
要求分配请求增量归零。正文中的CR、CRNEL、Unicode和转义逐字符保留；首轮裸CR
不能用于Rust原始字符串的生成错误报告保留，修订生成器使用Rust字符转义。

唯一涉及外部文件的共享程序检查固定不存在的文件。固件为这一条显式注入严格的
缺文件夹具，只接受原文件名并返回不存在/NotFound；不注入操作系统文件能力。
没有删除该用例或放宽其输出。

全共享首版在第20个共享场景`memory-port-output-limit-partial-prefix`中止。
`mcu-shared-emulation-20261124-r03-fragmentation`记录当时活跃请求11441542字节，
另申请4194304字节连续块失败。此前19共享程序与18基础用例通过，不能将37次
成功当成1068项完整通过。该历史候选的失败保持；后续r08只在显式片内堆配置下全过。

本流程没有修改语言来源或标准预期。即使有限语料全过，也不能推出所有R6RS输入、
小RAM容量、硬实时、全域分配失败恢复或真实设备均已验收。

后续语言优化仅涉及端口：输出原语释放多余快照，并将Vec增长限制在既有容量上限，
预留失败返回Resource。合并候选完整4236迁移、1068差分、16组容量及17组读取边界
通过；主机std/no_std真实4MiB申请拒绝各2场景通过。16MiB默认堆仍在提取大缓冲时
缺少连续空间，不通过更换报告标题或降低预期隐藏；显式片内堆配置才完成全1068项。

最终MCU示例使用talc，语言核心不依赖talc。首版linked_list_allocator及诊断双堆
候选仅保留在其历史报告中。两配置均需独立构建、Clippy及锁定依赖许可材料。

## 重放

所有命令仅在远端执行；准备编号和报告路径必须使用新名字。

```sh
bash tools/remote.sh run python3 tools/provision_mcu_emulator.py \
  --id 新模拟器编号 --report docs/evidence/新的模拟器准备.json
bash tools/remote.sh run cargo fetch --locked --manifest-path examples/mcu-qemu/Cargo.toml
bash tools/remote.sh run python3 tools/run_mcu_emulation.py \
  --emulator .env/mcu-emulator/cortex-m7-20261124-r02/manifest.json \
  --report docs/evidence/新的基础固件验收.json
bash tools/remote.sh run python3 tools/run_mcu_emulation.py \
  --emulator .env/mcu-emulator/cortex-m7-20261124-r02/manifest.json \
  --internal-heap \
  --reference docs/progress/evidence/differential-port-buffer-20261124-r01/raw.json \
  --report docs/evidence/新的全共享固件验收.json
bash tools/remote.sh run python3 tools/run_mcu_emulation.py \
  --emulator .env/mcu-emulator/cortex-m7-20261124-r02/manifest.json \
  --internal-heap --oom-fail-stop \
  --report docs/evidence/新的OOM终止验收.json
bash tools/remote.sh run python3 tools/run_mcu_quality.py \
  --report docs/evidence/新的固件静态质量.json
bash tools/remote.sh run python3 tools/test_mcu_stack_evidence.py \
  --report docs/evidence/新的栈与终止证据校验.json
```

源码候选必须与参考报告匹配，否则驱动拒绝运行。报告保留模拟器与动态库身份、
生成语料摘要、固件源码摘要、ARM32 ELF摘要、完整命令与原始输出。示例独立Cargo.lock
及MIT第三方许可材料须随示例发行，不能只沿用语言workspace的依赖清单。

定位单组共享用例时，可以在完整库命令中添加 `--case-prefix nondirectory-prefix/`。
驱动从已通过的同源差分报告中提取匹配 ID 的程序、JVM 输出与条件类别，并拒绝空匹配。
报告的 `reference_total` 记录参考语料数，`planned_shared` 和 `executed_shared` 分别记录
本轮选取数和实际执行数。交付包要求完整固件的共享 ID 和顺序与整份参考报告一致。
文件路径用例使用独立的内存文件系统，每个用例从空状态开始。已有普通文件作为路径的
中间分量时，存在性查询返回假，打开该路径返回文件名条件。

## 生成离线仿真包

在指定远端的项目私有环境中，给同一源码的报告选一个新的批次前缀。下面以
`$batch` 表示该前缀，`$reference` 为这版源码的已通过双 VM 差分批次的
`docs/progress/evidence/<批次>/raw.json`。按上面的固件验收方式生成三份报告。

- 基础库使用 `--base-profile`，报告为 `docs/evidence/$batch-mcu-base.json`。
- 完整库使用 `--internal-heap --reference "$reference"`，报告为 `docs/evidence/$batch-mcu-full.json`。
- 故障注入使用 `--internal-heap --oom-fail-stop`，报告为 `docs/evidence/$batch-mcu-oom.json`。

基础、完整或 OOM 固件单独复验后，可以为打包器指定 `--base-report`、
`--full-report` 或 `--oom-report`。它会核对所选报告的语言源码、固件源码、配置、
模拟器及 ELF 摘要，并逐个重放解包后的镜像。

```sh
bash tools/env-run.sh python3 tools/build_license_inventory.py --manifest mcu \
  --id "$batch-mcu-license" --report "docs/evidence/$batch-mcu-license.json"
bash tools/env-run.sh python3 tools/build_mcu_kit.py --batch "$batch" --reference "$reference" \
  --emulator .env/mcu-emulator/cortex-m7-20261124-r02/manifest.json
```

打包器按名称、顺序和结果核对共享程序，检查三份 ELF、依赖许可及模拟器摘要。
它解包重跑三份固件，标准输出、标准错误和退出码分别与原报告一致后，写入
`dist/parrot-scheme-$batch-cortex-m7-qemu.tar.gz` 和对应证据。实际板卡需要独立的板级适配与验收。
