"""核对同一保存点的四份交付归档，并生成可用 sha256sum -c 重验的清单。"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import tempfile

from run_update_regression import ROOT


PACKAGES = {
    "cli-archive": "linux-x86_64",
    "sdk": "sdk",
    "cortex-m7-qemu": "cortex-m7-qemu",
    "rk3576": "rk3576",
}


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def read(path):
    return json.loads(path.read_bytes())


def require(condition, message):
    if not condition:
        raise ValueError(message)


def collect(root, batch, checkpoint, *, sdk_attempt=1, sdk_batch=None,
            cli_batch=None, mcu_batch=None, rk3576_batch=None):
    require(re.fullmatch(r"[a-z0-9-]+", batch), "候选名称无效")
    origins = {"sdk": sdk_batch, "cli-archive": cli_batch,
               "cortex-m7-qemu": mcu_batch, "rk3576": rk3576_batch}
    for kind, origin in origins.items():
        if origin is not None:
            require(re.fullmatch(r"[a-z0-9-]+", origin), f"{kind} 候选名称无效")
    require(re.fullmatch(r"[0-9]{8}T[0-9]{6}Z-[0-9a-f]{8}", checkpoint), "保存点名称无效")
    require(type(sdk_attempt) is int and sdk_attempt >= 1, "SDK 验收轮次无效")
    saved = root / "docs/progress/checkpoints" / checkpoint / "manifest.json"
    saved_manifest = read(saved)
    entries = saved_manifest["evidence"]
    scope_name = "docs/progress/scope.json"
    scope_path = saved.parent / scope_name
    require(digest(scope_path) == saved_manifest["files"][scope_name], "保存点的范围摘要不符")
    expected_archive = read(scope_path).get("current_jvm_archive_sha256")
    rows = []
    sources = None
    jvm = None
    for kind, suffix in PACKAGES.items():
        attempt = f"-r{sdk_attempt:02d}" if kind == "sdk" and sdk_attempt > 1 else ""
        origin = origins[kind] if origins[kind] is not None else batch
        identity = f"{origin}-{kind}{attempt}"
        directory = Path("docs/progress/evidence") / identity
        receipt = root / directory / "report.json"
        matches = [row for row in entries if row["id"] == identity]
        require(len(matches) == 1, f"{identity} 缺少唯一的保存点记录")
        entry = matches[0]
        require(entry["passed"] is True and entry["report"] == str(directory / "report.json")
                and entry["report_sha256"] == digest(receipt), f"{identity} 收据与保存点不一致")
        index = read(receipt)
        raw = root / directory / "raw.json"
        require(index["passed"] is True and index["source_sha256"] == digest(raw), f"{identity} 原报告摘要不符")
        evidence = read(raw)
        require(evidence["success"] is True and evidence["source_unchanged"] is True,
                f"{identity} 验收未通过或输入改变")
        candidate = evidence["source_digests"]
        require(isinstance(candidate, dict) and candidate and (sources is None or candidate == sources),
                f"{identity} 来源与其他归档不同")
        sources = candidate
        if expected_archive is not None or any(value is not None for value in origins.values()):
            if kind == "sdk":
                reference = evidence.get("shared_examples", {})
            elif kind == "rk3576":
                reference = evidence.get("manifest", {}).get("corpus_reference", {})
            else:
                reference = evidence.get("corpus_reference", {})
            snapshot = (reference.get("revision", ""), reference.get("archive_sha256", ""))
            require(re.fullmatch(r"[0-9a-f]{40}", snapshot[0]) and re.fullmatch(r"[0-9a-f]{64}", snapshot[1])
                    and (expected_archive is None or snapshot[1] == expected_archive)
                    and (jvm is None or jvm == snapshot), f"{identity} 的 JVM 来源与保存点或其他归档不符")
            jvm = snapshot
        filename = f"parrot-scheme-{origin}-{suffix}{attempt}.tar.gz"
        relative = Path("dist") / filename
        archive = root / relative
        require(evidence["archive"] == str(relative) and not archive.is_symlink(), f"{identity} 归档路径不符")
        require(digest(archive) == evidence["archive_sha256"], f"{identity} 归档摘要不符")
        rows.append(f"{evidence['archive_sha256']}  {filename}\n")
    return "".join(rows).encode("ascii")


def publish(root, batch, checkpoint, *, sdk_attempt=1, sdk_batch=None,
            cli_batch=None, mcu_batch=None, rk3576_batch=None):
    payload = collect(root, batch, checkpoint, sdk_attempt=sdk_attempt, sdk_batch=sdk_batch,
                      cli_batch=cli_batch, mcu_batch=mcu_batch, rk3576_batch=rk3576_batch)
    directory = root / "dist"
    target = directory / f"parrot-scheme-{batch}-SHA256SUMS"
    with tempfile.NamedTemporaryFile(dir=directory) as pending:
        pending.write(payload)
        pending.flush()
        os.fchmod(pending.fileno(), 0o644)
        try:
            os.link(pending.name, target)
        except FileExistsError:
            require(not target.is_symlink() and target.read_bytes() == payload, "已有清单与本次核验结果不符")
    return target


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--batch", required=True)
    parser.add_argument("--checkpoint", required=True)
    parser.add_argument("--sdk-attempt", type=int, default=1, help="选择保存点中指定轮次的已验收 SDK")
    parser.add_argument("--sdk-batch", help="选择同一保存点中的 SDK 批次，核对四份归档的 Rust 源码和 JVM 快照")
    parser.add_argument("--cli-batch", help="选择同一保存点中的已验 CLI 原归档，不复制或重命名")
    parser.add_argument("--mcu-batch", help="选择同一保存点中的已验 Cortex-M7 批次")
    parser.add_argument("--rk3576-batch", help="选择同一保存点中的已验 RK3576 批次")
    args = parser.parse_args()
    print(publish(ROOT, args.batch, args.checkpoint, sdk_attempt=args.sdk_attempt, sdk_batch=args.sdk_batch,
                  cli_batch=args.cli_batch, mcu_batch=args.mcu_batch, rk3576_batch=args.rk3576_batch))
