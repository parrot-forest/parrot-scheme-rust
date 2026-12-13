#!/usr/bin/env bash
# 在指定 Linux 构建环境，从已核验的语言源码和许可批次生成离线源码包。
set -euo pipefail
root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
if [[ "$root" != "$HOME/parrot/lang/scheme" || $# != 2 ]]; then
    echo '用法：在指定远端运行 bash tools/build_source_sdk.sh <许可批次的 raw.json> <输出 tar.gz>' >&2
    exit 2
fi
cd "$root"
receipt=$(realpath -- "$1")
output=$(realpath -m -- "$2")
[[ ! -e "$output" && ! -L "$output" ]]
materials=$(PYTHONPATH=tools python3 -c '
import hashlib,json,sys
from pathlib import Path
from run_release_install_review import license_materials
from run_update_regression import source_digests
p=Path(sys.argv[1])
record=json.loads((p.parent/"report.json").read_bytes())
assert record["passed"] and hashlib.sha256(p.read_bytes()).hexdigest()==record["source_sha256"]
print(license_materials(p, source_digests())[0])' "$receipt")
scratch=$(mktemp -d "$root/.env/language-sdk.XXXXXXXX")
archive=$(mktemp "$(dirname -- "$output")/.language-sdk.XXXXXXXX")
trap 'rm -rf -- "$scratch"; rm -f -- "$archive"' EXIT
kit="$scratch/parrot-scheme-sdk"
mkdir -p "$kit/.cargo" "$kit/examples"
cp -a -- Cargo.toml Cargo.lock rust-toolchain.toml rustfmt.toml crates LICENSE-MIT LICENSE-APACHE LICENSE-BOOST NOTICE "$kit/"
cp -a -- third_party "$kit/"
mkdir -p "$kit/patches"
cp -a -- patches/numeric "$kit/patches/"
cp -- .cargo/scheme-dependencies.toml "$kit/.cargo/"
cp -- docs/SOURCE-SDK.md "$kit/README.md"
cp -- tools/rebuild_sdk.py "$kit/rebuild.py"
cp -- examples/*.ss examples/*.scm examples/check.py "$kit/examples/"
cp -a -- examples/{libraries,small,medium,large} "$kit/examples/"
python3 -B tools/sdk_language_manual.py "$kit"
cp -a -- "$materials" "$kit/licenses"
cargo metadata --offline --locked --format-version 1 | python3 -c '
import json, sys
from pathlib import Path
root = Path.cwd()
registry_roots = {Path(p["manifest_path"]).parent.parent.relative_to(root).as_posix()
                  for p in json.load(sys.stdin)["packages"] if p["source"] is not None}
if len(registry_roots) != 1:
    raise SystemExit("需要为每个不同的依赖来源分别提供可重现路径映射")
Path(sys.argv[1]).write_text(json.dumps({"registry_root": registry_roots.pop()}, indent=2) + "\n")
' "$kit/build-paths.json"
cargo vendor --locked --offline --versioned-dirs "$kit/vendor" > "$scratch/vendor-config.toml"
# cargo vendor 给出的绝对目录属于构建机，归档应能整体搬迁。
sed "s|^directory = .*|directory = \"vendor\"|" "$scratch/vendor-config.toml" > "$kit/.cargo/config.toml"
cat .cargo/scheme-dependencies.toml >> "$kit/.cargo/config.toml"
PYTHONPATH=tools python3 -c '
import hashlib,json,sys
from pathlib import Path
from run_update_regression import source_digests
doc=json.loads(Path(sys.argv[1]).read_bytes())
kit=Path(sys.argv[2])
actual=source_digests(kit)
assert actual==doc["source_digests"]==source_digests(), "源码与验收批次不符"
assert not any(p.is_symlink() for p in kit.rglob("*")), "归档中含符号链接"
assert not any(p.name.startswith("._") or p.name == ".DS_Store" for p in kit.rglob("*")), "归档中含宿主元数据"' "$receipt" "$kit"
python3 -c '
import hashlib,json,sys
from pathlib import Path
kit=Path(sys.argv[1])
hashes={p.relative_to(kit).as_posix():hashlib.sha256(p.read_bytes()).hexdigest()
        for p in sorted(kit.rglob("*")) if p.is_file()}
(kit/"inputs.sha256.json").write_text(json.dumps(hashes,sort_keys=True,indent=2)+"\n")
' "$kit"
tar --sort=name --format=gnu --mtime=@0 --owner=0 --group=0 --numeric-owner --mode='u+rwX,go+rX,go-w' \
    -C "$scratch" -cf - parrot-scheme-sdk | gzip -n > "$archive"
chmod 644 "$archive"
ln -- "$archive" "$output"
sha256sum -- "$output"
