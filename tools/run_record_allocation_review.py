#!/usr/bin/env python3
"""在指定远端保留 Realm 记录表发布及写时复制真实分配拒绝与定向回归原件。"""
import argparse
import hashlib
import json
from pathlib import Path
import re
import resource
import subprocess

from evidence_context import context
from run_update_regression import source_digests

ROOT = Path(__file__).resolve().parents[1]


def main():
    if ROOT != Path.home() / "parrot/lang/scheme" or Path.cwd() != ROOT:
        raise SystemExit("仅允许在指定远端独立环境运行")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--report", required=True, type=Path)
    parser.add_argument("--related", action="store_true")
    args = parser.parse_args()
    target = (ROOT / args.report).resolve()
    target.relative_to(ROOT / "docs/evidence")
    if target.exists():
        raise SystemExit("拒绝覆盖已有原件")
    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
    before = source_digests()
    commands = [["cargo", "test", "--offline", "--locked", "-p", "parrot-scheme-rust", "--features", "test-support",
                 "--test", "record_allocation_recovery", "--", "--nocapture", "--test-threads=1"]]
    if args.related:
        commands.extend([
            ["cargo", "test", "--offline", "--locked", "-p", "parrot-scheme-rust", "--lib", "compiler::interaction_snapshot_tests::"],
            ["cargo", "test", "--offline", "--locked", "-p", "parrot-scheme-rust", "--lib", "compiler::realm_bindings::"],
            ["cargo", "test", "--offline", "--locked", "-p", "parrot-scheme-rust", "--features", "test-support",
             "--test", "wake_allocation_recovery", "--test", "engine_allocation", "--test", "host_bindings", "--test", "command_authority", "--test", "registry_executor"],
            ["cargo", "test", "--offline", "--locked", "-p", "parrot-scheme-rust", "--doc", "engine::"],
            ["cargo", "check", "--offline", "--locked", "-p", "parrot-scheme-rust", "--no-default-features"],
            ["cargo", "fmt", "--all", "--", "--check"],
            ["cargo", "clippy", "--offline", "--locked", "-p", "parrot-scheme-rust", "--all-targets",
             "--features", "test-support", "--", "-D", "warnings"],
            ["cargo", "clippy", "--offline", "--locked", "-p", "parrot-scheme-rust", "--all-targets",
             "--", "-D", "warnings"],
        ])
    stages = []
    for command in commands:
        run = subprocess.run(command, capture_output=True, text=True, timeout=900)
        rows = re.findall(r"test result: \w+\. (\d+) passed; (\d+) failed; (\d+) ignored; \d+ measured; (\d+) filtered out", run.stdout)
        counts = dict(zip(("passed", "failed", "ignored", "filtered"), (sum(int(row[i]) for row in rows) for i in range(4))))
        # 单独的子进程成功行在 --nocapture 输出中出现，不冒充父级测试数量。
        if command == commands[0] and rows:
            counts = dict(zip(("passed", "failed", "ignored", "filtered"), map(int, rows[-1])))
        selected = command[1] != "test" or bool(rows and counts["passed"] + counts["failed"] > 0)
        stages.append(dict(command=command, exit_code=run.returncode, stdout=run.stdout, stderr=run.stderr,
                           **counts, tests=counts["passed"] + counts["failed"], selection_nonempty=selected))
        print(json.dumps({k: v for k, v in stages[-1].items() if k not in ("stdout", "stderr")}), flush=True)
    unchanged = before == source_digests()
    report = dict(schema_version=1, success=unchanged and all(s["exit_code"] == 0 and s["selection_nonempty"] for s in stages),
                  source_digests=before, source_unchanged=unchanged, execution=context(), stages=stages,
                  tool_sha256=hashlib.sha256(Path(__file__).read_bytes()).hexdigest(),
                  scope="Realm 记录表初始化、独占和共享写入的实际单次/持续分配拒绝与事务恢复；非全域 OOM 证明。")
    target.parent.mkdir(parents=True, exist_ok=True)
    with target.open("x") as stream:
        json.dump(report, stream, ensure_ascii=False, indent=2)
        stream.write("\n")
    return 0 if report["success"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
