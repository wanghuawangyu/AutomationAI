# -*- coding: utf-8 -*-
"""生成集成测试 fixtures：
- tc_c2/tc_o2/tc_w3 的 YAML 与 tc_j3/tc_x3/tc_x4 的 ZIP（自足包：manifest + workflow/job.yaml + ops/ + clients/）
- tc_j2/op_always_fail.yaml + seed.sql；tc_r1/seed.sql（DB 注入，等效原文档口径）
- 包内 Client 的 command/binaryPath 解析为本机真实可执行路径（prompt=python stdin 模式，供执行类用例）
运行：python gen_fixtures.py
"""
import base64, os, shutil, sys, zipfile, time

HERE = os.path.dirname(os.path.abspath(__file__))
FIX = os.path.join(HERE, 'fixtures')

def w(path, text):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, 'w', encoding='utf-8', newline='\n') as f:
        f.write(text)

def zipp(path, files: dict):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with zipfile.ZipFile(path, 'w', zipfile.ZIP_DEFLATED) as z:
        for name, data in files.items():
            z.writestr(name, data)

def b64(s): return base64.b64encode(s.encode()).decode()

# ---------- 本机可执行路径 ----------
PY = sys.executable.replace('\\', '/')
BASH = shutil.which('bash') or r'C:\Program Files\Git\bin\bash.exe'
PS = shutil.which('powershell') or r'C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe'

PROMPT_CMD = PY
PROMPT_ARGS = '-X utf8 -c "import sys,base64; d=sys.stdin.buffer.read(); sys.stdout.write(\'OUTPUT_ARGS: approved: \'+base64.b64encode(b\'true\').decode()+chr(10)); sys.stdout.write(\'PROMPT_LEN:\'+str(len(d))+chr(10))"'

def client_yaml(name, ctype, desc, command=None, args=None, binary=None):
    binary = binary.replace(chr(92), '/') if binary else binary
    binary = binary.replace(chr(92), '/') if binary else binary
    lines = ['name: %s' % name, 'type: %s' % ctype, 'description: %s' % desc]
    if ctype == 'prompt':
        lines += ['command: %s' % command]
        if args: lines += ['argsTemplate: "%s"' % args.replace('"', '\\"')]
        lines += ['inputMode: stdin', 'outputMode: text', 'exitCodeSuccess: [0]']
    else:
        lines += ['binaryPath: "%s"' % binary, 'exitCodeSuccess: [0]']
    return '\n'.join(lines) + '\n'

CLAUDE_CODE = client_yaml('Claude Code', 'prompt', '测试用 prompt Client（stdin 模式）',
                          command=PROMPT_CMD, args=PROMPT_ARGS)
BASH_CLIENT = client_yaml('bash-build', 'bash', '构建脚本', binary=BASH)
PY_CLIENT = client_yaml('py-runner', 'python', 'Python 执行器', binary=PY)
PS_CLIENT = client_yaml('ps-runner', 'powershell', 'PowerShell 执行器', binary=PS)

# ---------- TC-C2：11 个 Client ----------
C2 = [
    ('tc_c2_01.yaml', 'claude-review', 'prompt', '代码审查', 'claude', '--print --output-format json', None, '$.result'),
    ('tc_c2_02.yaml', 'claude-deploy', 'prompt', '部署助手', 'claude', '--print --output-format json', None, '$.url'),
    ('tc_c2_03.yaml', 'codex-lint', 'prompt', '静态检查', 'codex', '--quiet', None, None),
    ('tc_c2_04.yaml', 'gemini-analyze', 'prompt', '结果分析', 'gemini', '', None, None),
    ('tc_c2_05.yaml', 'bash-build', 'bash', '构建脚本', None, None, BASH, None),
    ('tc_c2_06.yaml', 'bash-clean', 'bash', '清理脚本', None, None, BASH, None),
    ('tc_c2_07.yaml', 'bash-deploy', 'bash', '部署脚本', None, None, 'C:/develop/Git/bin/bash.exe', None),  # /bin/bash 等价占位
    ('tc_c2_08.yaml', 'py-report', 'python', '生成报表', None, None, PY, None),
    ('tc_c2_09.yaml', 'py-sync', 'python', '数据同步', None, None, PY, None),
    ('tc_c2_10.yaml', 'ps-restart', 'powershell', '重启服务', None, None, PS, None),
    ('tc_c2_11.yaml', 'ps-collect', 'powershell', '采集指标', None, None, PS, None),
]
for fn, name, ctype, desc, cmd, args, binp, jpath in C2:
    body = ['name: %s' % name, 'type: %s' % ctype, 'description: %s' % desc]
    if ctype == 'prompt':
        body += ['command: %s' % cmd]
        if args: body += ['argsTemplate: "%s"' % args]
        body += ['inputMode: stdin', 'outputMode: text']
        if jpath: body += ['outputJsonPath: %s' % jpath]
        body += ['exitCodeSuccess: [0]']
    else:
        body += ['binaryPath: "%s"' % binp.replace(chr(92), '/'), 'exitCodeSuccess: [0]']
    w(os.path.join(FIX, 'tc_c2', fn), '\n'.join(body) + '\n')

