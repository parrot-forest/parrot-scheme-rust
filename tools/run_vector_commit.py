#!/usr/bin/env python3
"""在指定构建机验证 vector-fill! 写入中的取消顺序，并记录响应时间。"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import statistics
import subprocess
import sys


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def summarize(lines, rounds):
    if not 1 <= rounds <= 64:
        raise ValueError("轮数超出范围")
    expected = {(n, pos, r) for n in (4096, 32768, 262144)
                for pos in (1, n // 2, n - 2) for r in range(rounds)}
    timings = {}
    for row in lines.splitlines():
        n, pos, r, before, returned, cancelled = map(int, row.split("\t"))
        key = n, pos, r
        if key not in expected or before < 0 or not 0 <= returned <= cancelled:
            raise ValueError(f"取消时序错误或样本重复 {row}")
        expected.remove(key)
        timings.setdefault(f"{n}-{pos}", []).append((returned, cancelled))
    if expected:
        raise ValueError(f"缺失 {len(expected)} 个样本")
    result = {}
    for key, rows in timings.items():
        result[key] = {}
        for name, times in zip(("return_ns", "cancelled_ns"), zip(*rows), strict=True):
            result[key][name] = dict(median=statistics.median(times), maximum=max(times),
                                     p95=sorted(times)[(rounds * 95 + 99) // 100 - 1])
    return result


def main():
    root = Path.cwd()
    if root != Path.home() / "parrot/lang/scheme":
        raise SystemExit("只能在指定远端根目录运行")
    sys.path.insert(0, str(root / "tools"))
    from run_update_regression import source_digests
    from host_sdk_consumer import configure_consumer
    from evidence_context import context

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--batch", required=True)
    parser.add_argument("--rounds", type=int, default=20, choices=range(1, 65))
    args = parser.parse_args()
    if not re.fullmatch(r"[a-z0-9][a-z0-9-]*", args.batch):
        parser.error("批次名称无效")
    work = root / ".env/vector-commit" / args.batch
    report = root / "docs/evidence" / (args.batch + ".json")
    if report.exists() or work.exists():
        parser.error("禁止覆盖既有批次")
    probe = Path(__file__).parent / "probes/vector_commit.rs"
    before = source_digests()
    probe_hash = sha(probe)
    driver_hash = sha(Path(__file__))
    profiles = {}
    for label in ("std", "nostd"):
        dest = work / label
        (dest / "src").mkdir(parents=True)
        (dest / "src/main.rs").write_bytes(probe.read_bytes())
        (dest / "Cargo.toml").write_text(
            '[workspace]\n[package]\nname="vector-commit"\nversion="0.0.0"\nedition="2024"\n'
            '[dependencies]\nparrot-scheme-rust={path=' + json.dumps(str(root / "crates/scheme"))
            + ',default-features=' + str(label == "std").lower() + '}\n')
        configure_consumer(root, dest)
        binary = dest / "target/release/vector-commit"
        for name, cmd in [
            ("lock", ["cargo", "generate-lockfile", "--offline"]),
            ("build", ["cargo", "build", "--offline", "--locked", "--release"]),
            ("run", [str(binary), str(args.rounds)]),
        ]:
            with (dest / (name + ".out")).open("xb") as out, (dest / (name + ".err")).open("xb") as err:
                subprocess.run(cmd, cwd=dest, timeout=600, check=True, stdout=out, stderr=err,
                               env=dict(os.environ, CARGO_TARGET_DIR=str(dest / "target")))
        if (dest / "run.err").stat().st_size or sha(dest / "src/main.rs") != probe_hash:
            raise ValueError("执行出现异常输出或探针来源变化")
        profiles[label] = dict(summary=summarize((dest / "run.out").read_text(), args.rounds),
                               binary=sha(binary), output=sha(dest / "run.out"), lock=sha(dest / "Cargo.lock"))
    if source_digests() != before or sha(probe) != probe_hash or sha(Path(__file__)) != driver_hash:
        raise ValueError("验收期间源码发生变化")
    result = dict(success=True, execution=context(), tests=18 * args.rounds, rounds=args.rounds,
                  source_digests=before, source_unchanged=True, probe_sha256=probe_hash,
                  driver_sha256=driver_hash, profiles=profiles, full_comparisons=18,
                  commit_interruptible=False, hard_realtime_guarantee=False)
    with report.open("x") as f:
        json.dump(result, f, indent=2)
    print(result["tests"], sha(report))


if __name__ == "__main__":
    main()
