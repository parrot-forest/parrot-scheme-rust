#!/usr/bin/env python3
"""从已验收 SDK 构建独立消费者，记录单步运行集合操作的耗时。"""
import argparse
import json
import os
from pathlib import Path
import re
import shutil
import statistics
import subprocess
import tarfile

from host_sdk_consumer import configure_consumer, resolved_manifests
from progress_tracker import digest


def summarize(raw):
    groups = {}
    for row in raw.splitlines():
        name, size, round_id, calls, advances, execute, other, elapsed = row.split("\t")
        size, round_id, calls, advances, execute, other, elapsed = map(
            int, (size, round_id, calls, advances, execute, other, elapsed))
        if not (calls >= advances > 0 and elapsed >= execute > 0 and 0 <= other <= elapsed):
            raise ValueError(row)
        runs = groups.setdefault((name, size), [])
        if len(runs) != round_id:
            raise ValueError(row)
        runs.append((calls, advances, execute, other, elapsed))
    summary = []
    for name in ("strip", "list", "complement", "subset", "projection"):
        for size in (64, 256, 1024, 2048):
            runs = groups.pop((name, size))
            if len(runs) != 6:
                raise ValueError((name, size))
            calls, advances, execute, other, elapsed = zip(*runs[1:])
            summary.append(dict(operation=name, width=size, samples=len(calls),
                                calls=list(calls), advances=list(advances),
                                median_peak_ns=statistics.median(execute), max_peak_ns=max(execute),
                                median_other_peak_ns=statistics.median(other),
                                median_total_ns=statistics.median(elapsed)))
    if groups:
        raise ValueError("未知样本")
    return summary


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--sdk", type=Path, required=True)
    parser.add_argument("--batch", required=True)
    args = parser.parse_args()
    root = Path.cwd()
    if root != Path.home() / "parrot/lang/scheme" or not re.fullmatch("[a-z0-9-]+", args.batch):
        parser.error("仅允许远端隔离目录内的独立批次")
    output = root / "docs/evidence" / (args.batch + "-public.json")
    sdk_hash = digest(args.sdk)
    sdk = json.loads(args.sdk.read_bytes())
    archive = root / sdk["archive"]
    if not sdk["success"] or not sdk["source_unchanged"] or digest(archive) != sdk["archive_sha256"]:
        parser.error("SDK 未通过验收或摘要变化")
    work = root / ".env" / args.batch
    work.mkdir()
    with tarfile.open(archive) as kit:
        kit.extractall(work, filter="data")
    sdk_root = work / "parrot-scheme-sdk"
    sources = sdk["source_digests"]

    def check_input():
        if (digest(archive) != sdk["archive_sha256"] or digest(args.sdk) != sdk_hash
                or any(digest(sdk_root / key) != value for key, value in sources.items())):
            raise ValueError("SDK 输入变化")

    check_input()
    consumer = work / "consumer"
    (consumer / "src").mkdir(parents=True)
    probe = Path(__file__).parent / "probes/collection_slices.rs"
    shutil.copyfile(probe, consumer / "src/main.rs")
    (consumer / "Cargo.toml").write_text(
        '[package]\nname="collection-slices"\nversion="0.0.0"\nedition="2024"\n'
        '[workspace]\n[dependencies]\nparrot-scheme-rust={path="../parrot-scheme-sdk/crates/scheme"}\n')
    expected = configure_consumer(sdk_root, consumer)
    target = work / "target"

    def run(*cmd):
        return subprocess.run(cmd, cwd=consumer, env=dict(os.environ, CARGO_TARGET_DIR=str(target)),
                              check=True, stdout=subprocess.PIPE, text=True, timeout=900).stdout

    run("cargo", "generate-lockfile", "--offline")
    metadata = json.loads(run("cargo", "metadata", "--offline", "--locked", "--format-version", "1"))
    resolved_manifests(metadata, expected)
    run("cargo", "build", "--release", "--locked", "--offline")
    binary = target / "release/collection-slices"
    raw = run(str(binary))
    (work / "measurements.tsv").write_text(raw)
    results = summarize(raw)
    check_input()
    if digest(probe) != digest(consumer / "src/main.rs"):
        raise ValueError("测量程序变化")
    data = dict(passed=True, verified_task_ids=[], checks=sum(x["samples"] for x in results),
                summaries=results, raw=raw, sdk_sha256=sdk_hash, source_digests=sources,
                probe_sha256=digest(probe), runner_sha256=digest(Path(__file__)),
                binary_sha256=digest(binary), archive_sha256=sdk["archive_sha256"],
                lock_sha256=digest(consumer / "Cargo.lock"), physical_board=False,
                scope="每组首轮预热。单次 run_slice(1) 耗时按指令计数是否改变分组。仅记录实测值，不保证最坏时限。")
    with output.open("x") as f:
        json.dump(data, f, ensure_ascii=False, indent=2)
    print(digest(output))
    for row in results:
        print(row["operation"], row["width"], row["advances"], row["median_peak_ns"])


if __name__ == "__main__":
    main()