# ---------- TC-O2：11 个 OP ----------
def op_yaml(name, ctype, desc, content, timeout, inputs='[]', outputs='[]'):
    return '\n'.join([
        'name: %s' % name, 'version: 1', 'type: %s' % ctype, 'description: %s' % desc,
        'content: |', *[('  ' + l) for l in content.split('\n')],
        'timeoutSeconds: %d' % timeout,
        'inputs: %s' % inputs, 'outputs: %s' % outputs,
    ]) + '\n'

BASH_OK = 'echo bash_ok\nprintf "OUTPUT_ARGS: count: %s\\n" "$(printf 7 | base64)"'
PY_OK = 'import base64\nprint("python_ok")\nprint("OUTPUT_ARGS: count: " + base64.b64encode(b"42").decode())'
PS_OK = 'Write-Output "powershell_ok"\n$b=[Text.Encoding]::UTF8.GetBytes("ok"); Write-Output ("OUTPUT_ARGS: ok: " + [Convert]::ToBase64String($b))'
FAIL_BASH = 'echo about_to_fail\nexit 1'

O2 = [
    ('tc_o2_01.yaml', 'op_prompt_review', 'prompt', 300, '代码审查', '审查代码并给出结论',
     '[{name: code, type: string, required: true, default: null, description: 待审查代码}]',
     '[{name: approved, type: string, description: 是否通过}]'),
    ('tc_o2_02.yaml', 'op_prompt_deploy', 'prompt', 120, '部署到生产', '部署应用',
     '[{name: env, type: string, required: true, default: null, description: 目标环境}]',
     '[{name: url, type: string, description: 访问地址}]'),
    ('tc_o2_03.yaml', 'op_codex_lint', 'prompt', 60, '静态检查', '运行 lint',
     '[]', '[{name: issues, type: string, description: 问题列表}]'),
    ('tc_o2_04.yaml', 'op_gemini_analyze', 'prompt', 300, '结果分析', '分析结果',
     '[]', '[]'),
    ('tc_o2_05.yaml', 'op_bash_build', 'bash', 60, '构建产物', BASH_OK,
     '[{name: target, type: string, required: false, default: null, description: 构建目标}]',
     '[{name: count, type: string, description: 产物数}]'),
    ('tc_o2_06.yaml', 'op_bash_clean', 'bash', 30, '清理缓存', BASH_OK,
     '[]', '[{name: count, type: string, description: 清理条数}]'),
    ('tc_o2_07.yaml', 'op_bash_deploy', 'bash', 120, '部署脚本', BASH_OK,
     '[]', '[{name: url, type: string, description: 地址}]'),
    ('tc_o2_08.yaml', 'op_python_report', 'python', 300, '生成报表', PY_OK,
     '[]', '[{name: count, type: string, description: 行数}]'),
    ('tc_o2_09.yaml', 'op_python_sync', 'python', 300, '同步数据', PY_OK,
     '[]', '[{name: count, type: string, description: 同步数}]'),
    ('tc_o2_10.yaml', 'op_ps_restart', 'powershell', 60, '重启服务', PS_OK,
     '[]', '[{name: ok, type: string, description: 是否成功}]'),
    ('tc_o2_11.yaml', 'op_ps_collect', 'powershell', 60, '采集指标', PS_OK,
     '[]', '[{name: ok, type: string, description: 指标}]'),
]
for fn, name, ctype, to, desc, content, inputs, outputs in O2:
    w(os.path.join(FIX, 'tc_o2', fn), op_yaml(name, ctype, desc, content, to, inputs, outputs))

# 失败 OP（tc_j2 共享）
w(os.path.join(FIX, 'tc_j2', 'op_always_fail.yaml'),
  op_yaml('op_always_fail', 'bash', '必定失败', FAIL_BASH, 30, '[]', '[]'))

# 可执行 OP fixtures（执行类用例直接用）：长跑 / 超时
w(os.path.join(FIX, 'tc_o2', 'op_sleep3.yaml'),
  op_yaml('op_sleep3', 'bash', '长跑 3 秒', 'echo slow_start\nsleep 3\necho slow_end', 30, '[]', '[]'))
w(os.path.join(FIX, 'tc_o2', 'op_timeout1.yaml'),
  op_yaml('op_timeout1', 'bash', '1 秒超时', 'echo t0\nsleep 5\necho never', 1, '[]', '[]'))

# ---------- Workflow 包（自足） ----------
def op_file(name, ctype, desc, content, timeout, inputs, outputs):
    return op_yaml(name, ctype, desc, content, timeout, inputs, outputs)

