#!/usr/bin/env python3
"""验证 Rust 静态边界；正例必须成功，反例必须返回预期诊断码，不能以任意编译失败充数。"""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
from evidence_context import context

ROOT = Path(__file__).resolve().parents[1]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--report", type=Path, help="将本批结果保存至新的证据文件")
    args = parser.parse_args()
    destination = args.report or ROOT / "docs/evidence/rust-contracts.json"
    if args.report:
        destination.resolve().relative_to((ROOT / "docs/evidence").resolve())
        if destination.exists():
            parser.error("证据文件已存在")
    build = subprocess.run(['cargo', 'build', '--offline', '--locked', '-p', 'parrot-scheme-rust',
                            '--message-format=json'], cwd=ROOT, capture_output=True, text=True, timeout=300)
    if build.returncode:
        print(build.stderr)
        return build.returncode
    library = None
    artifacts = {}
    for line in build.stdout.splitlines():
        message = json.loads(line)
        if message.get('reason') == 'compiler-artifact':
            artifact = next((Path(p) for p in message['filenames'] if p.endswith('.rlib')), None)
            if artifact is not None:
                artifacts[message['target']['name']] = artifact
                if message['target']['name'] == 'parrot_scheme_rust':
                    library = artifact
    if library is None:
        raise RuntimeError('Missing successful core library build artifact')
    dependencies = library.parent / 'deps' if (library.parent / 'deps').is_dir() else library.parent
    output = ROOT / '.env/contracts'
    output.mkdir(parents=True, exist_ok=True)
    catalog = json.loads((ROOT / 'compat/contracts.json').read_text())
    cases = []
    for case in catalog['cases']:
        source = ROOT / 'compat/contracts' / (case['id'] + '.rs')
        compiled_source = source
        internal_sha256 = None
        if case.get('internal_op') or case.get('internal_function'):
            compiler = (ROOT / 'crates/scheme/src/compiler.rs').read_text()
            start = compiler.index('type ValueBindingGroup = ')
            end = compiler.index('\npub(crate) struct Program', start) if case.get('internal_function') else compiler.index('\n#[derive(Clone, Debug, Default)]\npub(crate) struct Function', start)
            declaration = compiler[start:end]
            internal_sha256 = hashlib.sha256(declaration.encode()).hexdigest()
            # 使用实现里的确切指令声明；不构造或执行宏计划，仅检查操作数字段类型。
            prelude = ('use parrot_scheme_rust::{Datum as RuntimeDatum, Error, SourceSpan};\n'
                       'use std::collections::BTreeMap;\n'
                       '// compiler.rs uses the crate-local one-parameter Result alias.\n'
                       '// Recreate that alias in the standalone contract crate.\n'
                       'type Result<T> = core::result::Result<T, Error>;\n'
                       'mod syntax { #[derive(Clone, Debug)] pub enum Plan {} }\n'
                       'mod name_table { #[derive(Clone, Debug, Default)] pub struct NameTable<T>(core::marker::PhantomData<T>); }\n')
            # The extracted compiler declarations are compiled outside the defining
            # crate, so their crate-private allocation diagnostic constructor is not
            # visible.  Preserve the same public error kind/message semantics through
            # the public constructor while keeping the declaration under test intact.
            declaration = declaration.replace(
                'Error::allocation_failed(',
                'Error::try_message(parrot_scheme_rust::ErrorKind::Resource, ',
            )
            compiled_source = output / (case['id'] + '.rs')
            compiled_source.write_text(prelude + declaration + '\n' + source.read_text())
        command = ['rustc', '--edition=2024', '--crate-name', 'contract_' + case['id'], '--emit=metadata',
                   '--error-format=json', '--out-dir', str(output), '-L', 'dependency=' + str(dependencies),
                   '--extern', 'parrot_scheme_rust=' + str(library), str(compiled_source)]
        if case.get('internal_op') or case.get('internal_function'):
            # 使用本次 Cargo 构建实际解析的依赖，不能选目录内任意旧 rlib。
            shared = artifacts.get('triomphe')
            if shared is None:
                raise RuntimeError('Missing triomphe build artifact for compiler contracts')
            command.extend(['--extern', 'triomphe=' + str(shared)])
        run = subprocess.run(command, cwd=ROOT, capture_output=True, text=True, timeout=60)
        diagnostics = []
        for line in run.stderr.splitlines():
            try:
                diagnostic = json.loads(line)
            except json.JSONDecodeError:
                continue
            if diagnostic.get('level') == 'error' and diagnostic.get('code'):
                diagnostics.append(diagnostic['code']['code'])
        expected = case.get('error')
        passed = run.returncode == 0 if expected is None else run.returncode != 0 and diagnostics and all(code == expected for code in diagnostics)
        cases.append({**case, 'passed': passed, 'command': command, 'exit_code': run.returncode,
                      'source_sha256': hashlib.sha256(source.read_bytes()).hexdigest(),
                      'internal_op_sha256': internal_sha256,
                      'diagnostic_codes': diagnostics, 'stderr': run.stderr})
        print(case['id'] + ': ' + ('通过' if passed else '失败'), flush=True)
    report = {'schema_version': 1, 'execution': context(), 'cases': cases,
              'passed': all(case['passed'] for case in cases)}
    with destination.open("x" if args.report else "w", encoding="utf-8") as output:
        json.dump(report, output, ensure_ascii=False, indent=2)
        output.write("\n")
    return 0 if report['passed'] else 1


if __name__ == '__main__':
    raise SystemExit(main())
