#!/usr/bin/env python3
"""在远端私有环境直接编译、执行冻结 JVM 的原始 JUnit 测试。"""
import hashlib
import json
import argparse
from pathlib import Path
import signal
import subprocess
import shutil
import tarfile
import urllib.request
import zipfile
import xml.etree.ElementTree as ET

from evidence_context import context
from jvm_cli_artifacts import fingerprints

ROOT = Path(__file__).resolve().parents[1]


def digests(root):
    return {str(p.relative_to(root)): hashlib.sha256(p.read_bytes()).hexdigest()
            for p in sorted(root.rglob('*')) if p.is_file()}


def main():
    from current_jvm import is_review_workspace
    if not is_review_workspace(ROOT):
        raise SystemExit('只允许在指定远端执行')
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--report', type=Path, help='新证据文件，默认由当前快照和修订类型确定')
    parser.add_argument('--java-patch', type=Path)
    parser.add_argument('--historical-reference', action='store_true', help='复现指定的历史批次')
    parser.add_argument('--deterministic-reference', action='store_true', help='按当前修正清单构建 JVM 兼容参考')
    parser.add_argument('--runtime-update', action='store_true',
                        help='在批准的确定性数学参考之上核验运行时增量')
    parser.add_argument('--reader-update', action='store_true', help='包含 11 月 27 日 Reader 增量及其父修订')
    parser.add_argument('--inline-scalar', action='store_true', help='包含 12 月 1 日标量转义及 REPL 增量')
    parser.add_argument('--port-read-all', action='store_true', help='包含自定义端口首次 EOF 及容量边界增量')
    parser.add_argument('--executor-pause', action='store_true', help='在端口修正版上纳入核心执行器暂停与恢复')
    parser.add_argument('--sparse-symbols', action='store_true', help='含最新符号打印规则与两个端口、边界测试')
    parser.add_argument('--division-limits', action='store_true', help='含精确除法返回值的位数限制与其原始测试')
    parser.add_argument('--scalar-ports', action='store_true', help='含 Unicode 标量、字符串输入端口和整数转换更新')
    parser.add_argument('--power-parity', action='store_true', help='含非精确实数幂与精确整数指数的奇偶性更新')
    parser.add_argument('--duplex-ports', action='store_true', help='含双向端口、转码方向切换与位置更新')
    parser.add_argument('--rationalize-wide', action='store_true', help='含 rationalize 私有宽区间端点与原始测试')
    parser.add_argument('--temporary-eof', action='store_true', help='含同步、异步和自定义端口的临时 EOF')
    parser.add_argument('--native-eol', action='store_true', help='含宿主行尾及打包 CLI 原始测试')
    parser.add_argument('--file-redirection', action='store_true', help='含已关闭外层端口的动态重定向恢复')
    parser.add_argument('--directory-suffix', action='store_true', help='含目录后缀及空路径的原始文件方法')
    parser.add_argument('--nondirectory-prefix', action='store_true', help='含非目录前缀的原始文件查询测试')
    parser.add_argument('--working-directory', action='store_true', help='含 Engine 宿主工作目录及跨阶段文件访问')
    parser.add_argument('--polar-projection', action='store_true', help='含极端精确半径和角度的极坐标投影')
    parser.add_argument('--blocked-file-operations', action='store_true', help='包含文件操作遇到非目录前缀时的原始合同')
    parser.add_argument('--inverse-circular', action='store_true', help='包含实数反三角函数分支与精确偏移新增用例')
    parser.add_argument('--ordered-traversal', action='store_true', help='含遍历时读取后续元素及续延重入合同')
    parser.add_argument('--binary32-rounding', action='store_true', help='含精确有理数直接写入单精度字节向量的合同')
    parser.add_argument('--collection-range', action='store_true', help='含现有集合的索引范围及整数字段宽度分类')
    parser.add_argument('--string-append-scalar', action='store_true', help='包含字符串追加的 Unicode 标量上限合同')
    parser.add_argument('--language-update', action='store_true', help='包含 12 月 4 日列表、位段、哈希表及库导入的修正参考')
    parser.add_argument('--port-range', action='store_true', help='包含端口读取计数与结果上限的修正参考')
    parser.add_argument('--equal-periods', action='store_true', help='包含循环结构等价关系与修改观察')
    parser.add_argument('--cons-star', action='store_true', help='包含长参数列表 cons* 及原版 JUnit')
    parser.add_argument('--upstream-archive', type=Path, help='直接执行项目私有目录中 git archive 导出的上游原版')
    parser.add_argument('--working-snapshot', type=Path, help='执行 .runtime 内的工作区快照，清单和同目录 input.tar 必须逐项匹配')
    parser.add_argument('--candidate-snapshot', type=Path, help='独立审查同一上游的新工作树，在独立批次运行原版测试')
    args = parser.parse_args()
    if args.deterministic_reference and args.historical_reference:
        parser.error('当前修正清单与历史参考不可同时选择')
    args.cons_star |= args.equal_periods
    args.port_range |= args.cons_star
    args.language_update |= args.port_range
    args.string_append_scalar |= args.language_update
    args.collection_range |= args.string_append_scalar
    args.binary32_rounding |= args.collection_range
    args.ordered_traversal |= args.binary32_rounding
    args.inverse_circular |= args.ordered_traversal
    args.blocked_file_operations |= args.inverse_circular
    args.polar_projection |= args.blocked_file_operations
    args.working_directory |= args.polar_projection
    args.nondirectory_prefix |= args.working_directory
    args.directory_suffix |= args.nondirectory_prefix
    args.file_redirection |= args.directory_suffix
    args.native_eol |= args.file_redirection
    args.temporary_eof |= args.native_eol
    args.rationalize_wide |= args.temporary_eof
    args.duplex_ports |= args.rationalize_wide
    args.power_parity |= args.duplex_ports
    args.scalar_ports |= args.power_parity
    args.division_limits |= args.scalar_ports
    args.sparse_symbols |= args.division_limits
    args.executor_pause |= args.sparse_symbols
    args.port_read_all |= args.executor_pause
    args.inline_scalar |= args.port_read_all
    args.reader_update |= args.inline_scalar
    if not args.historical_reference:
        from current_jvm import current_manifest
        active = current_manifest()
        if args.candidate_snapshot:
            candidate = args.candidate_snapshot.resolve(strict=True)
            candidate.relative_to(ROOT / '.runtime')
            if (args.working_snapshot or args.upstream_archive or args.deterministic_reference or args.report
                    or candidate.name != 'input.json' or candidate.parent == active.parent
                    or json.loads(candidate.read_bytes()).get('upstream') != json.loads(active.read_bytes())['upstream']):
                parser.error('候选需要同一 JVM 上游的独立快照，并使用候选专属的原版报告')
            active = candidate
        if args.upstream_archive or (args.working_snapshot and args.working_snapshot.resolve() != active):
            parser.error('上游原版验收使用 compat/current-jvm-source.json 指定的工作区')
        args.working_snapshot = active
        if args.report is None:
            flavor = 'reference' if args.deterministic_reference else 'original'
            args.report = Path('docs/evidence') / f'{active.parent.name}-{flavor}.json'
    elif args.candidate_snapshot:
        parser.error('候选使用当前 JVM 上游')
    elif args.report is None:
        args.report = Path('docs/evidence/jvm-original-review-r02.json')
    archived = args.upstream_archive or args.working_snapshot
    if args.upstream_archive and args.working_snapshot:
        parser.error('必须明确选择提交归档或工作区快照')
    if archived and (args.java_patch or args.reader_update or args.runtime_update):
        parser.error('上游原版与补丁修订必须分别验收')
    target = (ROOT / args.report).resolve()
    target.relative_to(ROOT / 'docs/evidence')
    if target.exists():
        raise SystemExit('报告已存在，复验请使用新批次')
    source = ROOT / '.runtime/upstream-jvm/2026-11-20'
    output = ROOT / '.env/jvm-review' / target.stem
    output.mkdir(parents=True, exist_ok=False)
    reference_patch = None
    archive_info = None
    snapshot = None
    if archived:
        if args.working_snapshot:
            manifest_path = args.working_snapshot.resolve(strict=True)
            manifest_path.relative_to(ROOT / '.runtime')
            snapshot = json.loads(manifest_path.read_bytes())
            archive = manifest_path.with_name('input.tar').resolve(strict=True)
            archive.relative_to(manifest_path.parent)
            if snapshot.get('kind') != 'working-tree' or not snapshot.get('files') or hashlib.sha256(archive.read_bytes()).hexdigest() != snapshot['archive_sha256']:
                parser.error('工作区快照来源或归档摘要不匹配')
        else:
            archive = args.upstream_archive.resolve(strict=True)
            archive.relative_to(ROOT / '.env')
        source = output / 'sources'
        with tarfile.open(archive, 'r:') as tree:
            if not all(m.isdir() or m.isreg() for m in tree.getmembers()):
                parser.error('上游源码归档只允许普通文件和目录')
            tree.extractall(source, filter='data')
        if snapshot is None:
            with archive.open('rb') as raw:
                commit = subprocess.check_output(['git', 'get-tar-commit-id'], stdin=raw, text=True).strip()
            archive_info = {'commit': commit, 'sha256': hashlib.sha256(archive.read_bytes()).hexdigest(),
                            'archive': str(archive.relative_to(ROOT))}
    elif args.runtime_update or args.reader_update:
        if args.java_patch:
            parser.error('--runtime-update 已包含已批准的父补丁')
        from jvm_runtime_update import prepare_update
        reference_patch = prepare_update(output / 'sources', reader_update=args.reader_update,
                                         inline_scalar=args.inline_scalar, port_read_all=args.port_read_all,
                                         executor_pause=args.executor_pause, sparse_symbols=args.sparse_symbols,
                                         division_limits=args.division_limits, scalar_ports=args.scalar_ports,
                                         power_parity=args.power_parity, duplex_ports=args.duplex_ports,
                                         rationalize_wide=args.rationalize_wide, temporary_eof=args.temporary_eof,
                                         native_eol=args.native_eol, file_redirection=args.file_redirection,
                                         directory_suffix=args.directory_suffix, nondirectory_prefix=args.nondirectory_prefix,
                                         working_directory=args.working_directory, polar_projection=args.polar_projection,
                                         blocked_file_operations=args.blocked_file_operations, inverse_circular=args.inverse_circular,
                                         ordered_traversal=args.ordered_traversal, binary32_rounding=args.binary32_rounding,
                                         collection_range=args.collection_range, string_append_scalar=args.string_append_scalar,
                                         language_update=args.language_update, port_range=args.port_range, cons_star=args.cons_star, equal_periods=args.equal_periods)
        source = Path(reference_patch['source_root'])
    elif args.java_patch:
        from jvm_reference_patch import prepare
        reference_patch = prepare(args.java_patch, output / 'sources')
        source = Path(reference_patch['source_root'])
    gson = ROOT / '.env/downloads/gson-2.10.1.jar'
    if not gson.exists():
        urllib.request.urlretrieve(
            'https://repo.maven.apache.org/maven2/com/google/code/gson/gson/2.10.1/gson-2.10.1.jar', gson)
    junit = ROOT / '.env/downloads/junit-platform-console-standalone-1.8.2.jar'
    deps = sorted((ROOT / '.runtime/upstream-dependencies').rglob('*.jar')) + [gson]
    main_classes, test_classes = output / 'main', output / 'test'
    main_classes.mkdir(exist_ok=True)
    test_classes.mkdir(exist_ok=True)
    before = digests(source)
    if snapshot is not None and before != snapshot['files']:
        parser.error('解包后的源码与工作区清单不同')
    current_math = None
    if args.deterministic_reference:
        from current_jvm import apply_math_reference
        current_math, before = apply_math_reference(source, before)
    report = {'execution': context(), 'source_before': before, 'steps': [],
              'current_reference_correction': current_math,
              'java_reference_patch': reference_patch}
    expected_methods = []
    executed_methods = []
    if archive_info:
        report['upstream_archive'] = archive_info
    if snapshot is not None:
        report['working_snapshot'] = {'base_commit': snapshot['base_commit'], 'archive_sha256': snapshot['archive_sha256'],
                                      'manifest_sha256': hashlib.sha256(manifest_path.read_bytes()).hexdigest()}
    verify_methods = bool(archived or args.port_read_all)
    if verify_methods:
        catalog_path = output / 'source-test-catalog.json'
        with catalog_path.open('xb') as catalog_file:
            subprocess.run(['java', ROOT / 'tools/JavaTestCatalog.java', source], stdout=catalog_file, check=True)
        expected_methods = sorted(m['id'] for m in json.loads(catalog_path.read_bytes())['methods'])
        report['catalog_sha256'] = hashlib.sha256(catalog_path.read_bytes()).hexdigest()
        report['catalog_tool_sha256'] = hashlib.sha256((ROOT/'tools/JavaTestCatalog.java').read_bytes()).hexdigest()

    def run(argv, cwd=ROOT, timeout=120, reset_sigint=False):
        step = {'command': [str(x) for x in argv], 'cwd': str(cwd)}
        try:
            result = subprocess.run([str(x) for x in argv], cwd=cwd, text=True,
                                    capture_output=True, timeout=timeout,
                                    preexec_fn=(lambda: signal.signal(signal.SIGINT, signal.SIG_DFL))
                                    if reset_sigint else None)
            step.update(exit_code=result.returncode, stdout=result.stdout, stderr=result.stderr)
        except subprocess.TimeoutExpired as error:
            step.update(exit_code=124, timed_out=True,
                        stdout=str(error.stdout), stderr=str(error.stderr))
        report['steps'].append(step)
        return step['exit_code']

    jar = output / 'scheme-cli.jar'
    dependencies_before = fingerprints(ROOT, deps)
    try:
        main_sources = sorted((source / 'core/src/main/java').rglob('*.java'))
        main_sources += sorted((source / 'cli/src/main/java').rglob('*.java'))
        cp = ':'.join(str(x) for x in deps)
        if run(['javac', '--release', '11', '-encoding', 'UTF-8', '-cp', cp,
                '-d', main_classes, *main_sources]):
            return 1
        for module in ['core', 'cli']:
            resources = source / module / 'src/main/resources'
            if resources.exists():
                shutil.copytree(resources, main_classes, dirs_exist_ok=True)
        catalog = main_classes / 'parrot/lang/scheme/cli/r6rs-declarations.json'
        catalog.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(source / 'docs/reference/r6rs-declarations.json', catalog)
        gson_notice = 'META-INF/licenses/gson/LICENSE'
        pom = ET.parse(source / 'cli/pom.xml')
        include_gson = any(
            resource.findtext('{*}directory') == '../licenses/gson'
            and resource.findtext('{*}targetPath') == 'META-INF/licenses/gson'
            and 'LICENSE' in [entry.text for entry in resource.findall('{*}includes/{*}include')]
            for resource in pom.findall('{*}build/{*}resources/{*}resource')
        )
        if include_gson:
            (main_classes / gson_notice).parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(source / 'licenses/gson/LICENSE', main_classes / gson_notice)
        # 与上游 Maven 打包行为对齐：坐标资源由 Maven Archiver 生成，
        # jar CLI 不会自动生成；版本声明只取上游 POM，不改动冻结源码。
        coordinates = {
            key: pom.findtext('{*}' + key) or pom.findtext('{*}parent/{*}' + key)
            for key in ('groupId', 'artifactId', 'version')
        }
        if any(not value or any(char in value for char in '\r\n/\\')
               or '${' in value for value in coordinates.values()):
            raise ValueError('CLI Maven 坐标缺失或无法直接解析')
        metadata = ('META-INF/maven/' + coordinates['groupId'] + '/'
                    + coordinates['artifactId'] + '/pom.properties')
        metadata_path = main_classes / metadata
        metadata_path.parent.mkdir(parents=True, exist_ok=True)
        metadata_bytes = ''.join(key + '=' + coordinates[key] + '\n'
                                 for key in ('groupId', 'artifactId', 'version')).encode('utf-8')
        metadata_path.write_bytes(metadata_bytes)
        shutil.copyfile(source / 'cli/pom.xml', metadata_path.with_name('pom.xml'))
        entries = {}
        for plugin in pom.findall('{*}build/{*}plugins/{*}plugin'):
            if plugin.findtext('{*}artifactId') != 'maven-jar-plugin':
                continue
            configured = plugin.find('{*}configuration/{*}archive/{*}manifestEntries')
            if configured is not None:
                for entry in configured:
                    name = entry.tag.rsplit('}', 1)[-1]
                    value = (entry.text or '').replace('${project.version}', coordinates['version'])
                    if not value or '${' in value or any(c in value for c in '\r\n'):
                        raise ValueError('无法解析 CLI manifest 属性：' + name)
                    entries[name] = value
        manifest = output / 'MANIFEST.MF'
        # java -jar 及公开 API 探针共用相同私有依赖。
        classpath = ' '.join(p.as_uri() for p in deps)
        raw = f'Manifest-Version: 1.0\nMain-Class: parrot.lang.scheme.cli.Main\nClass-Path: {classpath}\n'
        raw += ''.join(name + ': ' + value + '\n' for name, value in entries.items())
        manifest.write_text(raw + '\n')
        if run(['jar', '--create', '--file', jar, '--manifest', manifest, '-C', main_classes, '.']):
            return 1
        with zipfile.ZipFile(jar) as archive:
            if archive.read(metadata) != metadata_bytes:
                raise ValueError('CLI Maven 坐标资源与 POM 不同')
        report['cli_maven_coordinates'] = coordinates
        report['cli_manifest_entries'] = entries
        report['cli_maven_metadata_sha256'] = hashlib.sha256(metadata_bytes).hexdigest()
        if include_gson:
            with zipfile.ZipFile(jar) as archive:
                notice = archive.read(gson_notice)
            if notice != (source / 'licenses/gson/LICENSE').read_bytes():
                raise ValueError('独立构建的 CLI 与上游 Gson 许可正文不同')
            report['cli_gson_license_sha256'] = hashlib.sha256(notice).hexdigest()
        report['cli_artifacts'] = {**dependencies_before, **fingerprints(ROOT, [jar])}
        test_sources = sorted((source / 'core/src/test/java').rglob('*.java'))
        test_sources += sorted((source / 'cli/src/test/java').rglob('*.java'))
        test_cp = ':'.join([str(main_classes), str(junit), cp])
        if run(['javac', '--release', '11', '-encoding', 'UTF-8', '-cp', test_cp,
                '-d', test_classes, *test_sources]):
            return 1
        code = run(['java', '-Xmx768m', f'-Dcli.jar={jar}', '-jar', junit,
                    '--class-path', ':'.join([str(test_classes), str(main_classes), cp]),
                    '--scan-class-path', '--include-classname', '.*(Test|IT)',
                    '--disable-ansi-colors', '--details', 'summary',
                    '--reports-dir', output / 'reports'], cwd=source / 'cli', timeout=1800, reset_sigint=True)
        totals = {'tests': 0, 'failures': 0, 'errors': 0, 'skipped': 0}
        failures = []
        for path in sorted((output / 'reports').glob('TEST-*.xml')):
            suite = ET.parse(path).getroot()
            for key in totals:
                totals[key] += int(suite.attrib.get(key, 0))
            for test in suite.findall('testcase'):
                if verify_methods:
                    method = test.attrib['name'].partition('(')[0]
                    executed_methods.append(test.attrib['classname'].rsplit('.', 1)[-1] + '#' + method)
                for node in list(test.findall('failure')) + list(test.findall('error')):
                    failures.append({'class': test.attrib.get('classname'),
                                     'name': test.attrib.get('name'),
                                     'message': node.attrib.get('message'), 'details': node.text})
        report.update({'totals': totals, 'failures': failures, 'exit_code': code})
        print(json.dumps(totals), flush=True)
    finally:
        report['cli_artifacts_unchanged'] = (
            'cli_artifacts' in report and all(p.is_file() for p in [jar, *deps])
            and report['cli_artifacts'] == fingerprints(ROOT, [jar, *deps]))
        report['source_after'] = digests(source)
        report['source_unchanged'] = report['source_after'] == before
        if reference_patch:
            from jvm_reference_patch import frozen_unchanged
            report['parent_frozen_source_unchanged'] = frozen_unchanged()
            report['source_unchanged'] &= report['parent_frozen_source_unchanged']
        report['execution_after'] = context()
        expected = len(json.loads((ROOT / 'compat/java-tests.json').read_text())['methods'])
        if reference_patch:
            expected += reference_patch['additional_junit_methods']
        if archived:
            expected = len(expected_methods)
        if verify_methods:
            report.update(declared_methods=expected_methods, executed_methods=sorted(executed_methods),
                          missing_methods=sorted(set(expected_methods)-set(executed_methods)),
                          extra_methods=sorted(set(executed_methods)-set(expected_methods)))
        report['expected_tests'] = expected
        report['success'] = (len(report['steps']) == 4 and
                             all(step['exit_code'] == 0 for step in report['steps']) and
                             report.get('totals') == {'tests': expected, 'failures': 0, 'errors': 0, 'skipped': 0} and
                             report['source_unchanged'] and report['cli_artifacts_unchanged'] and
                             (not verify_methods or (expected > 0 and expected == len(expected_methods) == len(set(expected_methods))
                                                   and expected_methods == sorted(executed_methods))))
        with target.open('x') as stream:
            stream.write(json.dumps(report, ensure_ascii=False, indent=2) + '\n')
        print('报告:', target, flush=True)
    return 0 if report['success'] else 1


if __name__ == '__main__':
    raise SystemExit(main())