REVIEW_OP = op_file('op_prompt_review', 'prompt', '代码审查', '审查代码并给出结论', 300,
                    '[{name: code, type: string, required: true, default: null, description: 待审查代码}]',
                    '[{name: approved, type: string, description: 是否通过}]')
CLEAN_OP = op_file('op_bash_clean', 'bash', '清理缓存', BASH_OK, 30, '[]', '[{name: count, type: string, description: 清理条数}]')
FAIL_OP = op_file('op_always_fail', 'bash', '必定失败', FAIL_BASH, 30, '[]', '[]')
SLEEP_OP = op_file('op_sleep3', 'bash', '长跑 3 秒', 'echo slow_start\nsleep 3\necho slow_end', 30, '[]', '[]')

def wf_yaml(name, desc, op_version, with_client=True, inputs='[]', outputs='[]', nid_prefix='02'):
    client_line = (', clientName: "Claude Code", bindings: {code: {kind: literal, value: sample-code}}'
                   if with_client else '')
    return '\n'.join([
        'name: %s' % name, 'version: 1', 'description: %s' % desc,
        'inputs: %s' % inputs, 'outputs: %s' % outputs,
        'nodes:',
        '  - {workflowNodeId: %s0000000000000000000000000001, label: node_start, kind: start, position: {x: 40, y: 120}}' % nid_prefix,
        '  - {workflowNodeId: %s0000000000000000000000000002, label: node_op, kind: op, opName: op_prompt_review, opVersion: %d%s, position: {x: 240, y: 120}}' % (nid_prefix, op_version, client_line),
        '  - {workflowNodeId: %s0000000000000000000000000003, label: node_end, kind: end, position: {x: 440, y: 120}}' % nid_prefix,
        'edges:',
        '  - {from: %s0000000000000000000000000001, to: %s0000000000000000000000000002, condition: on_success}' % (nid_prefix, nid_prefix),
        '  - {from: %s0000000000000000000000000002, to: %s0000000000000000000000000003, condition: on_success}' % (nid_prefix, nid_prefix),
    ]) + '\n'

def wf_zip(path, name, desc, op_version, nid_prefix, extra_ops=(), extra_clients=(), with_client=True):
    files = {
        'workflow.yaml': wf_yaml(name, desc, op_version, with_client, nid_prefix=nid_prefix),
        'ops/op_prompt_review.yaml': REVIEW_OP,
        'clients/Claude Code.yaml': CLAUDE_CODE,
        'manifest.json': __import__('json').dumps({
            'kind': 'workflow', 'schemaVersion': 1, 'workflow': {'name': name, 'version': 1},
            'clients': [{'name': 'Claude Code', 'file': 'clients/Claude Code.yaml'}],
            'ops': [{'name': 'op_prompt_review', 'file': 'ops/op_prompt_review.yaml'}],
        }, ensure_ascii=False, indent=2),
    }
    for on, oy in extra_ops: files['ops/%s.yaml' % on] = oy
    for cn, cy in extra_clients: files['clients/%s.yaml' % cn] = cy
    zipp(path, files)

W3 = [
    ('tc_w3_01.zip', 'wf_deploy_prod', '生产部署', 1, '0101'),
    ('tc_w3_02.zip', 'wf_deploy_stage', '预发部署', 2, '0102'),
    ('tc_w3_03.zip', 'wf_release_check', '发布检查', 1, '0103'),
    ('tc_w3_04.zip', 'wf_code_review', '代码审查', 1, '0104'),
    ('tc_w3_05.zip', 'wf_log_scan', '日志扫描', 2, '0105'),
    ('tc_w3_06.zip', 'wf_build_pipeline', '构建流水线', 1, '0106'),
    ('tc_w3_07.zip', 'wf_smoke_test', '冒烟测试', 2, '0107'),
    ('tc_w3_08.zip', 'wf_notify', '通知', 1, '0108'),
    ('tc_w3_09.zip', 'wf_cleanup', '清理缓存', 1, '0109'),
    ('tc_w3_10.zip', 'wf_metrics', '采集指标', 1, '0110'),
    ('tc_w3_11.zip', 'wf_report', '生成报表', 1, '0111'),
]
for fn, name, desc, ver, prefix in W3:
    wf_zip(os.path.join(FIX, 'tc_w3', fn), name, desc, ver, prefix)

# YAML 载荷也单独提供（文档口径：打包前 payload）
for fn, name, desc, ver, prefix in W3:
    y = fn.replace('.zip', '.yaml')
    w(os.path.join(FIX, 'tc_w3', y), wf_yaml(name, desc, ver, nid_prefix=prefix))

