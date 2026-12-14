"""联合核对无过滤工作区日志、调度测试、迁移断言与 MCU 仿真来源。"""
import argparse
from collections import Counter
import hashlib
import json
from pathlib import Path
import re

from current_java_migration import workspace_results
from run_update_regression import source_digests

ROOT = Path(__file__).resolve().parents[1]
COMMON = """
heap::collection::tests::epoch_reset_and_paged_sweep_are_resumable_without_stale_retention
heap::collection::tests::interrupted_wide_retirement_keeps_its_slot_charged_and_reclaims_it_once
heap::collection::tests::long_bytecode_traversal_resumes_and_marks_cyclic_function_edges
heap::collection::tests::wide_live_graph_yields_and_preserves_the_last_child_until_mark_complete
heap::syntax_gc_tests::syntax_objects_and_code_plans_yield_before_sweeping_and_keep_the_last_root
heap::sweep_tests::cancellation_during_automatic_sweep_preserves_owner_cleanup_and_closure
host_boundary_budget_tests::repeated_exports_and_gc_share_the_active_allocation_ledger
values::tests::root_publication_invalidates_both_append_and_already_scanned_slot_reuse
values::tests::sliced_root_scan_bounds_sparse_slots_and_resumes_without_duplicates
vm::code_gc::cooperative_collection_contract::automatic_gc_yields_before_finishing_a_wide_live_graph
vm::code_gc::tests::interrupted_code_retirement_keeps_partial_index_counts_and_old_closure
vm::collection::tests::completion_collection_yields_and_flushes_each_host_stream_once
vm::collection::tests::cancelled_plans_never_resume_but_the_same_vm_and_explicit_gc_recover
vm::collection::tests::deferred_maintenance_preserves_debug_roots_and_does_not_repeat_output
vm::collection::tests::gc_maintenance_does_not_charge_scheme_instructions_or_repeat_debug_events
vm::collection::tests::all_root_and_mutator_domains_invalidate_every_collection_phase
vm_maintenance_after_cancellation_runs_without_an_executor
collection_allocation_failures_preserve_roots_code_and_unreleased_payloads
""".split()
HOST = ['terminal_fiber_maintenance_preserves_failure_and_cancellation',
        'interaction_maintenance_preserves_result_then_allows_next_submission']


def require(ok, message):
    if not ok:
        raise ValueError(message)


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def suite(data, sources, standard):
    if standard:
        workspace_results(data, sources)
    else:
        require(data['command'] == ['cargo', 'test', '--offline', '--locked', '--no-fail-fast',
                                     '-p', 'parrot-scheme-rust', '--no-default-features',
                                     '--features', 'test-support'], 'no_std 命令不符')
    require(data['success'] and data['source_digests'] == sources and data['source_unchanged'],
            '回归未通过或候选已变化')
    log = data['log']
    require(hashlib.sha256(log.encode()).hexdigest() == data['log_sha256'], '日志摘要不符')
    names = Counter(re.findall(r'^test (.+?) \.\.\. ok$', log, re.M))
    summaries = [line for line in log.splitlines() if line.startswith('test result:')]
    counts = re.findall(r'^test result: ok\. (\d+) passed; 0 failed; 0 ignored; 0 measured; 0 filtered out;', log, re.M)
    require(data['exit_code'] == data['failed'] == data['ignored'] == data['filtered'] == 0
            and len(counts) == len(summaries) > 0
            and sum(map(int, counts)) == data['passed'] == data['tests'] == sum(names.values()),
            '有过滤、忽略、失败或计数不符')
    expected = COMMON + (HOST if standard else [])
    for name in expected:
        require(names[name] == 1, '用例缺失或重复 ' + name)
    return dict(passed=data['passed'], log_sha256=data['log_sha256'], required=expected)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--batch', required=True)
    args = parser.parse_args()
    require(ROOT == Path.home() / 'parrot/lang/scheme' and re.fullmatch(r'[\w-]+', args.batch),
            '需要指定远端项目和合法批次名')
    sources = source_digests(ROOT)
    raw = {}
    directory = ROOT / 'docs/evidence'
    def read(label):
        path = directory / (args.batch + '-' + label + '.json')
        raw[label] = sha(path)
        return json.loads(path.read_bytes())

    std = suite(read('workspace'), sources, True)
    core = suite(read('no-default'), sources, False)
    migration = read('java')
    ref = json.loads((ROOT / 'compat/current-jvm-source.json').read_bytes())
    require(migration['success'] and migration['all_java_assertions_passed']
            and migration['failed'] == 0 and not migration['unported']
            and migration['tests'] == migration['passed'] == len(migration['cases']) > 0
            and all(row['status'] == '通过' for row in migration['cases'])
            and migration['workspace_log_sha256'] == std['log_sha256']
            and migration['workspace_receipt']['sha256'] == raw['workspace']
            and migration['source_unchanged'] and migration['source_digests'] == sources
            and migration['archive_sha256'] == ref['archive_sha256'], 'JVM 断言来源或数量不符')
    for label in ('contracts', 'probes'):
        record = migration['stage_reports'][label]
        data = read('java-' + label)
        require(raw['java-' + label] == record['sha256'] and data['cases']
                and all(item['passed'] for item in data['cases']), '迁移专项未通过 ' + label)
    firmware = {str(p.relative_to(ROOT)): sha(p) for p in (ROOT / 'examples/mcu-qemu').rglob('*') if p.is_file()}
    mcu = {}
    for label in ('base', 'full', 'oom'):
        result = read('mcu-' + label)
        require(result['success'] and result['passed'] == result['tests'] == len(result['cases']) > 0
                and result['source_unchanged'] and result['source_digests'] == sources
                and result['firmware_sources'] == firmware and result['artifact']['arm32_elf']
                and result['internal_heap_enabled'] == (label != 'base')
                and result['base_profile_enabled'] == (label == 'base')
                and result['oom_fail_stop_enabled'] == (label == 'oom')
                and all(case['passed'] for case in result['cases']), '固件来源或配置错误 ' + label)
        if label != 'oom':
            require(result['stack']['guard_intact'] and result['stack']['corruption_self_check']
                    and result['memory']['dropped_live_bytes'] == 0, '栈或堆未通过 ' + label)
        else:
            require(result['fail_stop'], '缺少内存耗尽终止证据')
        mcu[label] = {key:result[key] for key in ('passed','stack','memory','fail_stop')}
    require(sources == source_digests(ROOT), '核对期间来源发生变化')
    report = dict(passed=True, checks=std['passed'] + core['passed'], std=std, no_std=core,
                  source_digests=sources, source_count=len(sources), raw_sha256=raw,
                  jvm={k:migration[k] for k in ('revision','archive_sha256','passed','methods','generated','manual_migrated')},
                  mcu=mcu, verified_task_ids=[], tool_sha256=sha(Path(__file__)))
    with (directory / (args.batch + '-joint.json')).open('x') as stream:
        json.dump(report, stream, ensure_ascii=False, indent=2)
        stream.write('\n')
    print(report['checks'], report['jvm'], mcu)


if __name__ == '__main__':
    main()
