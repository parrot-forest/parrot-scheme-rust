"""从同候选 ARM 仿真原件打包离线板测套件，并重新执行解包后的入口。"""
import argparse
import gzip
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tarfile

from evidence_context import context
from public_build_inputs import assert_public_binary, public_projection, target_rustflags
from current_jvm import current_corpus_identity
from run_release_install_review import license_materials
from run_update_regression import matches_reference_sources, source_digests


ROOT = Path.cwd().resolve()


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def expected_protocol(observation):
    def encoded(value):
        return value.encode("utf-8").hex()
    lines = ["O\t" + encoded(observation["output"])]
    lines.extend("V\t" + encoded(text) for text in observation["values"])
    if observation["error"] is not None:
        lines.append("E\t" + observation["error"])
    else:
        status = observation["exit_status"]
        lines.append("S\t" + ("none" if status is None else str(status)))
    return "\n".join(lines) + "\n"


def arm_binaries(root, arm, emulator):
    probe_record, = arm["products"]
    def checked(record, name):
        path = (root / record["path"]).resolve(strict=True)
        path.relative_to(root / ".env")
        if (path.name != name or not record["arm64_elf"] or path.stat().st_size != record["bytes"]
                or sha(path) != record["sha256"]):
            raise ValueError(f"ARM 产物与仿真记录不符：{name}")
        return path

    probe = checked(probe_record, "scheme-probe")
    version = arm.get("schema_version", 1)
    if version == 1 and "cli_product" not in arm:
        return probe, probe.with_name("parrot-scheme-rust"), "制包时与独立构建比对"
    if version != 2 or not arm.get("cli_product"):
        raise ValueError("ARM 仿真报告缺少当前格式的 CLI 记录")
    record = arm["cli_product"]
    cli = checked(record, "parrot-scheme-rust")
    index = record["smoke_step"]
    if type(index) is not int or not 0 <= index < len(arm["steps"]):
        raise ValueError("CLI 启动检查步骤不存在")
    step = arm["steps"][index]
    if (step["command"] != [str(emulator), "-cpu", arm["cpu"], str(cli), "-e", "(+ 40 2)"]
            or step["exit_code"] != 0 or step["stdout"] != "42\n" or step["stderr"]):
        raise ValueError("CLI 启动记录与固定产物不符")
    return probe, cli, "仿真期间固定摘要并执行"


