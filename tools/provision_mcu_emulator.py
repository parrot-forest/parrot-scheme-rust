#!/usr/bin/env python3
"""在项目.env解包并冻结Cortex-M模拟器及动态运行库，不安装系统包。"""
import argparse
from email.parser import Parser
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess

from evidence_context import context

ROOT = Path(__file__).resolve().parents[1]
VERSION = '1:8.2.2+ds-0ubuntu1.18'
SNAPSHOT = 'https://snapshot.ubuntu.com/ubuntu/20261124T000000Z/'
# 取自 mcu-emulator-provision-20261124-r02 的已验收包清单。
FROZEN = {
    'qemu-system-arm': ('q/qemu', VERSION, 'amd64', '06184a21b9c8dc573ab6d255e9826cc4732df90e56bd65c52e92ad640af4d60a'),
    'qemu-system-common': ('q/qemu', VERSION, 'amd64', '0a0b744f31e87d72dd0465436b8dfbb1ef9f574ecd0d5a2e9dd8c5cb7d0fef1f'),
    'qemu-system-data': ('q/qemu', VERSION, 'all', 'a14b88d864859bd61c8a3274971da4ecb7da6cec15be6c265d0d411f783d5f2e'),
    'libfdt1': ('d/device-tree-compiler', '1.7.0-2build1', 'amd64', '274d20dfab9d6b216b5de85446a93f6ce5b2cd82c847b8dfdc508577f76eb96a'),
    'libslirp0': ('libs/libslirp', '4.7.0-1ubuntu3.1', 'amd64', '4efa2d1c509de4d10fe965e86a3d864bf542996caf476d9111fd882c73857164'),
    'liburing2': ('libu/liburing', '2.5-1build1', 'amd64', 'c2aef62accee92a06263c3ad4ef46132c13e409b54296c44792a20491830a7b0'),
}
MISSING_PACKAGES = {
    'libaio.so.1t64': 'libaio1t64', 'libaio.so.1': 'libaio1t64',
    'libbpf.so.1': 'libbpf1', 'libfdt.so.1': 'libfdt1',
    'libibverbs.so.1': 'libibverbs1', 'libpmem.so.1': 'libpmem1',
    'librdmacm.so.1': 'librdmacm1t64', 'libslirp.so.0': 'libslirp0',
    'liburing.so.2': 'liburing2',
}


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def frozen_archive(name, version, cache, downloads, run):
    if name not in FROZEN:
        raise ValueError('缺少固定包: ' + name)
    directory, pinned, architecture, checksum = FROZEN[name]
    if version is not None and version != pinned:
        raise ValueError('固定版本不符: ' + name)
    filename = f"{name}_{pinned.split(':')[-1]}_{architecture}.deb"
    url = SNAPSHOT + 'pool/main/' + directory + '/' + filename
    archive = downloads / filename
    cached = cache / filename
    if cached.is_file():
        shutil.copyfile(cached, archive)
        source = 'cache'
    else:
        result = run(['curl', '--fail', '--location', '--silent', '--show-error',
                      '--proto', '=https', '--connect-timeout', '20', '--max-time', '90',
                      '--output', str(archive), url])
        if result.returncode:
            raise ValueError('快照下载失败: ' + name)
        source = 'snapshot'
    if digest(archive) != checksum:
        raise ValueError('固定包摘要不符: ' + name)
    return archive, dict(package=name, version=pinned, url=url, sha256=checksum,
                         bytes=archive.stat().st_size, source=source)


