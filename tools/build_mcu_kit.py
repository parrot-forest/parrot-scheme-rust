"""从同一版源码的三份 Cortex-M7 固件报告生成离线包，解包后逐项重放。"""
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
import tempfile

from evidence_context import context
from public_build_inputs import assert_public_binary, read_public_report, write_public_report
from run_mcu_emulation import BASE_CASES, EXPECTED, emulation_timeout, sha
from run_update_regression import matches_reference_sources, source_digests
from current_jvm import current_corpus_identity

ROOT = Path.cwd().resolve()
MODES = ("base", "oom", "full")


def read(path):
    return json.loads(path.read_bytes())


def require(condition, message):
    if not condition:
        raise ValueError(message)


def shared_case_ids(reference, fixed):
    require(reference["failed"] == 0 and reference["unchanged_during_verification"]
            and matches_reference_sources(reference, fixed), "共享语料的源码与候选不符")
    ids = [c["id"] for c in reference["cases"]]
    require(len(ids) == len(set(ids)) == reference["total"] == reference["passed"] > 0
            and all(c["passed"] and c["java"] == c["rust"] for c in reference["cases"]),
            "共享程序清单或逐项结果不完整")
    return ids


def validate_mode(mode, data, shared_ids, reference_sha):
    require(data["base_profile_enabled"] == (mode == "base")
            and data["oom_fail_stop_enabled"] == (mode == "oom")
            and data["internal_heap_enabled"] == (mode != "base"), f"{mode} 固件配置不符")
    cases = BASE_CASES if mode == "base" else ["allocator-oom-fail-stop"] if mode == "oom" else EXPECTED
    shared = shared_ids if mode == "full" else []
    require(data["cases"] == [{"name": name, "passed": True} for name in cases], f"{mode} 固件用例不符")
    require(data["reference_sha256"] == (reference_sha if mode == "full" else None)
            and data["shared_cases"] == [{"id": name, "passed": True} for name in shared]
            and data["tests"] == data["passed"] == len(cases) + len(shared), f"{mode} 共享语料不符")


