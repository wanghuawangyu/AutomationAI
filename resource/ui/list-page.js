/**
 * list-page.js —— 管理列表通用状态机（后端分页）
 *
 * var list = ListPage.create({
 *   endpoint: '/api/clients',
 *   defaultPageSize: 10,
 *   emptyPagePolicy: 'previous' | 'last',
 *   buildParams: function () { return { keyword: '...' }; },
 *   render: function (items, meta) { ... },
 *   onState: function (meta) { ... }   // 可选
 * });
 *
 * 页面通过 reload/filterChanged/refreshCurrent/setPage/setPageSize 驱动；
 * 控制器负责请求序列号、空页回退、错误保留旧数据。
 */
var ListPage = (function () {
  function create(cfg) {
    var conf = cfg || {};
    var state = {
      page: 1,
      pageSize: Number(conf.defaultPageSize || 10),
      total: 0,
      items: [],
      requestSeq: 0,
      loading: false,
      lastError: null,
      sortBy: null,
      sortOrder: 'desc',
      emptyPagePolicy: conf.emptyPagePolicy === 'last' ? 'last' : 'previous'
    };

    function snapshot() {
      return {
        page: state.page,
        pageSize: state.pageSize,
        total: state.total,
        items: state.items.slice(),
        loading: state.loading,
        lastError: state.lastError,
        sortBy: state.sortBy,
        sortOrder: state.sortOrder
      };
    }

    function buildUrl() {
      var params = new URLSearchParams();
      params.set('page', String(state.page));
      params.set('pageSize', String(state.pageSize));
      if (state.sortBy) {
        params.set('sortBy', state.sortBy);
        params.set('sortOrder', state.sortOrder);
      }
      var extra = conf.buildParams ? (conf.buildParams() || {}) : {};
      Object.keys(extra).forEach(function (k) {
        var v = extra[k];
        if (v === undefined || v === null || v === '') return;
        params.set(k, String(v));
      });
      return conf.endpoint + '?' + params.toString();
    }

    function emit() {
      var meta = snapshot();
      if (conf.render) conf.render(meta.items, meta);
      if (conf.onState) conf.onState(meta);
      return meta;
    }

    function fetchPage(isRetry) {
      var seq = ++state.requestSeq;
      state.loading = true;
      var url = buildUrl();
      return mockFetch(url).then(function (resp) {
        if (seq !== state.requestSeq) return null;
        state.loading = false;
        if (!resp || resp.error) {
          state.lastError = resp || { error: { code: 'NETWORK_ERROR', message: '请求失败' } };
          return emit();
        }
        state.lastError = null;
        state.items = listItems(resp);
        state.total = Number(resp.total || 0);
        state.page = Number(resp.page || state.page);
        state.pageSize = Number(resp.pageSize || state.pageSize);

        if (!state.items.length && state.page > 1 && !isRetry) {
          var lastPage = Math.max(1, Math.ceil(state.total / state.pageSize));
          state.page = state.emptyPagePolicy === 'last' ? lastPage : Math.max(1, state.page - 1);
          return fetchPage(true);
        }
        return emit();
      }, function (err) {
        if (seq !== state.requestSeq) return null;
        state.loading = false;
        state.lastError = { error: { code: 'NETWORK_ERROR', message: (err && err.message) || '请求失败' } };
        return emit();
      });
    }

    return {
      reload: function (opts) {
        if (!opts || opts.resetPage !== false) state.page = 1;
        return fetchPage(false);
      },
      refreshCurrent: function () { return fetchPage(false); },
      setPage: function (page) {
        state.page = Math.max(1, Number(page) || 1);
        return fetchPage(false);
      },
      setPageSize: function (size) {
        state.pageSize = Number(size) || Number(conf.defaultPageSize || 10);
        state.page = 1;
        return fetchPage(false);
      },
      filterChanged: function () {
        state.page = 1;
        return fetchPage(false);
      },
      setSort: function (field) {
        if (!state.sortBy || state.sortBy !== field) {
          state.sortBy = field;
          state.sortOrder = 'desc';
        } else if (state.sortOrder === 'desc') {
          state.sortOrder = 'asc';
        } else {
          state.sortBy = null;
          state.sortOrder = 'desc';
        }
        state.page = 1;
        return fetchPage(false);
      },
      handleEmptyPage: function (total) {
        return fetchPage(false);
      },
      getState: snapshot
    };
  }

  function sortHeader(list, field, label, style) {
    var sort = list.getState();
    var active = sort.sortBy === field;
    var order = active ? sort.sortOrder : '';
    var aria = active ? (order === 'asc' ? 'ascending' : 'descending') : 'none';
    var icon = active ? (order === 'asc' ? '↑' : '↓') : '↕';
    var styleAttr = style ? ' style="' + style + '"' : '';
    return '<th class="th-sortable" data-sort-field="' + field + '" role="button" tabindex="0"' +
      ' aria-sort="' + aria + '"' + styleAttr + '>' + label +
      '<span class="sort-indicator" aria-hidden="true">' + icon + '</span></th>';
  }

  function bindSort(root, list, beforeSort) {
    if (!root || root.getAttribute('data-sort-bound') === '1') return;
    root.setAttribute('data-sort-bound', '1');
    function activate(el) {
      if (!el) return;
      var field = el.getAttribute('data-sort-field');
      if (!field) return;
      if (beforeSort) beforeSort();
      list.setSort(field);
    }
    root.addEventListener('click', function (e) {
      activate(e.target.closest('[data-sort-field]'));
    });
    root.addEventListener('keydown', function (e) {
      if (e.key !== 'Enter' && e.key !== ' ' && e.key !== 'Spacebar') return;
      var el = e.target.closest('[data-sort-field]');
      if (!el) return;
      e.preventDefault();
      activate(el);
    });
  }

  return { create: create, sortHeader: sortHeader, bindSort: bindSort };
})();
