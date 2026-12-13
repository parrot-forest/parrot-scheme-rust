"""发布构建的稳定路径及公开证据投影；原始证据保留在构建工作区。"""
import hashlib
import json
from pathlib import Path
import socket


def target_rustflags(root, prefix=''):
    root = Path(root).resolve()
    # Cargo 的目标 RUSTFLAGS 按空白拆分；固定远端路径应满足这一约束。
    if any(char.isspace() for char in str(root)):
        raise ValueError('发布构建根目录含空白，不能安全写入目标RUSTFLAGS')
    return (prefix + f' --remap-path-prefix={Path.home()}=/scheme-build-home'
            f' --remap-path-prefix={root}=/parrot-scheme-rust').strip()


def public_projection(value, root, *, build_home=None, hostname=None):
    replacements = [(str(Path(root).resolve()), '${SCHEME_REMOTE_ROOT}'),
                    (str(build_home or Path.home()), '${SCHEME_BUILD_HOME}'),
                    (hostname or socket.gethostname(), '${SCHEME_BUILD_HOST}')]
    def redact(item):
        if isinstance(item, str):
            for private, public in replacements:
                if private:
                    item = item.replace(private, public)
            return item
        if isinstance(item, dict):
            return {redact(key): redact(content) for key, content in item.items()}
        if isinstance(item, list):
            return [redact(content) for content in item]
        return item
    return redact(value)


def write_public_report(source, destination, root):
    raw = Path(source).read_bytes()
    result = dict(schema_version=1, source_report_sha256=hashlib.sha256(raw).hexdigest(),
                  projection='仅将构建机器路径和主机名替换为逻辑名称；原始报告由摘要固定。',
                  report=public_projection(json.loads(raw), root))
    Path(destination).write_text(json.dumps(result, ensure_ascii=False, indent=2) + '\n')


def read_public_report(source, projected, root):
    """从公开副本读取报告，同时核对不可变原件和完整投影内容。"""
    raw = Path(source).read_bytes()
    value = json.loads(Path(projected).read_bytes())
    if (value.get('schema_version') != 1
            or value.get('source_report_sha256') != hashlib.sha256(raw).hexdigest()
            or value.get('report') != public_projection(json.loads(raw), root)):
        raise ValueError('公开报告与来源摘要或投影内容不符')
    return value['report']


def assert_public_binary(path, root):
    data = Path(path).read_bytes()
    if any(private.encode() in data for private in (str(Path(root).resolve()), str(Path.home()))):
        raise ValueError('制品仍包含私有构建路径，不能发布')
