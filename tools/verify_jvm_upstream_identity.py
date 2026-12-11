#!/usr/bin/env python3
"""核对唯一 JVM 上游目录的当前内容与冻结快照逐字节一致。

来源配置只固定归档摘要；本工具再从来源目录重新读取每个文件，
确认运行、审查和差分所用的 602 个文件确实就是当前目录的内容。
"""
import hashlib
import json
import sys
from pathlib import Path

import current_jvm
from evidence_context import context

ROOT = current_jvm.ROOT


def digest(data):
    return hashlib.sha256(data).hexdigest()


def main():
    parser = __import__('argparse').ArgumentParser(description=__doc__)
    parser.add_argument('--report', required=True, type=Path)
    parser.add_argument(
        '--upstream',
        type=Path,
        help='远端镜像工作区的绝对路径；默认按来源配置解析 ../languages/parrot-scheme-jvm',
    )
    args = parser.parse_args()
    manifest_path = current_jvm.current_manifest()
    manifest = json.loads(manifest_path.read_bytes())
    config = json.loads(current_jvm.CONFIG.read_bytes())
    archive = manifest_path.with_name('input.tar')
    if digest(archive.read_bytes()) != config['archive_sha256']:
        raise SystemExit('固定归档摘要与来源配置不同')
    upstream = (
        args.upstream.expanduser().resolve(strict=True)
        if args.upstream
        else (ROOT / config['upstream']).resolve(strict=True)
    )
    if Path(__import__('subprocess').check_output(
            ['git', '--no-optional-locks', '-C', str(upstream), 'rev-parse', '--show-toplevel']
    ).decode().strip()) != upstream:
        raise SystemExit('来源目录不是独立的 Git 工作区根')
    head = __import__('subprocess').check_output(
        ['git', '--no-optional-locks', '-C', str(upstream), 'rev-parse', 'HEAD']
    ).decode().strip()
    status = __import__('subprocess').check_output(
        ['git', '--no-optional-locks', '-C', str(upstream), 'status', '--porcelain=v1', '--untracked-files=all']
    ).decode().splitlines()
    missing, mismatched, mode_mismatched = [], [], []
    checked = 0
    for name, expected in manifest['files'].items():
        path = upstream / name
        if not path.is_file():
            missing.append(name)
            continue
        if digest(path.read_bytes()) != expected:
            mismatched.append(name)
            continue
        mode = 0o755 if path.stat().st_mode & 0o111 else 0o644
        if mode != manifest['modes'][name]:
            mode_mismatched.append(name)
            continue
        checked += 1
    success = (
        head == manifest['base_commit']
        and status == manifest['status']
        and not missing
        and not mismatched
        and not mode_mismatched
        and checked == len(manifest['files'])
    )
    report = {
        'success': success,
        'tests': len(manifest['files']),
        'checks': [
            {'name': 'commit', 'passed': head == manifest['base_commit'], 'value': head},
            {'name': 'status', 'passed': status == manifest['status'], 'value': status},
            {'name': 'content', 'passed': not mismatched and not missing,
             'files': checked, 'missing': missing, 'mismatched': mismatched},
            {'name': 'modes', 'passed': not mode_mismatched, 'mismatched': mode_mismatched},
        ],
        'upstream': config['upstream'],
        'resolved_upstream': (
            str(upstream.relative_to(ROOT))
            if upstream.is_relative_to(ROOT)
            else '<remote-build-root>/../parrot-scheme-jvm'
        ),
        'archive_sha256': config['archive_sha256'],
        'manifest_sha256': config['manifest_sha256'],
        'execution': context(),
        'scope': (
            '唯一 JVM 上游目录的当前提交、工作区状态、文件内容与可执行位逐项对照固定快照。'
            '只证明来源身份一致，不替代语言对齐、测试迁移或发行验收。'
        ),
    }
    text = json.dumps(report, ensure_ascii=False, indent=2) + '\n'
    args.report.parent.mkdir(parents=True, exist_ok=True)
    args.report.write_text(text)
    print(json.dumps({'success': success, 'files': checked}, ensure_ascii=False))
    return 0 if success else 1


if __name__ == '__main__':
    sys.exit(main())