# tc_j3：schedule OP Job（cron 每分钟）
JOB_J3_YAML = '\n'.join([
    'name: tc_j3_schedule', 'description: 每分钟 schedule OP Job',
    'target: {kind: op, opName: op_prompt_review, opVersion: 1, clientName: "Claude Code"}',
    'workspace: /path/to/workspace', 'inputs: {code: sample}',
    'trigger: {kind: schedule, cron: "* * * * *"}', 'concurrency: skip', 'enabled: true',
]) + '\n'
zipp(os.path.join(FIX, 'tc_j3', 'tc_j3_schedule.zip'), {
    'job.yaml': JOB_J3_YAML,
    'ops/op_prompt_review.yaml': REVIEW_OP,
    'clients/Claude Code.yaml': CLAUDE_CODE,
    'manifest.json': __import__('json').dumps({
        'kind': 'job', 'schemaVersion': 1, 'job': {'name': 'tc_j3_schedule', 'version': 1},
        'target': {'kind': 'op', 'name': 'op_prompt_review', 'version': 1, 'file': 'ops/op_prompt_review.yaml'},
        'clients': [{'name': 'Claude Code', 'file': 'clients/Claude Code.yaml'}],
        'ops': [{'name': 'op_prompt_review', 'file': 'ops/op_prompt_review.yaml'}],
    }, ensure_ascii=False, indent=2),
})

# tc_x3：Start→prompt→bash→End（两节点均绑 Client）
WF_X3 = '\n'.join([
    'name: wf_tc_x3_multi', 'version: 1', 'description: 多类型多节点工作流',
    'inputs: []', 'outputs: []',
    'nodes:',
    '  - {workflowNodeId: 03030000000000000000000000000001, label: node_start, kind: start, position: {x: 40, y: 120}}',
    '  - {workflowNodeId: 03030000000000000000000000000002, label: node_review, kind: op, opName: op_prompt_review, opVersion: 1, clientName: "Claude Code", bindings: {code: {kind: literal, value: sample-code}}, position: {x: 220, y: 120}}',
    '  - {workflowNodeId: 03030000000000000000000000000003, label: node_build, kind: op, opName: op_bash_clean, opVersion: 1, clientName: bash-build, position: {x: 400, y: 120}}',
    '  - {workflowNodeId: 03030000000000000000000000000004, label: node_end, kind: end, position: {x: 580, y: 120}}',
    'edges:',
    '  - {from: 03030000000000000000000000000001, to: 03030000000000000000000000000002, condition: on_success}',
    '  - {from: 03030000000000000000000000000002, to: 03030000000000000000000000000003, condition: on_success}',
    '  - {from: 03030000000000000000000000000003, to: 03030000000000000000000000000004, condition: on_success}',
]) + '\n'
zipp(os.path.join(FIX, 'tc_x3', 'tc_x3_multi.zip'), {
    'workflow.yaml': WF_X3,
    'ops/op_prompt_review.yaml': REVIEW_OP,
    'ops/op_bash_clean.yaml': CLEAN_OP,
    'clients/Claude Code.yaml': CLAUDE_CODE,
    'clients/bash-build.yaml': BASH_CLIENT,
    'manifest.json': __import__('json').dumps({
        'kind': 'workflow', 'schemaVersion': 1, 'workflow': {'name': 'wf_tc_x3_multi', 'version': 1},
        'clients': [{'name': 'Claude Code', 'file': 'clients/Claude Code.yaml'},
                    {'name': 'bash-build', 'file': 'clients/bash-build.yaml'}],
        'ops': [{'name': 'op_prompt_review', 'file': 'ops/op_prompt_review.yaml'},
                {'name': 'op_bash_clean', 'file': 'ops/op_bash_clean.yaml'}],
    }, ensure_ascii=False, indent=2),
})
w(os.path.join(FIX, 'tc_x3', 'workflow.yaml'), WF_X3)

