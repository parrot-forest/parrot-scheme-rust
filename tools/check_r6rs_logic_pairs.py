"""R6RS 逻辑形式与组合访问器，用独立预期补充共享差分。"""
import itertools


def cases():
    def case(name, expression, values):
        return dict(id=name, program="(import (rnrs)) " + expression,
                    expect=dict(output="", values=values, error=None, exit_status=None))

    def guarded(expr):
        return ("(guard (e ((assertion-violation? e) 'assertion) (else 'unexpected)) "
                + expr + ")")

    for op, identity, stop in (("and", "#t", "#f"), ("or", "#f", "42")):
        yield case(op + "/empty", f"({op})", [identity])
        yield case(op + "/skip-error", f"({op} {stop} (car #f))", [stop])
        yield case(op + "/take-error", guarded(f"({op} {identity} (car #f))"), ["assertion"])
        yield case(op + "/last-many", f"({op} {identity} (values 1 2 3))", ["1", "2", "3"])
        yield case(op + "/last-none", f"({op} {identity} (values))", [])
        yield case(op + "/single", f"({op} (values 3 4))", ["3", "4"])
        yield case(op + "/truth", f"({op} '() 9)", ["9" if op == "and" else "()"])
        yield case(op + "/effect", "(let ((n 0)) (list (begin "
                   f"({op} (begin (set! n (+ n 1)) {stop}) (set! n 99)) n)))", ["(1)"])
        yield case(op + "/tail", "(let loop ((i 5000)) (if (= i 0) i "
                   f"({op} {identity} (loop (- i 1)))))", ["0"])

    def pair_tree(depth, n=1):
        if not depth:
            return str(n)
        return f"({pair_tree(depth - 1, 2*n)} . {pair_tree(depth - 1, 2*n+1)})"

    for depth in (2, 3, 4):
        for path in itertools.product("ad", repeat=depth):
            name = "c" + "".join(path) + "r"
            target = 1
            for char in reversed(path):
                target = 2 * target + int(char == "d")
            yield case(name + "/value", f"({name} '{pair_tree(depth)})", [str(target)])
            for level in range(depth):
                yield case(name + f"/invalid-{level}",
                           guarded(f"({name} '{pair_tree(level)})"), ["assertion"])


def main():
    import argparse
    import json
    import os
    import tempfile
    from pathlib import Path

    from compat import ROOT, command, digest, parse_probe
    from run_update_regression import source_digests

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--differential", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    if ROOT != Path.home() / "parrot/lang/scheme":
        parser.error("仅允许在指定远端项目根运行")
    ref = json.loads(args.differential.read_bytes())
    oracle = ref["java_build"]
    build = ROOT / oracle["build_root"]
    classes = build / "classes"
    jars = sorted((build / "dependencies").glob("*.jar"))
    classpath = os.pathsep.join(map(str, [classes, *jars]))
    rust = Path(os.environ["CARGO_TARGET_DIR"]) / "release/scheme-probe"
    java = ROOT / ".env/jdk/bin/java"
    reference = digest(args.differential)
    deps = {p.name: digest(p) for p in jars}

    def verify():
        if not (ref["total"] == ref["passed"] and ref["parent_frozen_source_unchanged"]
                and ref["unchanged_during_verification"] and digest(args.differential) == reference
                and source_digests() == ref["source_digests"]
                and digest(rust) == ref["rust_probe_sha256"]
                and {p.name: digest(p) for p in jars} == deps
                and {str(p.relative_to(classes)): digest(p) for p in classes.rglob("*")
                     if p.is_file()} == oracle["classes"]):
            raise ValueError("差分基准或当前输入不一致")

    verify()
    results = []
    with tempfile.TemporaryDirectory(dir=ROOT / ".env") as tmp:
        program = Path(tmp) / "case.ss"
        for row in cases():
            program.write_text(row["program"], encoding="utf-8")
            row["java"] = parse_probe(command([java, "-cp", classpath, "JavaProbe", program]))
            row["rust"] = parse_probe(command([rust, program]))
            row["passed"] = row["expect"] == row["java"] == row["rust"]
            results.append(row)
    verify()
    passed = len(results) == len({row["id"] for row in results}) == 142 and all(
        row["passed"] for row in results)
    with args.output.open("x", encoding="utf-8") as out:
        json.dump(dict(passed=passed, checks=len(results), cases=results, complete_conformance=False,
                       source_digests=ref["source_digests"], jvm=ref["corpus_reference"],
                       differential_sha256=reference, dependency_digests=deps,
                       tool_sha256=digest(Path(__file__)), verified_task_ids=[]), out, indent=2)
    print(f"通过 {sum(row['passed'] for row in results)}/{len(results)}")
    return 0 if passed else 1


if __name__ == "__main__":
    raise SystemExit(main())
