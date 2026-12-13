"""复用已通过安装验收的归档，在包外执行当前全部共享程序及同源 SDK 示例。"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tarfile
import tempfile

from current_jvm import current_corpus_identity
from evidence_context import context
from install_release import read_archive
from progress_evidence import differential_passed
from run_update_regression import source_digests
from shared_examples import verify as verify_examples


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def main():
    root = Path.cwd().resolve()
    if root != Path.home() / 'parrot/lang/scheme':
        raise SystemExit('仅允许在指定远端运行')
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--batch', required=True)
    parser.add_argument('--install', required=True, type=Path)
    parser.add_argument('--sdk', required=True, type=Path)
    parser.add_argument('--reference', required=True, type=Path)
    args = parser.parse_args()
    if not re.fullmatch('[a-z0-9-]+', args.batch):
        parser.error('批次名无效')
    for path in (args.install, args.sdk, args.reference):
        path.resolve(strict=True).relative_to(root / 'docs')
    report = root / 'docs/evidence' / (args.batch + '-cli-archive.json')
    archive = root / 'dist' / ('parrot-scheme-' + args.batch + '-linux-x86_64.tar.gz')
    if report.exists() or archive.exists():
        parser.error('报告或归档已存在')
    inputs = {name: sha(path) for name, path in (
        ('install', args.install), ('sdk', args.sdk), ('reference', args.reference),
        ('harness', Path(__file__)))}
    fixed = source_digests(root)
    install, sdk, reference = [json.loads(p.read_bytes()) for p in (
        args.install, args.sdk, args.reference)]
    result = dict(success=False, execution=context(), inputs=inputs, observations=[],
                  source_digests=fixed, shared_examples={})
    try:
        assert install['success'] and sdk['success'] and differential_passed(reference)
        assert install['source_unchanged'] and sdk['source_unchanged']
        assert fixed == install['source_digests'] == sdk['source_digests'] == reference['source_digests']
        identity = current_corpus_identity(reference)
        assert sdk['shared_examples']['archive_sha256'] == identity['archive_sha256']
        selected, = [row for row in install['artifacts'] if Path(row['path']).name == 'candidate.tar.gz']
        source = root / selected['path']
        assert sha(source) == selected['sha256']
        manifest, payload = read_archive(source)
        expected_binary = selected['binary_sha256']
        assert manifest['files'][manifest['executable']]['sha256'] == expected_binary
        sdk_archive = root / sdk['archive']
        assert sha(sdk_archive) == sdk['archive_sha256']
        result.update(corpus_reference=identity, install_sha256=inputs['install'],
                      sdk_sha256=inputs['sdk'], binary_sha256=expected_binary,
                      planned_cases=len(reference['cases']))
        with tempfile.TemporaryDirectory(dir=root / '.env', prefix=args.batch + '-cli-') as directory:
            work = Path(directory)
            extracted = work / 'cli'
            extracted.mkdir()
            for name, data in payload.items():
                target = extracted / name
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_bytes(data)
                target.chmod(manifest['files'][name]['mode'])
            binary = extracted / manifest['executable']
            assert sha(binary) == expected_binary
            for index, case in enumerate(reference['cases'], 1):
                with tempfile.TemporaryDirectory(dir=work) as scenario:
                    cwd = Path(scenario)
                    program = cwd / 'differential.ss'
                    program.write_text(case['program'])
                    process = subprocess.run([binary, program], cwd=cwd, input=b'',
                                             capture_output=True, timeout=90)
                expected = case['java']
                output = expected['output']
                if expected['error'] is None and expected['exit_status'] is None:
                    output += ''.join(value + '\n' for value in expected['values'])
                code = 1 if expected['error'] else (expected['exit_status'] or 0) & 255
                stdout = process.stdout.decode('utf-8')
                stderr = process.stderr.decode('utf-8')
                # CLI 带源码位置的错误文本可比嵌入式报告更丰富；错误类别不可改变。
                error_ok = (f'[{expected["error"]}]' in stderr.splitlines()[0]
                            if expected['error'] and stderr else not expected['error'] and not stderr)
                passed = process.returncode == code and stdout == output and error_ok
                result['observations'].append(dict(id=case['id'], passed=passed,
                    code=process.returncode, stdout=stdout, stderr=stderr,
                    expected=dict(code=code, stdout=output, error=expected['error'])))
                if index % 200 == 0:
                    print(f'解包CLI共享程序 {index}/{len(reference["cases"])}', flush=True)
            assert all(row['passed'] for row in result['observations']), '解包CLI共享程序结果不符'
            with tarfile.open(sdk_archive) as packaged:
                packaged.extractall(work, filter='data')
            kit = work / 'parrot-scheme-sdk'
            assert source_digests(kit) == fixed
            verify_examples(root, kit, binary, result['shared_examples'])
            assert sha(binary) == expected_binary
        assert sha(source) == selected['sha256'] and sha(sdk_archive) == sdk['archive_sha256']
        assert fixed == source_digests(root) and inputs == {name: sha(path) for name, path in (
            ('install', args.install), ('sdk', args.sdk), ('reference', args.reference),
            ('harness', Path(__file__)))}
        # 发布同一已验证安装包的字节，不另行构建或改变清单。
        with archive.open('xb') as target, source.open('rb') as origin:
            shutil.copyfileobj(origin, target)
            target.flush()
            os.fsync(target.fileno())
        assert sha(archive) == selected['sha256']
        result.update(success=True, tests=len(result['observations']) + len(result['shared_examples']['cases']),
                      source_unchanged=True, archive=str(archive.relative_to(root)), archive_sha256=sha(archive),
                      scope='同一安装验收归档解包后执行当前全部共享程序，逐项核对输出、值、错误类别及退出状态；另用同源SDK中的20个共享示例验证解包CLI。CLI包与已验安装包逐字节相同。')
    except Exception as error:
        result.update(error=str(error), source_unchanged=fixed == source_digests(root),
                      tests=len(result['observations']), failed_cases=[r['id'] for r in result['observations'] if not r['passed']])
    finally:
        with report.open('x') as stream:
            json.dump(result, stream, ensure_ascii=False, indent=2)
    print(json.dumps({key: result.get(key) for key in ('success', 'tests', 'failed_cases', 'archive')}, ensure_ascii=False))
    return 0 if result['success'] else 1


if __name__ == '__main__':
    raise SystemExit(main())
