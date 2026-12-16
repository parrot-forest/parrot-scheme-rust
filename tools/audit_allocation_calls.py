"""从指定 SDK 的 std/no_std MIR 导出可回查的语言核心分配候选入口。"""
import argparse
from collections import Counter
import gzip
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import tarfile

from evidence_context import context
from progress_tracker import digest

ROOT = Path(__file__).resolve().parents[1]
SPAN = re.compile(r'// scope \d+ at (crates/scheme/src/[^:]+):(\d+):(\d+): (\d+):(\d+)$')


def method_name(callee):
    # The final type argument can itself contain qualified paths and fn() -> T.
    if callee.endswith('>'):
        depth = 0
        for i in range(len(callee) - 1, -1, -1):
            if callee[i] == '>' and (i == 0 or callee[i - 1] != '-'):
                depth += 1
            elif callee[i] == '<':
                depth -= 1
                if depth == 0:
                    if callee[:i].endswith('::'):
                        callee = callee[:i-2]
                    break
    return callee.rsplit('::', 1)[-1]


def category(callee):
    # 按完整路径识别语义不同的同名入口。保留索引行，方便继续审查其间接调用。
    if callee == 'vm::Vm::collect':
        return '垃圾回收入口'
    if callee in ('runtime_costs::reserve', 'ResourceBudget::reserve'):
        return '资源预算记账'
    # Calls through combinators can carry a constructor as a function item.
    if re.search(r'\bBox\b.*?::new\}', callee):
        return '间接装箱'
    member = method_name(callee)
    if re.search(r'::(?:try_reserve(?:_exact)?|try_new)(?:::<.*>)?$', callee):
        return '可失败预留或构造'
    if re.search(r'\b(?:Box|Rc|Arc)::<.*>::new$', callee):
        return '装箱或共享对象'
    if member in ('with_capacity', 'reserve', 'reserve_exact', 'into_boxed_slice', 'into_boxed_str'):
        return '容量申请或改变表示'
    if re.search(r'::collect(?:::<.*>)?$', callee):
        return '迭代器收集'
    if member in ('push', 'push_str', 'extend', 'extend_from_slice', 'insert', 'resize', 'resize_with'):
        return '容器增长候选'
    if member in ('to_owned', 'to_vec', 'to_string', 'clone', 'clone_from', 'format'):
        return '复制或格式化候选'
    return '其他调用'


def called(line):
    code = line.lstrip()
    if not re.match(r'_\d+ = ', code) or ' -> ' not in code:
        return None
    rhs = code.split(' = ', 1)[1].split(' -> [', 1)[0].split(' -> unwind', 1)[0]
    if not rhs.endswith(')'):
        return None
    # Find the argument list past any parenthesized types in the function path.
    depth = 1
    for index in range(len(rhs)-2, -1, -1):
        char = rhs[index]
        if char == ')':
            depth += 1
        elif char == '(':
            depth -= 1
            if depth == 0:
                return rhs[:index]
    return None


def collect(profile, kit, work, output, probe_files):
    flags = [] if profile == 'std' else ['--no-default-features']
    cmd = ['cargo','rustc','--offline','--locked','-p','parrot-scheme-rust','--lib',
           *flags,'--','-Zunpretty=mir','-Zmir-include-spans=yes']
    env = dict(os.environ, CARGO_TARGET_DIR=str(work/'target'), CARGO_INCREMENTAL='0',
               CARGO_PROFILE_DEV_DEBUG='0', RUSTC_BOOTSTRAP='parrot_scheme_rust')
    counts = Counter()
    encoded = hashlib.sha256()
    anchors = set()
    files = set()
    function = ''
    with (work/(profile+'.log')).open('x') as errors, subprocess.Popen(
        cmd, cwd=kit, env=env, stdout=subprocess.PIPE, stderr=errors,
    ) as proc:
        for data in proc.stdout:
            encoded.update(data)
            line = data.decode().rstrip()
            if line.startswith('fn '):
                function = line[3:].partition('(')[0]
            if ' -> ' not in line or '// scope ' not in line:
                continue
            match = SPAN.search(line)
            if not match:
                continue
            callee = called(line)
            if callee is None:
                continue
            path, start, col, end, end_col = match.groups()
            kind = category(callee)
            files.add(path)
            counts[kind] += 1
            if path in probe_files:
                anchors.add((path,int(start),int(end),kind))
            row = dict(profile=profile,file=path,line=int(start),column=int(col),
                       end_line=int(end),end_column=int(end_col),function=function,callee=callee,category=kind)
            output.write(json.dumps(row,ensure_ascii=False,separators=(',',':'))+'\n')
        if proc.wait():
            raise RuntimeError((work/(profile+'.log')).read_text()[-2500:])
    assert counts['其他调用'] and counts['可失败预留或构造']
    return dict(calls=sum(counts.values()),files=len(files),categories=dict(counts),
                mir_sha256=encoded.hexdigest(),command=cmd), anchors


