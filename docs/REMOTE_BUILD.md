# 独立远端构建与测试环境

在远端以 `bash tools/env-run.sh --release 命令 参数…` 启动完整发行批次。共享锁从首项源码校验持有到所有子任务退出。手工更新远端构建根的源码或 JVM 快照配置统一通过 `bash tools/env-run.sh --source-update 命令 参数…` 获取同一文件的独占锁，`tools/remote.sh sync` 的源码传输也获取独占锁。等待期间在独立候选目录继续编辑和验证。

当前 JVM 上游为 `../languages/parrot-scheme-jvm`，项目配置以 `../languages/parrot-scheme-jvm` 表示该目录。当前快照提交为 `be9e30c`。本机在 Rust 项目执行 `python3 tools/current_jvm.py 新批次名`，会只读采集整个 Git 工作区，并打印提交、文件数、归档 SHA-256 和快照位置。默认将 `input.json` 和 `input.tar` 写到仓库外的 `~/.cache/parrot-scheme-rust/jvm-snapshots/新批次名/`。也可以用 `--output-dir 目录` 指定其他仓外位置。将两件输入传到远端项目的 `.runtime/新批次名/`，再将 `compat/current-jvm-source.json` 的快照路径、清单及归档 SHA-256 同步更新。原版 JUnit 和双 VM 差分默认读取这份配置。历史批次的快照脚本仅供复现当时的记录。

快照切换后，在远端执行 `bash tools/env-run.sh python3 tools/review_jvm_update.py --previous-snapshot .runtime/前一批次/input.json --report docs/evidence/新批次-inventory.json`。当前版本从来源配置读取，上一版从同一上游的快照读取。报告记录两边的提交、工作区状态和归档摘要，并逐项列出新增、删除、内容或权限变化。用新的报告文件名保留每次复核结果。 用 `tools/progress_evidence.py --kind inventory` 登记时，工具会重新读取两份归档，逐项核对文件变动和快照身份。较早生成的双快照报告可用 `--previous-snapshot` 补充上一份清单的位置。

要重新生成自动迁移的 Rust 测试和标准库声明，运行 `bash tools/env-run.sh python3 tools/migrate_java_tests.py --output-dir .runtime/新批次-generated`。工具使用同一份快照和项目内的 JDK，在新目录中生成测试、声明、AST 清单和摘要。人工映射见 `compat/current-java-manual.json`，执行验收使用 `tools/run_java_tests.py`。

根据用户要求，从本次迁移开始，当前电脑只编辑、同步源码与读取报告，不运行编译器或测试。所有 Rust 构建、Java 参考编译、测试迁移生成和验证都在指定远端执行。

- 主机：`${SCHEME_REMOTE_HOST}`，SSH 端口 `1922`。
- 独立项目目录：`~/parrot/lang/scheme`。
- Rustup：项目内 `.env/rustup`；Cargo、注册表和依赖缓存：`.env/cargo`。
- Rust 构建产物：`.env/target`；JDK：`.env/jdk`；临时文件：`.env/tmp`。
- `.env/<候选名>` 下的独立工作区使用 `bash tools/env-run.sh --candidate <候选名> cargo test --offline --locked`。入口同时切换工作目录和 `CARGO_TARGET_DIR` 到该候选的 `target`。主工作区的默认缓存仅供主源码使用。候选内容变化的文件按上述同步方式刷新远端时间。
- 固定版本：Rust 1.93.0（含 rustfmt、Clippy）、Temurin JDK 21.0.13+9；Java 参考核心使用 Java 11 编译目标。
- 最低版本验证：额外安装 Rust 1.85.0 到同一私有 Rustup 目录，测试产物单独使用 .env/target-msrv-1.85；默认仍为 1.93.0。
- 已安装交叉检查目标：`thumbv7em-none-eabihf`、`wasm32-unknown-unknown`、`aarch64-unknown-linux-musl`。
- 下载归档：`.env/downloads`；冻结 Java 源码和固定依赖：`.runtime/compat`。
- 不使用 sudo、系统包管理器，不修改系统 Java、Rust、默认 PATH、shell 启动文件或用户默认工具链。
- 不把认证密码写入源码、脚本、文档或证据。优先使用现有 SSH 认证。
- 源码同步不使用 `--delete`，也不传输本机 `target`、Java class 或工具链；远端已有环境目录不被同步覆盖。
- 测试证据仅从远端拉取，`sync` 排除 `docs/evidence`，避免本机旧报告覆盖远端的新结果。
- `sync` 同样排除 `docs/progress/evidence` 与保存点，且先校验远端已有批次在本机索引中没有丢失或修改。每次注册证据后立即拉回远端 `docs/progress/`，再开始下一次同步；校验不能替代对并发写入的串行管理。
- 内容同步使用 `rsync -a --checksum --no-times`：按内容判断是否传输，内容变化的接收文件采用远端当前时间。不能保留早于旧构建产物的来源mtime，否则Cargo可能把旧产物当作最新；六项真实Cargo复现及修复验证见 `sync-cache-20261123-r01`。
- `verify.py`把源码及工具清单的SHA256作为候选目录，分别构建于 `.env/target-verification/<摘要>/stable` 和 `msrv-1.85`。更改候选不会继承旧候选工程缓存，报告固定摘要和实际目录；普通开发仍使用 `.env/target`，不能把其增量结果冒充独立clean发布构建。
- ARM64用户态模拟器仅校验后解包至 `.env/qemu`，显式调用，独立构建目录为 `.env/target-arm-emulation`；详见[ARM仿真验证](ARM-EMULATION.md)。

