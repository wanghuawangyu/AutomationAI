# -*- coding: utf-8 -*-
"""TC-OPD-015..020：OP 编辑区固定高度与 CRLF/LF 脚本换行。"""
import os
import sqlite3

from conftest import create_op, wait_for

BASE = 1796480000000


def _db_path(server):
    return os.path.join(server.run_dir, 'data', 'data.db')


def _insert_op_run(server, op, bodies):
    """插入一个单次 OP Run 与多条 step 记录，body 按顺序对应 retry 1..N。"""
    conn = sqlite3.connect(_db_path(server), timeout=10)
    try:
        conn.execute(
            "INSERT INTO job_runs(run_id,job_id,job_kind,job_version,job_name,triggered_by,"
            "target_kind,target_id,target_version,target_name,name,inputs,workspace,status,"
            "started_at_ms,finished_at_ms,duration_ms,created_at_ms,updated_at_ms) "
            "VALUES('vinc0','virtual-vinc0','virtual',NULL,?,'single_op','op',?,1,?,?,'{}','/ws',"
            "'success',?,?,400,?,?)",
            (op['name'], op['opId'], op['name'], 'single-inc',
             str(BASE + 30000), str(BASE + 35000), str(BASE + 30000), str(BASE + 30000)))
        for idx, body in enumerate(bodies, start=1):
            started = str(BASE + 40000 + (idx - 1) * 10000)
            conn.execute(
                "INSERT INTO step_records(record_id,run_id,step_id,activation_seq,retry_seq,op_id,"
                "op_version,op_name,source,status,inputs,body_snapshot,workspace,timeout_ms,"
                "created_at_ms,started_at_ms,finished_at_ms,duration_ms) "
                "VALUES(?,?, 'st_inc',1,?,?,1,?,'step','success','{}',?,'/ws',30000,?,?,?,1000)",
                ('sinc%d' % idx, 'vinc0', idx, op['opId'], op['name'], body,
                 started, started, started))
        conn.commit()
    finally:
        conn.close()


def test_tc_opd_015_016_content_area_fixed_height(page, ctx):
    page.goto(ctx.url('op.html'))
    wait_for(lambda: 'OP 管理' in page.content())
    page.click('text=＋ 新建')
    wait_for(lambda: page.locator('#contentArea').is_visible())

    metrics = page.evaluate("""() => {
      const el = document.getElementById('contentArea');
      const cs = getComputedStyle(el);
      return {height: el.getBoundingClientRect().height, resize: cs.resize,
              overflowY: cs.overflowY, clientHeight: el.clientHeight, scrollHeight: el.scrollHeight};
    }""")
    assert abs(metrics['height'] - 540) <= 0.5, metrics
    assert metrics['resize'] == 'none', metrics
    assert metrics['overflowY'] == 'auto', metrics

    page.fill('#contentArea', '\n'.join(['line-%02d' % i for i in range(90)]))
    scrolled = page.evaluate("""() => {
      const el = document.getElementById('contentArea');
      return {height: el.getBoundingClientRect().height, clientHeight: el.clientHeight,
              scrollHeight: el.scrollHeight, resize: getComputedStyle(el).resize};
    }""")
    assert abs(scrolled['height'] - 540) <= 0.5, scrolled
    assert scrolled['scrollHeight'] > scrolled['clientHeight'], scrolled
    assert scrolled['resize'] == 'none', scrolled


def test_tc_opd_017_018_list_detail_newlines(page, ctx):
    cases = [
        ('tc_opd_crlf', 'line-1\r\nline-2\rline-3\nline-4',
         ['line-1', 'line-2', 'line-3', 'line-4']),
        ('tc_opd_lf', '  line-1\nline-2\nline-3', ['  line-1', 'line-2', 'line-3']),
    ]
    for name, content, _ in cases:
        create_op(ctx, name, 'prompt', content)

    page.goto(ctx.url('op.html'))
    wait_for(lambda: all(name in page.content() for name, _, _ in cases))

    for name, _, expected in cases:
        page.locator('tbody tr', has_text=name).first.locator('td').first.click()
        wait_for(lambda: page.locator('.detail-row:visible td.pre-wrap').count() == 1)
        cell = page.locator('.detail-row:visible td.pre-wrap').first
        assert cell.evaluate("el => getComputedStyle(el).whiteSpace") == 'pre-wrap'
        assert cell.inner_text().split('\n') == expected, (name, cell.inner_text())
        page.locator('tbody tr', has_text=name).first.locator('td').first.click()


def test_tc_opd_019_020_execution_detail_newlines_and_switch(page, ctx):
    op = create_op(ctx, 'tc_opd_exec', 'prompt', 'first')
    _insert_op_run(ctx, op, ['line-a\r\nline-b\rline-c', 'line-d\nline-e'])
    page.goto(ctx.url('index.html') + '?runId=vinc0&stepId=st_inc&activationSeq=1&retrySeq=1')
    wait_for(lambda: page.locator('#view-op-detail.active').count() == 1)
    page.click('#opBodyToggleIcon')
    wait_for(lambda: page.locator('#opBodyBlock').is_visible())

    body = page.locator('#opBodyBlock')
    assert body.evaluate("el => getComputedStyle(el).whiteSpace") == 'pre-wrap'
    assert body.inner_text().split('\n') == ['line-a', 'line-b', 'line-c']

    page.select_option('#opHistorySelect', '0')
    wait_for(lambda: body.inner_text().split('\n') == ['line-d', 'line-e'])
    assert body.evaluate("el => getComputedStyle(el).whiteSpace") == 'pre-wrap'