# 失败工作流包（A 成功 → B 失败；重试/重跑失败系列复用）
WF_FAIL = '\n'.join([
    'name: wf_tc_fail', 'version: 1', 'description: 含失败节点工作流',
    'inputs: []', 'outputs: []',
    'nodes:',
    '  - {workflowNodeId: 04040000000000000000000000000001, label: node_start, kind: start, position: {x: 40, y: 120}}',
    '  - {workflowNodeId: 04040000000000000000000000000002, label: node_ok, kind: op, opName: op_bash_clean, opVersion: 1, clientName: bash-build, position: {x: 200, y: 120}}',
    '  - {workflowNodeId: 04040000000000000000000000000003, label: node_fail, kind: op, opName: op_always_fail, opVersion: 1, clientName: bash-build, position: {x: 360, y: 120}}',
    '  - {workflowNodeId: 04040000000000000000000000000004, label: node_end, kind: end, position: {x: 520, y: 120}}',
    'edges:',
    '  - {from: 04040000000000000000000000000001, to: 04040000000000000000000000000002, condition: on_success}',
    '  - {from: 04040000000000000000000000000002, to: 04040000000000000000000000000003, condition: on_success}',
    '  - {from: 04040000000000000000000000000003, to: 04040000000000000000000000000004, condition: on_success}',
]) + '\n'
zipp(os.path.join(FIX, 'tc_x3', 'wf_tc_fail.zip'), {
    'workflow.yaml': WF_FAIL,
    'ops/op_bash_clean.yaml': CLEAN_OP,
    'ops/op_always_fail.yaml': FAIL_OP,
    'clients/bash-build.yaml': BASH_CLIENT,
    'manifest.json': __import__('json').dumps({
        'kind': 'workflow', 'schemaVersion': 1, 'workflow': {'name': 'wf_tc_fail', 'version': 1},
        'clients': [{'name': 'bash-build', 'file': 'clients/bash-build.yaml'}],
        'ops': [{'name': 'op_bash_clean', 'file': 'ops/op_bash_clean.yaml'},
                {'name': 'op_always_fail', 'file': 'ops/op_always_fail.yaml'}],
    }, ensure_ascii=False, indent=2),
})

# 长跑工作流（终止系列）：Start→A(sleep3)→B(sleep3)→End
WF_SLOW = '\n'.join([
    'name: wf_tc_slow', 'version: 1', 'description: 长跑工作流',
    'inputs: []', 'outputs: []',
    'nodes:',
    '  - {workflowNodeId: 05050000000000000000000000000001, label: node_start, kind: start, position: {x: 40, y: 120}}',
    '  - {workflowNodeId: 05050000000000000000000000000002, label: node_a, kind: op, opName: op_sleep3, opVersion: 1, clientName: bash-build, position: {x: 200, y: 120}}',
    '  - {workflowNodeId: 05050000000000000000000000000003, label: node_b, kind: op, opName: op_sleep3, opVersion: 1, clientName: bash-build, position: {x: 360, y: 120}}',
    '  - {workflowNodeId: 05050000000000000000000000000004, label: node_end, kind: end, position: {x: 520, y: 120}}',
    'edges:',
    '  - {from: 05050000000000000000000000000001, to: 05050000000000000000000000000002, condition: on_success}',
    '  - {from: 05050000000000000000000000000002, to: 05050000000000000000000000000003, condition: on_success}',
    '  - {from: 05050000000000000000000000000003, to: 05050000000000000000000000000004, condition: on_success}',
]) + '\n'
zipp(os.path.join(FIX, 'tc_x3', 'wf_tc_slow.zip'), {
    'workflow.yaml': WF_SLOW,
    'ops/op_sleep3.yaml': SLEEP_OP,
    'clients/bash-build.yaml': BASH_CLIENT,
    'manifest.json': __import__('json').dumps({
        'kind': 'workflow', 'schemaVersion': 1, 'workflow': {'name': 'wf_tc_slow', 'version': 1},
        'clients': [{'name': 'bash-build', 'file': 'clients/bash-build.yaml'}],
        'ops': [{'name': 'op_sleep3', 'file': 'ops/op_sleep3.yaml'}],
    }, ensure_ascii=False, indent=2),
})

# ---------- tc_x4：Job ZIP 三件套 ----------
def job_zip(path, name, desc, target_yaml, manifest_target, extra_files):
    files = {'job.yaml': target_yaml, 'manifest.json': __import__('json').dumps(manifest_target, ensure_ascii=False, indent=2)}
    files.update(extra_files)
    zipp(path, files)

# schedule Workflow Job
JOB_X4SW_YAML = '\n'.join([
    'name: tc_x4_schedule_workflow', 'description: 每分钟 schedule Workflow Job',
    'target: {kind: workflow, workflowName: wf_deploy_prod, workflowVersion: 1}',
    'workspace: /path/to/workspace', 'inputs: {}',
    'trigger: {kind: schedule, cron: "* * * * *"}', 'concurrency: skip', 'enabled: true',
]) + '\n'
wf_zip(os.path.join(FIX, 'tc_w3', 'tc_w3_01.zip'), 'wf_deploy_prod', '生产部署', 1, '0101')  # 确保 wf_deploy_prod 包存在
job_zip(os.path.join(FIX, 'tc_x4', 'tc_x4_schedule_workflow.zip'), 'tc_x4_schedule_workflow',
        '每分钟 schedule Workflow Job', JOB_X4SW_YAML,
        {'kind': 'job', 'schemaVersion': 1, 'job': {'name': 'tc_x4_schedule_workflow', 'version': 1},
         'target': {'kind': 'workflow', 'name': 'wf_deploy_prod', 'version': 1, 'file': 'workflows/wf_deploy_prod.yaml'},
         'clients': [{'name': 'Claude Code', 'file': 'clients/Claude Code.yaml'}],
         'workflows': [{'name': 'wf_deploy_prod', 'file': 'workflows/wf_deploy_prod.yaml'}],
         'ops': [{'name': 'op_prompt_review', 'file': 'ops/op_prompt_review.yaml'}]},
        {'workflows/wf_deploy_prod.yaml': wf_yaml('wf_deploy_prod', '生产部署', 1, nid_prefix='0101'),
         'ops/op_prompt_review.yaml': REVIEW_OP,
         'clients/Claude Code.yaml': CLAUDE_CODE})

