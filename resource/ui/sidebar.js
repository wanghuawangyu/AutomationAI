/* 共享左侧菜单栏：页面只保留挂载点，菜单结构与 active 状态在此统一维护 */
(function () {
  var mount = document.getElementById('app-sidebar');
  if (!mount) return;

  var page = mount.getAttribute('data-page') || '';
  var items = [
    { key: 'client', href: 'client.html', icon: '🧩', label: 'Client 管理' },
    { key: 'op', href: 'op.html', icon: '📦', label: 'OP 管理' },
    { key: 'workflow', href: 'workflow.html', icon: '📋', label: 'Workflow 管理' },
    { key: 'job', href: 'job.html', icon: '⏰', label: 'Job 管理' },
    { key: 'runs', href: 'index.html', icon: '📜', label: '运行历史', star: true }
  ];

  function menuHtml() {
    return items.map(function (it) {
      var active = it.key === page ? ' active' : '';
      var current = active ? ' aria-current="page"' : '';
      var star = it.star ? '<span class="star">★</span>' : '';
      return '<a class="menu-item' + active + '" href="' + it.href + '"' + current + '>' +
        '<span class="mi-icon">' + it.icon + '</span>' + it.label + star + '</a>';
    }).join('');
  }

  var settingsActive = page === 'settings' ? ' active' : '';
  var settingsCurrent = settingsActive ? ' aria-current="page"' : '';

  mount.innerHTML =
    '<div class="brand">' +
      '<div class="brand-mark">⚡</div>' +
      '<div>' +
        '<div class="brand-name">AI 自动化</div>' +
        '<div class="brand-desc">CLI 工作流编排器</div>' +
      '</div>' +
    '</div>' +
    '<nav class="menu">' + menuHtml() + '</nav>' +
    '<div class="sidebar-foot">' +
      '<a class="foot-settings' + settingsActive + '" href="settings.html"' + settingsCurrent + '>' +
        '<span class="mi-icon">⚙️</span>设置</a>' +
      '<div class="foot-hint">执行点只有 Job · 后台运行</div>' +
    '</div>';
})();
