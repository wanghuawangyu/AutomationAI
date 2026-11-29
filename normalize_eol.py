# -*- coding: utf-8 -*-
"""统一换行符：html/js/rs/md/py -> LF；ps1/bat -> CRLF。

用法：
    python normalize_eol.py            # 处理脚本所在目录（项目根）
    python normalize_eol.py <路径>     # 处理指定目录
    python normalize_eol.py --dry-run  # 只报告，不写盘

幂等：已是目标换行符的文件不重写。二进制内容（含 NUL）自动跳过。
"""
import os
import sys

# 目标换行符按扩展名划分
LF_EXT = {'.html', '.js', '.rs', '.md', '.py'}
CRLF_EXT = {'.ps1', '.bat'}

# 不进入的目录（git 内部 / 缓存 / 临时产物 / 构建产物）
SKIP_DIRS = {'.git', '__pycache__', 'temp', 'target', 'node_modules',
             'zipverify1', '.idea', '.vscode'}

# 路径级排除（相对根目录，/ 分隔）：docs 测试设计文档开发时不动
SKIP_PATHS = {'docs/cli非交互式/tests'}


def unify(data):
    """先把 \\r\\n 与孤立 \\r 统一成 \\n，作为两种目标的公共前置步骤。"""
    return data.replace(b'\r\n', b'\n').replace(b'\r', b'\n')


def convert(data, target):
    body = unify(data)
    if target == 'LF':
        return body
    return body.replace(b'\n', b'\r\n')


def main():
    args = [a for a in sys.argv[1:]]
    dry_run = '--dry-run' in args or '-n' in args
    args = [a for a in args if not a.startswith('-')]
    root = os.path.abspath(args[0]) if args else os.path.dirname(os.path.abspath(__file__))

    changed, unchanged, skipped = [], 0, []
    for dirpath, dirnames, filenames in os.walk(root):
        dirnames[:] = [d for d in dirnames if d not in SKIP_DIRS]
        for name in filenames:
            ext = os.path.splitext(name)[1].lower()
            if ext in LF_EXT:
                target = 'LF'
            elif ext in CRLF_EXT:
                target = 'CRLF'
            else:
                continue
            path = os.path.join(dirpath, name)
            rel = os.path.relpath(path, root).replace('\\', '/')
            if any(rel == p or rel.startswith(p + '/') for p in SKIP_PATHS):
                continue
            with open(path, 'rb') as f:
                data = f.read()
            if b'\x00' in data:  # 防御：扩展名对但内容是二进制
                skipped.append(path)
                continue
            out = convert(data, target)
            if out == data:
                unchanged += 1
                continue
            if not dry_run:
                with open(path, 'wb') as f:
                    f.write(out)
            changed.append((rel, target))

    print(f"扫描根目录: {root}{'（dry-run，未写盘）' if dry_run else ''}")
    print(f"重写 {len(changed)} 个文件，已符合目标 {unchanged} 个，跳过二进制 {len(skipped)} 个")
    for rel, target in changed:
        print(f"  [{target}] {rel}")
    for path in skipped:
        print(f"  [跳过二进制] {path}")


if __name__ == '__main__':
    main()
