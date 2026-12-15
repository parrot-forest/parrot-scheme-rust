"""离线检查 Linux 长路径转换对分配拒绝的处理。"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import resource
import shutil
import subprocess
import sys
import tempfile

from host_sdk_consumer import configure_consumer, resolved_manifests
from run_update_regression import source_digests


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def probe(candidate, work, probes, name, expected):
    root = work / name
    (root / "src").mkdir(parents=True)
    shutil.copyfile(probes / f"{name}.rs", root / "src/main.rs")
    fixture = "heap_allocation_probe.rs"
    shutil.copyfile(candidate / "crates/scheme/tests/fixtures" / fixture, root / "src" / fixture)
    manifest = configure_consumer(candidate, root)
    dependency = json.dumps(str(manifest["parrot-scheme-rust"].parent))
    (root / "Cargo.toml").write_text(
        f'[workspace]\n[package]\nname="{name}"\nversion="0.0.0"\nedition="2024"\n'
        f'[dependencies]\nparrot-scheme-rust={{path={dependency}}}\n')
    target = root / "target"
    env = dict(os.environ, CARGO_TARGET_DIR=str(target))

    def cargo(*args):
        return subprocess.run(["cargo", *args], cwd=root, env=env, check=True,
                              stdout=subprocess.PIPE, timeout=900).stdout

    cargo("generate-lockfile", "--offline")
    metadata = json.loads(cargo("metadata", "--offline", "--locked", "--format-version", "1"))
    resolved_manifests(metadata, manifest)
    cargo("build", "--release", "--locked", "--offline")
    exe = target / "release" / name
    rows = []
    for length in (82, 637, 645, 1414, 3523):
        with tempfile.TemporaryDirectory(dir=work) as tmp:
            path = Path(tmp)
            remaining = length - len(os.fsencode(path))
            if remaining < 2:
                raise ValueError("临时目录前缀过长，请使用短的工作目录")
            while remaining:
                part = min(110, remaining - 1)
                if remaining - part == 2:
                    part -= 1
                path /= "p" * part
                remaining -= part + 1
            path.mkdir(parents=True)
            if len(os.fsencode(path)) != length:
                raise ValueError("未到达指定路径长度")
            result = subprocess.run([exe], cwd=root, env=dict(env, TMPDIR=str(path)),
                                    capture_output=True, timeout=120)
            lines = result.stdout.decode().splitlines()
            if result.returncode or lines != expected or result.stderr:
                raise ValueError((name, length, result.returncode, lines, result.stderr[-300:]))
            rows.append(dict(length=length, output=lines, exit_code=result.returncode))
    return dict(probe=digest(root / "src/main.rs"), binary=digest(exe),
                fixture=digest(root / "src" / fixture), runs=rows)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--candidate", type=Path, required=True)
    parser.add_argument("--probes", type=Path, default=Path("tools/probes"))
    parser.add_argument("--work", type=Path, required=True)
    args = parser.parse_args()
    if sys.platform != "linux":
        parser.error("仅用于 Linux")
    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
    candidate = args.candidate.resolve(strict=True)
    initial = source_digests(candidate)
    work = args.work.resolve()
    work.mkdir(parents=True)
    checks = {
        "path_operation": [
            "CALL %file-open steps=5 allocations=6",
            "CALL %file-open denials=12 preserved=true resume=ok",
            "CALL file-exists? steps=1 allocations=3",
            "CALL file-exists? denials=6 preserved=true resume=ok",
            "CALL delete-file steps=1 allocations=3",
            "CALL delete-file denials=6 preserved=true resume=ok",
        ],
        "os_diagnostic": [
            "exists=false allocations=3 refusals=6 typed_diagnostics=4",
            "exists=true allocations=3 refusals=6 typed_diagnostics=4",
        ],
    }
    results = {key: probe(candidate, work, args.probes, key, expected)
               for key, expected in checks.items()}
    if source_digests(candidate) != initial:
        raise ValueError("候选来源变化")
    report = dict(passed=True, checks=180, results=results, source_digests=initial,
                  tool=digest(Path(__file__)), verified_task_ids=[])
    with (work / "report.json").open("x") as stream:
        json.dump(report, stream, indent=2)
    print("两份独立探针、五种路径长度和 180 次拒绝通过")


if __name__ == "__main__":
    main()
