#!/usr/bin/env python3
"""仅在指定远端固化原始报告；失败及部分测试不会升级为完整任务通过。"""
import argparse
import hashlib
import json
from pathlib import Path
import re
import tarfile
from evidence_context import context
from progress_tracker import parse_tasks, task_ids

ROOT = Path(__file__).resolve().parents[1]


def sha(data):
    return hashlib.sha256(data).hexdigest()


def full_regression_passed(report):
    passed = report.get('passed')
    total = report.get('tests', passed)
    return (type(passed) is int and passed > 0
            and type(total) is int and total == passed
            and report.get('success', True) is True
            and all(type(report.get(k)) is int and report[k] == 0
                    for k in ('exit_code', 'failed', 'ignored', 'filtered'))
            and report.get('source_unchanged') is True)


def differential_passed(report):
    total = report.get('total')
    if not (type(total) is int and total > 0 and type(report.get('passed')) is int
            and report['passed'] == total and type(report.get('failed')) is int and report['failed'] == 0
            and report.get('success', True) is True and report.get('unchanged_during_verification') is True):
        return False
    if 'cases' not in report:
        return True
    cases = report['cases']
    return (isinstance(cases, list) and len(cases) == total
            and all(isinstance(case, dict) and case.get('passed') is True for case in cases))


def verify_inventory(report, previous_snapshot=None):
    from review_jvm_update import compare_snapshots
    locator = report.get('previous_snapshot')
    if locator is None and previous_snapshot is None:
        raise ValueError('请用 --previous-snapshot 指定生成此清单时使用的上一份 input.json')
    path = (ROOT / (previous_snapshot or locator)).resolve(strict=True)
    if locator is not None and (ROOT / locator).resolve(strict=True) != path:
        raise ValueError('指定的上一份快照与清单中的位置不同')
    expected = compare_snapshots(path)
    fields = ('schema_version', 'success', 'previous', 'current', 'tests', 'total_changes', 'changes')
    # JSON 的布尔值和整数在 Python 中可比较相等，证据字段必须同时匹配类型和内容。
    for key in fields:
        if json.dumps(report.get(key), sort_keys=True) != json.dumps(expected[key], sort_keys=True):
            raise ValueError(f'JVM 清单字段与快照复核不符 {key}')
    return dict(previous=expected['previous'], current=expected['current'],
                files=expected['tests'], changes=expected['total_changes'])


def bounded_metrics(metrics):
    if len(json.dumps(metrics, ensure_ascii=False).encode()) <= 128 * 1024:
        return metrics
    compact, omitted, retained = {}, [], 0
    for key, value in metrics.items():
        size = len(json.dumps(value, ensure_ascii=False).encode())
        if size <= 32768 and retained + size <= 128 * 1024:
            compact[key] = value
            retained += size
        else:
            omitted.append({'field': key, 'entries': len(value) if isinstance(value, (list, dict)) else None})
    compact['_omitted_from_summary'] = omitted
    compact['_full_data'] = '完整数据保留在同批次raw.json，source_sha256固定原件摘要。'
    return compact