def matching_cases(arm_rows, ref_rows):
    observed = {row["id"]: row for row in arm_rows}
    ids = {row["id"] for row in ref_rows}
    return (len(observed) == len(arm_rows) == len(ref_rows) == len(ids) and ids == observed.keys()
            and all(row["passed"] and observed[row["id"]]["passed"]
                    and row["java"] == row["rust"] == observed[row["id"]]["arm"]
                    == observed[row["id"]]["expected_java"] for row in ref_rows))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--batch", required=True)
    parser.add_argument("--arm", type=Path, required=True)
    parser.add_argument("--reference", type=Path, required=True)
    parser.add_argument("--licenses", type=Path, required=True)
    args = parser.parse_args()
    if Path.cwd() != ROOT or ROOT != (Path.home() / 'parrot/lang/scheme') or not re.fullmatch("[a-z0-9-]+", args.batch):
        parser.error("需要指定远端和有效的批次编号")
    report_file = ROOT/"docs/evidence"/(args.batch+".json")
    archive = ROOT/"dist"/("parrot-scheme-"+args.batch+".tar.gz")
    if report_file.exists() or archive.exists():
        parser.error("批次已存在")
    fixed = source_digests()
    arm_bytes, ref_bytes = args.arm.read_bytes(), args.reference.read_bytes()
    arm, ref = json.loads(arm_bytes), json.loads(ref_bytes)
    identity = current_corpus_identity(ref)
    arm_sha, ref_sha = hashlib.sha256(arm_bytes).hexdigest(), hashlib.sha256(ref_bytes).hexdigest()
    if not (arm["success"] and arm["source_unchanged"] and arm["source_digests"] == fixed
            and ref_sha == arm["reference_sha256"] and ref["failed"] == 0 and ref["unchanged_during_verification"]
            and matches_reference_sources(ref, fixed) and ref["passed"] == ref["total"]
            and matching_cases(arm["cases"], ref["cases"])
            and len(arm["cases"]) == ref["total"] == len(ref["cases"]) > 0
            and len(arm["products"]) == 1 and arm["target"] == "aarch64-unknown-linux-musl"):
        raise ValueError("ARM 与 JVM 对照原件不属于同一通过候选")
    licenses, receipt = license_materials(args.licenses, fixed)
    work = ROOT/".env"/args.batch
    kit = work/"rk3576-language"
    work.mkdir()
    (kit/"bin").mkdir(parents=True)
    emulator = ROOT/".env/qemu/8.2.2-ubuntu1.18/usr/bin/qemu-aarch64-static"
    probe, cli, cli_origin = arm_binaries(ROOT, arm, emulator)
    sysroot = Path(subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip())
    linker = sysroot/"lib/rustlib/x86_64-unknown-linux-gnu/bin/rust-lld"
    if sha(linker) != arm["linker_sha256"]:
        raise ValueError("链接器与 ARM 验收批次不同")
    clean_target = work/"target-clean"
    command = ["cargo", "build", "--offline", "--locked", "--release", "--workspace", "--target", arm["target"]]
    flags = target_rustflags(ROOT, '-C linker-flavor=ld.lld -C link-self-contained=yes')
    if arm.get('rustflags') != flags:
        raise ValueError('ARM原件与发布构建的路径映射选项不一致')
    env = dict(os.environ, CARGO_TARGET_DIR=str(clean_target),
               CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER=str(linker),
               CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_RUSTFLAGS=flags)
    subprocess.run(command, cwd=ROOT, env=env, check=True)
    build = dict(command=command, linker_sha256=sha(linker), rustflags=flags, binaries={}, cli_origin=cli_origin)
    for name, original in (("parrot-scheme-rust", cli), ("scheme-probe", probe)):
        src = clean_target/arm["target"]/"release"/name
        digests = [sha(original), sha(src)]
        record = arm["products"][0] if name == "scheme-probe" else arm.get("cli_product")
        if digests[0] != digests[1] or (record is not None and digests[0] != record["sha256"]):
            raise ValueError(f"原始产物与独立构建不同: {name}")
        build["binaries"][name] = digests
        header = src.open("rb")
        with header:
            ident = header.read(20)
        if ident[:6] != b"\x7fELF\x02\x01" or int.from_bytes(ident[18:20], "little") != 183:
            raise ValueError("需要 AArch64 ELF64 小端可执行文件")
        packaged = kit/"bin"/name
        shutil.copyfile(src, packaged)
        if sha(packaged) != digests[1]:
            raise ValueError(f"写入套件的二进制摘要不符: {name}")
        packaged.chmod(0o755)
        assert_public_binary(packaged, ROOT)
    shutil.copytree(licenses, kit/"licenses")
    for member in ("accept.py", "README.md"):
        shutil.copyfile(ROOT/"tools/rk3576"/member, kit/member)
    cases = [dict(id=c["id"], program=c["program"], expected=expected_protocol(c["java"])) for c in ref["cases"]]
    (kit/"cases.json").write_text(json.dumps(cases, ensure_ascii=False))
    files = {str(p.relative_to(kit)):sha(p) for p in sorted(kit.rglob("*")) if p.is_file()}
    manifest = dict(candidate=args.batch, target=arm["target"], arm_sha256=arm_sha, corpus_reference=identity,
                    jvm_reference_sha256=ref_sha, license_sha256=receipt["sha256"],
                    files=files, case_count=len(cases), independent_build=build)
    (kit/"manifest.json").write_text(json.dumps(public_projection(manifest, ROOT), ensure_ascii=False, indent=2))
    packed = work/"kit.tar.gz"
    with packed.open("xb") as dest, gzip.GzipFile(filename="", fileobj=dest, mode="wb", mtime=0) as zipped:
        with tarfile.open(fileobj=zipped, mode="w") as tar:
            for path in sorted(kit.rglob("*")):
                if path.is_file():
                    entry = tarfile.TarInfo(str(path.relative_to(work)))
                    entry.size = path.stat().st_size
                    entry.mode = 0o755 if path.parent == kit/"bin" else 0o644
                    with path.open("rb") as stream:
                        tar.addfile(entry, stream)
    replay = work/"replay"
    with tarfile.open(packed) as tar:
        tar.extractall(replay, filter="data")
    if sha(emulator) != arm["emulator_sha256"]:
        raise ValueError("用于解包重放的 QEMU 与仿真报告不符")
    command = ["python3", str(replay/kit.name/"accept.py"), "--qemu", str(emulator),
               "--report", str(work/"observations.json")]
    result = subprocess.run(command, cwd=replay, capture_output=True, text=True)
    observations = json.loads((work/"observations.json").read_bytes())
    unchanged = (identity == current_corpus_identity(ref) and fixed == source_digests() and sha(args.arm) == arm_sha and sha(args.reference) == ref_sha
                 and sha(emulator) == arm["emulator_sha256"] and sha(linker) == arm["linker_sha256"]
                 and all(sha(replay/kit.name/p) == digest for p,digest in files.items()))
    success = (result.returncode == 0 and observations["success"] and observations["tests"] == len(cases)
               and observations["corpus_reference"] == identity and observations["jvm_reference_sha256"] == ref_sha
               and observations["passed_tests"] == observations["planned_tests"] == len(cases)
               and observations["failed_tests"] == observations["unexecuted_tests"] == 0
               and unchanged and observations["environment"] == "QEMU 用户态")
    if success:
        archive.hardlink_to(packed)
    report = dict(success=success, tests=observations["tests"], source_digests=fixed, source_unchanged=unchanged,
                  archive=str((archive if success else packed).relative_to(ROOT)), archive_sha256=sha(packed), manifest=manifest,
                  execution=context(), observations=observations, command=command, exit_code=result.returncode,
                  stdout=result.stdout, stderr=result.stderr, physical_board=False,
                  scope="从交付归档解压后离线运行 AArch64 CLI 和全量 JVM 对照语料，环境为 QEMU 用户态。")
    with report_file.open("x") as stream:
        json.dump(report, stream, ensure_ascii=False, indent=2)
    print(json.dumps({k:report[k] for k in ("success","tests","archive_sha256")}))
    return 0 if success else 1


if __name__ == "__main__":
    raise SystemExit(main())
