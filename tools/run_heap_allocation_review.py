#!/usr/bin/env python3
"""远端通过公开原生回调注入一次真实分配失败，核对受管堆扩容及恢复。"""
import argparse
import hashlib
import json
from pathlib import Path
import resource
import subprocess

from evidence_context import context
from host_sdk_consumer import configure_consumer, resolved_manifests
from run_update_regression import source_digests

ROOT = Path(__file__).resolve().parents[1]
PROBE = (ROOT / 'crates/scheme/tests/fixtures/heap_allocation_probe.rs').read_text() + r'''
fn main() {
    run(std::env::args().nth(1).unwrap().parse().unwrap());
}
'''


def no_core():
    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))


def main():
    if ROOT != (Path.home() / 'parrot/lang/scheme'):
        raise SystemExit('只允许在指定远端执行')
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--report', type=Path, required=True)
    args = parser.parse_args()
    target = (ROOT / args.report).resolve()
    target.relative_to(ROOT / 'docs/evidence')
    if target.exists():
        raise SystemExit('拒绝覆盖报告')
    output = ROOT / '.env/heap-allocation-review' / target.stem
    (output / 'src').mkdir(parents=True, exist_ok=False)
    (output / 'src/main.rs').write_text(PROBE)
    (output / 'Cargo.toml').write_text(
        '[package]\nname="scheme-heap-allocation-review"\nversion="0.0.0"\nedition="2024"\n'
        '[workspace]\n[dependencies]\nparrot-scheme-rust={path="' + str(ROOT / 'crates/scheme') + '"}\n')
    # 包外探针必须使用与正式 SDK 相同的本地依赖补丁和 vendor 源，
    # 否则 Cargo 可能解析到上游不兼容版本，导致工具自身编译失败。
    expected = configure_consumer(ROOT, output)
    resolved = {}
    before = source_digests()
    steps = []
    cases = []
    manifest = str(output / 'Cargo.toml')
    for command in [
        ['cargo', 'generate-lockfile', '--offline', '--manifest-path', manifest],
        ['cargo', 'metadata', '--offline', '--locked', '--format-version', '1'],
        ['cargo', 'build', '--release', '--offline', '--locked', '--manifest-path', manifest],
    ]:
        run = subprocess.run(command, cwd=output, capture_output=True, text=True, timeout=600)
        steps.append({'command': command, 'exit_code': run.returncode, 'stdout': run.stdout, 'stderr': run.stderr})
        if run.returncode:
            break
        if command[:2] == ['cargo', 'metadata']:
            resolved = resolved_manifests(json.loads(run.stdout), expected)
    if len(steps) == 3 and all(step['exit_code'] == 0 for step in steps):
        for threshold in [16384, 65536, 262144]:
            command = [str(ROOT / '.env/target/release/scheme-heap-allocation-review'), str(threshold)]
            try:
                run = subprocess.run(command, cwd=output, capture_output=True, text=True, timeout=60, preexec_fn=no_core)
                step = {'command': command, 'exit_code': run.returncode, 'stdout': run.stdout, 'stderr': run.stderr}
            except subprocess.TimeoutExpired as error:
                step = {'command': command, 'exit_code': 124, 'timed_out': True,
                        'stdout': str(error.stdout), 'stderr': str(error.stderr)}
            steps.append(step)
            case = {'threshold': threshold, 'passed': step['exit_code'] == 0}
            if case['passed']:
                fields = step['stdout'].strip().split('\t')
                case.update(failed_bytes=int(fields[1]), imports_before_failure=int(fields[2]))
                case['passed'] = len(fields) == 4 and int(fields[0]) == threshold and fields[3] == 'true'
            cases.append(case)
    unchanged = before == source_digests()
    report = {'schema_version': 1, 'success': len(cases) == 3 and all(case['passed'] for case in cases) and unchanged,
              'tests': len(cases), 'passed': sum(case['passed'] for case in cases), 'cases': cases, 'steps': steps,
              'source_digests': before, 'source_unchanged': unchanged, 'execution': context(),
              'resolved_manifests': resolved,
              'probe_sha256': hashlib.sha256(PROBE.encode()).hexdigest(),
              'scope': '独立进程System代理分配器在原生import_reference窗口拒绝一次大分配；要求heap slot Resource、失败账本不变、guard不可吞掉、GC后原Root/宿主引用存活及同VM求值恢复。仅覆盖受管堆槽数组扩容，不覆盖任意持续OOM或全部宿主分配。'}
    with target.open('x') as stream:
        json.dump(report, stream, ensure_ascii=False, indent=2)
        stream.write('\n')
    print(json.dumps({key: report[key] for key in ['success', 'tests', 'passed', 'cases']}, ensure_ascii=False))
    return 0 if report['success'] else 1


if __name__ == '__main__':
    raise SystemExit(main())
