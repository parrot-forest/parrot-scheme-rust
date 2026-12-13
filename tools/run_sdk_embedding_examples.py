"""以当前 JVM 原始嵌入程序和离线 SDK 的独立消费者核验相同宿主行为。"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile

from current_jvm import extract_current
from evidence_context import context
from host_sdk_consumer import configure_consumer, resolved_manifests
from jvm_cli_artifacts import current_cli
from run_update_regression import source_digests


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def owner_send_diagnostic(message):
    """接受闭包捕获 Engine 后违反 spawn 的 Send 约束的两种诊断链。"""
    rendered = message.get('rendered') or ''
    return (message.get('level') == 'error'
            and (message.get('code') or {}).get('code') == 'E0277'
            and any(text in message.get('message', '') for text in (
                'cannot be sent between threads safely',
                'cannot be shared between threads safely'))
            and 'Engine' in rendered and '`Send`' in rendered and 'spawn' in rendered
            and any(span.get('is_primary') and span.get('file_name') == 'examples/foreign_owner.rs'
                    and any('std::thread::spawn(move ||' in text.get('text', '')
                            for text in span.get('text', []))
                    for span in message.get('spans', [])))


def check_isolation_owner(consumer, cargo, env):
    fixture = consumer / 'examples'
    fixture.mkdir(exist_ok=True)
    probe = fixture / 'foreign_owner.rs'
    commands = {
        'evaluate': 'engine.evaluate("2")',
        'close': 'engine.close()',
    }
    errors = {}
    for operation, call in commands.items():
        probe.write_text(
            'use parrot_scheme_rust::Engine;\nfn main() {\n'
            '    let mut engine = Engine::default();\n'
            '    engine.evaluate("1").unwrap();\n'
            '    std::thread::spawn(move || { ' + call + '.unwrap(); }).join().unwrap();\n}\n')
        checked = subprocess.run([*cargo, 'check', '--offline', '--locked', '--example', 'foreign_owner',
                                  '--message-format=json'], cwd=consumer, env=env, text=True,
                                 capture_output=True, timeout=120)
        diagnostics = [entry['message'] for line in checked.stdout.splitlines()
                       for entry in [json.loads(line)] if entry.get('reason') == 'compiler-message']
        codes = [msg for msg in diagnostics if owner_send_diagnostic(msg)]
        if checked.returncode == 0 or not codes:
            raise ValueError(f'Engine 跨线程操作 {operation} 缺少 Send 所有权诊断')
        errors[operation] = [msg['message'] for msg in codes]
    return errors


def verify_host_contracts(root, stage, kit, env, result):
    consumer = stage / 'host-consumer'
    tests = consumer / 'tests'
    tests.mkdir(parents=True)
    fixtures = root / 'compat/host-registry-consumer'
    sources = sorted(fixtures.glob('*.rs'))
    invalid = fixtures / 'escaped_context.rs'
    suites = {path.stem: path for path in sources if path != invalid}
    if not invalid.is_file() or not {'mixed_cancellation', 'managed', 'calls'} <= suites.keys():
        raise ValueError('包外宿主测试来源缺失')
    detail = result['host_contracts'] = dict(fixture_sha256={p.name:sha(p) for p in sources}, runs=[])
    for path in suites.values():
        shutil.copyfile(path, tests / path.name)
    (consumer / 'Cargo.toml').write_text(
        '[workspace]\n[package]\nname="host-consumer"\nversion="0.0.0"\nedition="2024"\n'
        '[features]\ndefault=["std"]\nstd=["parrot-scheme-rust/std"]\n'
        '[dependencies]\nparrot-scheme-rust={default-features=false,path='
        + json.dumps(str(kit / 'crates/scheme')) + '}\n')
    expected = configure_consumer(kit, consumer)
    def cargo(*args, reject=False):
        cp = subprocess.run(['cargo', *args], cwd=consumer, env=env,
                            capture_output=True, text=True, timeout=600)
        detail['runs'].append(dict(command=cp.args, exit_code=cp.returncode, stdout=cp.stdout, stderr=cp.stderr))
        if reject and cp.returncode == 0:
            raise ValueError('宿主回调上下文逃逸应被编译器拒绝')
        if not reject:
            cp.check_returncode()
        return cp.stdout
    cargo('generate-lockfile', '--offline')
    metadata = json.loads(cargo('metadata', '--offline', '--locked', '--format-version', '1'))
    detail['resolved_manifests'] = resolved_manifests(metadata, expected)
    detail['passed_tests'] = {}
    for name, path in suites.items():
        expected_names = set(re.findall(r'^#\[test\]\s+fn (\w+)\(', path.read_text(), re.M))
        if name == 'mixed_cancellation':
            expected_names.update(re.findall(r'^#\[test\]\s+fn (\w+)\(', suites['managed'].read_text(), re.M))
        flags = [[], ['--no-default-features']] if name == 'calls' else [[]]
        for options in flags:
            output = cargo('test', '--offline', '--locked', *options, '--test', name)
            actual = re.findall(r'^test (\w+) \.\.\. ok$', output, re.M)
            if (not expected_names or sorted(expected_names) != sorted(actual) or
                    f'{len(actual)} passed; 0 failed; 0 ignored; 0 measured; 0 filtered out' not in output):
                raise ValueError(f'宿主测试逐名结果与 {path.name} 不符')
            detail['passed_tests'][name + ('/no_std' if options else '/std')] = actual
    src = consumer / 'src'
    src.mkdir()
    shutil.copyfile(invalid, src / 'main.rs')
    lines = cargo('check', '--offline', '--locked', '--bin', 'host-consumer', '--message-format=json', reject=True)
    errors = [row['message'] for row in map(json.loads, lines.splitlines())
              if row.get('reason') == 'compiler-message' and row['message']['level'] == 'error']
    if not errors or any((error.get('code') or {}).get('code') != 'E0521' or
                         not any(span['is_primary'] and any('Some(cx)' in t['text'] for t in span['text'])
                                 for span in error['spans']) for error in errors):
        raise ValueError('回调生存期反例未命中预期的 E0521 和源码位置')
    detail['rejected_escape'] = True
    return sum(map(len, detail['passed_tests'].values())) + 1


def main():
    # 验收工具可先在仓库外的隔离候选中复验；运行目录仍必须是指定远端。
    root = Path.cwd().resolve()
    if root != (Path.home() / 'parrot/lang/scheme'):
        raise SystemExit('请在指定远端运行')
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--sdk', type=Path, required=True)
    parser.add_argument('--report', type=Path, required=True)
    parser.add_argument('--host-contracts', action='store_true', help='同时运行 Rust SDK 包外通用宿主合同')
    args = parser.parse_args()
    for path in (args.sdk, args.report):
        if path.resolve().parent != root / 'docs/evidence':
            parser.error('需要项目证据目录内的文件')
    if args.report.exists():
        parser.error('报告已经存在')
    sdk = json.loads(args.sdk.read_bytes())
    archive = root / sdk['archive']
    snapshot, receipt, jar, artifacts = current_cli(root)
    assert sdk['success'] and sdk['source_unchanged'] and sha(archive) == sdk['archive_sha256']
    assert source_digests(root) == sdk['source_digests']
    assert sdk['shared_examples']['archive_sha256'] == snapshot['archive_sha256']
    result = dict(success=False, execution=context(), revision=snapshot['base_commit'],
                  archive_sha256=sdk['archive_sha256'], jvm_archive_sha256=snapshot['archive_sha256'],
                  jvm_receipt_sha256=sha(receipt), sdk_receipt_sha256=sha(args.sdk),
                  harness_sha256=sha(Path(__file__)), cases=[])
    try:
        with tempfile.TemporaryDirectory(dir=root / '.env') as stage:
            stage = Path(stage)
            jvm, selected = extract_current(stage)
            assert selected == snapshot
            subprocess.run(['tar', '-xzf', archive, '-C', stage], check=True)
            kit = stage / 'parrot-scheme-sdk'
            assert source_digests(kit) == sdk['source_digests']
            consumer = stage / 'consumer'
            consumer.mkdir()
            shutil.copyfile(kit / 'Cargo.lock', consumer / 'Cargo.lock')
            cargo = ['cargo', '--config', str(kit / '.cargo/config.toml')]
            env = dict(os.environ, CARGO_HOME=str(stage/'cache'), CARGO_TARGET_DIR=str(stage/'target'))
            manifest = ('[workspace]\n[package]\nname="embedding-contracts"\nversion="0.0.0"\nedition="2024"\n'
                        '[dependencies]\nparrot-scheme-rust={path='+json.dumps(str(kit/'crates/scheme'))+'}\n')
            cases = [('EmbeddingExample','basic'), ('EmbeddingContracts','contracts'),
                     ('NativeCatalogExample','catalog')]
            available = {p.stem for p in (jvm/'examples/embedding/src/main/java').glob('*.java')}
            if "EmbeddedIsolation" in available:
                cases.append(("EmbeddedIsolation", "isolation"))
            if available != {klass for klass, _ in cases}:
                raise ValueError(f'JVM 嵌入示例与 Rust 对照清单不符：{sorted(available)}')
            for _, name in cases:
                shutil.copyfile(root/'compat/embedding-examples'/f'{name}.rs', consumer/f'{name}.rs')
                manifest += f'[[bin]]\nname="{name}"\npath="{name}.rs"\n'
            (consumer/'Cargo.toml').write_text(manifest)
            subprocess.run(cargo+['generate-lockfile','--offline'], cwd=consumer, env=env, check=True)
            subprocess.run(cargo+['build','--bins','--locked','--offline'], cwd=consumer, env=env, check=True)
            for klass, name in cases:
                java_file = jvm/f'examples/embedding/src/main/java/{klass}.java'
                rust_bin = stage/'target/debug'/name
                row = dict(java_class=klass, java_source_sha256=sha(java_file),
                           rust_source_sha256=sha(consumer/f'{name}.rs'), rust_binary_sha256=sha(rust_bin))
                result['cases'].append(row)
                if name == 'isolation':
                    row['rust_foreign_owner'] = check_isolation_owner(consumer, cargo, env)
                for side, command in [('java',['java','-cp',str(jar),str(java_file)]), ('rust',[str(rust_bin)])]:
                    if name == 'isolation':
                        directory = stage / ('isolation-' + side)
                        directory.mkdir()
                        command.append(str(directory))
                        if side == 'java':
                            command.append(str(jar))
                    run = subprocess.run(command, cwd=consumer, capture_output=True, timeout=90)
                    row[side] = dict(exit_code=run.returncode, stdout=run.stdout.decode(), stderr=run.stderr.decode())
                assert row['java'] == row['rust'] and row['rust']['exit_code'] == 0 and not row['rust']['stderr'], klass
            count = verify_host_contracts(root, stage, kit, env, result) if args.host_contracts else 0
            assert current_cli(root) == (snapshot,receipt,jar,artifacts) and sha(archive) == result['archive_sha256']
            assert source_digests(kit) == sdk['source_digests'] == source_digests(root)
            result.update(success=True, tests=len(cases) + count, source_unchanged=True,
                          source_digests=sdk['source_digests'], upstream=snapshot['upstream'],
                          scope=f'当前 JVM {len(cases)} 个公开嵌入程序与空缓存 Rust 包外消费者。另执行 {count} 项 Rust 宿主合同。')
    finally:
        with args.report.open('x') as stream:
            json.dump(result, stream, ensure_ascii=False, indent=2)


if __name__ == '__main__':
    main()
