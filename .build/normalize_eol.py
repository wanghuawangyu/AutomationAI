# -*- coding: utf-8 -*-
"""统一换行符与编码，规则同 ~/.dsh/AGENTS.md：

    .bat / .ps1 等 Windows 脚本 -> CRLF，.ps1 另需 UTF-8 BOM
    其余文本文件                 -> LF，UTF-8

用法（脚本位于 .build/，默认处理其上一级即仓库根）：
    python .build/normalize_eol.py            # 处理仓库根
    python .build/normalize_eol.py <路径>     # 处理指定目录
    python .build/normalize_eol.py --dry-run  # 只报告，不写盘

幂等：已符合目标的文件不重写。二进制内容、非 UTF-8 文本自动跳过并报告。
"""
import os
import sys

# Windows 脚本：CRLF，其中 .ps1 另需 BOM
CRLF_EXT = {'.ps1', '.bat', '.cmd'}

# 明确的二进制类型：不按文本处理
BINARY_EXT = {'.zip', '.gz', '.7z', '.xlsx', '.xls', '.docx', '.pdf',
              '.png', '.jpg', '.jpeg', '.gif', '.ico', '.webp',
              '.dll', '.lib', '.a', '.exe', '.so', '.dylib',
              '.woff', '.woff2', '.ttf', '.db', '.sqlite'}

# 不进入的目录：版本库内部 / 缓存 / 构建与临时产物（.build 自身要纳入检查，不在此列）
SKIP_DIRS = {'.git', '__pycache__', '.pytest_cache', 'temp', 'target',
             'node_modules', 'zipverify1', '.idea', '.vscode',
             '.zcode', '.sessions'}

BOM = b'\xef\xbb\xbf'


def unify(data):
    """先把 \\r\\n 与孤立 \\r 统一成 \\n，作为两种目标的公共前置步骤。"""
    return data.replace(b'\r\n', b'\n').replace(b'\r', b'\n')


def convert(data, target):
    """按目标换行符重建内容，返回 (内容, 实际目标)。"""
    body = unify(data)
    if target == 'CRLF':
        return body.replace(b'\n', b'\r\n')
    return body


def decide(name, data):
    """返回 (目标换行符, 是否需要 BOM)；None 表示该文件不归本工具管。"""
    ext = os.path.splitext(name)[1].lower()
    if ext in BINARY_EXT:
        return None
    if ext in CRLF_EXT:
        return 'CRLF', ext == '.ps1'
    return 'LF', data.startswith(BOM)


def apply_bom(data, need_bom):
    """按需增删开头的 UTF-8 BOM。"""
    body = data[len(BOM):] if data.startswith(BOM) else data
    return BOM + body if need_bom else body


def process(path, rel, dry_run):
    """处理单个文件，返回 ('changed'|'ok'|'binary'|'undecodable', 说明)。"""
    with open(path, 'rb') as f:
        data = f.read()
    if b'\x00' in data:
        return 'binary', ''
    rule = decide(rel, data)
    if rule is None:
        return 'binary', ''
    target, need_bom = rule
    try:
        unify(data).decode('utf-8')
    except UnicodeDecodeError:
        return 'undecodable', rel
    out = apply_bom(convert(data, target), need_bom)
    if out == data:
        return 'ok', ''
    if not dry_run:
        with open(path, 'wb') as f:
            f.write(out)
    return 'changed', f'[{target}{"+BOM" if need_bom else ""}] {rel}'


def iter_files(root):
    """遍历根目录下的候选文件，产出 (绝对路径, 相对路径)。"""
    for dirpath, dirnames, filenames in os.walk(root):
        dirnames[:] = [d for d in dirnames if d not in SKIP_DIRS]
        for name in filenames:
            path = os.path.join(dirpath, name)
            yield path, os.path.relpath(path, root).replace('\\', '/')


def main():
    args = sys.argv[1:]
    dry_run = '--dry-run' in args or '-n' in args
    paths = [a for a in args if not a.startswith('-')]
    # 默认根目录：脚本所在目录的上一级，即仓库根
    default_root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    root = os.path.abspath(paths[0]) if paths else default_root

    buckets = {'changed': [], 'ok': [], 'binary': [], 'undecodable': []}
    for path, rel in iter_files(root):
        status, detail = process(path, rel, dry_run)
        buckets[status].append(detail)

    suffix = '（dry-run，未写盘）' if dry_run else ''
    print(f'扫描根目录: {root}{suffix}')
    print(f'待改写 {len(buckets["changed"])} 个，已合规 {len(buckets["ok"])} 个，'
          f'二进制跳过 {len(buckets["binary"])} 个，非 UTF-8 跳过 {len(buckets["undecodable"])} 个')
    for detail in buckets['changed']:
        print(f'  {detail}')
    for rel in buckets['undecodable']:
        print(f'  [非 UTF-8] {rel}')


if __name__ == '__main__':
    main()