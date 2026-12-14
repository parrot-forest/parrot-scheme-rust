"""在远端隔离副本重放三种堆槽布局的分配与释放。"""
import ast
import csv
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

from run_update_regression import source_digests

ROOT = Path(__file__).resolve().parents[1]
TOOLS = ROOT / "tools"
SIZES = [1, 32, 33, 64, 65, 192, 256, 257, 1024, 1025, 4096, 4097,
         32768, 32769, 65537, 100000]


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def inspect_measurement(path):
    rows = {}
    with path.open() as stream:
        for n, calls, live, peak, raw in csv.reader(stream, delimiter="\t"):
            sizes = ast.literal_eval(raw)
            if (not isinstance(sizes, dict) or not sizes
                    or not all(type(x) is int and x > 0 for pair in sizes.items() for x in pair)
                    or int(n) in rows or sum(sizes.values()) != int(calls)
                    or not 0 < int(live) <= int(peak) or max(sizes) > int(peak)):
                raise ValueError("申请数量、大小或峰值记录不一致")
            rows[int(n)] = dict(calls=int(calls), requested=int(live), peak=int(peak),
                                max_block=max(sizes), sizes=sizes)
    if list(rows) != SIZES:
        raise ValueError("规模顺序不符或场景遗漏")
    return rows


def main():
    if (ROOT != Path.home() / "parrot/lang/scheme" or Path.cwd() != ROOT
            or Path(os.environ.get("CARGO_HOME", "")) != ROOT / ".env/cargo"):
        raise SystemExit("请在指定构建目录通过 tools/env-run.sh --release 运行")
    paths = [TOOLS / n for n in ("heap_storage_fixture.rs", "heap_storage_meter.rs",
                                "heap-slot-pages.patch", "heap-slot-index.patch",
                                "run_heap_storage_review.py")]
    tools = {p.name: digest(p) for p in paths}
    source = source_digests()
    work = Path(tempfile.mkdtemp(prefix="heap-storage-", dir=ROOT / ".env"))
    print(work, flush=True)
    report = dict(success=False, tools=tools, source_digests=source, cases={})
    try:
        for kind, patch in (("flat", None), ("p64", paths[2]), ("p32", paths[3])):
            build = work / kind
            for name, expected in source.items():
                dest = build / name
                dest.parent.mkdir(exist_ok=True, parents=True)
                shutil.copyfile(ROOT / name, dest)
                if digest(dest) != expected:
                    raise ValueError(f"输入变化 {name}")
            if patch:
                subprocess.run(["git", "apply", "--check", patch], cwd=build, check=True)
                subprocess.run(["git", "apply", patch], cwd=build, check=True)
            with (build / "crates/scheme/src/lib.rs").open("ab") as entry:
                entry.write(b"\n" + paths[0].read_bytes())
            target = work / "target"
            with (work / (kind + ".log")).open("xb") as log:
                subprocess.run(["cargo", "build", "-p", "parrot-scheme-rust", "--offline",
                                "--locked", "--no-default-features", "--features", "test-support",
                                "--target-dir", target], cwd=build, stdout=log,
                               stderr=subprocess.STDOUT, check=True, timeout=600)
            lib = target / "debug"
            exe = work / (kind + "-meter")
            subprocess.run(["rustc", "--edition=2024", "-Dwarnings", "-O", "--extern",
                            "parrot_scheme_rust=" + str(lib / "libparrot_scheme_rust.rlib"),
                            "-L", "dependency=" + str(lib / "deps"), paths[1], "-o", exe],
                           check=True, timeout=180)
            trace = work / (kind + ".tsv")
            with trace.open("xb") as stream:
                subprocess.run([exe], stdout=stream, check=True, timeout=180)
            report["cases"][kind] = inspect_measurement(trace)
        if source_digests() != source or any(tools[p.name] != digest(p) for p in paths):
            raise ValueError("验证期间输入发生变化")
        report.update(success=True, tests=sum(len(v) for v in report["cases"].values()))
    finally:
        with (work / "result.json").open("x") as stream:
            json.dump(report, stream, sort_keys=True)
    print(report["tests"], flush=True)


if __name__ == "__main__":
    main()
