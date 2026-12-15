"""将逐位置拒绝日志与生产 MIR 对照。源码变化后必须重新审阅路径。"""
import argparse
from collections import Counter
import json
from pathlib import Path
import re

from probe_object_sites import NATIVE_CASES, coverage, mapped_evidence, sha
from run_update_regression import source_digests


INVENTORY = '9e10a9f7ecc37f6ab25f813593ffa61391ce5a81a649ce2b3f56fde7d19d0faa'

# 已按此版源码逐个核对。同一调用可接收不同的对象，按日志中的实际变体过滤。
FORWARDED = {
    11: [113, 209],  # container_fill
    12: [114, 210],  # custom_join
    29: [116, 214],  # extract_port_output
    55: [122, 224],  # list_conversion
    79: [123, 230],  # utf_conversion
    93: [137], 94: [201],  # condition
    95: [159], 96: [160],  # environment
    97: [162],  # publish_table
    100: [205], 101: [203],  # record
    102: [126], 103: [152],  # case_closure / publish_environment
}

SPECIAL = {
    148: '环境大小预检', 150: '精简库替换环境', 153: '堆接纳后清空旧所有者',
    154: '续延退休', 155: '求值环境退休', 156: '语法对象退休', 157: '语法计划退休',
    172: '分页列表查询', 177: '原语替换 Pair', 182: '替换 car', 183: '替换 cdr',
    188: '批量替换输入端口', 190: '端口状态提交', 198: 'Promise 缓存提交',
}


# 463 项来源的两个枚举查找入口、哈希表快照和记录发布已重新逐项核对。
CURRENT_INVENTORY = '2753cf388d5ca0ba1db960eac27ab73e2958dc79b72368298c6358f8ba6a05cb'
# 查看器版的 32 个位置仅行号变化，两配置的 256 个调用、名称和片段均已逐项比对。
INSPECT_INVENTORY = '7486d01b038b17c8b64ef9cd2c4cc260c9f5fd0e3800bc9b7da0067294dc432e'
# 闭包版仅 vm.rs 的 28 个位置移动，两个配置均逐项比对过调用与源码。
CLOSURE_INVENTORY = '92db16008cca4642147644fd696a75244e0bb9519b05941bc6ddb0d1e02684dd'
FILL_INVENTORY = '48f97db73cb1bcae93ab67902c6fdbbb50b09624c1e85b56be8cfff6b49c6001'
# 分页向量版每种配置 256 处。9 处构造或调用改为 .into()，对象和委托关系不变。
PAGED_INVENTORY = '4230d77c4d09cad4a994a6ccec8bb1edf703446ad989febc00c93712c7a4e172'
# 字符与字节分片版：两配置各 256 个位置的函数、对象类型和片段与向量分页版相同。
SCALAR_FILL_INVENTORY = 'ab3b404907900b3616f4b592948c6b31c40d93732f0b85fd7999ad7f16bf7e3a'
# 符号分片版两配置各 6 处行号移动，逐项比对函数、类型和对应代码后登记。
SPELLING_INVENTORY = 'c3df1077cbb135cb05e8ecd1d1a2d493147da682dc6e073199afb1e26ac505bc'
# 长符号复用版两配置各 42 处行号移动，256 个调用的函数、类型与代码片段一致。
SYMBOL_STORAGE_INVENTORY = '876886f41e0c3305ac2e290ae03d31d57ba513cda40e44ef174069481f7ed97c'
REVIEWED_INVENTORIES = frozenset((
    INVENTORY, CURRENT_INVENTORY, INSPECT_INVENTORY, CLOSURE_INVENTORY, FILL_INVENTORY,
    PAGED_INVENTORY,
    SCALAR_FILL_INVENTORY,
    SPELLING_INVENTORY,
    SYMBOL_STORAGE_INVENTORY,
))
CURRENT_FORWARDED = {
    11: [114, 212],  # container_fill
    12: [115, 213],  # custom_join
    30: [117, 217],  # extract_port_output
    56: [123, 227],  # list_conversion
    79: [124, 233],  # utf_conversion
    93: [138], 94: [204],  # condition
    95: [161], 96: [162],  # environment
    97: [164],  # publish_table
    100: [208], 101: [206],  # record
    102: [127], 103: [154],  # case_closure / publish_environment
}

