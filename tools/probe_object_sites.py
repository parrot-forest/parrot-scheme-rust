"""在隔离副本中逐处拒绝真实堆发布，保留原始调度、错误、GC 与同 VM 重试结果。"""
import argparse
from collections import Counter, defaultdict
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess

from run_update_regression import source_digests


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def once(source, old, new):
    if source.count(old) != 1:
        raise ValueError(f'插桩位置不唯一 {old}')
    return source.replace(old, new)


def rust_string(text):
    hashes = '#'
    while '"' + hashes in text:
        hashes += '#'
    return 'r' + hashes + '"' + text + '"' + hashes


NATIVE_CASES = {'build_full', 'build_base', 'host_reference', 'library_batch', 'library_fallback'}


def prepare(root, work, inventory, cases):
    source = inventory['source_digests']
    if source != source_digests(root):
        raise ValueError('当前源码与 MIR 清单不同')
    work.mkdir(exist_ok=False)
    for name in source:
        dest = work / name
        dest.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(root / name, dest)
    if source_digests(work) != source:
        raise ValueError('隔离副本与当前源码不同')
    heap = work / 'crates/scheme/src/heap.rs'
    text = heap.read_text()
    # 保留行号。三个委托入口都传递调用方位置，实际拒绝仍由 check_new_object 产生。
    for marker in ('pub fn alloc(', 'pub(crate) fn alloc_retained(', 'pub(crate) fn alloc_vector('):
        text = once(text, marker, '#[track_caller] ' + marker)
    start = 'self.check_new_object(bytes, logical_bytes)?;'
    marker = start + '\n        // Reserve before charging'
    code = ('let restore = crate::object_publication_probe::reject(core::panic::Location::caller(), object)'
            '.then(|| core::mem::replace(&mut self.max_objects, self.live)); '
            'let checked = self.check_new_object(bytes, logical_bytes); '
            'if let Some(previous) = restore { self.max_objects = previous; } checked?;')
    text = once(text, marker, code + '\n        // Reserve before charging')
    heap.write_text(text)
    module = work / 'crates/scheme/src/vm/object_publication_probe.rs'
    harness = root / 'tools/probes/object_publication.rs'
    spec = text.split('pub(crate) enum Object {', 1)[1].split('\n}', 1)[0]
    variants = re.findall(r'^    (\w+)([({,]| \{)', spec, re.M)
    patterns = {'(': '(..)', ' {': ' { .. }', '{': ' { .. }', ',': ''}
    arms = [f'Object::{name}{patterns[op]} => "{name}",' for name, op in variants]
    if set(name for name, _ in variants) != set(inventory['profiles']['std']['constructors']):
        raise ValueError('探针缺少对象变体')
    tests = []
    for name, row in cases.items():
        if not re.fullmatch(r'[a-z][a-z0-9_]*', name):
            raise ValueError('用例方法名错误')
        args = [name, row['setup'], row['expression'], row['unchanged'], row['expected']]
        if row.get('phase', 'run') not in ('run', 'submission') or name in NATIVE_CASES:
            raise ValueError(f'用例阶段或名称错误 {name}')
        arguments = [*map(rust_string, args), 'true' if row.get('phase') == 'submission' else 'false']
        tests.append(f'#[test]\nfn case_{name}() {{ check_case(' + ', '.join(arguments) + '); }')
    module.write_text(harness.read_text() + '\nfn variant(object: &Object) -> &\'static str { match object {\n'
                      + '\n'.join(arms) + '\n} }\n' + '\n'.join(tests) + '\n')
    vm = work / 'crates/scheme/src/vm.rs'
    vm.write_text(vm.read_text() + '\npub(crate) mod object_publication_probe;\n')
    lib = work / 'crates/scheme/src/lib.rs'
    lib.write_text(lib.read_text() + '\nuse vm::object_publication_probe;\n')
    return source_digests(work)


def map_call(sites, file, line, col):
    # rustc 的调用方列指向方法名。嵌套堆调用取包含该点的最小调用表达式。
    spans = [(i, s) for i, s in enumerate(sites) if s[0] == '堆入口' and file == s[2]
             and (s[3], s[4]) <= (line, col) < (s[5], s[6])]
    if not spans:
        raise ValueError(f'MIR 中缺少调用位置 {file}:{line}:{col}')
    spans.sort(key=lambda pair: (pair[1][5] - pair[1][3], pair[1][6] - pair[1][4]))
    return spans[0]