本机操作入口：

```sh
bash tools/remote.sh sync
bash tools/remote.sh run cargo test --offline --locked --workspace
bash tools/remote.sh run python3 tools/run_java_tests.py
bash tools/remote.sh pull-evidence
```

`tools/env-run.sh` 检查执行目录必须为指定远端路径，独立 Rustup、Java、javac 必须存在，不通过系统工具链回退；仅在当前命令的子进程内配置工具链与缓存目录。首次下载依赖需要远端访问官方分发站和 crates.io；依赖到齐后验收使用 `--offline --locked`。所有安装版本、归档哈希与验证结果记录到 `docs/evidence/remote-environment.json` 及各验收报告。本机旧测试报告属于迁移前证据，不得标为远端验收。

最低版本回归可显式覆盖当前子进程，不改默认配置：

```sh
bash tools/remote.sh run env RUSTUP_TOOLCHAIN=1.85.0 \
  CARGO_TARGET_DIR=~/parrot/lang/scheme/.env/target-msrv-1.85 \
  cargo test --offline --locked --workspace --no-fail-fast
```

Rust 1.85 首次官方下载缓慢，安装时临时使用 RUSTUP_DIST_SERVER=https://rsproxy.cn 续传；rustup 校验分发归档，未持久化镜像设置。后续测试为 offline/locked，不需要下载源。

## 当前宿主与标准验收

提交 `e97107c7` 的参考 JVM 在源码快照上依次应用确定性数学和交互记录描述符补丁。`compat/current-jvm-source.json` 的 `reference_recipe` 指定补丁的顺序、补丁摘要以及四个 Java 文件修改前后的 SHA-256。构建入口会核对解包后的完整文件清单，运行 `bash tools/env-run.sh python3 tools/run_jvm_review.py --deterministic-reference` 可从快照重建。对照旧行为时可读取本次快照的原版 JUnit 报告。

当前基础差分按 `compat/language.json` 选择程序 ID，程序正文和四项预期结果取自当前快照绑定的回归语料。使用 `--full` 时还会读入 JVM 的 R6RS 测试。这样同一 ID 在基础与全量入口使用同一版程序和预期。当前语料的 SHA-256、补丁顺序以及编译使用的文件均记入差分报告。

同一快照需要复验时，用 `--report docs/evidence/<快照名>-reference-<新批次>.json` 写入新报告。验收后可在快照目录的 `accepted-reviews.json` 中填写 `reference` 的报告文件名和摘要。未指定的类型使用快照同名的默认报告。读取修正参考时，SDK 和差分工具会检查补丁清单、编译前后源码、JUnit 结果及运行时 JAR。

远端项目根目录的 `tools/run_sdk_host_suite.py --sdk <SDK报告名> --batch <新批次>` 默认从选定 JVM 快照重放公开嵌入示例，再从同一 Rust SDK 运行包外宿主合同。SDK 报告须绑定当前 JVM 归档。旧 host-api 模块的独立重放使用 `--historical-reference`。

`tools/build_standard_traceability.py --migration docs/progress/evidence/<迁移批次>/raw.json --report docs/evidence/<新报告>.json` 使用该快照的标准验证器、原版 JUnit XML 和同源码的 Rust 逐断言报告，输出条款到测试以及测试到条款的索引。两条命令均通过 `bash tools/env-run.sh python3` 执行。

## 独立仓库配置

设置 SCHEME_REMOTE_HOST 和 SCHEME_REMOTE_ROOT 后使用 tools/remote.sh。自托管工作流通过仓库变量 SCHEME_PROJECT、SCHEME_BUILD_USER 和 SCHEME_BUILD_ADDRESS 绑定专用运行器。JVM 路径相对 Rust 仓库根目录解析。原始运行日志与主机资料由验收环境保管，进度摘要提供原报告 SHA-256。

## 本机目录展示与公开材料

真实代码目录在进度服务的本机覆盖文件中记录。公开 `current.json`、保存点和离线导出使用 `${SCHEME_PROJECT}`、`${SCHEME_SESSION_WORKTREE}` 与相对 JVM 路径；本机覆盖文件必须保存在仓库外。

```sh
python3 tools/progress_tracker.py --root . serve --port 8784 --strict-port \
  --local-layout /path/to/progress-local.json
```

覆盖文件包含 `verified_at` 和 `entries`；每条目录提供 `name`、`path`、`role`、`git`、`relation`。覆盖只影响在线页面的“当前代码目录”，不会改变任务、验收结论或公开导出的内容。更改提交时无需反复创建“提交后再记录提交”的批次；目录核对保留核对时间和当时的提交身份。
