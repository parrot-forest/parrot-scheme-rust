"""索引 std/no_std 生产代码的堆对象构造和发布位置，供逐入口行为验收。"""
import argparse
from collections import Counter
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile

from audit_allocation_calls import SPAN, called
from run_update_regression import source_digests


CONSTRUCTOR = re.compile(r'= heap::Object::([A-Z]\w*)(?=[ ({;])')
HEAP_ENTRY = re.compile(r'heap::Heap::(alloc(?:_\w+)?|try_alloc(?:_\w+)?)$')


def check_tuple_body(header, lines):
    name = re.match(r'fn heap::Object::(\w+)\(', header)[1]
    fields = re.findall(r'(?:\(|, )(_\d+): ', header)
    if not fields or fields != [f'_{i + 1}' for i in range(len(fields))]:
        raise ValueError(f'{name} 的构造参数未知')
    code = [line.partition('//')[0].strip() for line in lines]
    code = [statement for statement in code if statement]
    construct = f"_0 = heap::Object::{name}(" + ', '.join(f'move {field}' for field in fields) + ');'
    expected = ['let mut _0: heap::Object;', 'bb0: {', construct, 'return;', '}', '}']
    if code != expected:
        raise ValueError(f'{name} 构造函数包含未审查的指令 {code}')
    return name, code


def collect(root, flags):
    command = ['cargo', 'rustc', '--offline', '--locked', '-p', 'parrot-scheme-rust',
               '--lib', *flags, '--', '-Zunpretty=mir', '-Zmir-include-spans=yes']
    env = dict(os.environ, RUSTC_BOOTSTRAP='parrot_scheme_rust')
    mir_hash = hashlib.sha256()
    sites = set()
    function = ''
    tuple_header = None
    tuple_lines = []
    tuple_bodies = {}
    with tempfile.TemporaryFile() as errors, subprocess.Popen(
        command, cwd=root, env=env, stdout=subprocess.PIPE, stderr=errors
    ) as proc:
        for raw in proc.stdout:
            mir_hash.update(raw)
            line = raw.decode().rstrip()
            if tuple_header is not None:
                tuple_lines.append(line)
                if line == '}':
                    name, code = check_tuple_body(tuple_header, tuple_lines)
                    entry = tuple_bodies.setdefault(name, dict(code=code, bodies=0))
                    if entry['code'] != code:
                        raise ValueError(f'{name} 两个 MIR 函数体不同')
                    entry['bodies'] += 1
                    tuple_header = None
            elif re.match(r'^fn heap::Object::[A-Z]\w*\(', line):
                tuple_header, tuple_lines = line, []
            if line.startswith('fn '):
                function = line[3:].split('(', 1)[0]
            span = SPAN.search(line)
            if not span:
                continue
            constructor = CONSTRUCTOR.search(line.split('//', 1)[0])
            callee = called(line.split('//', 1)[0].rstrip()) if 'Heap::' in line else None
            entry = HEAP_ENTRY.fullmatch(callee) if callee else None
            if constructor or entry:
                kind, label = ('构造', constructor[1]) if constructor else ('堆入口', entry[1])
                path, start, col, end, end_col = span.groups()
                sites.add((kind, label, path, int(start), int(col), int(end), int(end_col), function))
        if proc.wait():
            errors.seek(0)
            raise RuntimeError(errors.read().decode()[-3000:])
    if tuple_header is not None:
        raise ValueError('构造函数 MIR 不完整')
    return dict(command=command, mir_sha256=mir_hash.hexdigest(), sites=sorted(sites),
                tuple_bodies=tuple_bodies)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--report', type=Path, required=True)
    parser.add_argument('--reference-inventory', type=Path, help='核对历史生产清单的全部位置与源码摘要')
    args = parser.parse_args()
    root = Path.cwd()
    baseline = source_digests(root)
    heap = (root / 'crates/scheme/src/heap.rs').read_text()
    body = heap.split('pub(crate) enum Object {', 1)[1].split('\n}', 1)[0]
    declared = set(re.findall(r'^    (\w+)[(,{ ]', body, re.M))
    tuple_variants = set(re.findall(r'^    (\w+)\(', body, re.M))
    reference = json.loads(args.reference_inventory.read_bytes()) if args.reference_inventory else None
    if reference is not None and reference['source_digests'] != baseline:
        raise ValueError('参考清单与生产源码不同')
    profiles = {}
    for name, flags in [('std', []), ('no_std', ['--no-default-features'])]:
        profile = collect(root, flags)
        variants = Counter(row[1] for row in profile['sites'] if row[0] == '构造')
        entries = Counter(row[1] for row in profile['sites'] if row[0] == '堆入口')
        if not declared or set(variants) != declared or not {'alloc', 'alloc_retained'} <= entries.keys():
            raise ValueError(f'{name} 构造名称差集 {sorted(declared ^ variants.keys())}，堆入口 {entries}')
        profile.update(constructors=dict(sorted(variants.items())), heap_entries=dict(sorted(entries.items())))
        if set(profile['tuple_bodies']) != tuple_variants:
            raise ValueError(f'{name} 生成的元组构造函数与枚举声明不一致')
        generated = {row[1] for row in profile['sites'] if row[0] == '构造'
                     and row[7] == 'heap::Object::' + row[1]}
        if generated != tuple_variants:
            raise ValueError(f'{name} 未关联所有元组构造位置')
        if reference is not None and list(map(list, profile['sites'])) != reference['profiles'][name]['sites']:
            raise ValueError(f'{name} 的生产位置已改变')
        profiles[name] = profile
    if source_digests(root) != baseline:
        raise RuntimeError('采集期间源码有变动')
    report = dict(success=True, source_digests=baseline, profiles=profiles,
                  columns=['类别', '名称', '文件', '行', '列', '结束行', '结束列', '函数'],
                  scope='包含编译器生成的构造及直接堆调用。同一位置去重。逐入口失败、GC与恢复行为单独验收。',
                  verified_task_ids=[])
    if args.reference_inventory:
        report['reference_sha256'] = hashlib.sha256(args.reference_inventory.read_bytes()).hexdigest()
    with args.report.open('x', encoding='utf-8') as out:
        json.dump(report, out, ensure_ascii=False, indent=2)
    for name, profile in profiles.items():
        print(name, len(profile['constructors']), '种变体', len(profile['sites']), '个位置')


if __name__ == '__main__':
    main()
