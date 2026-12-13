"""从解包的 SDK 使用空 Cargo 缓存离线构建，并记录可供复核的结果。"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess


def digest(path):
    h = hashlib.sha256()
    with path.open("rb") as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            h.update(block)
    return h.hexdigest()


def verify_inputs(kit, expected):
    actual = {}
    for path in kit.rglob("*"):
        if path.is_symlink():
            raise ValueError(f"SDK 中包含符号链接 {path}")
        if path.is_file() and path != kit / "inputs.sha256.json":
            actual[path.relative_to(kit).as_posix()] = digest(path)
    if actual != expected:
        differences = sorted(p for p in actual.keys() | expected.keys() if actual.get(p) != expected.get(p))
        raise ValueError("SDK 输入与清单不同 " + ", ".join(differences[:10]))


def rebuild(output, published_cli):
    kit = Path(__file__).resolve().parent
    output = output.resolve()
    if kit == output or kit in output.parents:
        raise ValueError("请使用 SDK 目录外的新目录保存构建结果")
    reference = digest(published_cli) if published_cli is not None else None
    output.mkdir()
    env = dict(os.environ, CARGO_HOME=str(output / "cargo-home"), CARGO_TARGET_DIR=str(output / "target"),
               CARGO_NET_OFFLINE="true", CARGO_INCREMENTAL="0", LC_ALL="C", TZ="UTC", SOURCE_DATE_EPOCH="0")
    (output / "cargo-home").mkdir()
    manifest = kit / "inputs.sha256.json"
    expected = json.loads(manifest.read_bytes())
    result = dict(success=False, inputs_sha256=digest(manifest), inputs=len(expected), steps=[])
    def run(name, command):
        log = output / (name + ".log")
        with log.open("xb") as stream:
            process = subprocess.run(command, cwd=kit, env=env, stdout=stream, stderr=subprocess.STDOUT)
        result["steps"].append(dict(name=name, command=command, exit_code=process.returncode,
                                    log=log.name, log_sha256=digest(log)))
        if process.returncode:
            raise RuntimeError(f"{name} 退出码为 {process.returncode}，详见 {log}")
    try:
        verify_inputs(kit, expected)
        registry_root = Path(json.loads((kit / "build-paths.json").read_bytes())["registry_root"])
        if registry_root.is_absolute() or ".." in registry_root.parts:
            raise ValueError("无效的归档依赖来源路径")
        logical_root = "/src/parrot-scheme-rust"
        flags = (env["CARGO_ENCODED_RUSTFLAGS"].split("\x1f") if env.get("CARGO_ENCODED_RUSTFLAGS")
                 else env.get("RUSTFLAGS", "").split())
        flags.extend([f"--remap-path-prefix={kit}={logical_root}",
                      f"--remap-path-prefix={kit / 'vendor'}={logical_root}/{registry_root.as_posix()}",
                      f"--remap-path-prefix={output / 'target'}=/build"])
        env["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(flags)
        run("rustc", ["rustc", "-vV"])
        run("cargo", ["cargo", "-V"])
        run("build", ["cargo", "build", "--offline", "--locked", "--release", "--workspace"])
        run("full-std", ["cargo", "test", "--offline", "--locked", "--workspace", "--no-fail-fast",
                         "--features", "parrot-scheme-rust/test-support"])
        run("full-nostd", ["cargo", "test", "--offline", "--locked", "-p", "parrot-scheme-rust",
                           "-p", "parrot-scheme-host-metadata", "--no-default-features", "--no-fail-fast",
                           "--features", "parrot-scheme-rust/test-support"])
        cli = output / "target/release" / ("parrot-scheme-rust.exe" if os.name == "nt" else "parrot-scheme-rust")
        run("tail-sum", [str(cli), "examples/tail-sum-display.ss"])
        if (output / "tail-sum.log").read_bytes() != b"Hello World\n5000050000\n":
            raise ValueError("尾递归示例输出与基线不同")
        result["cli_sha256"] = digest(cli)
        if published_cli is not None:
            if digest(published_cli) != reference:
                raise ValueError("用于比较的发布 CLI 在构建期间发生变化")
            result["published_cli_sha256"] = reference
            result["byte_identical"] = result["cli_sha256"] == reference
            if not result["byte_identical"]:
                raise ValueError("复建 CLI 与提供的发布 CLI 摘要不同，详见 rebuild.json")
        verify_inputs(kit, expected)
        if digest(manifest) != result["inputs_sha256"]:
            raise ValueError("复建期间 SDK 输入清单发生变化")
        result["success"] = True
    finally:
        (output / "rebuild.json").write_text(json.dumps(result, ensure_ascii=False, indent=2)+"\n", encoding="utf-8")
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="新的输出目录")
    parser.add_argument("--published-cli", type=Path, help="用于 SHA-256 比对的已发布可执行文件")
    args = parser.parse_args()
    result = rebuild(args.output, args.published_cli)
    print("复建与两种配置的测试通过。报告", args.output / "rebuild.json")
    if "byte_identical" in result:
        print("发布 CLI 的字节比对结果", "相同" if result["byte_identical"] else "不同")