# manual OP Job
JOB_X4MO_YAML = '\n'.join([
    'name: tc_x4_manual_op', 'description: 手动 OP Job',
    'target: {kind: op, opName: op_prompt_review, opVersion: 1, clientName: "Claude Code"}',
    'workspace: /path/to/workspace', 'inputs: {code: manual-sample}',
    'trigger: {kind: manual}', 'concurrency: skip', 'enabled: true',
]) + '\n'
job_zip(os.path.join(FIX, 'tc_x4', 'tc_x4_manual_op.zip'), 'tc_x4_manual_op',
        '手动 OP Job', JOB_X4MO_YAML,
        {'kind': 'job', 'schemaVersion': 1, 'job': {'name': 'tc_x4_manual_op', 'version': 1},
         'target': {'kind': 'op', 'name': 'op_prompt_review', 'version': 1, 'file': 'ops/op_prompt_review.yaml'},
         'clients': [{'name': 'Claude Code', 'file': 'clients/Claude Code.yaml'}],
         'ops': [{'name': 'op_prompt_review', 'file': 'ops/op_prompt_review.yaml'}]},
        {'ops/op_prompt_review.yaml': REVIEW_OP, 'clients/Claude Code.yaml': CLAUDE_CODE})

# manual Workflow Job
JOB_X4MW_YAML = '\n'.join([
    'name: tc_x4_manual_workflow', 'description: 手动 Workflow Job',
    'target: {kind: workflow, workflowName: wf_deploy_prod, workflowVersion: 1}',
    'workspace: /path/to/workspace', 'inputs: {}',
    'trigger: {kind: manual}', 'concurrency: skip', 'enabled: true',
]) + '\n'
job_zip(os.path.join(FIX, 'tc_x4', 'tc_x4_manual_workflow.zip'), 'tc_x4_manual_workflow',
        '手动 Workflow Job', JOB_X4MW_YAML,
        {'kind': 'job', 'schemaVersion': 1, 'job': {'name': 'tc_x4_manual_workflow', 'version': 1},
         'target': {'kind': 'workflow', 'name': 'wf_deploy_prod', 'version': 1, 'file': 'workflows/wf_deploy_prod.yaml'},
         'workflows': [{'name': 'wf_deploy_prod', 'file': 'workflows/wf_deploy_prod.yaml'}],
         'ops': [{'name': 'op_prompt_review', 'file': 'ops/op_prompt_review.yaml'}]},
        {'workflows/wf_deploy_prod.yaml': wf_yaml('wf_deploy_prod', '生产部署', 1, nid_prefix='0101'),
         'ops/op_prompt_review.yaml': REVIEW_OP,
         'clients/Claude Code.yaml': CLAUDE_CODE})

# bash / python / powershell 执行用 Client YAML（测试经 UI/API 创建时使用）
w(os.path.join(FIX, 'tc_c2', 'clients_exec.yaml'),
   BASH_CLIENT + '\n---\n' + PY_CLIENT + '\n---\n' + PS_CLIENT)

# ---------- seed.sql（tc_r1：11 条 runs + 11 条 steps；时间相对 now） ----------
NOW_MS = "(CAST(strftime('%s','now') AS INTEGER) * 1000)"

def run_sql(idx, name, kind, jver, trig, tkind, tid, tver, tname, ws, status, ago_ms, term, fin_off=0):
    started = "NULL" if status == 'waiting' else f"{NOW_MS} - {ago_ms}"
    finished = "NULL" if status in ('waiting', 'running') else f"{NOW_MS} - {ago_ms} + {fin_off}"
    duration = "NULL" if status in ('waiting', 'running') else str(fin_off)
    jver_sql = "NULL" if jver is None else str(jver)
    term_sql = "NULL" if term is None else str(term)
    return f"""INSERT INTO job_runs(run_id,job_id,job_kind,job_version,triggered_by,target_kind,target_id,target_version,target_name,name,inputs,workspace,status,terminated_by,started_at_ms,finished_at_ms,duration_ms,created_at_ms,updated_at_ms)
VALUES('r{idx:02d}','seed-job-{idx:02d}','{kind}',{jver_sql},'{trig}','{tkind}','{tid}',{tver},'{tname}','{name}','{{}}','{ws}','{status}',{term_sql},{started},{finished},{duration},{NOW_MS} - {ago_ms} - 1000,{NOW_MS} - {ago_ms} + {fin_off});
"""

