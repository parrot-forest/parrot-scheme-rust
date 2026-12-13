#!/usr/bin/env python3
"""核对已完成的合批日志，保留逐名增删记录并生成可供 SDK 重建比较的收据。"""
import argparse
from collections import Counter
import hashlib
import json
from pathlib import Path
import re

from current_java_migration import workspace_results
from evidence_context import context
from run_candidate_full import suites
from run_update_regression import source_digests

ROOT = Path(__file__).resolve().parents[1]


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def main():
    if ROOT != Path.home() / 'parrot/lang/scheme' or Path.cwd() != ROOT:
        raise SystemExit('仅在指定远端执行')
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--source', required=True, type=Path)
    parser.add_argument('--baseline', required=True, type=Path)
    parser.add_argument('--report', required=True, type=Path)
    args = parser.parse_args()
    output = args.report.resolve()
    output.relative_to(ROOT / 'docs/evidence')
    if output.exists():
        raise SystemExit('拒绝覆盖既有收据')
    source, baseline = [json.loads(p.read_bytes()) for p in (args.source, args.baseline)]
    fixed = source_digests()
    if not (source['success'] and source['source_unchanged'] and source['source_digests'] == fixed
            and baseline['success'] and len(source['stages']) == 2):
        raise ValueError('需要当前源码的完整双配置结果及已通过的历史基线')
    report = dict(success=False, execution=context(), source_digests=fixed,
                  source_sha256=sha(args.source), baseline_sha256=sha(args.baseline),
                  harness_sha256=sha(Path(__file__)), logs={}, counts={}, commands={},
                  tests=0, added={}, relocated_doctests={}, missing={})
    normalize = lambda name: re.sub(r'\(line \d+\)', '(line *)', name)
    for profile, stage in zip(('full-std', 'full-nostd'), source['stages']):
        if not (stage['exit_code'] == stage['failed'] == stage['filtered'] == stage['ignored'] == 0
                and stage['passed'] == stage['tests'] > 0 and not stage['stderr']):
            raise ValueError('合批日志不完整或不是合并 stdout/stderr 的原件')
        command = stage['command']
        if profile == 'full-std':
            workspace_results(dict(stage, success=True, source_unchanged=True, source_digests=fixed,
                                   log=stage['stdout'], log_sha256=hashlib.sha256(stage['stdout'].encode()).hexdigest()), fixed)
        elif command != ['cargo', 'test', '--offline', '--locked', '--no-fail-fast',
                          '-p', 'parrot-scheme-rust', '-p', 'parrot-scheme-host-metadata',
                          '--no-default-features', '--features', 'parrot-scheme-rust/test-support']:
            raise ValueError('不是独立 no_std 核心及宿主元数据的完整命令')
        observed, prior = suites(stage['stdout']), suites(baseline['logs'][profile])
        if sum(sum(v.values()) for v in observed.values()) != stage['tests']:
            raise ValueError('逐名测试与汇总计数不一致')
        additions, relocations, missing = [], [], []
        for target in sorted(observed.keys() | prior.keys()):
            want, got = prior.get(target, Counter()), observed.get(target, Counter())
            old, new = want - got, got - want
            if target not in observed:
                missing.append(dict(target=target, missing_target=True))
            if target.startswith('Doc-tests '):
                for name, count in list(old.items()):
                    matches = [candidate for candidate, n in new.items()
                               if n == count and normalize(candidate) == normalize(name)]
                    if len(matches) == 1:
                        replacement = matches[0]
                        relocations.append(dict(target=target, old=name, new=replacement, count=count))
                        del old[name]
                        del new[replacement]
            missing.extend(dict(target=target, name=name, count=count) for name, count in old.items())
            additions.extend(dict(target=target, name=name, count=count) for name, count in new.items())
        report['logs'][profile], report['counts'][profile] = stage['stdout'], stage['tests']
        report['commands'][profile] = command
        report['added'][profile], report['relocated_doctests'][profile] = additions, relocations
        report['missing'][profile] = missing
        report['tests'] += stage['tests']
    report['source_unchanged'] = fixed == source_digests()
    report['success'] = report['source_unchanged'] and not any(report['missing'].values())
    report['scope'] = '当前源码双配置完整逐名结果；允许新增用例和唯一同名 doctest 行号移动，任何旧用例缺失均失败。'
    with output.open('x') as stream:
        json.dump(report, stream, ensure_ascii=False, indent=2)
        stream.write('\n')
    print(json.dumps({k: report[k] for k in ('success', 'counts', 'missing', 'relocated_doctests')}, ensure_ascii=False))
    return 0 if report['success'] else 1


if __name__ == '__main__':
    raise SystemExit(main())