def mapped_evidence(output, sites, root):
    rows = []
    for line in output.splitlines():
        if not line.startswith('PROVEN\t'):
            continue
        _, case, file, ln, col, variant, ordinal, total = line.split('\t')
        i, call = map_call(sites, file, int(ln), int(col))
        direct = []
        for j, s in enumerate(sites):
            if s[:2] != ['构造', variant] or s[2] != file:
                continue
            if (call[3], call[4]) <= (s[3], s[4]) and (s[5], s[6]) <= (call[5], call[6]):
                data = (root / file).read_bytes().splitlines(keepends=True)
                before = b''.join(data[call[3]-1:s[3]-1]) + data[s[3]-1][:s[4]-1]
                before = before[call[4]-1:].decode()
                if re.search(r'\.alloc\(\s*$', before):
                    direct.append(j)
        rows.append(dict(case=case, site=i, direct_constructors=direct, variant=variant,
                         occurrence=int(ordinal), observed=int(total)))
    return rows


def coverage(sites, rows):
    witnesses = defaultdict(set)
    for row in rows:
        for site in [row['site'], *row['direct_constructors']]:
            witnesses[site].add(row['case'])
    # 下标来自已固定摘要的生产 MIR。没有定位证据的位置单列，方便逐个复验。
    return [dict(site=index, location=site, cases=sorted(witnesses[index]))
            for index, site in enumerate(sites)]


def main():
    root = Path.cwd().resolve()
    if root != Path.home() / 'parrot/lang/scheme':
        raise SystemExit('此验收仅在指定远端执行')
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--inventory', type=Path, required=True)
    parser.add_argument('--work', type=Path, required=True)
    parser.add_argument('--report', type=Path, required=True)
    args = parser.parse_args()
    work = args.work.resolve()
    work.relative_to(root / '.env')
    args.report.resolve().relative_to(root / 'docs/evidence')
    if args.report.exists():
        parser.error('报告已存在')
    inv = json.loads(args.inventory.read_bytes())
    cases_file = root / 'compat/heap-publication-cases.json'
    cases = json.loads(cases_file.read_bytes())
    traced = prepare(root, work, inv, cases)
    report = dict(passed=False, profiles={}, inventory_sha256=sha(args.inventory),
                  harness_sha256=sha(root / 'tools/probes/object_publication.rs'), driver_sha256=sha(Path(__file__)),
                  cases_sha256=sha(cases_file), source_digests=inv['source_digests'], instrumented_digests=traced)
    try:
        for mode, flags in [('std', []), ('no_std', ['--no-default-features'])]:
            command = ['cargo', 'test', '--offline', '--locked', '-p', 'parrot-scheme-rust', *flags,
                       '--lib', 'object_publication_probe::case_', '--', '--nocapture', '--test-threads=1']
            env = dict(os.environ, CARGO_TARGET_DIR=str(work/'target'))
            proc = subprocess.run(command, env=env, cwd=work, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
            log = work / (mode + '.log')
            log.write_bytes(proc.stdout)
            output = proc.stdout.decode()
            # libtest 可将当次用例第一行 stdout 接在方法名之后。
            output = re.sub(r'^test vm::object_publication_probe::case_\w+ \.\.\. (?=PROVEN\t)', '', output, flags=re.M)
            sites = inv['profiles'][mode]['sites']
            rows = mapped_evidence(output, sites, root)
            counts = Counter(row['case'] for row in rows)
            expected = cases.keys() | NATIVE_CASES
            ok = (proc.returncode == 0 and counts.keys() == expected
                  and f'{len(expected)} passed; 0 failed; 0 ignored;' in output)
            report['profiles'][mode] = dict(passed=ok, command=command, log_sha256=sha(log), rows=rows,
                                            cases_with_witnesses=sorted(counts), exit_code=proc.returncode,
                                            site_coverage=coverage(sites, rows))
            print(mode, ok, len(counts), len(rows), flush=True)
            if not ok:
                print(output[-3600:], flush=True)
                break
        else:
            report['passed'] = True
    finally:
        report['source_unchanged'] = (source_digests(work) == traced and source_digests(root) == inv['source_digests'])
        report['passed'] &= report['source_unchanged']
        with args.report.open('x') as stream:
            json.dump(report, stream, ensure_ascii=False, indent=2)
    return 0 if report['passed'] else 1


if __name__ == '__main__':
    raise SystemExit(main())
