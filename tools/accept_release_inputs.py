"""核对当前语言源码、JVM参考、全量收据及已验SDK之间的绑定，不代替产品总验收。"""
import argparse
import hashlib
import json
from pathlib import Path

from evidence_context import context
from jvm_cli_artifacts import current_cli
from progress_evidence import differential_passed
from run_update_regression import source_digests


def sha(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


def main():
    root = Path.cwd().resolve()
    if root != Path.home() / 'parrot/lang/scheme':
        raise SystemExit('仅允许在指定远端运行')
    parser = argparse.ArgumentParser(description=__doc__)
    names = ('workspace', 'migration', 'standard', 'differential', 'sdk', 'cli')
    for name in (*names, 'report'):
        parser.add_argument('--' + name, required=True, type=Path)
    args = parser.parse_args()
    paths = {name: getattr(args, name).resolve(strict=True) for name in names}
    for path in paths.values():
        path.relative_to(root / 'docs')
    report = args.report.resolve()
    report.relative_to(root / 'docs/evidence')
    if report.exists():
        parser.error('拒绝覆盖已有报告')
    receipts = {name: dict(path=str(path.relative_to(root)), sha256=sha(path))
                for name, path in paths.items()}
    data = {name: json.loads(path.read_bytes()) for name, path in paths.items()}
    fixed = source_digests(root)
    snapshot, junit_path, jar, artifacts = current_cli(root)
    w, m, s, diff, sdk, cli = (data[name] for name in names)
    checks = {}
    checks['六份输入绑定当前完整语言源码'] = all(d['source_digests'] == fixed for d in data.values())
    checks['六份输入均通过且来源稳定'] = all(d.get('success', True) is True and
        d.get('source_unchanged', d.get('unchanged_during_verification')) is True for d in data.values())
    checks['双配置未缺失旧测试且计数一致'] = (not any(w['missing'].values()) and
        set(w['counts']) == {'full-std', 'full-nostd'} and all(n > 0 for n in w['counts'].values()) and
        sum(w['counts'].values()) == w['tests'])
    checks['JVM全部断言逐项执行'] = (m['execution_complete'] and m['all_java_assertions_passed'] and
        m['failed'] == 0 and not m['unported'] and len(m['cases']) == m['passed'] == m['tests'] and
        len({row['id'] for row in m['cases']}) == len(m['cases']) and
        all(row['status'] == '通过' for row in m['cases']))
    checks['迁移复用的std日志未变'] = (hashlib.sha256(w['logs']['full-std'].encode()).hexdigest()
        == m['workspace_log_sha256'] and sha(root / m['workspace_receipt']['path'])
        == m['workspace_receipt']['sha256'])
    checks['R6RS义务及迁移报告绑定'] = (s['verification']['passed'] and
        s['migration_sha256'] == receipts['migration']['sha256'] and
        s['tests'] == len(s['obligation_methods']) == len(s['verification']['obligations']) and
        set(s['obligation_methods']) == set(s['verification']['obligations']))
    checks['共享程序每项Java与Rust一致'] = (differential_passed(diff) and
        all(row['java'] == row['rust'] for row in diff['cases']))
    checks['JVM快照一致'] = (m['archive_sha256'] == s['archive_sha256'] ==
        sdk['shared_examples']['archive_sha256'] == cli['corpus_reference']['archive_sha256'] ==
        snapshot['archive_sha256'] and m['revision'] == s['revision'] == snapshot['base_commit'])
    checks['SDK逐名计数及工作区收据绑定'] = (sdk['test_counts'] == w['counts'] and
        sdk['regression_sha256'] == receipts['workspace']['sha256'] and
        sdk['source_receipt']['differential_sha256'] == receipts['differential']['sha256'])
    checks['SDK复建CLI及归档摘要'] = (sdk['offline_rebuild']['byte_identical'] and
        sha(root / sdk['archive']) == sdk['archive_sha256'])
    checks['CLI归档重放全部当前共享程序'] = (len(cli['observations']) == diff['total'] and
        [row['id'] for row in cli['observations']] == [row['id'] for row in diff['cases']] and
        all(row['passed'] for row in cli['observations']) and
        cli['sdk_sha256'] == receipts['sdk']['sha256'] and sha(root / cli['archive']) == cli['archive_sha256'])
    checks['读取期间输入保持不变'] = (source_digests(root) == fixed and
        all(sha(path) == receipts[name]['sha256'] for name, path in paths.items()) and
        current_cli(root) == (snapshot, junit_path, jar, artifacts))
    result = dict(success=all(checks.values()), tests=len(checks), checks=checks,
                  source_digests=fixed, source_unchanged=True, receipts=receipts,
                  jvm_archive_sha256=snapshot['archive_sha256'], revision=snapshot['base_commit'],
                  reference=dict(report=str(junit_path.relative_to(root)), sha256=sha(junit_path),
                                 jar_sha256=sha(jar)), execution=context(), harness_sha256=sha(__file__),
                  complete_conformance=s['verification']['complete_conformance'],
                  scope='当前源码、JVM、逐名双配置、迁移断言、R6RS义务、全部共享程序、SDK与CLI归档的绑定检查；保留标准报告的完整符合性标记，不自动关闭可靠性、真实设备或发行签名门禁。')
    with report.open('x') as stream:
        json.dump(result, stream, ensure_ascii=False, indent=2)
    print(json.dumps(dict(success=result['success'], checks=checks), ensure_ascii=False))
    return 0 if result['success'] else 1


if __name__ == '__main__':
    raise SystemExit(main())