def make_archive(directory, output):
    with output.open("xb") as dest, gzip.GzipFile(filename="", mode="wb", fileobj=dest, mtime=0) as gz:
        with tarfile.open(fileobj=gz, mode="w") as tar:
            for path in sorted(directory.rglob("*")):
                if path.is_file():
                    entry = tarfile.TarInfo(str(path.relative_to(directory)))
                    entry.size = path.stat().st_size
                    entry.mode = 0o644
                    with path.open("rb") as stream:
                        tar.addfile(entry, stream)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--batch", required=True, help="同组报告的前缀")
    parser.add_argument("--reference", required=True, type=Path)
    parser.add_argument("--emulator", required=True, type=Path)
    parser.add_argument("--base-report", type=Path, help="另行重放的同源基础固件报告")
    parser.add_argument("--oom-report", type=Path, help="另行重放的同源 OOM 报告")
    parser.add_argument("--full-report", type=Path, help="另行重放的同源完整固件报告")
    args = parser.parse_args()
    if Path.cwd() != ROOT or ROOT != (Path.home() / 'parrot/lang/scheme') or not re.fullmatch("[a-z0-9-]+", args.batch):
        parser.error("需要在指定远端使用有效批次名")
    args.reference.resolve().relative_to(ROOT/"docs/progress/evidence")
    args.emulator.resolve().relative_to(ROOT/".env/mcu-emulator")
    tag = args.batch + "-cortex-m7-qemu"
    raw_dir = ROOT/"docs/evidence"
    output = raw_dir/(tag+".json")
    archive = ROOT/"dist"/("parrot-scheme-"+tag+".tar.gz")
    require(not output.exists() and not archive.exists(), "交付批次已存在")
    fixed = source_digests()
    reference_bytes = args.reference.read_bytes()
    reference = json.loads(reference_bytes)
    identity = current_corpus_identity(reference)
    receipt = read(args.reference.with_name("report.json"))
    reference_sha = hashlib.sha256(reference_bytes).hexdigest()
    require(receipt["passed"] and receipt["source_sha256"] == reference_sha, "共享语料裁定不符")
    ids = shared_case_ids(reference, fixed)
    emulator = read(args.emulator)
    require(emulator["success"] and sha(ROOT/emulator["binary"]) == emulator["binary_sha256"], "QEMU 摘要不符")
    for lib in emulator["libraries"]:
        require(sha(args.emulator.parent/"runtime"/lib["name"]) == lib["sha256"], "QEMU 运行库摘要不符")
    license_file = raw_dir/(args.batch+"-mcu-license.json")
    license_report = read(license_file)
    materials = (ROOT/license_report["output_directory"]).resolve()
    materials.relative_to(ROOT/"docs/licenses")
    require(license_report["manifest"] == "examples/mcu-qemu/Cargo.toml" and license_report["success"]
            and license_report["source_unchanged"] and license_report["source_digests"] == fixed
            and not license_report["issues"] and license_report["package_count"] == license_report["packages_with_notices"] > 0,
            "MCU 许可报告不符")
    require({str(p.relative_to(ROOT)):sha(p) for p in materials.rglob("*") if p.is_file()} == license_report["artifacts"]
            and all(sha(ROOT/k) == v for k,v in license_report["input_digests"].items()), "MCU 许可材料已改变")
    firmware = {str(p.relative_to(ROOT)):sha(p) for p in (ROOT/"examples/mcu-qemu").rglob("*") if p.is_file()}
    with tempfile.TemporaryDirectory(dir=ROOT/".env", prefix=tag+"-") as tmp:
        work = Path(tmp)
        kit = work/"kit"
        reports = kit/"reports"
        reports.mkdir(parents=True)
        shutil.copytree(materials, kit/"licenses")
        write_public_report(license_file, reports/"licenses.json", ROOT)
        mode_reports = {}
        for mode in MODES:
            path = raw_dir/(args.batch+"-mcu-"+mode+".json")
            selected = {"base": args.base_report, "full": args.full_report, "oom": args.oom_report}[mode]
            if selected:
                path = selected.resolve(strict=True)
                path.relative_to(raw_dir)
            data = read(path)
            mode_reports[mode] = path
            require(data["success"] and data["source_unchanged"] and data["source_digests"] == fixed
                    and data["firmware_sources"] == firmware and data["emulator_manifest_sha256"] == sha(args.emulator),
                    f"{mode} 固件不是当前候选")
            validate_mode(mode, data, ids, reference_sha)
            elf = ROOT/data["artifact"]["path"]
            elf.resolve().relative_to(ROOT/".env/mcu-artifacts")
            require(data["artifact"]["arm32_elf"] and sha(elf) == data["artifact"]["sha256"], f"{mode} ELF 不符")
            assert_public_binary(elf, ROOT)
            shutil.copyfile(elf, kit/(mode+".elf"))
            write_public_report(path, reports/(mode+".json"), ROOT)
        (kit/"使用说明.md").write_text(
            "# Cortex-M7 离线仿真固件\n\n模型为 MPS2 AN500。解包后运行 `sha256sum -c SHA256SUMS`，再运行\n\n"
            "```sh\nqemu-system-arm -M mps2-an500 -cpu cortex-m7 -display none -serial none -monitor none "
            "-semihosting-config enable=on,target=native -kernel full.elf\n```\n\n"
            f"完整固件运行 {len(ids)} 个共享程序，预期退出 0。用 base.elf 验证基础库，预期退出 0。"
            "用 oom.elf 注入分配失败，预期打印终止诊断并退出 1。各配置的内存与栈观测见 reports/。\n")
        sums = "".join(sha(p)+"  "+str(p.relative_to(kit))+"\n" for p in sorted(kit.rglob("*")) if p.is_file())
        (kit/"SHA256SUMS").write_text(sums)
        packed = work/"kit.tar.gz"
        make_archive(kit, packed)
        unpacked = work/"replay"
        with tarfile.open(packed) as tar:
            tar.extractall(unpacked, filter="data")
        subprocess.run(["sha256sum","--quiet","-c","SHA256SUMS"], cwd=unpacked, check=True)
        read_public_report(license_file, unpacked/"reports/licenses.json", ROOT)
        results = {}
        for mode in MODES:
            data = read_public_report(mode_reports[mode], unpacked/"reports"/(mode+".json"), ROOT)
            command = emulator["prefix"]+["-M","mps2-an500","-cpu","cortex-m7","-display","none","-serial",
                "none","-monitor","none","-semihosting-config","enable=on,target=native","-kernel",str(unpacked/(mode+".elf"))]
            replay = subprocess.run(command, env=dict(os.environ, **emulator["environment"]), text=True,
                                    capture_output=True, timeout=emulation_timeout(data['shared_cases']))
            prior = data["steps"][1]
            require(replay.returncode == prior["exit_code"] == int(mode=="oom") and replay.stdout == prior["stdout"]
                    and replay.stderr == prior["stderr"], f"{mode} 解包重放输出或退出码改变")
            results[mode] = dict(exit_code=replay.returncode, elf_sha256=sha(unpacked/(mode+".elf")), checks=data["tests"])
        require(source_digests() == fixed and sha(args.reference) == reference_sha
                and read(args.reference.with_name("report.json")) == receipt, "重放期间语言源码或共享差分来源改变")
        require(identity == current_corpus_identity(reference), "制包期间 JVM 基线改变")
        result = dict(success=True, tests=len(results), results=results, source_unchanged=True, source_digests=fixed,
                      corpus_reference=identity,
                      archive=str(archive.relative_to(ROOT)), archive_sha256=sha(packed), physical_board=False,
                      reference_sha256=reference_sha, emulator_sha256=emulator["binary_sha256"], execution=context())
        os.link(packed, archive)
        with output.open("x") as out:
            json.dump(result, out, ensure_ascii=False, indent=2)


if __name__ == "__main__":
    main()
