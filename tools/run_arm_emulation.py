#!/usr/bin/env python3
"""在远端私有QEMU上执行ARM64语言套件和固定JVM共享语料。"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import struct
import subprocess
import tempfile
import time

from compat import parse_probe
from evidence_context import context
from public_build_inputs import assert_public_binary, target_rustflags
from run_update_regression import matches_reference_sources, source_digests

ROOT = Path.cwd().resolve()
TARGET = 'aarch64-unknown-linux-musl'


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def migration_names(report, declarations):
    if report.get('source_unchanged') is not True:
        raise ValueError('迁移报告的源码发生变化')
    if 'assertions' in report:
        points = report['assertions']
        if (report.get('success') is not True or not points or not report.get('archive_sha256')
                or len({row['id'] for row in points}) != len(points) or report.get('tests') != len(points)
                or any(not row['rust_tests'] for row in points)):
            raise ValueError('SDK 的逐断言映射不完整')
        names = {name for row in points for name in row['rust_tests']}
    else:
        if (not report.get('all_java_assertions_passed') or not report.get('execution_complete')
                or not report.get('cases') or any(row['status'] != '通过' for row in report['cases'])):
            raise ValueError('冻结迁移报告未逐项通过')
        names = {row['rust_test'] for row in report['cases']}
    expected = {n for n in names if n.startswith('java_') and '::' not in n}
    generated = {n for n in expected if re.fullmatch(r'java_\d+_\w+', n)}
    if not declarations or generated != declarations:
        raise ValueError('迁移报告与当前生成的 Rust 测试名称不同')
    return expected


def snapshot_product(source, directory):
    binary = directory / source.name
    shutil.copy2(source, binary)
    with binary.open('rb') as stream:
        header = stream.read(20)
    return {'path': str(binary.relative_to(ROOT)), 'sha256': digest(binary),
            'arm64_elf': len(header) == 20 and header[:6] == b'\x7fELF\x02\x01'
                         and struct.unpack_from('<H', header, 18)[0] == 183,
            'bytes': binary.stat().st_size}


def allocator_resolution(metadata, root):
    expected = {'parrot-scheme-rust': root / 'crates/scheme/Cargo.toml',
                'num-bigint': root / 'third_party/num-bigint-0.4.8/Cargo.toml'}
    resolved = {}
    for name, manifest in expected.items():
        packages = [p for p in metadata['packages'] if p['name'] == name]
        if (len(packages) != 1 or packages[0]['source'] is not None
                or Path(packages[0]['manifest_path']) != manifest):
            return {}
        resolved[name] = str(manifest.relative_to(root))
    return resolved


def main():
    if ROOT != (Path.home() / 'parrot/lang/scheme'):
        raise SystemExit('只允许在指定远端执行')
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--report', required=True, type=Path)
    parser.add_argument('--reference', required=True, type=Path)
    parser.add_argument('--migration', required=True, type=Path)
    parser.add_argument('--reuse-std', type=Path, help='复核同一候选、平台和命令已完成的标准配置原始输出')
    args = parser.parse_args()
    report_path = (ROOT / args.report).resolve()
    report_path.relative_to(ROOT / 'docs/evidence')
    if report_path.exists():
        raise SystemExit('拒绝覆盖报告')
    reference_path, migration_path = [(ROOT / path).resolve() for path in [args.reference, args.migration]]
    for path in [reference_path, migration_path]:
        path.relative_to(ROOT / 'docs/progress/evidence')
    reference_bytes, migration_bytes = reference_path.read_bytes(), migration_path.read_bytes()
    reference, migration = json.loads(reference_bytes), json.loads(migration_bytes)
    reference_sha = hashlib.sha256(reference_bytes).hexdigest()
    migration_sha = hashlib.sha256(migration_bytes).hexdigest()
    before = source_digests()
    declarations = set(re.findall(r'^fn (java_\d+_\w+)\(', (ROOT/'crates/scheme/tests/java_language.rs').read_text(), re.M))
    expected = migration_names(migration, declarations)
    for path, checksum in ((reference_path, reference_sha), (migration_path, migration_sha)):
        receipt = json.loads(path.with_name('report.json').read_bytes())
        if receipt.get('passed') is not True or receipt.get('source_sha256') != checksum:
            raise ValueError('登记依据与验收原件不同')
    if (reference.get('failed') != 0 or not reference.get('unchanged_during_verification')
            or not reference.get('cases') or not all(case['passed'] for case in reference['cases'])
            or not matches_reference_sources(reference, before)
            or reference['total'] != reference.get('passed') or len(reference['cases']) != reference['total']
            or before != migration['source_digests']):
        raise SystemExit('需要同源码候选完整通过的固定差分和迁移证据')
    emulator = ROOT / '.env/qemu/8.2.2-ubuntu1.18/usr/bin/qemu-aarch64-static'
    sysroot = Path(subprocess.check_output(['rustc', '--print', 'sysroot'], text=True).strip())
    linker = sysroot / 'lib/rustlib/x86_64-unknown-linux-gnu/bin/rust-lld'
    if not emulator.is_file() or not linker.is_file():
        raise SystemExit('独立QEMU或Rust自带链接器缺失')
    emulator_sha, linker_sha = digest(emulator), digest(linker)
    temporary = ROOT / '.env/arm-emulation' / report_path.stem
    temporary.mkdir(parents=True, exist_ok=False)
    target_directory = temporary / 'cargo-target'
    environment = dict(os.environ)
    environment.update({
        'CARGO_TARGET_DIR': str(target_directory),
        'CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER': str(linker),
        'CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_RUSTFLAGS': target_rustflags(
            ROOT, '-C linker-flavor=ld.lld -C link-self-contained=yes'),
        'CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_RUNNER': str(emulator) + ' -cpu cortex-a72',
    })
    tool_digests = {str(path.relative_to(ROOT)): digest(path) for path in
                    [Path(__file__), ROOT / 'tools/compat.py', ROOT / 'tools/run_update_regression.py']}
    steps, cases, suites, products, allocator_cases = [], [], [], [], []
    allocator_dependencies = {}
    cli_product = None
    cli_passed = False
    prior = None
    reused = None
    if args.reuse_std:
        prior_path = args.reuse_std.resolve(strict=True)
        prior_path.relative_to(ROOT/'docs/evidence')
        prior = json.loads(prior_path.read_bytes())
        if (prior.get('source_unchanged') is not True or prior['source_digests'] != before
                or prior['target'] != TARGET or prior['cpu'] != 'cortex-a72'
                or prior['emulator_sha256'] != emulator_sha or prior['linker_sha256'] != linker_sha
                or prior['reference_sha256'] != reference_sha or prior['execution']['versions'] != context()['versions']
                or prior.get('rustflags') != environment['CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_RUSTFLAGS']
                or not prior['steps'] or prior['steps'][0]['exit_code'] != 0):
            raise ValueError('旧标准配置的运行身份或返回值不匹配')
        reused = {'report': str(prior_path.relative_to(ROOT)), 'sha256': digest(prior_path), 'step': 0}

    def run(command, timeout, cwd=ROOT):
        started = time.monotonic()
        try:
            result = subprocess.run(command, cwd=cwd, env=environment, capture_output=True,
                                    text=True, timeout=timeout)
            step = {'command': command, 'exit_code': result.returncode,
                    'stdout': result.stdout, 'stderr': result.stderr}
        except subprocess.TimeoutExpired as error:
            step = {'command': command, 'exit_code': 124, 'timed_out': True,
                    'stdout': str(error.stdout), 'stderr': str(error.stderr)}
        step['elapsed_seconds'] = time.monotonic() - started
        steps.append(step)
        return step

    for no_std in [False, True]:
        command = ['cargo', 'test', '--offline', '--locked', '--release', '--target', TARGET,
                   '-p', 'parrot-scheme-rust', '--lib', '--test', 'java_language',
                   '--test', 'java_runtime', '--test', 'language', '--test', 'properties',
                   '--test', 'library_profiles', '--test', 'sparse_symbols',
                   *(['--no-default-features'] if no_std else []),
                   '--', '--test-threads=4', '--format=pretty']
        print('ARM64语言套件: ' + ('no_std' if no_std else 'std'), flush=True)
        if not no_std and prior is not None:
            step = prior['steps'][0]
            if step['command'] != command:
                raise ValueError('旧标准配置命令不同')
            steps.append(step)
        else:
            step = run(command, 1800)
        summaries = re.findall(r'test result: \w+\. (\d+) passed; (\d+) failed; (\d+) ignored;.*?(\d+) filtered out;', step['stdout'])
        actual = set(re.findall(r'^test (\S+) \.\.\. ok$', step['stdout'], re.MULTILINE))
        # Generated language names are stable; runtime/unit cfg differs for no_std.
        expected.update(('symbols_with_sparse_escapes_round_trip_at_the_reader_token_limit',
                         'port_writers_and_readers_preserve_long_symbols_with_mixed_characters'))
        passed = (step['exit_code'] == 0 and len(summaries) == 7 and expected.issubset(actual)
                  and all(int(count) > 0 and int(failed) == int(ignored) == int(filtered) == 0
                          for count, failed, ignored, filtered in summaries))
        suites.append({'configuration': 'no_std' if no_std else 'std', 'passed': passed,
                       'tests': sum(int(count) + int(failed) for count, failed, _, _ in summaries),
                       'missing_generated_tests': sorted(expected - actual), 'summaries': summaries})
        print(json.dumps({key: value for key, value in suites[-1].items()
                          if key != 'missing_generated_tests'}
                         | {'missing_generated_tests': len(expected - actual)}), flush=True)
        if not passed:
            print(step['stdout'][-10000:] + step['stderr'][-10000:], flush=True)
            break
    if len(suites) == 2 and all(suite['passed'] for suite in suites):
        fixture = temporary / 'allocation-probe'
        (fixture / 'src').mkdir(parents=True)
        (fixture / 'src/main.rs').write_text(
            (ROOT / 'crates/scheme/tests/fixtures/heap_allocation_probe.rs').read_text()
            + '\nfn main() { run(std::env::args().nth(1).unwrap().parse().unwrap()); }\n')
        manifest = fixture / 'Cargo.toml'
        manifest.write_text('[package]\nname="scheme-arm-allocation-review"\nversion="0.0.0"\nedition="2024"\n'
                            '[workspace]\n[dependencies]\nparrot-scheme-rust={path="'
                            + str(ROOT / 'crates/scheme') + '"}\n')
        cargo = ['cargo', '--config', str(ROOT / '.cargo/scheme-dependencies.toml')]
        step = run([*cargo, 'generate-lockfile', '--offline', '--manifest-path', str(manifest)], 60)
        if step['exit_code'] == 0:
            step = run([*cargo, 'metadata', '--offline', '--locked', '--format-version', '1',
                        '--filter-platform', TARGET, '--manifest-path', str(manifest)], 90)
            if step['exit_code'] == 0:
                allocator_dependencies = allocator_resolution(json.loads(step['stdout']), ROOT)
        if allocator_dependencies:
            step = run([*cargo, 'build', '--offline', '--locked', '--release', '--target', TARGET,
                        '--manifest-path', str(manifest)], 600)
            if step['exit_code'] == 0:
                binary = target_directory / TARGET / 'release/scheme-arm-allocation-review'
                for threshold in [16384, 65536, 262144]:
                    step = run([str(emulator), '-cpu', 'cortex-a72', str(binary), str(threshold)], 60)
                    fields = step['stdout'].strip().split('\t')
                    allocator_cases.append({'threshold': threshold, 'passed': step['exit_code'] == 0
                                            and len(fields) == 4 and fields[0] == str(threshold)
                                            and fields[3] == 'true', 'stdout': step['stdout']})
    if len(allocator_cases) == 3 and all(case['passed'] for case in allocator_cases):
        step = run(['cargo', 'build', '--offline', '--locked', '--release', '--workspace', '--target', TARGET], 900)
        if step['exit_code'] == 0:
            release = target_directory / TARGET / 'release'
            artifacts = temporary / 'artifacts'
            artifacts.mkdir()
            products.append(snapshot_product(release / 'scheme-probe', artifacts))
            cli_product = snapshot_product(release / 'parrot-scheme-rust', artifacts)
            assert_public_binary(ROOT / cli_product['path'], ROOT)
            assert_public_binary(ROOT / products[0]['path'], ROOT)
            binary = ROOT / products[0]['path']
            if cli_product['arm64_elf']:
                step = run([str(emulator), '-cpu', 'cortex-a72', str(ROOT / cli_product['path']),
                            '-e', '(+ 40 2)'], 60, temporary)
                cli_product['smoke_step'] = len(steps) - 1
                cli_passed = step['exit_code'] == 0 and step['stdout'] == '42\n' and step['stderr'] == ''
            if products[0]['arm64_elf'] and cli_passed:
                program = temporary / 'case.ss'
                for index, original in enumerate(reference['cases']):
                    program.write_text(original['program'])
                    with tempfile.TemporaryDirectory(dir=temporary) as cwd:
                        step = run([str(emulator), '-cpu', 'cortex-a72', str(binary), str(program)], 60, cwd)
                    case = {'id': original['id'], 'passed': False}
                    if step['exit_code'] == 0 and not step['stderr']:
                        try:
                            case['arm'] = parse_probe(step['stdout'])
                            case['passed'] = case['arm'] == original['java']
                        except (ValueError, IndexError) as error:
                            case['protocol_error'] = str(error)
                    case['expected_java'] = original['java']
                    cases.append(case)
                    if (index + 1) % 100 == 0:
                        print(f'ARM共享语料 {index + 1}/{len(reference["cases"])}，失败{sum(not c["passed"] for c in cases)}', flush=True)
    unchanged = before == source_digests() and tool_digests == {
        name: digest(ROOT / name) for name in tool_digests}
    unchanged &= (reference_sha == digest(reference_path) and migration_sha == digest(migration_path)
                  and emulator_sha == digest(emulator) and linker_sha == digest(linker)
                  and all(p['sha256'] == digest(ROOT / p['path']) for p in products)
                  and (cli_product is None or cli_product['sha256'] == digest(ROOT / cli_product['path'])))
    success = (len(suites) == 2 and all(suite['passed'] for suite in suites)
               and len(cases) == reference['total'] and all(case['passed'] for case in cases)
               and bool(products) and all(item['arm64_elf'] for item in products) and cli_passed
               and len(allocator_cases) == 3 and all(case['passed'] for case in allocator_cases) and unchanged)
    data = {
        'schema_version': 2, 'success': success, 'cli_product': cli_product, 'reused_std': reused,
        'tests': sum(suite['tests'] for suite in suites) + len(cases) + len(allocator_cases) + int(cli_passed),
        'suites': suites, 'cases': cases, 'steps': steps, 'products': products,
        'allocator_cases': allocator_cases, 'allocator_dependencies': allocator_dependencies,
        'source_digests': before, 'source_unchanged': unchanged, 'tool_digests': tool_digests,
        'reference_sha256': reference_sha, 'migration_sha256': migration_sha,
        'emulator_sha256': emulator_sha, 'linker_sha256': linker_sha, 'execution': context(),
        'target': TARGET, 'cpu': 'cortex-a72',
        'rustflags': environment['CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_RUSTFLAGS'],
        'scope': 'QEMU用户态执行ARM64 musl的五类标准语言测试，std/no_std分别执行，并与固定JVM共享语料逐例比较。分配失败复用正式回归fixture，由宿主显式启动三个ARM子进程；未运行CLI多进程套件，未注册系统binfmt。不代表RK3576整机、MCU固件、板级内存或真实时延验收。',
    }
    with report_path.open('x') as output:
        json.dump(data, output, ensure_ascii=False, indent=2)
        output.write('\n')
    print(json.dumps({'success': success, 'tests': data['tests'], 'shared_cases': len(cases)}, ensure_ascii=False))
    return 0 if success else 1


if __name__ == '__main__':
    raise SystemExit(main())
