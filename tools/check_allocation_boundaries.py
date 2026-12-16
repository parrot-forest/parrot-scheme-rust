"""核对 SDK 编译调用索引中直接收集、装箱和预留操作的边界。"""
import argparse
from collections import Counter
import gzip
import json
from pathlib import Path
import re

from audit_allocation_calls import category
from progress_tracker import digest
from run_update_regression import source_digests


# 仅接受逐项复核过的实现。保留文件约束，避免同名宿主 API 被自动放行。
RESERVES = {
    "compiler/capture_copy_work.rs": r"copy_work::reserve::<(?:compiler::Compiler<'_>|vm::Vm)>",
    "files.rs": r"FileSlot::reserve",
    "gc_work.rs": r"gc_work::Worklist::<T>::reserve",
    "records.rs": r"uid::Registry::reserve",
    "references.rs": r"values::Roots::reserve",
    "values.rs": r"values::Roots::reserve",
    "vm/collection.rs": r"FreeCodeSlots::reserve",
}
MARKERS = {
    "async_io.rs": {"RequiresAsyncDispatch"},
    "compilation_inspector.rs": {"OutputCancelled", "OutputAllocationFailure"},
}
PREFIX = "crates/scheme/src/"


def boundary(row, sources):
    path = row["file"]
    line = row["line"]
    name = row["callee"]
    kind = category(name)
    if kind != row["category"] or path not in sources or not path.startswith(PREFIX):
        raise ValueError(f"分类或来源不符 {path}:{line} {name}")
    file = path[len(PREFIX):]
    if kind == "容量申请或改变表示":
        if file in RESERVES and re.fullmatch(RESERVES[file], name):
            return "已审查的可失败预留"
    elif kind == "装箱或共享对象":
        marker = re.fullmatch(r"(?:alloc|std)::boxed::Box::<(\w+)>::new", name)
        if marker and marker[1] in MARKERS.get(file, set()):
            if re.search(r"\bstruct " + marker[1] + r"\s*;", sources[path]):
                return "零大小错误标记"
        if file == "cancellation.rs":
            if (re.fullmatch(r"(?:alloc|std)::sync::Arc::<(?:std::sync::atomic::)?AtomicBool>::new", name)
                    or name == "triomphe::Arc::<CancellationState>::new"):
                lines = sources[path].splitlines()
                if 1 <= line <= len(lines) and "Arc::new(" in lines[line - 1]:
                    return "兼容令牌接口"
    elif kind not in ("间接装箱", "迭代器收集"):
        if not re.search(r"::(?:from_iter|try_collect|unzip|partition|shared_flag)(?:::<.*>)?$|"
                         r"<(?:\w+::)*Cancellation as Default>::default$", name):
            return None
    raise ValueError(f"需要审查 {path}:{line} {name}")


def verify_review(review, source, decisions):
    for path, expected in review["files"].items():
        if source.get(path) != expected:
            raise ValueError(f"预留或装箱实现已变更 {path}")
    def signature(rows):
        return Counter(tuple(sorted(entry.items())) for entry in rows)
    if signature(review["decisions"]) != signature(decisions):
        raise ValueError("重点调用清单已变化，须核对增删及重复位置")


def check(report, root):
    index = Path(report["index"])
    if not report["success"] or digest(index) != report["index_sha256"]:
        raise ValueError("调用索引失败或摘要不符")
    source = source_digests(root)
    if source != report["source_digests"]:
        raise ValueError("调用索引与候选源码不一致")
    files = {k: (root / k).read_text() for k in source if k.startswith(PREFIX) and k.endswith(".rs")}
    groups = {profile: Counter() for profile in ("std", "nostd")}
    decisions = []
    with gzip.open(index, "rt", encoding="utf-8") as stream:
        for line in stream:
            row = json.loads(line)
            reason = boundary(row, files)
            groups[row["profile"]][row["category"]] += 1
            if reason is not None:
                decisions.append(dict(profile=row["profile"], file=row["file"], line=row["line"],
                                      callee=row["callee"], reason=reason))
    for profile, counts in groups.items():
        expected = report["profiles"][profile]
        if not counts or dict(counts) != expected["categories"] or counts.total() != expected["calls"]:
            raise ValueError(f"{profile} 调用数量不符")
    if source_digests(root) != source or digest(index) != report["index_sha256"]:
        raise ValueError("核对期间输入发生变化")
    baseline = Path(__file__).with_name("allocation-boundaries.json")
    verify_review(json.loads(baseline.read_bytes()), source, decisions)
    return dict(passed=True, source_digests=source, index=report["index_sha256"],
                baseline=digest(baseline),
                checks=sum(c.total() for c in groups.values()), categories=groups, decisions=decisions,
                verified_task_ids=[], complete_oom_coverage=False, tool=digest(Path(__file__)))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--candidate", type=Path, required=True)
    parser.add_argument("--report", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    result = check(json.loads(args.report.read_bytes()), args.candidate)
    result["report"] = digest(args.report)
    with args.output.open("x") as output:
        json.dump(result, output, indent=2, ensure_ascii=False)
    print(result["checks"], Counter(x["reason"] for x in result["decisions"]))
