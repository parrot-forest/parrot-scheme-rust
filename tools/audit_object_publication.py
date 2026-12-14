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


def collect(root, flags):
    command = ['cargo', 'rustc', '--offline', '--locked', '-p', 'parrot-scheme-rust',
               '--lib', *flags, '--', '-Zunpretty=mir', '-Zmir-include-spans=yes']
    env = dict(os.environ, RUSTC_BOOTSTRAP='parrot_scheme_rust')
    mir_hash = hashlib.sha256()
    sites = set()
    function = ''
    with tempfile.TemporaryFile() as errors, subprocess.Popen(
        command, cwd=root, env=env, stdout=subprocess.PIPE, stderr=errors
    ) as proc:
        for raw in proc.stdout:
            mir_hash.update(raw)
            line = raw.decode().rstrip()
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
    return dict(command=command, mir_sha256=mir_hash.hexdigest(), sites=sorted(sites))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--report', type=Path, required=True)
    args = parser.parse_args()
    root = Path.cwd()
    baseline = source_digests(root)
    heap = (root / 'crates/scheme/src/heap.rs').read_text()
    body = heap.split('pub(crate) enum Object {', 1)[1].split('\n}', 1)[0]
    declared = set(re.findall(r'^    (\w+)[(,{ ]', body, re.M))
    profiles = {}
    for name, flags in [('std', []), ('no_std', ['--no-default-features'])]:
        profile = collect(root, flags)
        variants = Counter(row[1] for row in profile['sites'] if row[0] == '构造')
        entries = Counter(row[1] for row in profile['sites'] if row[0] == '堆入口')
        if not declared or set(variants) != declared or not {'alloc', 'alloc_retained'} <= entries.keys():
            raise ValueError(f'{name} 构造名称差集 {sorted(declared ^ variants.keys())}，堆入口 {entries}')
        profile.update(constructors=dict(sorted(variants.items())), heap_entries=dict(sorted(entries.items())))
        profiles[name] = profile
    if source_digests(root) != baseline:
        raise RuntimeError('采集期间源码有变动')
    report = dict(success=True, source_digests=baseline, profiles=profiles,
                  columns=['类别', '名称', '文件', '行', '列', '结束行', '结束列', '函数'],
                  scope='包含编译器生成的构造及直接堆调用。同一位置去重。逐入口失败、GC与恢复行为单独验收。',
                  verified_task_ids=[])
    with args.report.open('x', encoding='utf-8') as out:
        json.dump(report, out, ensure_ascii=False, indent=2)
    for name, profile in profiles.items():
        print(name, len(profile['constructors']), '种变体', len(profile['sites']), '个位置')


if __name__ == '__main__':
    main()
