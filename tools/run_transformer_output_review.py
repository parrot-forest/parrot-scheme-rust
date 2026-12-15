"""在指定远端复制语言实现，逐次拒绝宏转换器输出过程中的内存申请。"""
import argparse
import json
import os
from pathlib import Path
import re
import resource
import shutil
import subprocess

from probe_object_sites import sha
from run_update_regression import source_digests

PROBES = Path(__file__).resolve().parent / "probes"
KINDS = ["string", "runtime-vector", "runtime-pairs", "syntax-list", "syntax-vector"]


def prepare(source, digests, copy):
    for name in digests:
        path = copy / name
        path.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(source / name, path)
    if source_digests(copy) != digests:
        raise ValueError("隔离副本来源不一致")
    crate = copy / "crates/scheme"
    src = crate / "src"
    tests = (src / "compiler/tests.rs").read_text()
    start = "pub(super) fn compiler"
    if tests.count(start) != 1:
        raise ValueError("需要核对测试编译器构造函数")
    # 使用编译器原有的测试工厂。插入的探针仅在本次副本中可见。
    factory = tests.split(start)[1].split("\n}", 1)[0]
    with (src / "compiler/expansion.rs").open("a") as f:
        f.write("\nfn probe_compiler" + factory + "\n}\n")
        f.write((PROBES / "transformer_output.rs").read_text())
    for name, module in [("compiler.rs", "expansion"), ("lib.rs", "compiler")]:
        with (src / name).open("a") as f:
            f.write(f"\npub use {module}::check_output_probe;\n")
    shutil.copyfile(PROBES / "transformer_denials.rs", crate / "tests/transformer_trial.rs")


def build(work, copy, mode):
    cmd = ["cargo", "test", "--offline", "--locked", "--no-run", "--message-format=json",
           "-p", "parrot-scheme-rust", "--test", "transformer_trial"]
    if mode == "nostd":
        cmd.append("--no-default-features")
    result = subprocess.run(cmd, cwd=copy, text=True, timeout=900, capture_output=True,
                            env=dict(os.environ, CARGO_TARGET_DIR=str(work / "target")))
    (work / (mode + ".log")).write_text(result.stdout + result.stderr)
    result.check_returncode()
    binary, = [Path(row["executable"]) for row in map(json.loads, result.stdout.splitlines())
               if row.get("executable") and row["target"]["name"] == "transformer_trial"]
    return binary, cmd


def exercise(binary, copy, stream, kind, ordinal, persistent):
    proc = subprocess.run([binary, "--nocapture", "--exact", "refuse"], timeout=30, cwd=copy,
                          env=dict(os.environ, SHAPE=str(kind), DENY=str(ordinal),
                                   PERSIST=str(int(persistent))), text=True, capture_output=True)
    stream.write(json.dumps(dict(kind=kind, ordinal=ordinal, persistent=persistent,
                                 code=proc.returncode, stdout=proc.stdout, stderr=proc.stderr)) + "\n")
    stream.flush()
    proc.check_returncode()
    match, = re.findall(r"REQUESTS=(\d+) FAILED=(\d+)", proc.stdout)
    if (int(match[1]) > 0) != (ordinal > 0) or "1 passed; 0 failed" not in proc.stdout:
        raise ValueError("拒绝位置或执行次数不符")
    return int(match[0])


def main():
    root = Path.cwd()
    if root != Path.home() / "parrot/lang/scheme":
        raise SystemExit("仅在指定远端执行")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--batch", required=True)
    parser.add_argument("--source", type=Path, default=root)
    args = parser.parse_args()
    if not re.fullmatch("[a-z0-9-]+", args.batch):
        parser.error("无效批次名")
    source = args.source.resolve()
    if source != root:
        source.relative_to(root / ".env")
    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
    work = root / ".env" / args.batch
    work.mkdir()
    copy = work / "worktree"
    before = source_digests(source)
    prepare(source, before, copy)
    frozen = source_digests(copy)
    results = {}
    count = 0
    for mode in ("std", "nostd"):
        binary, cmd = build(work, copy, mode)
        log = work / (mode + ".jsonl")
        widths = {}
        with log.open("x") as stream:
            for i, name in enumerate(KINDS):
                size = exercise(binary, copy, stream, i, 0, False)
                if size < 1:
                    raise ValueError(name + " 未命中任何申请")
                widths[name] = size
                for ordinal in range(1, size + 1):
                    for persistent in (False, True):
                        exercise(binary, copy, stream, i, ordinal, persistent)
                        count += 1
        results[mode] = dict(log=sha(log), binary=sha(binary), requests=widths, command=cmd)
        print(mode, widths, flush=True)
    if before != source_digests(source) or frozen != source_digests(copy):
        raise ValueError("测试期间来源发生变化")
    report = dict(passed=True, checks=count, profiles=results, source_digests=before,
                  instrumented=frozen, tool=sha(Path(__file__)),
                  probes={p: sha(PROBES / p) for p in ["transformer_output.rs", "transformer_denials.rs"]})
    with (root / "docs/evidence" / (args.batch + ".json")).open("x") as f:
        json.dump(report, f, indent=2)


if __name__ == "__main__":
    main()