CURRENT_SPECIAL = {
    150: '环境大小预检', 152: '精简库替换环境', 155: '堆接纳后清空旧所有者',
    156: '续延退休', 157: '求值环境退休', 158: '语法对象退休', 159: '语法计划退休',
    174: '分页列表查询', 179: '原语替换 Pair', 185: '替换 car', 186: '替换 cdr',
    191: '批量替换输入端口', 193: '端口状态提交', 201: 'Promise 缓存提交',
}


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def classify(sites, rows, bodies, inventory=INVENTORY):
    require(inventory in REVIEWED_INVENTORIES, '需要审查新的发布位置清单')
    forwarded, special, vector = ((FORWARDED, SPECIAL, 250)
                                  if inventory == INVENTORY else (CURRENT_FORWARDED, CURRENT_SPECIAL, 253))
    result = {}

    def add(index, category, cases=(), calls=()):
        require(index not in result, f'位置重复 {index}')
        result[index] = dict(category=category, location=sites[index],
                             cases=sorted(set(cases)), calls=sorted(set(calls)))

    for record in coverage(sites, rows):
        if record['cases']:
            add(record['site'], '直接定位', record['cases'])
    for call, indices in forwarded.items():
        for index in indices:
            kind, variant, filename = sites[index][:3]
            require(kind == '构造' and filename == sites[call][2], f'构造路径改变 {index}')
            cases = [r['case'] for r in rows if r['site'] == call and r['variant'] == variant]
            require(cases, f'缺少 {variant} 经过 {call} 的拒绝证据')
            add(index, '经同一函数发布', cases, [call])
    for method, target in [('alloc', 98), ('alloc_vector', 99)]:
        require(sites[target][1] == 'alloc_retained' and sites[target][-1].endswith('::' + method),
                f'堆内委托改变 {method}')
        matching = [r for r in rows if sites[r['site']][1] == method]
        require(matching, f'委托没有证据 {method}')
        calls = {r['site'] for r in matching}
        cases = {r['case'] for r in matching}
        add(target, '内部委托', cases, calls)
        if method == 'alloc_vector':
            require(all(r['variant'] == 'Vector' for r in matching), '向量委托类型不符')
            add(vector, '经同一函数发布', cases, [target])
    for index, site in enumerate(sites):
        if site[0] == '构造' and site[-1] == 'heap::Object::' + site[1]:
            require(site[1] in bodies, f'缺少生成函数体 {site[1]}')
            add(index, '生成函数体')
    for index, label in special.items():
        require(sites[index][0] == '构造', f'专项目标改变 {index}')
        add(index, '独立专项待核对')
        result[index]['operation'] = label
    require(set(result) == set(range(len(sites))), '清单存在未说明的位置')
    return [dict(site=i, **result[i]) for i in range(len(sites))]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('inventory', 'tuples', 'probe', 'work', 'report'):
        parser.add_argument('--' + name, type=Path, required=True)
    args = parser.parse_args()
    root = Path.cwd().resolve()
    require(root == Path.home() / 'parrot/lang/scheme', '仅在指定远端执行')
    args.report.resolve().relative_to(root / 'docs/evidence')
    args.work.resolve().relative_to(root / '.env')
    inv, tuples, probe = [json.loads(p.read_bytes()) for p in (args.inventory, args.tuples, args.probe)]
    require(inv['success'] and tuples['success'] and probe['passed'] and probe['source_unchanged'],
            '输入批次未通过')
    inventory = sha(args.inventory)
    require(inventory in REVIEWED_INVENTORIES and inventory == tuples['reference_sha256'] == probe['inventory_sha256'],
            'MIR 清单变化，需要重新核对路径')
    require(source_digests(root) == inv['source_digests'] == probe['source_digests'] == tuples['source_digests'],
            '已验收来源不同')
    cases = root / 'compat/heap-publication-cases.json'
    require(sha(cases) == probe['cases_sha256']
            and sha(root / 'tools/probes/object_publication.rs') == probe['harness_sha256']
            and sha(root / 'tools/probe_object_sites.py') == probe['driver_sha256'], '探针输入变化')
    expected = set(json.loads(cases.read_bytes())) | NATIVE_CASES
    profiles = {}
    for mode in ('std', 'no_std'):
        trace = probe['profiles'][mode]
        log = args.work / (mode + '.log')
        require(trace['passed'] and trace['exit_code'] == 0 and sha(log) == trace['log_sha256'], '日志不符')
        output = re.sub(r'^test vm::object_publication_probe::case_\w+ \.\.\. (?=PROVEN\t)', '',
                        log.read_text(), flags=re.M)
        sites = inv['profiles'][mode]['sites']
        require(sites == tuples['profiles'][mode]['sites'], '两次 MIR 来源不符')
        rows = mapped_evidence(output, sites, root)
        require(rows == trace['rows'] and {r['case'] for r in rows} == expected, '日志未覆盖完整用例集')
        require(f'test result: ok. {len(expected)} passed; 0 failed; 0 ignored;' in output, '测试汇总不符')
        paths = classify(sites, rows, tuples['profiles'][mode]['tuple_bodies'], inventory)
        counts = Counter(row['category'] for row in paths)
        profiles[mode] = dict(counts=counts, trials=len(rows), cases=len(expected), sites=paths)
        print(mode, counts, len(rows))
    report = dict(passed=True, profiles=profiles, inventory_sha256=inventory,
                  probe_sha256=sha(args.probe), tuples_sha256=sha(args.tuples),
                  driver_sha256=sha(Path(__file__)), verified_task_ids=[])
    with args.report.open('x', encoding='utf-8') as stream:
        json.dump(report, stream, ensure_ascii=False, indent=2)


if __name__ == '__main__':
    main()
