/* 详情 / 执行历史 双标签公共组件：配置驱动，页面只提供列定义、取数函数与查看行为。 */
(function (global) {
  'use strict';

  var PAGE_SIZE = 5;

  function esc(v) {
    return String(v == null ? '' : v).replace(/[&<>"']/g, function (c) {
      return { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c];
    });
  }

  function fmtTime(v) {
    if (v == null || v === '') return '-';
    var n = Number(v);
    if (!isFinite(n)) return '-';
    var d = new Date(n);
    if (isNaN(d.getTime())) return '-';
    function p(x) { return x < 10 ? '0' + x : '' + x; }
    return d.getFullYear() + '-' + p(d.getMonth() + 1) + '-' + p(d.getDate()) + ' ' +
      p(d.getHours()) + ':' + p(d.getMinutes()) + ':' + p(d.getSeconds());
  }

  function fmtDuration(ms) {
    if (ms == null || ms === '') return '-';
    var n = Number(ms);
    if (!isFinite(n)) return '-';
    return (n / 1000).toFixed(1) + 's';
  }

  function jobNameText(row) {
    if (row && row.jobName != null && row.jobName !== '') return row.jobName;
    if (row && row.jobKind === 'virtual') return '单次执行';
    return '-';
  }

  function statusBadge(status) {
    var map = {
      success: 'badge badge-success">✓ 成功',
      failed: 'badge badge-failed">✗ 失败',
      timeout: 'badge badge-timeout">⏱ 超时',
      running: 'badge badge-running">● 运行中',
      waiting: 'badge badge-waiting">⏳ 等待中',
      terminating: 'badge badge-terminating">⏹ 终止中',
      cancelled: 'badge badge-off">⊘ 已取消'
    };
    var body = map[status] || 'badge badge-off">-';
    return '<span class="' + body + '</span>';
  }

  function triggerText(v) {
    if (typeof global.triggerTextOf === 'function') {
      var t = global.triggerTextOf(v);
      // 历史列沿用触发方式的短文案（手动 / 定时 / 重试），不展示「持久 Job /」前缀
      return String(t || v || '-').replace(/^持久 Job \/ /, '');
    }
    var map = { manual: '手动', schedule: '定时', retry: '重试', single_op: '单次执行', single_workflow: '单次执行' };
    return map[v] || v || '-';
  }

  function ensureStyle() {
    if (document.getElementById('historyTabsStyle')) return;
    var st = document.createElement('style');
    st.id = 'historyTabsStyle';
    st.textContent =
      '.ht-bar{display:flex;gap:4px;border-bottom:1px solid var(--border,#e5e7eb);margin:0 0 10px;padding:0 4px}' +
      '.ht-tab{appearance:none;border:0;background:transparent;padding:8px 14px;cursor:pointer;color:var(--text-dim,#6b7280);font-size:13px;border-bottom:2px solid transparent}' +
      '.ht-tab.active{color:var(--text,#111827);font-weight:600;border-bottom-color:var(--primary,#2563eb)}' +
      '.ht-pane{display:none}.ht-pane.active{display:block}' +
      '.ht-table{width:100%;border-collapse:collapse;font-size:13px;table-layout:fixed}' +
      '.ht-table th{text-align:left;padding:8px;color:var(--text-dim,#6b7280);font-weight:500;border-bottom:1px solid var(--border,#e5e7eb);white-space:nowrap}' +
      '.ht-table td{padding:8px;border-bottom:1px solid var(--border-soft,#f0f0f0);vertical-align:middle;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}' +
      '.badge{display:inline-block;font-size:11.5px;font-weight:600;padding:2px 9px;border-radius:999px;white-space:nowrap}' +
      '.badge-success{color:#16a34a;background:#e8f7ee}' +
      '.badge-failed{color:#dc2626;background:#fdecec}' +
      '.badge-timeout{color:#b45309;background:#fef3c7}' +
      '.badge-running{color:#1d6df0;background:rgba(29,109,240,.1)}' +
      '.badge-waiting{color:#6b7280;background:#f0f1f4}' +
      '.badge-terminating{color:#d97706;background:#fef3c7}' +
      '.badge-off{color:#6b7280;background:#f0f1f4}' +
      '.ht-empty{padding:18px 8px;text-align:center;color:var(--text-dim,#6b7280)}' +
      '.ht-error{padding:12px 8px;color:#b91c1c;background:#fef2f2;border-radius:4px;margin:6px 0}' +
      '.ht-pager{display:flex;align-items:center;justify-content:flex-end;gap:8px;padding:10px 4px 2px;font-size:12px;color:var(--text-dim,#6b7280)}' +
      '.ht-pager button{border:1px solid var(--border,#d1d5db);background:#fff;border-radius:4px;padding:3px 9px;cursor:pointer}' +
      '.ht-pager button:disabled{opacity:.45;cursor:not-allowed}';
    document.head.appendChild(st);
  }

  function mount(host, opts) {
    ensureStyle();
    opts = opts || {};
    if (!host) return null;
    host.innerHTML = '';
    host.className = (host.className || '') + ' ht-root';

    var bar = document.createElement('div');
    bar.className = 'ht-bar';
    var detailTab = document.createElement('button');
    detailTab.type = 'button';
    detailTab.className = 'ht-tab active';
    detailTab.textContent = opts.detailLabel || '详情';
    var historyTab = document.createElement('button');
    historyTab.type = 'button';
    historyTab.className = 'ht-tab';
    historyTab.textContent = opts.historyLabel || '执行历史';
    bar.appendChild(detailTab);
    bar.appendChild(historyTab);

    var detailPane = document.createElement('div');
    detailPane.className = 'ht-pane active';
    detailPane.innerHTML = opts.detailHtml || '';

    var historyPane = document.createElement('div');
    historyPane.className = 'ht-pane';

    host.appendChild(bar);
    host.appendChild(detailPane);
    host.appendChild(historyPane);

    var seq = 0;
    var loaded = false;
    var state = { page: 1, total: 0, items: [] };

    function activate(which) {
      var isDetail = which === 'detail';
      detailTab.classList.toggle('active', isDetail);
      historyTab.classList.toggle('active', !isDetail);
      detailPane.classList.toggle('active', isDetail);
      historyPane.classList.toggle('active', !isDetail);
    }

    function render() {
      var cols = opts.columns || [];
      var totalPages = Math.max(1, Math.ceil(state.total / PAGE_SIZE));
      var html = '<table class="ht-table"><thead><tr>';
      cols.forEach(function (c) {
        html += '<th style="width:' + esc(c.width || (100 / cols.length) + '%') + '">' + esc(c.label) + '</th>';
      });
      html += '</tr></thead><tbody>';
      if (!state.items.length) {
        html += '<tr><td colspan="' + cols.length + '"><div class="ht-empty">暂无执行记录</div></td></tr>';
      } else {
        state.items.forEach(function (row, ri) {
          html += '<tr>';
          cols.forEach(function (c) {
            html += '<td>' + c.render(row, ri) + '</td>';
          });
          html += '</tr>';
        });
      }
      html += '</tbody></table>';
      html += '<div class="ht-pager">' +
        '<button type="button" data-ht="prev"' + (state.page <= 1 ? ' disabled' : '') + '>上一页</button>' +
        '<span>第 ' + state.page + ' / ' + totalPages + ' 页 · 共 ' + state.total + ' 条</span>' +
        '<button type="button" data-ht="next"' + (state.page >= totalPages ? ' disabled' : '') + '>下一页</button>' +
        '</div>';
      historyPane.innerHTML = html;
      var prev = historyPane.querySelector('[data-ht="prev"]');
      var next = historyPane.querySelector('[data-ht="next"]');
      if (prev) prev.onclick = function () { if (state.page > 1) fetchPage(state.page - 1); };
      if (next) next.onclick = function () { if (state.page < totalPages) fetchPage(state.page + 1); };
      historyPane.querySelectorAll('[data-view]').forEach(function (btn) {
        // 真实 <a href> 入口交给浏览器原生导航，保证左键当前窗口、右键可新窗口
        if (!btn || btn.tagName === 'A') return;
        btn.onclick = function () {
          var idx = Number(btn.getAttribute('data-view'));
          if (opts.onView) opts.onView(state.items[idx], idx);
        };
      });
    }

    function fetchPage(page) {
      var my = ++seq;
      historyPane.innerHTML = '<div class="ht-empty">加载中…</div>';
      Promise.resolve(opts.fetchPage(page, PAGE_SIZE)).then(function (res) {
        if (my !== seq) return;
        if (!res || res.error) {
          var code = res && res.error ? String(res.error.code || '') : '';
          var msg = code.indexOf('_NOT_FOUND') >= 0
            ? '对象不存在或已删除'
            : ('加载失败：' + (res && res.error ? (res.error.message || res.error.code) : '未知错误'));
          historyPane.innerHTML = '<div class="ht-error">' + esc(msg) +
            ' <button type="button" data-ht="retry">重试</button></div>';
          var retry = historyPane.querySelector('[data-ht="retry"]');
          if (retry) retry.onclick = function () { fetchPage(page); };
          return;
        }
        loaded = true;
        state.page = Number(res.page) || page;
        state.total = Number(res.total) || 0;
        state.items = Array.isArray(res.items) ? res.items : [];
        render();
      }).catch(function (e) {
        if (my !== seq) return;
        historyPane.innerHTML = '<div class="ht-error">加载失败：' + esc(e && e.message ? e.message : e) +
          ' <button type="button" data-ht="retry">重试</button></div>';
        var retry = historyPane.querySelector('[data-ht="retry"]');
        if (retry) retry.onclick = function () { fetchPage(page); };
      });
    }

    detailTab.onclick = function () { activate('detail'); };
    historyTab.onclick = function () {
      activate('history');
      fetchPage(1);   // 每次切回都重置第 1 页并实时请求，不缓存
    };

    return {
      showDetail: function () { activate('detail'); },
      showHistory: function () { activate('history'); fetchPage(1); },
      refreshHistory: function () { if (loaded) fetchPage(1); }
    };
  }

  global.HistoryTabs = {
    mount: mount,
    pageSize: PAGE_SIZE,
    fmtTime: fmtTime,
    fmtDuration: fmtDuration,
    jobNameText: jobNameText,
    statusBadge: statusBadge,
    triggerText: triggerText,
    esc: esc
  };
})(window);
