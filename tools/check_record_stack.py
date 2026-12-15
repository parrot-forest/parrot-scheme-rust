"""离线复核记录构造和 VM 启动的 Linux 宿主栈边界。"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import resource
import signal
import shutil
import subprocess

from host_sdk_consumer import configure_consumer, resolved_manifests
from run_update_regression import source_digests


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def measure(exe, kb):
    run = subprocess.run([exe, str(kb)], capture_output=True, text=True, timeout=60)
    phases = [x for x in run.stderr.splitlines() if x in ("init", "start", "run", "recovery", "drop")]
    if run.returncode == 0:
        if exe.name == "record_phases":
            if phases != ["init", "start", "run", "recovery", "drop"]:
                raise ValueError("阶段不完整")
        elif run.stdout.strip() != "128 ok, 129 restricted, recovery 42":
            raise ValueError("记录构造或恢复结果不符")
    elif run.returncode != -signal.SIGABRT or "stack overflow" not in run.stderr:
        raise RuntimeError(run.stderr)
    return dict(kib=kb, exit_code=run.returncode, phases=phases)


def profile(source, work, default, optimize):
    work.mkdir()
    manifests = configure_consumer(source, work)
    binaries = work / "src/bin"
    binaries.mkdir(parents=True)
    inputs = {}
    for name in ("record_depth", "record_phases"):
        path = Path(__file__).resolve().parent / "probes" / (name + ".rs")
        shutil.copyfile(path, binaries / path.name)
        inputs[name] = sha(path)
    dep = json.dumps(str(manifests["parrot-scheme-rust"].parent))
    (work / "Cargo.toml").write_text(
        '[workspace]\n[package]\nname="stack-check"\nversion="0.0.0"\nedition="2024"\n'
        f'[dependencies]\nparrot-scheme-rust={{path={dep},default-features={json.dumps(default)}}}\n'
        f'[profile.release]\nopt-level={json.dumps(optimize)}\n')
    target = work / "target"
    env = dict(os.environ, CARGO_TARGET_DIR=str(target))

    def cargo(*args):
        return subprocess.check_output(["cargo", *args], cwd=work, env=env, timeout=900)

    cargo("generate-lockfile", "--offline")
    metadata = json.loads(cargo("metadata", "--locked", "--offline", "--format-version", "1"))
    resolved_manifests(metadata, manifests)
    cargo("build", "--locked", "--offline", "--release")
    results = {}
    for name in inputs:
        exe = target / "release" / name
        rows = [measure(exe, kb) for kb in (128, 96, 80, 72, 68, 64, 60, 56)]
        results[name] = dict(binary=sha(exe), rows=rows)
        print(work.name, name, [r["kib"] for r in rows if not r["exit_code"]], flush=True)
    return dict(std=default, optimize=optimize, inputs=inputs, results=results,
                lock=sha(work / "Cargo.lock"))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--candidate", type=Path, required=True)
    parser.add_argument("--work", type=Path, required=True)
    args = parser.parse_args()
    source = args.candidate.resolve(strict=True)
    work = args.work.resolve()
    work.mkdir()
    before = source_digests(source)
    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
    profiles = {}
    for optimize in (3, "s"):
        for default in (True, False):
            key = ("std" if default else "core") + "-" + str(optimize)
            profiles[key] = profile(source, work / key, default, optimize)
    unchanged = before == source_digests(source)
    passed = unchanged and all(
        row["exit_code"] == 0
        for p in profiles.values() for test in p["results"].values()
        for row in test["rows"] if row["kib"] >= 64)
    report = dict(source_digests=before, unchanged=unchanged, profiles=profiles, passed=passed,
                  rustc=subprocess.check_output(["rustc", "-Vv"], text=True), tool=sha(Path(__file__)))
    with (work / "report.json").open("x") as output:
        json.dump(report, output, indent=2)
    return 0 if passed else 1


if __name__ == "__main__":
    raise SystemExit(main())
