#!/usr/bin/env python3
"""在远端独立副本验证 VM 启动的每个申请位置。使用 env-run.sh --release 运行。"""
import argparse
from concurrent.futures import ThreadPoolExecutor, as_completed
import hashlib
import json
import os
from pathlib import Path
import re
import resource
import shutil
import subprocess

from run_update_regression import source_digests

ROOT = Path(__file__).resolve().parents[1]
PROBE = ROOT / "tools/startup_sweep.rs"


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def build(work, profile):
    args = ["bash", "tools/env-run.sh", "--candidate", work.name, "cargo", "test",
            "--locked", "--offline", "-p", "parrot-scheme-rust", "--test", "startup_sweep",
            "--features", "test-support", "--release", "--no-run", "--message-format=json"]
    if profile == "nostd":
        args.append("--no-default-features")
    env = dict(os.environ, CARGO_PROFILE_RELEASE_LTO="false",
               CARGO_PROFILE_RELEASE_CODEGEN_UNITS="16", CARGO_PROFILE_RELEASE_DEBUG="1")
    with (work / (profile + ".log")).open("x") as log:
        run = subprocess.run(args, env=env, cwd=ROOT, text=True, stdout=log,
                             stderr=subprocess.STDOUT, timeout=900)
    lines = (work / (profile + ".log")).read_text().splitlines()
    if run.returncode:
        raise RuntimeError("\n".join(lines[-10:]))
    records = [json.loads(line) for line in lines if line.startswith("{")]
    binary, = [Path(r["executable"]) for r in records if r.get("executable")]
    binary.resolve().relative_to(work.resolve())
    return binary


def invoke(binary, full, libraries, start, end):
    env = dict(os.environ, SWEEP_FULL=str(int(full)), SWEEP_START=str(start), SWEEP_END=str(end),
               SWEEP_LIBRARIES="\n".join(libraries))
    return subprocess.run([binary, "--exact", "startup_sweep", "--nocapture", "--test-threads=1"],
                          env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                          text=True, timeout=180)


