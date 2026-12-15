#!/usr/bin/env python3
"""Measure fill commit and cancellation via the public VM on the designated build host."""
import argparse
import hashlib
import itertools
import json
import os
import statistics
from pathlib import Path
import subprocess
import sys


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def summarize(text, rounds):
    if not 1 <= rounds <= 128:
        raise ValueError("invalid sample count")
    expected = set(itertools.product(
        ("vector", "string", "bytevector"), (4096, 32768, 262144),
        range(rounds), ("cancel", "commit")))
    times = {}
    for row in text.splitlines():
        name, count, trial, action, ns, slices = row.split("\t")
        identity = (name, int(count), int(trial), action)
        if identity not in expected or int(ns) < 0 or int(slices) * 256 != int(count):
            raise ValueError(f"invalid or duplicate sample: {row}")
        expected.remove(identity)
        times.setdefault(f"{name}-{count}-{action}", []).append(int(ns))
    if expected:
        raise ValueError(f"{len(expected)} missing samples")
    result = {}
    for label, values in sorted(times.items()):
        values.sort()
        result[label] = dict(samples=len(values), median_ns=statistics.median(values),
                             p95_ns=values[(len(values)*95+99)//100-1], max_ns=values[-1])
    return result


def main():
    root = Path.cwd()
    if root != Path.home() / "parrot/lang/scheme":
        raise SystemExit("run from the designated remote workspace")
    sys.path.insert(0, str(root / "tools"))
    from run_update_regression import source_digests
    from host_sdk_consumer import configure_consumer
    from evidence_context import context

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--batch", required=True)
    parser.add_argument("--rounds", type=int, default=20, choices=range(1,129))
    args = parser.parse_args()
    if not args.batch or any(c not in "abcdefghijklmnopqrstuvwxyz0123456789-" for c in args.batch):
        parser.error("invalid batch")
    work = root / ".env/fill-latency" / args.batch
    out = root / "docs/evidence" / (args.batch + ".json")
    if out.exists() or work.exists():
        parser.error("batch already exists")
    before = source_digests()
    probe = Path(__file__).parent / "probes/mutable_fill_latency.rs"
    (work / "src").mkdir(parents=True)
    (work / "src/main.rs").write_bytes(probe.read_bytes())
    (work / "Cargo.toml").write_text(
        '[package]\nname="fill-latency"\nversion="0.0.0"\nedition="2024"\n'
        '[workspace]\n[dependencies]\nparrot-scheme-rust={path="'
        + str(root / "crates/scheme") + '"}\n')
    configure_consumer(root, work)
    binary = work / "target/release/fill-latency"
    commands = [["cargo","generate-lockfile","--offline"],
                ["cargo","build","--offline","--locked","--release"],
                [str(binary),str(args.rounds)]]
    steps = []
    for cmd in commands:
        proc = subprocess.run(cmd, cwd=work, timeout=600, capture_output=True, text=True,
                              env=dict(os.environ, CARGO_TARGET_DIR=str(work / "target")))
        steps.append(dict(command=cmd, exit_code=proc.returncode, stdout=proc.stdout, stderr=proc.stderr))
        if proc.returncode:
            print(proc.stderr[-1800:],file=sys.stderr)
            break
    success = len(steps)==3 and all(s["exit_code"]==0 for s in steps)
    result = summarize(steps[-1]["stdout"], args.rounds) if success else {}
    unchanged = before == source_digests() and sha(probe) == sha(work / "src/main.rs")
    data = dict(success=success and unchanged, source_unchanged=unchanged, source_digests=before,
                summary=result, tests=sum(x["samples"] for x in result.values()),
                rounds=args.rounds, probe_sha256=sha(probe), driver_sha256=sha(Path(__file__)),
                binary_sha256=sha(binary) if binary.exists() else None, execution=context(), steps=steps)
    with out.open("x") as stream:
        json.dump(data,stream,indent=2)
    print(data["success"], data["tests"], sha(out))
    return 0 if data["success"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
