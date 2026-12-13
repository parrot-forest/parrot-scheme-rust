"""用当前 JVM 快照核对每个语言断言的输入、预期及 Rust 执行结果。"""
from collections import Counter
import hashlib
import json
from pathlib import Path
import re
import subprocess
import sys
import tempfile

from current_jvm import current_manifest, extract_current
from evidence_context import context
from migrate_java_tests import rust_string
from run_update_regression import source_digests

ROOT = Path(__file__).resolve().parents[1]
MANUAL = ROOT / "compat/current-java-manual.json"
GENERATED = ROOT / "crates/scheme/tests/java_language.rs"


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def require(condition, message):
    if not condition:
        raise ValueError(message)


def current_catalog(directory):
    source, manifest = extract_current(directory)
    jdk = ROOT / ".env/jdk/bin"
    subprocess.run([jdk / "javac", "-encoding", "UTF-8", "-d", directory,
                    ROOT / "tools/JavaTestCatalog.java"], check=True)
    raw = subprocess.check_output([jdk / "java", "-cp", directory, "JavaTestCatalog", source])
    return json.loads(raw), sha(raw), manifest


def samples(case):
    for i, example in enumerate(case.get("samples", [case]), 1):
        label = case["id"] + (f" [输入 {i}]" if "samples" in case else "")
        yield [label, example["program"], example["mode"], example["expected"]]


def generated_points(catalog):
    cases = {case["id"]: case for case in catalog["cases"]}
    tests = GENERATED.read_text()
    pattern = r"^#\[test\]\s+fn (java_(\d+)_\w+)\(\)\s*\{(.*?)^\}"
    points, numbers = {}, set()
    string = r'"(?:[^"\\]|\\.)*"'
    program = rf'(?:{string}|include_str!\("fixtures/[\w./-]+\.ss"\))'
    call = re.compile(rf"\s*check\(\s*({string})\s*,\s*({program})\s*,\s*({string})\s*,\s*({string})\s*,?\s*\);")
    for match in re.finditer(pattern, tests, re.M | re.S):
        name, number, body = match.groups()
        calls = []
        pos = 0
        while body[pos:].strip():
            step = call.match(body, pos)
            require(step, "生成用例含未知调用：" + name)
            row = list(step.groups())
            if row[1].startswith("include_str!"):
                fixture = (GENERATED.parent / row[1].removeprefix('include_str!("').removesuffix('")')).resolve(strict=True)
                fixture.relative_to(GENERATED.parent / "fixtures")
                row[1] = rust_string(fixture.read_text().removesuffix("\n"))
            calls.append(row)
            pos = step.end()
        require(calls, "生成用例为空：" + name)
        point = calls[0][0][1:-1].split(" [输入 ")[0]
        require(point in cases and point not in points, "生成断言已移除或重复：" + point)
        expected = [list(map(rust_string, row)) for row in samples(cases[point])]
        require(calls == expected, "Scheme 输入、期望值或观察方式已变更：" + point)
        slug = re.sub("[^a-z0-9]", "_", point.lower())
        require(name == f"java_{number}_{slug}" and int(number) not in numbers, "Rust 用例名称或编号不符：" + point)
        numbers.add(int(number))
        points[point] = name
    require(numbers == set(range(len(numbers))) and len(numbers) == len(re.findall(r"^fn java_\d+_", tests, re.M))
            and numbers, "生成测试编号不连续或函数漏读")
    return points


def workspace_results(receipt, sources):
    require(receipt["success"] and receipt["source_unchanged"] and receipt["source_digests"] == sources,
            "工作区测试的源码与当前候选不一致")
    command = receipt["command"]
    flags = ["--offline", "--locked", "--no-fail-fast", "--workspace"]
    accepted = [sorted(flags), sorted(flags + ["--features", "parrot-scheme-rust/test-support"])]
    require(command[:2] == ["cargo", "test"] and sorted(command[2:]) in accepted
            and receipt["exit_code"] == receipt["failed"] == receipt["ignored"] == receipt["filtered"] == 0,
            "需要无过滤的 std 工作区完整回归")
    log = receipt["log"]
    require(sha(log.encode()) == receipt["log_sha256"], "工作区日志摘要不符")
    passed = Counter(re.findall(r"^test (.+?) \.\.\. ok$", log, re.M))
    require(sum(passed.values()) == receipt["passed"] == receipt["tests"] and passed, "工作区结果计数不符")
    return passed