def main():
    if ROOT != (Path.home() / 'parrot/lang/scheme'):
        raise SystemExit('只允许指定远端')
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--id', required=True)
    parser.add_argument('--frozen', action='store_true', help='按固定版本和摘要从项目缓存或 Ubuntu 快照恢复')
    parser.add_argument('--report', required=True, type=Path)
    args = parser.parse_args()
    if not re.fullmatch('[a-zA-Z0-9_-]+', args.id):
        parser.error('编号非法')
    report = (ROOT / args.report).resolve()
    report.relative_to(ROOT / 'docs/evidence')
    if report.exists():
        parser.error('拒绝覆盖报告')
    work = ROOT / '.env/mcu-emulator' / args.id
    work.mkdir(parents=True, exist_ok=False)
    extracted = work / 'root'
    extracted.mkdir()
    downloads = work / 'downloads'
    downloads.mkdir()
    packages, steps, libraries = [], [], []

    def run(command, environment=None):
        result = subprocess.run(command, cwd=work, env=environment, text=True,
                                capture_output=True, timeout=120)
        steps.append({'command': command, 'exit_code': result.returncode,
                      'stdout': result.stdout, 'stderr': result.stderr})
        return result

    def indexed_archive(name, version):
        metadata = run(['apt-cache', 'show', name])
        if metadata.returncode:
            raise ValueError('无法读取包索引: ' + name)
        candidates = [Parser().parsestr(block) for block in metadata.stdout.split('\n\n') if block.strip()]
        selected = next((item for item in candidates if item['Package'] == name
                         and (version is None or item['Version'] == version)), None)
        if selected is None or not re.fullmatch('[0-9a-f]{64}', selected.get('SHA256', '')):
            raise ValueError('缺少固定包来源或摘要: ' + name)
        relative = selected['Filename']
        if not relative.startswith('pool/') or '..' in Path(relative).parts:
            raise ValueError('非法包来源')
        for index, base in enumerate(['https://archive.ubuntu.com/ubuntu/',
                                      'https://mirrors.aliyun.com/ubuntu/']):
            url = base + relative
            archive = downloads / (name + '-' + str(index) + '.deb')
            result = run(['curl', '--fail', '--location', '--silent', '--show-error',
                          '--proto', '=https', '--connect-timeout', '20', '--max-time', '90',
                          '--output', str(archive), url])
            if result.returncode == 0:
                break
        else:
            raise ValueError('下载失败: ' + name)
        if digest(archive) != selected['SHA256']:
            raise ValueError('包摘要不符: ' + name)
        return archive, {'package': name, 'version': selected['Version'], 'url': url,
                         'sha256': selected['SHA256'], 'bytes': archive.stat().st_size}

    def package(name, version=None):
        if args.frozen:
            archive, record = frozen_archive(name, version, ROOT / '.env/downloads', downloads, run)
        else:
            archive, record = indexed_archive(name, version)
        result = run(['dpkg-deb', '--extract', str(archive), str(extracted)])
        if result.returncode:
            raise ValueError('解包失败: ' + name)
        packages.append(record)

    success, error = False, None
    try:
        for name in ['qemu-system-arm', 'qemu-system-common', 'qemu-system-data']:
            package(name, VERSION)
        binary = extracted / 'usr/bin/qemu-system-arm'
        environment = dict(os.environ, LD_LIBRARY_PATH=':'.join(str(extracted / path) for path in
                           ['usr/lib/x86_64-linux-gnu', 'lib/x86_64-linux-gnu']))
        for _ in range(5):
            linked = run(['ldd', str(binary)], environment)
            missing = re.findall(r'^\s*(\S+)\s+=>\s+not found\s*$', linked.stdout, re.M)
            if not missing:
                break
            for name in sorted(set(missing)):
                if name not in MISSING_PACKAGES:
                    raise ValueError('未映射的缺失运行库: ' + name)
                package(MISSING_PACKAGES[name])
        else:
            raise ValueError('动态依赖未收敛')
        if linked.returncode or 'not found' in linked.stdout:
            raise ValueError('动态运行库解析失败')
        runtime = work / 'runtime'
        runtime.mkdir()
        paths = re.findall(r'^\s*(\S+)\s+=>\s+(/\S+)\s+\(', linked.stdout, re.M)
        loader_match = re.search(r'^\s*(/\S*ld-linux\S+)\s+\(', linked.stdout, re.M)
        if loader_match is None:
            raise ValueError('未定位动态加载器')
        paths.append(('ld-linux-x86-64.so.2', loader_match[1]))
        for name, original in paths:
            if Path(name).name != name:
                raise ValueError('非法运行库名称')
            source = Path(original).resolve(strict=True)
            destination = runtime / name
            shutil.copy2(source, destination)
            libraries.append({'name': name, 'source': str(source),
                              'sha256': digest(destination), 'bytes': destination.stat().st_size})
        loader = runtime / 'ld-linux-x86-64.so.2'
        prefix = [str(loader), '--library-path', str(runtime), str(binary), '-L',
                  str(extracted / 'usr/share/qemu')]
        isolated_environment = dict(os.environ)
        isolated_environment.pop('LD_LIBRARY_PATH', None)
        isolated_environment['QEMU_MODULE_DIR'] = str(extracted / 'usr/lib/x86_64-linux-gnu/qemu')
        version = run(prefix + ['--version'], isolated_environment)
        machines = run(prefix + ['-machine', 'help'], isolated_environment)
        success = (version.returncode == machines.returncode == 0
                   and 'version 8.2.2' in version.stdout and 'mps2-an500' in machines.stdout)
        manifest = {'schema_version': 1, 'success': success,
                    'prefix': prefix, 'environment': {'QEMU_MODULE_DIR': isolated_environment['QEMU_MODULE_DIR']},
                    'binary': str(binary.relative_to(ROOT)), 'binary_sha256': digest(binary),
                    'packages': packages, 'libraries': libraries}
        with (work / 'manifest.json').open('x') as stream:
            json.dump(manifest, stream, ensure_ascii=False, indent=2)
    except Exception as failure:
        error = type(failure).__name__ + ': ' + str(failure)
    data = {'schema_version': 1, 'success': success, 'tests': 2,
            'error': error, 'packages': packages, 'libraries': libraries, 'steps': steps,
            'manifest': str((work / 'manifest.json').relative_to(ROOT)), 'execution': context(),
            'scope': '仅准备项目私有的QEMU系统模拟器，解包已核对SHA256的Ubuntu包并复制冻结动态依赖；不运行维护脚本、不注册binfmt、不安装系统包。版本与MPS2 AN500机型可用性不等于固件启动、语言执行或真机验收。'}
    with report.open('x') as stream:
        json.dump(data, stream, ensure_ascii=False, indent=2)
    print(json.dumps({'success': success, 'error': error, 'manifest': data['manifest']}, ensure_ascii=False))
    return 0 if success else 1


if __name__ == '__main__':
    raise SystemExit(main())
