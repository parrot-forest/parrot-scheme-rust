#!/usr/bin/env python3
"""指定远端合批运行完整 std 工作区与独立 no_std 核心/宿主元数据测试。"""
import argparse
import hashlib
import json
from pathlib import Path
import re
import resource
import subprocess
import time

from evidence_context import context
from run_update_regression import source_digests

ROOT = Path(__file__).resolve().parents[1]


def main():
    if ROOT != Path.home() / 'parrot/lang/scheme' or Path.cwd() != ROOT:
        raise SystemExit('仅允许在指定远端独立环境运行')
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--report', required=True, type=Path)
    parser.add_argument('--workspace-report', type=Path, help='保存供迁移验收复用的同源 std 收据')
    args = parser.parse_args()
    target = (ROOT / args.report).resolve()
    target.relative_to(ROOT / 'docs/evidence')
    if target.exists():
        raise SystemExit('拒绝覆盖已有报告')
    workspace = (ROOT / args.workspace_report).resolve() if args.workspace_report else None
    if workspace:
        workspace.relative_to(ROOT / 'docs/evidence')
        if workspace.exists() or workspace == target:
            raise SystemExit('拒绝覆盖工作区收据')
    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
    before = source_digests()
    commands = [
        ['cargo', 'test', '--offline', '--locked', '--no-fail-fast', '--workspace', '--features',
         'parrot-scheme-rust/test-support'],
        ['cargo', 'test', '--offline', '--locked', '--no-fail-fast', '-p', 'parrot-scheme-rust',
         '-p', 'parrot-scheme-host-metadata', '--no-default-features', '--features',
         'parrot-scheme-rust/test-support'],
    ]
    stages = []
    for command in commands:
        start = time.monotonic()
        print('开始：' + ' '.join(command), flush=True)
        try:
            run = subprocess.run(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=1800)
            stdout, stderr, code = run.stdout, '', run.returncode
        except subprocess.TimeoutExpired as failure:
            stdout = (failure.stdout or b'').decode(errors='replace')
            stderr = (failure.stderr or b'').decode(errors='replace')
            code = 124
        rows = re.findall(r'test result: \w+\. (\d+) passed; (\d+) failed; (\d+) ignored; \d+ measured; (\d+) filtered out', stdout)
        counts = dict(zip(('passed', 'failed', 'ignored', 'filtered'),
                          (sum(int(row[i]) for row in rows) for i in range(4))))
        stage = dict(command=command, exit_code=code, stdout=stdout, stderr=stderr,
                     elapsed_seconds=round(time.monotonic() - start, 3), result_blocks=len(rows),
                     tests=counts['passed'] + counts['failed'], **counts)
        stages.append(stage)
        if command == commands[0] and workspace:
            receipt = dict(command=command, exit_code=code, success=bool(rows) and code == 0,
                           source_unchanged=before == source_digests(), source_digests=before,
                           tests=stage['tests'], **counts, log=stdout,
                           log_sha256=hashlib.sha256(stdout.encode()).hexdigest())
            workspace.parent.mkdir(parents=True, exist_ok=True)
            with workspace.open('x') as stream:
                json.dump(receipt, stream, ensure_ascii=False, indent=2)
                stream.write('\n')
        print(json.dumps({k: v for k, v in stage.items() if k not in ('stdout', 'stderr')}), flush=True)
    unchanged = before == source_digests()
    success = unchanged and all(s['exit_code'] == 0 and s['passed'] > 0
                                and s['failed'] == s['ignored'] == s['filtered'] == 0 for s in stages)
    report = dict(schema_version=1, success=success, source_unchanged=unchanged,
                  source_digests=before, execution=context(), stages=stages,
                  tool_sha256=hashlib.sha256(Path(__file__).read_bytes()).hexdigest(),
                  scope='std 全工作区与独立 no_std 核心/宿主元数据测试；两配置均启用 test-support。不替代 JVM 差分、离线 SDK、真机和生产签名。')
    target.parent.mkdir(parents=True, exist_ok=True)
    with target.open('x') as stream:
        json.dump(report, stream, ensure_ascii=False, indent=2)
        stream.write('\n')
    return 0 if success else 1


if __name__ == '__main__':
    raise SystemExit(main())
