"""在隔离副本中逐笔拒绝 syntax-case 与 syntax-rules 名字存储申请。"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess

from host_sdk_consumer import configure_consumer, resolved_manifests
from run_update_regression import source_digests


MARKERS = """
#[doc(hidden)]
pub mod page_probe {
    use core::sync::atomic::{AtomicUsize, Ordering};
    pub static TARGET: AtomicUsize = AtomicUsize::new(0);
    pub static SITE: AtomicUsize = AtomicUsize::new(0);
    pub fn at<T>(site: usize, f: impl FnOnce() -> T) -> T {
        let prev = SITE.swap(site, Ordering::Relaxed);
        let result = f();
        SITE.store(prev, Ordering::Relaxed);
        result
    }
}
"""


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def edit_once(path, old, new, count=1):
    text = path.read_text()
    if text.count(old) != count:
        raise ValueError(f"标记位置变化 {path.name} {old}")
    path.write_text(text.replace(old, new))


def instrument(tree):
    src = tree / "crates/scheme/src"
    with (src / "lib.rs").open("a") as lib:
        lib.write(MARKERS)
    rules = src / "compiler/syntax_rules.rs"
    for site, expr in enumerate([
        "captures.insert_owned(name, Capture::One(input))",
        "repeated.insert_owned(name, Vec::new())",
        "captures.insert_owned(name, Capture::Many(items))",
    ], 10):
        edit_once(rules, expr + "?", f"crate::page_probe::at({site}, || {expr})?")
    edit_once(rules, "crate::syntax::identifier_text(name)?",
              "crate::page_probe::at(13, || crate::syntax::identifier_text(name))?", 7)
    edit_once(src / "name_table.rs", "self.try_set_with_hint(key, binding, 0, diagnostic)",
              """let site = match diagnostic {
                "Cannot allocate syntax-case pattern dimensions" => 1,
                "Cannot allocate syntax-case literal table" => 2,
                "Cannot allocate syntax-rules pattern dimensions" => 4,
                "Cannot allocate syntax-rules literal table" => 5,
                "Cannot allocate syntax-rules definition" => 6,
                "Cannot allocate syntax-rules definition reference" => 7,
                "Cannot allocate syntax-rules introduction context" => 8,
                "Cannot allocate syntax-rules introduction" => 9,
                _ => 0,
              };
              crate::page_probe::at(site, || self.try_set_with_hint(key, binding, 0, diagnostic))""")
    edit_once(src / "compiler/syntax_case.rs", "crate::syntax::identifier_text(name)?",
              "crate::page_probe::at(3, || crate::syntax::identifier_text(name))?", 4)


def exercise(tree, work, default):
    src = work / "src"
    src.mkdir(parents=True)
    expected = configure_consumer(tree, work)
    path = json.dumps(str(expected["parrot-scheme-rust"].parent))
    (work / "Cargo.toml").write_text(
        '[workspace]\n[package]\nname="tables-oom"\nversion="0.0.0"\nedition="2024"\n'
        f'[dependencies]\nparrot-scheme-rust={{path={path},default-features={json.dumps(default)}}}\n')
    probe = Path(__file__).resolve().parent / "probes/syntax_case_tables.rs"
    fixture = tree / "crates/scheme/tests/fixtures/heap_allocation_probe.rs"
    shutil.copyfile(probe, src / "main.rs")
    shutil.copyfile(fixture, src / fixture.name)
    edit_once(src / fixture.name, "if !ACTIVE.load(Ordering::Relaxed) {",
              """if page_probe::TARGET.load(Ordering::Relaxed) == 0 ||
                page_probe::SITE.load(Ordering::Relaxed) != page_probe::TARGET.load(Ordering::Relaxed) ||
                !ACTIVE.load(Ordering::Relaxed) {""")
    env = dict(os.environ, CARGO_TARGET_DIR=str(work / "target"))

    def cargo(*args):
        return subprocess.check_output(["cargo", *args], cwd=work, env=env, timeout=900)

    cargo("generate-lockfile", "--offline")
    metadata = json.loads(cargo("metadata", "--locked", "--offline", "--format-version", "1"))
    resolved_manifests(metadata, expected)
    cargo("build", "--release", "--locked", "--offline")
    exe = work / "target/release/tables-oom"
    log = work / "result.log"
    with log.open("xb") as output:
        subprocess.run([exe], cwd=work, stdout=output, timeout=600, check=True)
    rows = {}
    for line in log.read_text().splitlines():
        match = re.fullmatch(r"(\w+) calls=(\d+) refusals=(\d+) gc=ok retry=ok", line)
        if not match or match[1] in rows or int(match[2]) < 1 or int(match[3]) != 2 * int(match[2]):
            raise ValueError(line)
        rows[match[1]] = int(match[3])
    if set(rows) != {"dimensions", "literals", "keys", "rule_dimensions", "rule_literals",
                     "definitions", "references", "contexts", "introduced", "single_capture",
                     "repeated_table", "many_capture", "rule_keys"}:
        raise ValueError("缺少入口")
    print(work.name, rows, flush=True)
    return dict(refusals=rows, binary=digest(exe), probe=digest(probe),
                fixture=digest(fixture), instrumented_fixture=digest(src / fixture.name),
                log=digest(log))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--candidate", type=Path, required=True)
    parser.add_argument("--work", type=Path, required=True)
    args = parser.parse_args()
    root = args.candidate.resolve(strict=True)
    work = args.work.resolve()
    work.mkdir()
    source = source_digests(root)
    tree = work / "copy"
    shutil.copytree(root, tree, ignore=shutil.ignore_patterns("target", ".env", ".git", ".runtime", "docs"))
    if source_digests(tree) != source:
        raise ValueError("隔离副本不完整")
    instrument(tree)
    modified = source_digests(tree)
    profiles = {p: exercise(tree, work / p, p == "std") for p in ("std", "nostd")}
    if source_digests(root) != source or source_digests(tree) != modified:
        raise ValueError("输入变化")
    count = sum(sum(row["refusals"].values()) for row in profiles.values())
    with (work / "report.json").open("x") as output:
        json.dump(dict(passed=True, checks=count, profiles=profiles, source_digests=source,
                       instrumented={k: h for k, h in modified.items() if source[k] != h},
                       verified_task_ids=[], tool=digest(Path(__file__))), output, indent=2)


if __name__ == "__main__":
    main()