def run_workspace(sources):
    cmd = ["cargo", "test", "--offline", "--locked", "--no-fail-fast", "--workspace"]
    run = subprocess.run(cmd, cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    raw = run.stdout
    totals = re.findall(rb"^test result: \w+\. (\d+) passed; (\d+) failed; (\d+) ignored; \d+ measured; (\d+) filtered out;", raw, re.M)
    passed, failed, ignored, filtered = [sum(int(row[i]) for row in totals) for i in range(4)]
    return dict(command=cmd, exit_code=run.returncode, success=bool(totals) and run.returncode == 0,
                source_unchanged=sources == source_digests(), source_digests=sources, passed=passed,
                failed=failed, ignored=ignored, filtered=filtered, tests=passed+failed, log=raw.decode(), log_sha256=sha(raw))


def execute(output, workspace_report):
    manifest_path = current_manifest()
    start_manifest = sha(manifest_path.read_bytes())
    sources = source_digests()
    with tempfile.TemporaryDirectory(dir=ROOT / ".env") as directory:
        catalog, catalog_hash, manifest = current_catalog(directory)
    generated = generated_points(catalog)
    manual = json.loads(MANUAL.read_bytes())
    require(manual["java_files"] == {x["path"]: x["sha256"] for x in catalog["files"]},
            "JVM 测试文件已变化，请复核人工映射")
    methods = {m["id"]: m for m in catalog["methods"]}
    current = {a["id"]: a for m in methods.values() for a in m["assertions"]}
    mapped = {key: [value] for key, value in generated.items()}
    for group in manual["groups"]:
        for point in group["assertions"]:
            require(point in current and point not in mapped and group["rust_tests"], "人工断言缺失或重复：" + point)
            mapped[point] = group["rust_tests"]
    require(current.keys() == mapped.keys(), "当前 JVM 有未迁移断言：" + str(sorted(current.keys() - mapped.keys())[:20]))
    if workspace_report is None:
        # 先保存昂贵的全量结果；后续合同或探针失败也能用明确的同源收据复验。
        workspace_report = output.with_name(output.stem + "-workspace.json")
        require(not workspace_report.exists(), "工作区收据已存在，请显式使用 --workspace-report")
        receipt = run_workspace(sources)
        with workspace_report.open("x") as stream:
            json.dump(receipt, stream, ensure_ascii=False, indent=2)
            stream.write("\n")
    else:
        receipt = json.loads(workspace_report.read_bytes())
    passes = workspace_results(receipt, sources)
    stage_reports = {}
    extra = {}
    for label, script, prefix in [("contracts", "check_rust_contracts.py", "contract"), ("probes", "run_embedding_probes.py", "probe")]:
        path = output.with_name(output.stem + "-" + label + ".json")
        run = subprocess.run([sys.executable, str(ROOT / "tools" / script), "--report", str(path)], cwd=ROOT)
        require(run.returncode == 0, "专项未通过：" + script)
        info = json.loads(path.read_bytes())
        for record in info["cases"]:
            key = prefix + "::" + record["id"]
            require(key not in extra and record["passed"] is True, "专项失败或重复：" + key)
            extra[key] = True
        stage_reports[label] = {"path": str(path.relative_to(ROOT)), "sha256": sha(path.read_bytes())}
    cases = []
    for point in sorted(mapped):
        targets = mapped[point]
        ok = all(extra.get(name) or passes[name] == 1 for name in targets)
        cases.append(dict(id=point, rust_test=targets[0], rust_tests=targets, source=current[point]["source"],
                          operation=current[point]["operation"], line=current[point]["line"],
                          status="通过" if ok else "缺少唯一执行记录"))
    failed = [c["id"] for c in cases if c["status"] != "通过"]
    unchanged = sources == source_digests() and sha(current_manifest().read_bytes()) == start_manifest
    proof = dict(schema_version=2, command=receipt["command"], success=unchanged and not failed,
                 execution=context(), execution_complete=not failed, all_java_assertions_passed=unchanged and not failed,
                 source_digests=sources, source_unchanged=unchanged, tests=len(cases), methods=len(methods),
                 generated=len(generated), generated_input_samples=sum(len(list(samples(c))) for c in catalog["cases"] if c["id"] in generated),
                 manual_migrated=len(cases)-len(generated), passed=len(cases)-len(failed), failed=len(failed),
                 unported=failed, cases=cases, archive_sha256=manifest["archive_sha256"], revision=manifest["base_commit"],
                 catalog_sha256=catalog_hash, manual_sha256=sha(MANUAL.read_bytes()), generated_file_sha256=sha(GENERATED.read_bytes()),
                 workspace_log_sha256=receipt["log_sha256"], stage_reports=stage_reports)
    if workspace_report:
        proof["workspace_receipt"] = {"path":str(workspace_report.relative_to(ROOT)), "sha256":sha(workspace_report.read_bytes())}
    else:
        proof["workspace_receipt"] = receipt
    with output.open("x") as stream:
        json.dump(proof, stream, ensure_ascii=False, indent=2)
    print(f"当前 JVM 的 {len(methods)} 个方法，{len(cases)-len(failed)}/{len(cases)} 个断言通过，自动 {len(generated)} 个。", flush=True)
    return 0 if proof["success"] else 1
