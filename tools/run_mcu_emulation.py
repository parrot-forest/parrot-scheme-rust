#!/usr/bin/env python3
"""执行Cortex-M7无OS固件中的真实Scheme核心，保留启动及独立语义结果。"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import struct
import subprocess
import time

from evidence_context import context
from public_build_inputs import assert_public_binary, target_rustflags
from run_update_regression import matches_reference_sources, source_digests

ROOT = Path.cwd().resolve()
EXPECTED = ['big-integer', 'rational', 'tail-call', 'hygiene', 'syntax-case',
            'multiple-values', 'dynamic-wind', 'continuation', 'condition', 'record',
            'unicode', 'hashtable', 'bytevector', 'memory-port', 'r6rs-program',
            'root-gc', 'cancel-recovery', 'native-extension', 'list-shape-slices', 'bytevector-equality-slices', 'bytevector-copy-slices',
            'list-conversion-slices', 'utf-conversion-slices', 'normalization-slices', 'sliced-work-budget', 'reader-comment-depth', 'stream-allocation-recovery']
BASE_CASES = [name for name in EXPECTED if name in {
    'big-integer', 'rational', 'tail-call', 'hygiene', 'multiple-values', 'dynamic-wind',
    'continuation', 'root-gc', 'cancel-recovery', 'native-extension', 'list-shape-slices', 'sliced-work-budget',
    'reader-comment-depth', 'stream-allocation-recovery'}]


def emulation_timeout(shared_cases):
    # 完整 JVM 语料在共享构建机上可能超过十分钟。
    return 1800 if shared_cases else 600


def parse_list_shape(output):
    rows = [line.split('\t') for line in output.splitlines() if line.startswith('LIST-SHAPE\t')]
    if len(rows) != 2:
        return None
    result = {}
    for name, row in zip(('length', 'list?'), rows):
        if len(row) != 5 or row[1] != name or not all(re.fullmatch(r'[0-9]{1,2}', n) for n in row[2:]):
            return None
        small, large, cancelled = map(int, row[2:])
        if not 0 < small < large < 64 or large - small != 5 or cancelled != 3:
            return None
        result[name] = dict(yields_65=small, yields_385=large, cancel_event=cancelled)
    return result


def parse_reader_slices(output, base_profile):
    def row(name):
        matches = [line.split('\t')[1:] for line in output.splitlines() if line.startswith(name + '\t')]
        if len(matches) == 1 and all(re.fullmatch(r'[0-9]{1,10}', s) for s in matches[0]):
            return list(map(int, matches[0]))
        return []

    depth = row('COMMENT-DEPTH')
    reader = row('STREAM-RECOVERY')
    if (len(depth) != 2 or depth[0] < 1 or depth[1] != depth[0] + 1 or len(reader) != 4
            or reader[0] != 4096 or reader[1] < 1 or reader[2:] != [42, 71]):
        return None
    yields = row('BYTEVECTOR-SLICES')
    copies = row('BYTEVECTOR-COPY-SLICES')
    conversions = [line.split('\t')[1:] for line in output.splitlines() if line.startswith('LIST-CONVERSION\t')]
    if base_profile:
        if conversions or any(s.startswith(('BYTEVECTOR-SLICES\t', 'BYTEVECTOR-COPY-SLICES\t')) for s in output.splitlines()):
            return None
    elif ([fields[0] for fields in conversions] != ['list->string', 'u8-list->bytevector']
          or any(len(fields) != 3 or not all(re.fullmatch(r'[0-9]{1,3}', x) for x in fields[1:])
                 or not 0 < int(fields[1]) < int(fields[2]) < 64 or int(fields[2]) - int(fields[1]) != 4
                 for fields in conversions)):
        return None
    elif (len(copies) != 2 or copies[0] == 0 or copies[1] != copies[0] + 2
          or len(yields) != 4 or yields[0] == 0
          or yields[1:] != [yields[0] + 1, yields[0] + 2, yields[0] + 2]):
        return None
    return dict(accepted_depth=depth[0], rejected_depth=depth[1], stream_offset=reader[0],
                rejected_allocations=reader[1], resumed_values=reader[2:], bytevector_yields=yields,
                bytevector_copy_yields=copies, list_conversion_yields={name: [int(a), int(b)] for name, a, b in conversions})


def parse_work_evidence(output):
    rows = [line.split('\t') for line in output.splitlines() if line.startswith('SLICED-WORK\t')]
    if len(rows) != 1 or len(rows[0]) != 5 or not all(re.fullmatch(r'[0-9]{1,20}', item) for item in rows[0][1:]):
        return None
    limit, yields, consumed, recovered = map(int, rows[0][1:])
    if limit != 2000 or consumed != limit or not 2 <= yields <= consumed or not 0 < recovered < consumed:
        return None
    return dict(work_limit=limit, yielded_slices=yields, final_work=consumed, next_evaluation_work=recovered)


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def parse_stack_evidence(output):
    rows = [line.split('\t') for line in output.splitlines() if line.startswith('STACK\t')]
    checks = [line for line in output.splitlines() if line.startswith('STACK-CHECK\t')]
    if len(rows) != 1 or checks != ['STACK-CHECK\tPASS'] or len(rows[0]) != 5:
        return None
    try:
        total, used, untouched, guard = map(int, rows[0][1:])
    except ValueError:
        return None
    if (total != 1048576 or used <= 0 or untouched < guard or guard != 256
            or used + untouched != total or any(value % 4 for value in [used, untouched])):
        return None
    return {'reserved_bytes': total, 'observed_used_bytes': used,
            'untouched_bytes': untouched, 'guard_bytes': guard,
            'guard_intact': True, 'corruption_self_check': True}


def parse_fail_stop_evidence(output, exit_code):
    lines = output.splitlines()
    armed = [index for index, line in enumerate(lines) if line.startswith('OOM-PROBE\t')]
    injected = [index for index, line in enumerate(lines) if line.startswith('OOM-INJECTED\t')]
    panics = [index for index, line in enumerate(lines) if line.startswith('PANIC\t')]
    messages = [(index, match) for index, line in enumerate(lines)
                if (match := re.search(r'(?:^|\t)memory allocation of (\d+) bytes failed$', line))]
    if (exit_code != 1 or len(armed) != 1 or len(injected) != 1 or len(panics) != 1
            or len(messages) != 1
            or lines[armed[0]] != 'OOM-PROBE\tARMED'
            or lines[injected[0]] != 'OOM-INJECTED\t1024\t1'
            or int(messages[0][1].group(1)) not in {0, 1024} or messages[0][0] < panics[0]
            or not armed[0] < injected[0] < panics[0]
            or lines.count('STACK-CHECK\tPASS') != 1
            or any(line.startswith(('CASE\t', 'SHARED\t', 'COMPLETE\t', 'TRAP')) for line in lines)):
        return None
    return {'requested_bytes': 1024, 'alignment': 1, 'allocator_returned_null': True,
            'terminal_diagnostic': True, 'exit_code': exit_code,
            'runtime_reported_bytes': int(messages[0][1].group(1)),
            'diagnostic_size_matches_request': messages[0][1].group(1) == '1024'}


def main():
    if ROOT != (Path.home() / 'parrot/lang/scheme'):
        raise SystemExit('只允许指定远端')
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--report', required=True, type=Path)
    parser.add_argument('--emulator', required=True, type=Path)
    parser.add_argument('--reference', type=Path)
    parser.add_argument('--case-prefix', help='仅重放参考报告中 ID 以指定前缀开头的用例')
    parser.add_argument('--internal-heap', action='store_true', help='显式借用片内空余SRAM约3MiB，保留1MiB栈')
    parser.add_argument('--oom-fail-stop', action='store_true', help='拒绝启动后真实1024字节申请，验收终止策略')
    parser.add_argument('--base-profile', action='store_true', help='基础库与 1 MiB 堆配置的固件验证')
    args = parser.parse_args()
    if args.case_prefix is not None and (not args.reference or not args.case_prefix):
        parser.error('筛选共享用例需要指定参考报告和非空前缀')
    if args.oom_fail_stop and args.reference:
        parser.error('故障探针不能冒充共享语料验收')
    if args.base_profile and (args.reference or args.internal_heap or args.oom_fail_stop):
        parser.error('基础库单独使用1MiB堆，不接完整语料或其他配置')
    report = (ROOT / args.report).resolve()
    report.relative_to(ROOT / 'docs/evidence')
    if report.exists():
        parser.error('拒绝覆盖报告')
    emulator_path = (ROOT / args.emulator).resolve()
    emulator_path.relative_to(ROOT / '.env/mcu-emulator')
    emulator_bytes = emulator_path.read_bytes()
    emulator = json.loads(emulator_bytes)
    emulator_sha = hashlib.sha256(emulator_bytes).hexdigest()
    if not emulator.get('success') or sha(ROOT / emulator['binary']) != emulator['binary_sha256']:
        raise ValueError('模拟器身份不符')
    runtime = emulator_path.parent / 'runtime'
    for library in emulator['libraries']:
        if sha(runtime / library['name']) != library['sha256']:
            raise ValueError('模拟器运行库改变')
    before = source_digests()
    sources = {str(path.relative_to(ROOT)): sha(path)
               for path in (ROOT / 'examples/mcu-qemu').rglob('*') if path.is_file()}
    tool = sha(Path(__file__))
    source_checker = ROOT / 'tools/run_update_regression.py'
    checker_sha = sha(source_checker)
    target = ROOT / '.env/target-mcu-probe'
    environment = dict(os.environ, CARGO_TARGET_DIR=str(target))
    environment['CARGO_TARGET_THUMBV7EM_NONE_EABIHF_RUSTFLAGS'] = target_rustflags(ROOT)
    environment.update(emulator['environment'])
    reference, reference_path, reference_sha, corpus = None, None, None, None
    selected_cases = []
    if args.reference:
        reference_path = (ROOT / args.reference).resolve()
        reference_path.relative_to(ROOT / 'docs/progress/evidence')
        reference_bytes = reference_path.read_bytes()
        reference = json.loads(reference_bytes)
        reference_sha = hashlib.sha256(reference_bytes).hexdigest()
        if (reference.get('failed') != 0 or not reference.get('unchanged_during_verification')
                or not matches_reference_sources(reference, before)):
            raise ValueError('共享程序需要同源码全部通过的固定差分')
        if len(reference['cases']) != reference['total'] or reference['passed'] != reference['total']:
            raise ValueError('参考报告的执行数量不完整')
        selected_cases = [case for case in reference['cases']
                          if args.case_prefix is None or case['id'].startswith(args.case_prefix)]
        if not selected_cases:
            raise ValueError('没有匹配的共享用例')
        work = ROOT / '.env/mcu-corpus' / report.stem
        work.mkdir(parents=True, exist_ok=False)
        corpus = work / 'shared.rs'

        def literal(text):
            return '"' + ''.join(
                character if 32 <= ord(character) < 127 and character not in {'"', '\\'}
                else '\\u{' + format(ord(character), 'x') + '}' for character in text) + '"'

        rows = ['const SHARED_CASES: &[SharedCase] = &[']
        for case in selected_cases:
            expected = case['java']
            rows.append('SharedCase { id: ' + literal(case['id']) + ', source: '
                        + literal(case['program']) + ', output: ' + literal(expected['output'])
                        + ', values: &[' + ','.join(literal(v) for v in expected['values'])
                        + '], error: ' + ('None' if expected['error'] is None else
                                         'Some(' + literal(expected['error']) + ')')
                        + ', exit_status: ' + ('None' if expected['exit_status'] is None else
                                              'Some(' + str(expected['exit_status']) + ')') + ' },')
        rows.append('];')
        corpus.write_text('\n'.join(rows) + '\n')
        environment['SCHEME_MCU_CORPUS'] = str(corpus)
    features = (['internal-heap'] if args.internal_heap else []) + (['oom-fail-stop'] if args.oom_fail_stop else []) + (['base-profile'] if args.base_profile else [])
    command = ['cargo', 'build', '--offline', '--locked', '--release', '--manifest-path',
               'examples/mcu-qemu/Cargo.toml', '--target', 'thumbv7em-none-eabihf',
               *(['--features', ','.join(features)] if features else [])]
    steps = []

    def run(command, timeout):
        start = time.monotonic()
        try:
            result = subprocess.run(command, cwd=ROOT, env=environment, text=True,
                                    capture_output=True, timeout=timeout)
            step = {'command': command, 'exit_code': result.returncode,
                    'stdout': result.stdout, 'stderr': result.stderr}
        except subprocess.TimeoutExpired as failure:
            def decode(value):
                return value.decode(errors='replace') if isinstance(value, bytes) else value or ''
            step = {'command': command, 'exit_code': 124, 'timed_out': True,
                    'stdout': decode(failure.stdout), 'stderr': decode(failure.stderr)}
        step['elapsed_seconds'] = time.monotonic() - start
        steps.append(step)
        return step

    build = run(command, 600)
    cases, shared, memory, artifact, stack, fail_stop = [], [], None, None, None, None
    sliced_work = reader_slices = list_shape = None
    if build['exit_code'] == 0:
        artifacts = ROOT / '.env/mcu-artifacts' / report.stem
        artifacts.mkdir(parents=True, exist_ok=False)
        binary = artifacts / 'firmware.elf'
        shutil.copy2(target / 'thumbv7em-none-eabihf/release/parrot-scheme-mcu-probe', binary)
        assert_public_binary(binary, ROOT)
        header = binary.read_bytes()[:52]
        artifact = {'path': str(binary.relative_to(ROOT)), 'bytes': binary.stat().st_size,
                    'sha256': sha(binary), 'arm32_elf': header[:6] == b'\x7fELF\x01\x01'
                    and struct.unpack_from('<H', header, 18)[0] == 40}
        execution = run(emulator['prefix'] + [
            '-M', 'mps2-an500', '-cpu', 'cortex-m7', '-display', 'none', '-serial', 'none',
            '-monitor', 'none', '-semihosting-config', 'enable=on,target=native',
            '-kernel', str(binary)], emulation_timeout(selected_cases))
        output = execution['stdout'] + execution['stderr']
        sliced_work = parse_work_evidence(output)
        reader_slices = parse_reader_slices(output, args.base_profile)
        list_shape = parse_list_shape(output)
        stack = parse_stack_evidence(output)
        fail_stop = parse_fail_stop_evidence(output, execution['exit_code'])
        for line in output.splitlines():
            fields = line.split('\t')
            if len(fields) == 3 and fields[0] == 'CASE':
                cases.append({'name': fields[1], 'passed': fields[2] == 'PASS'})
            if len(fields) == 3 and fields[0] == 'MEMORY':
                memory = {'dropped_live_bytes': int(fields[1]), 'peak_requested_bytes': int(fields[2])}
            if len(fields) == 3 and fields[0] == 'SHARED':
                shared.append({'id': fields[1], 'passed': fields[2] == 'PASS'})
        expected_cases = BASE_CASES if args.base_profile else EXPECTED
        complete = [line for line in output.splitlines() if line.startswith('COMPLETE\t')] == [
            f'COMPLETE\t{len(expected_cases)}\tPASS']
        if args.base_profile:
            complete = complete and output.splitlines().count('PROFILE\tbase\t1048576') == 1
    else:
        complete = False
    unchanged = (before == source_digests() and tool == sha(Path(__file__)) and checker_sha == sha(source_checker)
                 and sha(emulator_path) == emulator_sha and sha(ROOT / emulator['binary']) == emulator['binary_sha256']
                 and all(sha(runtime / lib['name']) == lib['sha256'] for lib in emulator['libraries'])
                 and (reference_path is None or sha(reference_path) == reference_sha)
                 and (artifact is None or sha(ROOT / artifact['path']) == artifact['sha256'])
                 and sources == {str(path.relative_to(ROOT)): sha(path)
                                 for path in (ROOT / 'examples/mcu-qemu').rglob('*') if path.is_file()})
    shared_success = (not shared if reference is None else
                      [case['id'] for case in shared] == [case['id'] for case in selected_cases]
                      and all(case['passed'] for case in shared))
    success = (len(steps) == 2 and all(step['exit_code'] == 0 for step in steps)
               and artifact['arm32_elf'] and [case['name'] for case in cases] == expected_cases
               and all(case['passed'] for case in cases) and complete and memory is not None
               and memory['dropped_live_bytes'] == 0 and stack is not None and sliced_work is not None
               and reader_slices is not None and list_shape is not None and unchanged and shared_success)
    if args.oom_fail_stop:
        success = (len(steps) == 2 and build['exit_code'] == 0 and artifact['arm32_elf']
                   and fail_stop is not None and unchanged)
        cases = [{'name': 'allocator-oom-fail-stop', 'passed': success}]
    data = {'schema_version': 1, 'success': success,
            'tests': 1 if args.oom_fail_stop else len(BASE_CASES if args.base_profile else EXPECTED) + len(selected_cases),
            'passed': sum(case['passed'] for case in cases) + sum(case['passed'] for case in shared),
            'cases': cases, 'shared_cases': shared, 'memory': memory, 'stack': stack,
            'internal_heap_enabled': args.internal_heap,
            'oom_fail_stop_enabled': args.oom_fail_stop, 'fail_stop': fail_stop,
            'base_profile_enabled': args.base_profile,
            'planned_shared': len(selected_cases), 'case_prefix': args.case_prefix,
            'reference_total': reference['total'] if reference else 0,
            'executed_shared': len(shared),
            'unexecuted_shared': len(selected_cases) - len(shared),
            'first_unreported_shared': selected_cases[len(shared)]['id']
            if len(shared) < len(selected_cases) else None,
            'completion_record': complete,
            'sliced_work': sliced_work,
            'reader_slices': reader_slices, 'list_shape': list_shape,
            'emulation_timeout_seconds': emulation_timeout(selected_cases),
            'artifact': artifact, 'steps': steps, 'source_digests': before,
            'firmware_sources': sources, 'source_unchanged': unchanged,
            'tool_sha256': tool, 'source_checker_sha256': checker_sha, 'emulator_manifest_sha256': emulator_sha,
            'reference_sha256': reference_sha,
            'rustflags': environment['CARGO_TARGET_THUMBV7EM_NONE_EABIHF_RUSTFLAGS'],
            'public_inputs_sha256': sha(Path(__file__).with_name('public_build_inputs.py')),
            'generated_corpus_sha256': sha(corpus) if corpus else None,
            'execution': context(),
            'scope': 'QEMU MPS2 AN500 Cortex-M7的thumbv7em-none-eabihf无OS固件，16MiB外部RAM堆；internal_heap_enabled为true时额外借用片内空余SRAM约3MiB并保留1MiB栈，不能称为原16MiB配置通过。固件验证完整库预期、Reader深度及分配故障恢复、字节向量分片；可选固定共享语料逐项新建VM，比对JVM输出、值束、错误与退出状态，并检查销毁增量0。启动汇编在首个Rust帧前填充栈，结束扫描连续未触碰前缀并要求底部256字节保护区完整；启动自测实际破坏/恢复首字并检查检测有效。哨兵只能测本次执行观察量，不能证明任意输入最坏栈深、无栈溢出、ISR安全或MPU隔离。唯一缺文件场景注入只接受原固定文件名的夹具，不注入OS文件系统。semihosting仅做日志/退出。不是小RAM、真机、设备时延、全部R6RS输入或全域OOM验收。启动和allocator的必要unsafe限于独立示例。'}
    with report.open('x') as stream:
        if args.base_profile:
            data['scope'] = ('Cortex-M7无OS基础库配置及严格1MiB外部堆，不借用片内堆，验证Reader边界及持续拒绝分配后的续读、基础数值、控制、'
                             '宏卫生、Root/GC、取消恢复和原生扩展；保留1MiB栈并测哨兵。'
                             '只运行明确支持的基础库用例，不代表全部共享语料、完整R6RS配置或1MiB总RAM验收。')
        if args.oom_fail_stop:
            data['scope'] = ('独立无OS固件启动VM后持续拒绝后续分配，明确请求1024字节并验证allocator返回null、'
                             '无分配panic诊断及semihosting退出1，禁止后续用例完成标记。语言核心未改。'
                             '这是不可恢复OOM的终止策略，不是Resource恢复、同VM恢复、硬件复位或watchdog验收；'
                             '后续冷启动须另用独立正常固件报告，不从本报告推导成功。')
        json.dump(data, stream, ensure_ascii=False, indent=2)
    print(json.dumps({key: data[key] for key in ['success', 'passed', 'memory']}, ensure_ascii=False))
    if not success:
        for step in steps:
            print(step['stdout'][-2000:] + step['stderr'][-5000:])
    return 0 if success else 1


if __name__ == '__main__':
    raise SystemExit(main())
