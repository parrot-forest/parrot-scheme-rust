"""把已通过的 Rust 测试组的 LLVM 计数对应到 MIR 清单中的源码起点。"""
import argparse
import bisect
import collections
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess

from progress_tracker import digest
from run_update_regression import source_digests


def counter_at(sites, files, root):
    counters = [None] * len(sites)
    lookup = {}
    for item in files:
        relative = str(Path(item['filename']).resolve().relative_to(root))
        segments = item['segments']
        lookup[relative] = ([(s[0], s[1]) for s in segments], segments)
    for i, (_, _, path, line, column, *_) in enumerate(sites):
        if path not in lookup:
            continue
        points, segments = lookup[path]
        pos = bisect.bisect_right(points, (line, column)) - 1
        if pos < 0:
            continue
        _, _, count, has_count, _, gap = segments[pos]
        if has_count and not gap:
            counters[i] = count
    return counters


def build(mode, suites, root, output):
    args = ['cargo', 'test', '--offline', '--locked', '--no-run', '-p', 'parrot-scheme-rust',
            '--features', 'test-support', '--message-format=json']
    if mode == 'no_std':
        args.append('--no-default-features')
    for suite in sorted(suites):
        args.extend(['--lib'] if suite == 'parrot_scheme_rust' else ['--test', suite])
    env = dict(os.environ, CARGO_INCREMENTAL='0', CARGO_PROFILE_TEST_DEBUG='0',
               RUSTFLAGS='-C instrument-coverage', LLVM_PROFILE_FILE=str(output/'build-%m.profraw'))
    artifacts = output/'artifacts.jsonl'
    with artifacts.open('x') as out, (output/'build.log').open('x') as err:
        subprocess.run(args, cwd=root, env=env, stdout=out, stderr=err, check=True)
    binaries = {}
    for line in artifacts.read_text().splitlines():
        message = json.loads(line)
        if message.get('executable') and message['profile']['test']:
            binaries[message['target']['name']] = Path(message['executable'])
    if binaries.keys() != suites:
        raise ValueError(f'未取得预期测试程序 {suites ^ binaries.keys()}')
    return binaries, args


def measure(binary, case, llvm, sites, root, dest):
    dest.mkdir()
    command = [str(binary), '--test-threads=4']
    if case:
        command.extend(['--exact', case])
    log = dest/'execution.log'
    with log.open('x') as stream:
        subprocess.run(command, cwd=root, stdout=stream, stderr=subprocess.STDOUT, check=True,
                       env=dict(os.environ, LLVM_PROFILE_FILE=str(dest/'data-%m.profraw')))
    output = log.read_text()
    passed = re.findall(r'^test (\S+) \.\.\. ok$', output, re.M)
    summary = re.findall(r'^test result: ok\. (\d+) passed; (\d+) failed; (\d+) ignored;', output, re.M)
    if summary != [(str(len(passed)), '0', '0')] or not passed or (case and passed != [case]):
        raise ValueError(f'测试执行清单不符 {log.name} {summary}')
    profiles = sorted(dest.glob('data-*.profraw'))
    merged = dest/'merged.profdata'
    subprocess.run([llvm/'llvm-profdata', 'merge', '-sparse', *profiles, '-o', merged], check=True)
    paths = sorted({root/s[2] for s in sites})
    data = json.loads(subprocess.check_output(
        [llvm/'llvm-cov', 'export', binary, '-instr-profile='+str(merged), '-skip-functions',
         '-skip-expansions', *paths]))
    counters = counter_at(sites, data['data'][0]['files'], root)
    if not any(c for c in counters if c is not None):
        raise ValueError(f'测试组未测到任何位置 {binary.name} {case}')
    return dict(tests=passed, counts=counters, log_sha256=digest(log),
                profdata_sha256=digest(merged))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--inventory', type=Path, required=True)
    parser.add_argument('--mode', choices=['std','no_std'], required=True)
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--case', action='append', required=True,
                        help='测试程序名，或 程序名::精确测试名')
    args = parser.parse_args()
    root = Path.cwd().resolve()
    dest = args.output.resolve()
    inventory_bytes = args.inventory.read_bytes()
    inventory = json.loads(inventory_bytes)
    sources = source_digests(root)
    if not inventory['success'] or sources != inventory['source_digests']:
        parser.error('清单与当前源码摘要不同')
    cases = list(dict.fromkeys(args.case))
    suites = {case.partition('::')[0] for case in cases}
    dest.mkdir(parents=True, exist_ok=False)
    binaries, build_args = build(args.mode, suites, root, dest)
    sites = inventory['profiles'][args.mode]['sites']
    llvm = Path(subprocess.check_output(['rustc','--print','target-libdir'], text=True).strip()).parent/'bin'
    report = dict(mode=args.mode, inventory_sha256=hashlib.sha256(inventory_bytes).hexdigest(),
                  tool_sha256=digest(Path(__file__)), build_args=build_args,
                  binaries={s:digest(b) for s,b in binaries.items()}, groups={},
                  llvm_version=subprocess.check_output([llvm/'llvm-cov','--version'], text=True).strip())
    for i, key in enumerate(cases):
        suite, _, exact = key.partition('::')
        group = measure(binaries[suite], exact, llvm, sites, root, dest/f'group-{i:02}')
        report['groups'][key] = group
        print(args.mode, key, len(group['tests']), sum(bool(n) for n in group['counts']), flush=True)
    if sources != source_digests(root):
        raise RuntimeError('测试期间源码变动')
    report.update(success=True, source_digests=sources, sites=sites, verified_task_ids=[])
    (dest/'report.json').write_text(json.dumps(report, ensure_ascii=False, indent=2)+'\n')


if __name__ == '__main__':
    main()