STEPS = []
def step_sql(idx, run, opid, opver, opname, status, ago_ms, fin_off=0):
    started = "NULL" if status == 'waiting' else f"{NOW_MS} - {ago_ms}"
    finished = "NULL" if status in ('waiting', 'running') else f"{NOW_MS} - {ago_ms} + {fin_off}"
    dur = "NULL" if status in ('waiting', 'running') else str(fin_off)
    exitc = "NULL" if status not in ('success', 'failed') else ("0" if status == 'success' else "1")
    timed = "0"
    return f"""INSERT INTO step_records(record_id,run_id,step_id,activation_seq,retry_seq,op_id,op_version,op_name,client_id,source,status,inputs,body_snapshot,workspace,outputs,raw_output,exit_code,error,timeout_ms,timed_out,created_at_ms,started_at_ms,finished_at_ms,duration_ms)
VALUES('s{idx:02d}','r{run:02d}','step-{run:02d}',1,1,'{opid}',{opver},'{opname}',NULL,'job','{status}','{{}}','body-{opname}','/path/ws-000',NULL,'output {status}',{exitc},NULL,60000,{timed},{NOW_MS} - {ago_ms} - 500,{started},{finished},{dur});
"""

ROWS = [
    (1, 'check_tests', 'virtual', None, 'single_op', 'op', 'op-1', 2, 'check_tests', '/path/ws-001', 'success', 10 * 60000, None, 5_000),
    (2, 'deploy_workflow', 'virtual', None, 'single_workflow', 'workflow', 'wf-1', 2, 'deploy_workflow', '/path/ws-002', 'failed', 30 * 60000, "'error'", 8_200),
    (3, 'hourly_check', 'persistent', 1, 'schedule', 'workflow', 'wf-1', 1, 'hourly_check', '/path/ws-003', 'success', 2 * 3600000, None, 5_300),
    (4, 'daily_cleanup', 'persistent', 2, 'schedule', 'op', 'op-1', 2, 'clean_logs', '/path/ws-001', 'success', 3 * 3600000, None, 3_200),
    (5, 'data_sync', 'persistent', 3, 'schedule', 'op', 'op-1', 3, 'process_data', '/path/ws-002', 'failed', 6 * 3600000, "'error'", 4_100),
    (6, 'deploy_workflow', 'persistent', 2, 'manual', 'workflow', 'wf-1', 2, 'deploy_workflow', '/path/ws-004', 'timeout', 20 * 3600000, "'timeout'", 120_000),
    (7, 'review', 'virtual', None, 'single_op', 'op', 'op-1', 2, 'review', '/path/ws-001', 'success', 40 * 3600000, None, 6_100),
    (8, 'hourly_check', 'persistent', 1, 'retry', 'workflow', 'wf-1', 1, 'hourly_check', '/path/ws-003', 'cancelled', 50 * 3600000, "'cancelled'", 1_500),
    (9, 'notify', 'persistent', 2, 'manual', 'op', 'op-1', 2, 'notify', '/path/ws-004', 'running', 5 * 60000, None, 0),
    (10, 'log_analysis', 'persistent', 1, 'schedule', 'workflow', 'wf-1', 1, 'log_analysis', '/path/ws-005', 'waiting', 0, None, 0),
    (11, 'clean_logs', 'persistent', 1, 'manual', 'op', 'op-1', 1, 'clean_logs', '/path/ws-005', 'success', 4 * 86400000, None, 3_100),
]
sql_parts = ['-- TC-R1 运行历史数据集（11 条 job_runs + 11 条 step_records；时间戳相对注入时刻）',
             '-- 注入：python -c 或者测试代码 sqlite3 执行本文件；waiting 行 started_at_ms 为 NULL']
for i, (idx, name, kind, jver, trig, tkind, tid, tver, tname, ws, status, ago, term, fin) in enumerate(ROWS, 1):
    sql_parts.append(run_sql(idx, name, kind, jver, trig, tkind, tid, tver, tname, ws, status, ago, term, fin))
    st = 'waiting' if status == 'waiting' else ('running' if status == 'running' else status)
    sql_parts.append(step_sql(idx, idx, tid.replace('op-', 'opx-').replace('wf-', 'wfx-'), tver, tname, st, ago, fin))
w(os.path.join(FIX, 'tc_r1', 'seed.sql'), '\n'.join(sql_parts) + '\n')

