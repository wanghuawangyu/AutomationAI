# -*- coding: utf-8 -*-
"""引用完整性：被 Workflow / Job 引用的 OP、被 Job 引用的 Workflow 禁止删除，但仍可修改。"""
from conftest import create_op, create_workflow, create_job, node


def _code(body):
    return ((body or {}).get("error") or {}).get("code")


def _client(server, name="ref-client"):
    st, body = server.api('/api/clients', 'POST', {
        "name": name, "type": "bash", "binaryPath": "C:/Windows/System32/cmd.exe",
    })
    assert st == 200, (st, body)
    return body


def _workflow_with_op(server, name, op):
    return create_workflow(server, name, [
        node('n-start', 'Start', 'start'),
        node('n-op', op['name'], 'op', opId=op['opId'], opVersion=op['version']),
        node('n-end', 'End', 'end'),
    ], [])


def test_op_referenced_by_workflow_cannot_delete_but_can_update(server):
    op = create_op(server, 'ref-op-wf', 'bash', 'echo hi')
    _workflow_with_op(server, 'ref-wf', op)

    st, body = server.api('/api/ops/%s' % op['opId'], 'DELETE')
    assert st == 409, (st, body)
    assert _code(body) == 'OP_REFERENCED'
    assert 'ref-wf' in body['error']['message']
    assert '不能删除' in body['error']['message'] and '仅修改' in body['error']['message']

    st, body = server.api('/api/ops/%s' % op['opId'])
    assert st == 200 and body['name'] == 'ref-op-wf', '删除被拒绝后 OP 必须仍存在'

    edited = dict(op)
    edited['description'] = 'edited while referenced'
    st, body = server.api('/api/ops/%s' % op['opId'], 'PUT',
                          {'op': edited, 'bumpVersion': False})
    assert st == 200 and body['description'] == 'edited while referenced', (st, body)


def test_op_referenced_by_job_cannot_delete(server):
    op = create_op(server, 'ref-op-job', 'bash', 'echo hi')
    client = _client(server)
    create_job(server, 'job-op-ref', {
        'kind': 'op', 'opId': op['opId'], 'opVersion': op['version'],
        'clientId': client['clientId'],
    }, {'kind': 'manual'})

    st, body = server.api('/api/ops/%s' % op['opId'], 'DELETE')
    assert st == 409, (st, body)
    assert _code(body) == 'OP_REFERENCED'
    assert 'job-op-ref' in body['error']['message']
    assert '不能删除' in body['error']['message'] and '仅修改' in body['error']['message']
    st, _ = server.api('/api/ops/%s' % op['opId'])
    assert st == 200


def test_workflow_referenced_by_job_cannot_delete_but_can_update(server):
    wf = create_workflow(server, 'ref-wf-job', [
        node('n-start', 'Start', 'start'),
        node('n-end', 'End', 'end'),
    ], [])
    create_job(server, 'job-wf-ref', {
        'kind': 'workflow', 'workflowId': wf['workflowId'], 'workflowVersion': wf['version'],
    }, {'kind': 'manual'})

    st, body = server.api('/api/workflows/%s' % wf['workflowId'], 'DELETE')
    assert st == 409, (st, body)
    assert _code(body) == 'WORKFLOW_REFERENCED'
    assert 'job-wf-ref' in body['error']['message']
    assert '不能删除' in body['error']['message'] and '仅修改' in body['error']['message']
    st, _ = server.api('/api/workflows/%s' % wf['workflowId'])
    assert st == 200

    edited = dict(wf)
    edited['description'] = 'edited while referenced'
    st, body = server.api('/api/workflows/%s' % wf['workflowId'], 'PUT',
                          {'workflow': edited, 'bumpVersion': False})
    assert st == 200 and body['description'] == 'edited while referenced', (st, body)


def test_unreferenced_op_and_workflow_can_delete(server):
    op = create_op(server, 'free-op', 'bash', 'echo hi')
    st, body = server.api('/api/ops/%s' % op['opId'], 'DELETE')
    assert st == 200, (st, body)
    st, _ = server.api('/api/ops/%s' % op['opId'])
    assert st == 404

    wf = create_workflow(server, 'free-wf', [
        node('n-start', 'Start', 'start'),
        node('n-end', 'End', 'end'),
    ], [])
    st, body = server.api('/api/workflows/%s' % wf['workflowId'], 'DELETE')
    assert st == 200, (st, body)
    st, _ = server.api('/api/workflows/%s' % wf['workflowId'])
    assert st == 404
