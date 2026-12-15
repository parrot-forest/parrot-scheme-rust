"""复核预检、原位替换、所有权转移和分页查询的 14 个专项位置。"""
import argparse
import json
import os
from pathlib import Path
import re
import shutil
import subprocess

from probe_object_sites import once, sha
from run_update_regression import source_digests
from verify_publication_paths import CURRENT_INVENTORY, CURRENT_SPECIAL, INVENTORY, SPECIAL, require


METHODS = {
    'environment_preflight': [148],
    'reduced_environment': [150],
    'retained_object_sentinel': [153],
    'continuation_retirement_keeps_slot_and_workspace_charged_through_refusal': [154],
    'environment_publication_gc_retires_unique_imports_in_bounded_steps': [155],
    'syntax_retirement_heap_slots_keep_payload_and_charge_until_complete': [156, 157],
    'paged_identity': [172],
    'pair_and_promise_update': [177, 198],
    'host_pair_update': [182, 183],
    'atomic_port_update': [188],
    'single_port_update': [190],
}


def select_methods(inventory):
    require(inventory in (INVENTORY, CURRENT_INVENTORY), '生产 MIR 已发生变化，请重新核对位置')
    if inventory == INVENTORY:
        return METHODS, SPECIAL
    by_name = {label: index for index, label in CURRENT_SPECIAL.items()}
    require(len(by_name) == len(CURRENT_SPECIAL) and set(by_name) == set(SPECIAL.values()),
            '专项含义变化')
    return {name: [by_name[SPECIAL[i]] for i in sites]
            for name, sites in METHODS.items()}, CURRENT_SPECIAL


def prepare(root, work, sources):
    work.mkdir(exist_ok=False)
    for name in sources:
        dest = work / name
        dest.parent.mkdir(exist_ok=True, parents=True)
        shutil.copyfile(root / name, dest)
    require(source_digests(work) == sources, '隔离副本与参考来源不符')
    heap = work / 'crates/scheme/src/heap.rs'
    harness = root / 'tools/probes/heap_transitions.rs'
    shutil.copyfile(harness, heap.parent / 'heap/heap_transitions.rs')
    # 在配额比较处把本次可用字节降至零，走原有拒绝路径，后续操作仍用原配额。
    original = 'if size > self.max_bytes.saturating_sub(total) {'
    replacement = ('let remaining = if heap_transitions::refuse(object) { 0 } '
                   'else { self.max_bytes.saturating_sub(total) }; if size > remaining {')
    heap.write_text(once(heap.read_text(), original, replacement) + '\nmod heap_transitions;\n')
    return source_digests(work)


def main():
    root = Path.cwd().resolve()
    require(root == Path.home() / 'parrot/lang/scheme', '只允许在指定远端验收')
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('inventory', 'work', 'report'):
        parser.add_argument('--' + name, type=Path, required=True)
    args = parser.parse_args()
    work = args.work.resolve()
    work.relative_to(root / '.env')
    args.report.resolve().relative_to(root / 'docs/evidence')
    require(not args.report.exists(), '请使用新批次')
    inventory = sha(args.inventory)
    methods, special = select_methods(inventory)
    inv = json.loads(args.inventory.read_bytes())
    sources = source_digests(root)
    require(sources == inv['source_digests'], '参考来源变化')
    require(sorted(i for group in methods.values() for i in group) == sorted(special), '专项位置缺失或重复')
    prepared = prepare(root, work, sources)
    report = dict(passed=False, profiles={}, methods=methods, inventory_sha256=inventory,
                  driver_sha256=sha(Path(__file__)), source_digests=sources,
                  harness_sha256=sha(root / 'tools/probes/heap_transitions.rs'),
                  instrumented_digests=prepared, verified_task_ids=[])
    try:
        for mode, flags in [('std', []), ('no_std', ['--no-default-features'])]:
            cmd = ['cargo', 'test', '--offline', '--locked', '-p', 'parrot-scheme-rust',
                   *flags, '--lib', '--', '--test-threads=1', *('::' + name for name in methods)]
            log = work / (mode + '.log')
            env = dict(os.environ, CARGO_TARGET_DIR=str(work / 'target'))
            with log.open('xb') as stream:
                status = subprocess.run(cmd, cwd=work, env=env, stdout=stream, stderr=subprocess.STDOUT)
            output = log.read_text()
            passed = re.findall(r'^test (\S+) \.\.\. ok$', output, re.M)
            ok = (status.returncode == 0 and sorted(n.split('::')[-1] for n in passed) == sorted(methods)
                  and f'test result: ok. {len(methods)} passed; 0 failed; 0 ignored;' in output)
            report['profiles'][mode] = dict(passed=ok, command=cmd, exit_code=status.returncode,
                                            log_sha256=sha(log), tests=passed)
            print(mode, ok, len(passed), flush=True)
            if not ok:
                print(output[-2600:])
                break
        else:
            report['passed'] = True
    finally:
        report['source_unchanged'] = sources == source_digests(root) and prepared == source_digests(work)
        report['passed'] &= report['source_unchanged']
        with args.report.open('x') as stream:
            json.dump(report, stream, indent=2, ensure_ascii=False)
    return 0 if report['passed'] else 1


if __name__ == '__main__':
    raise SystemExit(main())