# ---------- seed.sql（tc_j2：3 条 failed run，job 按名称解析） ----------
tc_j2_sql = """-- TC-J2「最近执行失败」预置：对 job_log_scan / job_cleanup / job_report 注入 failed 的 job_runs + step_records
-- 前置：这三个 Job 已创建、op_always_fail 已导入
INSERT INTO job_runs(run_id,job_id,job_kind,job_version,triggered_by,target_kind,target_id,target_version,target_name,name,inputs,workspace,status,terminated_by,started_at_ms,finished_at_ms,duration_ms,created_at_ms,updated_at_ms)
SELECT 'rj1', j.job_id, 'persistent', 1, 'schedule', 'op', (SELECT op_id FROM ops WHERE name='op_always_fail'), 1, 'op_always_fail', j.name, '{}', j.workspace, 'failed', 'error', %(NOW)s - 3600000, %(NOW)s - 3600000 + 2100, 2100, %(NOW)s - 3600000 - 1000, %(NOW)s - 3600000 + 2100
FROM jobs j WHERE j.name='job_log_scan';
INSERT INTO job_runs(run_id,job_id,job_kind,job_version,triggered_by,target_kind,target_id,target_version,target_name,name,inputs,workspace,status,terminated_by,started_at_ms,finished_at_ms,duration_ms,created_at_ms,updated_at_ms)
SELECT 'rj2', j.job_id, 'persistent', 1, 'schedule', 'op', (SELECT op_id FROM ops WHERE name='op_always_fail'), 1, 'op_always_fail', j.name, '{}', j.workspace, 'failed', 'error', %(NOW)s - 7200000, %(NOW)s - 7200000 + 1900, 1900, %(NOW)s - 7200000 - 1000, %(NOW)s - 7200000 + 1900
FROM jobs j WHERE j.name='job_cleanup';
INSERT INTO job_runs(run_id,job_id,job_kind,job_version,triggered_by,target_kind,target_id,target_version,target_name,name,inputs,workspace,status,terminated_by,started_at_ms,finished_at_ms,duration_ms,created_at_ms,updated_at_ms)
SELECT 'rj3', j.job_id, 'persistent', 1, 'schedule', 'op', (SELECT op_id FROM ops WHERE name='op_always_fail'), 1, 'op_always_fail', j.name, '{}', j.workspace, 'failed', 'error', %(NOW)s - 10800000, %(NOW)s - 10800000 + 2600, 2600, %(NOW)s - 10800000 - 1000, %(NOW)s - 10800000 + 2600
FROM jobs j WHERE j.name='job_report';
INSERT INTO step_records(record_id,run_id,step_id,activation_seq,retry_seq,op_id,op_version,op_name,client_id,source,status,inputs,body_snapshot,workspace,outputs,raw_output,exit_code,error,timeout_ms,timed_out,created_at_ms,started_at_ms,finished_at_ms,duration_ms)
SELECT 'sj1', 'rj1', 'rj1', 1, 1, (SELECT op_id FROM ops WHERE name='op_always_fail'), 1, 'op_always_fail', NULL, 'job', 'failed', '{}', 'fail', NULL, NULL, 'exit 1', 1, 'exit code 1', 30000, 0, %(NOW)s - 3600000, %(NOW)s - 3600000, %(NOW)s - 3600000 + 2100, 2100
WHERE EXISTS(SELECT 1 FROM job_runs WHERE run_id='rj1');
INSERT INTO step_records(record_id,run_id,step_id,activation_seq,retry_seq,op_id,op_version,op_name,client_id,source,status,inputs,body_snapshot,workspace,outputs,raw_output,exit_code,error,timeout_ms,timed_out,created_at_ms,started_at_ms,finished_at_ms,duration_ms)
SELECT 'sj2', 'rj2', 'rj2', 1, 1, (SELECT op_id FROM ops WHERE name='op_always_fail'), 1, 'op_always_fail', NULL, 'job', 'failed', '{}', 'fail', NULL, NULL, 'exit 1', 1, 'exit code 1', 30000, 0, %(NOW)s - 7200000, %(NOW)s - 7200000, %(NOW)s - 7200000 + 1900, 1900
WHERE EXISTS(SELECT 1 FROM job_runs WHERE run_id='rj2');
INSERT INTO step_records(record_id,run_id,step_id,activation_seq,retry_seq,op_id,op_version,op_name,client_id,source,status,inputs,body_snapshot,workspace,outputs,raw_output,exit_code,error,timeout_ms,timed_out,created_at_ms,started_at_ms,finished_at_ms,duration_ms)
SELECT 'sj3', 'rj3', 'rj3', 1, 1, (SELECT op_id FROM ops WHERE name='op_always_fail'), 1, 'op_always_fail', NULL, 'job', 'failed', '{}', 'fail', NULL, NULL, 'exit 1', 1, 'exit code 1', 30000, 0, %(NOW)s - 10800000, %(NOW)s - 10800000, %(NOW)s - 10800000 + 2600, 2600
WHERE EXISTS(SELECT 1 FROM job_runs WHERE run_id='rj3');
""".replace('%(NOW)s', NOW_MS)
w(os.path.join(FIX, 'tc_j2', 'seed.sql'), tc_j2_sql)

print('fixtures generated under', FIX)