def main():
    if ROOT != (Path.home() / 'parrot/lang/scheme'):
        raise SystemExit('证据只允许在指定远端生成')
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--kind', required=True, choices=['regression', 'jvm', 'differential', 'tracker', 'migration', 'inventory', 'browser', 'validation'])
    parser.add_argument('--source', required=True, type=Path)
    parser.add_argument('--id', required=True)
    parser.add_argument('--title', required=True)
    parser.add_argument('--task', action='append', required=True)
    parser.add_argument('--register', action='store_true')
    parser.add_argument('--verified-task', action='append', default=[], help='人工逐条裁定完整退出条件后明确指定，不自动关闭任务')
    parser.add_argument('--previous-snapshot', type=Path, help='复核早期版本的双快照清单时指定上一版 input.json')
    parser.add_argument('--direct', action='store_true', help='目录与固定快照逐文件核对；不需要上一版快照')
    parser.add_argument('--historical-inventory', action='store_true', help='复现首次冻结的 JVM 文件清单')
    args = parser.parse_args()
    if (args.previous_snapshot or args.historical_inventory) and args.kind != 'inventory':
        parser.error('快照参数仅适用于 JVM 文件清单')
    if args.historical_inventory and (args.previous_snapshot or args.verified_task):
        parser.error('历史清单只用于复现原批次')
    try:
        available = {task['id'] for task in parse_tasks((ROOT / 'docs/TASKS.md').read_text())}
        task_ids(args.task, available, '批次任务')
        task_ids(args.verified_task, set(args.task), '完整裁定任务')
    except ValueError as error:
        parser.error(str(error))
    if not re.fullmatch(r'[a-zA-Z0-9][a-zA-Z0-9_-]*', args.id):
        parser.error('批次编号非法')
    source = (ROOT / args.source).resolve()
    source.relative_to(ROOT)
    raw = source.read_bytes()
    result = json.loads(raw)
    passed, count = False, 0
    if args.kind == 'regression':
        metrics = {k: result.get(k) for k in ['passed', 'failed', 'ignored', 'filtered', 'source_unchanged', 'development_exclusions']}
        count = (result.get('passed') or 0) + (result.get('failed') or 0)
        passed = full_regression_passed(result)
        detail = f"自动测试 {metrics['passed']}/{count} 通过，{metrics['failed']} 失败，{metrics['filtered']} 未执行。仅本批次自动语料，不裁定完整语言交付。"
    elif args.kind == 'jvm':
        metrics = result.get('totals', {})
        count = metrics.get('tests', 0)
        passed = (result.get('success') is True and result.get('exit_code') == 0
                  and count > 0 and count == result.get('expected_tests') and result.get('source_unchanged') is True
                  and all(metrics.get(k) == 0 for k in ['failures', 'errors', 'skipped']))
        detail = f"JVM原始JUnit {count}项，失败{metrics.get('failures', 0)}，错误{metrics.get('errors', 0)}。只证明参考实现本批次回归，不代表review或Rust对齐完成。"
    elif args.kind == 'differential':
        metrics = {k: result.get(k) for k in ['total', 'passed', 'failed', 'unchanged_during_verification', 'baseline_sha256']}
        count = metrics.get('total') or 0
        passed = differential_passed(result)
        detail = f"差分 {metrics['passed']}/{count} 通过，{metrics['failed']} 失败；源码不变性{metrics['unchanged_during_verification']}。非不变候选报告只作诊断。"
    elif args.kind == 'migration':
        metrics = {k: result.get(k) for k in ['generated', 'manual_migrated', 'unported', 'passed', 'failed', 'execution_complete', 'all_java_assertions_passed']}
        count = len(result.get('cases', []))
        unported = result.get('unported', [])
        metrics['unported'] = len(unported) if isinstance(unported, list) else unported
        passed = result.get('execution_complete') is True and result.get('all_java_assertions_passed') is True and metrics['unported'] == 0
        detail = f"逐断言审计：未迁移{metrics['unported']}项；执行完整性{metrics['execution_complete']}。登记与真实通过分别记录。"
    elif args.kind == 'inventory' and args.historical_inventory:
        archived = ROOT / 'docs/progress/evidence/jvm-freeze-20261120-r01/report.json'
        if sha(raw) != json.loads(archived.read_bytes())['source_sha256']:
            parser.error('原件与首次登记的历史清单摘要不同')
        snapshot = ROOT / '.runtime/upstream-jvm/2026-11-20'
        mismatches = [n for n, digest in result['files'].items()
                      if not (snapshot / n).is_file() or sha((snapshot / n).read_bytes()) != digest]
        count = len(result['files'])
        passed = count > 0 and not mismatches
        metrics = {'revision': result['revision'], 'files': count, 'changes': result['total_changes'], 'mismatches': mismatches}
        detail = f"冻结JVM {metrics['revision'][:12]}，{count}文件，{metrics['changes']}变化或新纳入项；逐文件SHA256核对。通过仅指冻结完整。"
    elif args.kind == 'inventory':
        if args.direct:
            checks = result.get('checks')
            count = result.get('tests')
            passed = (result.get('success') is True and isinstance(checks, list) and bool(checks)
                      and all(check.get('passed') is True for check in checks)
                      and isinstance(count, int) and count > 0)
            metrics = {'files': count, 'checks': checks,
                       'archive_sha256': result.get('archive_sha256'),
                       'manifest_sha256': result.get('manifest_sha256')}
            detail = (f"唯一 JVM 上游目录的 {count} 个文件、提交、工作区状态和可执行位"
                      "已与固定快照逐项核对一致。")
        else:
            try:
                metrics = verify_inventory(result, args.previous_snapshot)
            except (KeyError, OSError, TypeError, ValueError, tarfile.TarError) as exc:
                parser.error(str(exc))
            count, passed = metrics['files'], True
            detail = (f"JVM {metrics['current']['base_commit'][:12]} 的 {count} 个文件已核对，"
                      f"与上一快照相比有 {metrics['changes']} 项变化。")
    else:
        passed = result.get('success', result.get('passed')) is True
        metrics = {k: v for k, v in result.items() if k not in ['stdout', 'stderr']}
        count = result.get('tests_run', result.get('tests'))
        if count is None and isinstance(result.get('checks'), list):
            count = len(result['checks'])
        count = count if isinstance(count, int) else 0
        detail = (result.get('scope', '项目结构或环境限定验证。') if args.kind == 'validation' else
                  '项目页面桌面、窄屏、筛选、依赖、失败证据、自动刷新及离线验收。'
                  if args.kind == 'browser' else '模板独立自测；不覆盖项目具体任务及语言运行时。')
    if not set(args.verified_task).issubset(args.task) or args.verified_task and not passed:
        parser.error('完整裁定任务必须属于批次范围，且报告必须通过')
    destination = ROOT / 'docs/progress/evidence' / args.id
    destination.mkdir(parents=True, exist_ok=False)
    (destination / 'raw.json').write_bytes(raw)
    report = {'schema_version': 1, 'passed': passed, 'checks': count,
              'stages': [{'name': '限定范围裁定', 'exit_code': 0 if passed else 1}],
              'kind': args.kind, 'metrics': bounded_metrics(metrics), 'scope': detail,
              'source_report': str(source.relative_to(ROOT)), 'source_sha256': sha(raw),
              'raw_report': 'raw.json', 'execution': context(), 'verified_task_ids': args.verified_task}
    encoded = (json.dumps(report, ensure_ascii=False, indent=2) + '\n').encode()
    (destination / 'report.json').write_bytes(encoded)
    batch = {'id': args.id, 'title': args.title, 'detail': detail, 'repository': 'main',
             'report': str((destination / 'report.json').relative_to(ROOT)), 'document': 'tasks',
             'task_ids': args.task, 'verified_task_ids': args.verified_task, 'sha256': sha(encoded)}
    if args.register:
        path = ROOT / 'docs/progress/current.json'
        value = json.loads(path.read_text())
        if any(b['id'] == args.id for b in value['batches']):
            raise SystemExit('拒绝覆盖已有批次')
        value['batches'].append(batch)
        path.write_text(json.dumps(value, ensure_ascii=False, indent=2) + '\n')
    print(json.dumps(batch, ensure_ascii=False))


if __name__ == '__main__':
    main()