def catalog(binary):
    run = subprocess.run([binary, "--exact", "selection_catalog", "--nocapture", "--test-threads=1"],
                         stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=180)
    if run.returncode:
        raise RuntimeError(f"双库检查失败\n{run.stdout[-1600:]}")
    names = tuple(re.findall(r"catalog=([^\r\n]+)", run.stdout))
    pairs, = re.findall(r"pairs=(\d+)", run.stdout)
    n = len(names) - 1
    if ("base" not in names or n < 3 or len(set(names)) != len(names)
            or int(pairs) != n * (n - 1) // 2):
        raise ValueError("库清单重复、缺失或组合数不一致")
    return names, int(pairs)


def check(job):
    mode, binary, label, full, libraries, total, start, end = job
    result = invoke(binary, full, libraries, start, end)
    trace = re.findall(r"at=(\d+) persistent=(true|false)", result.stdout)
    expected = [(str(i), flag) for i in range(start, end + 1) for flag in ("false", "true")]
    passed = (result.returncode == 0 and trace == expected
              and f"total={total}\n" in result.stdout
              and f"verified={start}..={end}\n" in result.stdout)
    row = dict(configuration=mode, selection=label, full=full, start=start, end=end, passed=passed,
               exit_code=result.returncode, attempts=len(trace),
               log_sha256=hashlib.sha256(result.stdout.encode()).hexdigest())
    if not passed:
        row["tail"] = result.stdout[-1000:]
    return row


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--batch", required=True)
    parser.add_argument("--jobs", type=int, default=4)
    selection = parser.add_mutually_exclusive_group()
    selection.add_argument("--matrix", action="store_true",
                           help="逐库及显式全选时逐次拒绝启动申请，并检查所有可选库两两组合的导入和恢复")
    selection.add_argument("--library", action="append", default=[], metavar="NAME",
                        help="只验证指定库组合，默认包含 base。每个库传一次，例如 --library 'io ports'")
    args = parser.parse_args()
    if any(not name.strip() or "\n" in name or "\r" in name for name in args.library):
        parser.error("库名必须为非空单行文本")
    if (ROOT != Path.home() / "parrot/lang/scheme" or Path.cwd() != ROOT
            or not re.fullmatch("[a-z0-9-]{1,80}", args.batch) or not 1 <= args.jobs <= 32):
        parser.error("只允许指定远端目录，批次名使用小写字母、数字、短横线，并发 1 至 32")
    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
    work = ROOT / ".env" / args.batch
    output = ROOT / "docs/evidence" / (args.batch + ".json")
    if output.exists():
        parser.error("报告已存在，使用新批次名")
    work.mkdir()
    inputs = source_digests()
    for name in [*inputs, "rust-toolchain.toml", "rustfmt.toml"]:
        (work / name).parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(ROOT / name, work / name)
    if source_digests(work) != inputs:
        raise ValueError("副本源码不一致")
    probe = work / "crates/scheme/tests/startup_sweep.rs"
    shutil.copyfile(PROBE, probe)
    initial = source_digests(work)
    jobs, bins, rows = [], {}, []
    libraries = tuple(dict.fromkeys(args.library))
    selections = {"0": (False, libraries)}
    if not libraries:
        selections["1"] = (True, ())
    matrix = {}
    for profile in ["std", "nostd"]:
        binary = build(work, profile)
        bins[profile] = dict(path=str(binary.relative_to(work)), sha256=digest(binary), counts={})
        if args.matrix:
            names, pairs = catalog(binary)
            if matrix and names != matrix["libraries"]:
                raise ValueError("两种编译配置的库清单不同")
            matrix = dict(libraries=names, pairs_per_profile=pairs)
            selections = {name: (False, (name,)) for name in names}
            selections["*"] = (False, names)
            print(profile, len(names), "个库，双库组合", pairs, flush=True)
        for label, (full, selected) in selections.items():
            run = invoke(binary, full, selected, 0, 0)
            if run.returncode:
                raise RuntimeError(f"{profile} 初始化失败\n{run.stdout[-1200:]}")
            total, = re.findall(r"total=(\d+)", run.stdout)
            count = int(total)
            if count == 0:
                raise ValueError("未测得启动分配")
            bins[profile]["counts"][label] = count
            jobs.extend((profile, binary, label, full, selected, count, i, min(i + 255, count))
                        for i in range(1, count + 1, 256))
    with ThreadPoolExecutor(max_workers=args.jobs) as pool:
        for future in as_completed([pool.submit(check, job) for job in jobs]):
            rows.append(future.result())
            if len(rows) % 50 == 0:
                print(len(rows), "/", len(jobs), flush=True)
    unchanged = (source_digests() == inputs and source_digests(work) == initial
                 and digest(probe) == digest(PROBE)
                 and all(digest(work / b["path"]) == b["sha256"] for b in bins.values()))
    rows.sort(key=lambda row: (row["configuration"], row["selection"], row["start"]))
    passed = sum(row["attempts"] for row in rows if row["passed"])
    total = 2 * sum(sum(b["counts"].values()) for b in bins.values())
    expected = sorted((job[0], job[2], job[-2], job[-1]) for job in jobs)
    actual = [(r["configuration"], r["selection"], r["start"], r["end"]) for r in rows]
    success = unchanged and passed == total and actual == expected and all(row["passed"] for row in rows)
    report = dict(success=success, tests=total, passed=passed, source_unchanged=unchanged,
                  source_digests=inputs, harness_sha256=digest(probe), binaries=bins, blocks=rows,
                  selected_libraries=list(libraries), matrix=matrix, driver_sha256=digest(Path(__file__)))
    with output.open("x") as stream:
        json.dump(report, stream, ensure_ascii=False, indent=2)
    print(output.name, passed, "/", total, flush=True)
    return int(not success)


if __name__ == "__main__":
    raise SystemExit(main())