def main():
    assert ROOT == (Path.home() / 'parrot/lang/scheme') == Path.cwd()
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--batch',required=True)
    parser.add_argument('--sdk-report',required=True,type=Path)
    parser.add_argument('--probes', type=Path, help='按当前 SDK 版本指定定位检查及适用配置')
    args = parser.parse_args()
    if not re.fullmatch(r'[a-z0-9-]+',args.batch):
        parser.error('批次名无效')
    sdk_path = args.sdk_report.resolve()
    sdk_path.relative_to(ROOT/'docs/evidence')
    sdk = json.loads(sdk_path.read_bytes())
    if args.probes:
        probe_bytes = args.probes.read_bytes()
        specs = json.loads(probe_bytes)
    else:
        specs = [
            ['rectangular','number.rs','let parts = <Box<_> as fallible_collections::FallibleBox<_>>::try_new((re, im))','可失败预留或构造',['std','nostd']],
            ['operands','numeric.rs','.try_reserve(1)','可失败预留或构造',['std','nostd']],
            ['pending-number','numeric.rs','>>::try_new(work)','可失败预留或构造',['std','nostd']],
            ['pending-cleanup','pending.rs','self.cleanup_failures.try_reserve(1).is_ok()','可失败预留或构造',['std']],
            ['pending-imports','pending.rs','.map(|value| self.import(value, true, 0))','迭代器收集',['std']],
        ]
    if not isinstance(specs, list) or not specs:
        parser.error('定位检查清单为空或格式错误')
    checked_sources = set()
    names = set()
    for key, file, text, kind, expected_profiles in specs:
        path = 'crates/scheme/src/' + file
        if (not key or key in names or not text or not kind or path not in sdk['source_digests']
                or not expected_profiles or not set(expected_profiles) <= {'std','nostd'}):
            parser.error('定位检查不完整、重名或引用了归档以外的源码')
        names.add(key)
        checked_sources.add(path)
    archive = ROOT/sdk['archive']
    assert sdk['success'] and digest(archive) == sdk['archive_sha256']
    work = ROOT/'.env'/args.batch
    work.mkdir()
    with tarfile.open(archive) as tar:
        tar.extractall(work,filter='data')
    kit = work/'parrot-scheme-sdk'
    def sources_ok():
        return all(digest(kit/name)==value for name,value in sdk['source_digests'].items())
    assert sources_ok()
    evidence = ROOT/'docs/evidence'
    index = evidence/(args.batch+'-calls.jsonl.gz')
    profiles, probes = {},{}
    with gzip.open(index,'xt',encoding='utf-8',compresslevel=4) as output:
        for profile in ('std','nostd'):
            profiles[profile], probes[profile] = collect(profile,kit,work,output,checked_sources)
    def probe(profile, file, text, kind):
        matches = [i for i,line in enumerate((kit/'crates/scheme/src'/file).read_text().splitlines(),1) if text in line]
        assert len(matches)==1,(file,text,matches)
        return any(f=='crates/scheme/src/'+file and lo<=matches[0]<=hi and k==kind
                   for f,lo,hi,k in probes[profile])
    checks = {}
    for profile in profiles:
        for key,file,src,kind,expected_profiles in specs:
            expected = profile in expected_profiles
            checks[profile+'-'+key] = probe(profile,file,src,kind)==expected
    assert sources_ok() and digest(archive)==sdk['archive_sha256']
    success = all(checks.values())
    report = dict(success=success,tests=len(checks),checks=checks,profiles=profiles,
                  index=str(index.relative_to(ROOT)),index_sha256=digest(index),
                  tool_sha256=digest(Path(__file__)),sdk_report_sha256=digest(sdk_path),
                  archive_sha256=sdk['archive_sha256'],source_digests=sdk['source_digests'],
                  rustc=subprocess.check_output(['rustc','-Vv'],text=True),execution=context(),
                  scope='固定工具链从同版离线归档编译的两种配置。逐行索引带语言核心源码位置、赋值结果及参数列表的 MIR 调用。候选类别是审查线索，容器预留、类型、间接回调和依赖内部可能改变实际分配；逐入口注入与恢复单独验收。')
    if args.probes:
        report['probe_spec_sha256'] = hashlib.sha256(probe_bytes).hexdigest()
        report['probe_spec'] = specs
    with (evidence/(args.batch+'.json')).open('x') as out:
        json.dump(report,out,ensure_ascii=False,indent=2)
    print(json.dumps(dict(success=success,checks=checks,profiles=profiles),ensure_ascii=False))
    return 0 if success else 1


if __name__=='__main__':
    raise SystemExit(main())
