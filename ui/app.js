/* Labs Hub — embedded, dependency-free frontend. */
(() => {
  'use strict';
  const $ = (selector, root = document) => root.querySelector(selector);
  const $$ = (selector, root = document) => [...root.querySelectorAll(selector)];
  const esc = value => String(value ?? '').replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
  const I = window.icon;
  const session = window.__LABS_BOOT__?.session || '';
  const previewBase = path => {
    const boot = window.__LABS_BOOT__ || {};
    const origin = boot.previewOrigin || `${location.protocol}//${location.hostname}:${boot.previewPort || 4781}`;
    return origin + path;
  };
  const cards = new Map();
  const visible = new Set();
  const frameIds = new Set();
  let state = null, view = 'all', layout = 'grid', language = '', query = '', sort = 'recent';
  let viewer = null, modal = null, menuActions = [], observer = null, visibleTimer = null;
  let lastGridKey = '', lastLanguageKey = '', lastVersionKey = '', pollTimer = null, connected = false;
  let repoCache = [], repoSearch = '', addTab = 'github', branchData = null, branchProject = null;
  let detailsCache = {}, modalBusy = false;
  try { layout = localStorage.getItem('labs-layout') || 'grid'; sort = localStorage.getItem('labs-sort') || 'recent'; } catch {}

  async function api(path, options = {}) {
    const controller = new AbortController();
    const timer = setTimeout(() => controller.abort(), options.timeout || 65000);
    try {
      const response = await fetch(path, {
        method: options.method || (options.body === undefined ? 'GET' : 'POST'),
        headers: { 'X-Labs-Session': session, 'Content-Type': 'application/json' },
        body: options.body === undefined ? undefined : JSON.stringify(options.body),
        signal: controller.signal, cache: 'no-store', credentials: 'same-origin'
      });
      const data = await response.json();
      if (!response.ok) throw new Error(data.error || `Ошибка ${response.status}`);
      return data;
    } catch (error) {
      if (error.name === 'AbortError') throw new Error('Время ожидания истекло. Проект может ещё устанавливаться — проверьте журнал.');
      if (error instanceof TypeError) throw new Error('Нет связи с хабом. Проверьте, что программа запущена.');
      throw error;
    } finally { clearTimeout(timer); }
  }
  function toast(message, error = false) {
    const node = document.createElement('div');
    node.className = `toast${error ? ' error' : ''}`;
    node.innerHTML = `${I(error ? 'help' : 'check', 16)}<span>${esc(message)}</span><button class="icon-button" aria-label="Закрыть">${I('x', 13)}</button>`;
    $('button', node).onclick = () => node.remove();
    $('#toast-root').append(node);
    setTimeout(() => node.remove(), error ? 10000 : 4500);
  }
  async function action(callback, button) {
    const original = button?.innerHTML;
    if (button) { button.disabled = true; button.innerHTML = `<span class="spinner"></span>${button.classList.contains('icon-button') ? '' : 'Подождите…'}`; }
    try { await callback(); } catch (error) { toast(error.message, true); }
    finally { if (button?.isConnected) { button.disabled = false; button.innerHTML = original; } }
  }
  const project = id => state?.projects.find(p => p.id === id);
  const instance = id => state?.projects.flatMap(p => p.instances).find(i => i.id === id);
  const primary = p => p?.instances.find(i => i.primary);
  const allInstances = () => state?.projects.flatMap(p => p.instances) || [];
  function relativeTime(timestamp) {
    if (!timestamp) return 'локально';
    const minutes = Math.max(0, Math.floor(Date.now() / 1000 - timestamp) / 60);
    if (minutes < 1) return 'только что';
    if (minutes < 60) return `${Math.floor(minutes)} мин назад`;
    if (minutes < 1440) return `${Math.floor(minutes / 60)} ч назад`;
    const days = Math.floor(minutes / 1440);
    if (days < 30) return `${days} дн назад`;
    return new Date(timestamp * 1000).toLocaleDateString('ru-RU', { day: 'numeric', month: 'short' });
  }
  function plural(n, forms = ['проект', 'проекта', 'проектов']) {
    const v = Math.abs(n) % 100;
    return `${n} ${v >= 11 && v <= 19 ? forms[2] : v % 10 === 1 ? forms[0] : v % 10 >= 2 && v % 10 <= 4 ? forms[1] : forms[2]}`;
  }
  function languageClass(lang) {
    if (/node|javascript|typescript/i.test(lang)) return 'js';
    if (/html/i.test(lang)) return 'html';
    return /rust|python|go/i.test(lang) ? lang.toLowerCase() : '';
  }
  function languageMark(lang) {
    if (/node/i.test(lang)) return 'JS';
    if (/html/i.test(lang)) return '</>';
    if (/rust/i.test(lang)) return 'RS';
    if (/python/i.test(lang)) return 'PY';
    if (/go/i.test(lang)) return 'GO';
    if (/java/i.test(lang)) return 'JV';
    return esc(lang.slice(0, 2).toUpperCase());
  }
  function statusInfo(runtime) {
    return {
      stopped: ['Готов к запуску', '', 'play'], running: ['Работает', 'green', 'activity'],
      installing: ['Установка зависимостей', 'amber', 'download'], starting: ['Запуск сервера', 'amber', 'refresh'],
      stopping: ['Останавливается', 'amber', 'stop'], error: ['Ошибка', 'red', 'help']
    }[runtime?.status || 'stopped'];
  }
  function fillIcons(root = document) { $$('[data-icon]', root).forEach(node => { node.outerHTML = I(node.dataset.icon, Number(node.dataset.size) || 18); }); }
  function setConnection(ok) {
    connected = ok;
    $('#connection-status').classList.toggle('offline', !ok);
    $('#connection-status').innerHTML = `<i></i> ${ok ? 'Локально' : 'Нет связи'}`;
  }
  async function refresh() {
    try { state = await api('/api/state'); setConnection(true); render(); }
    catch (error) { setConnection(false); if (!state) showInitialError(error.message); }
  }
  function showInitialError(message) {
    $('#empty-state').hidden = false;
    $('#empty-state').innerHTML = `<div class="empty-icon">${I('server', 25)}</div><h2>Хаб недоступен</h2><p>${esc(message)}</p><button class="button" id="retry-connection">${I('refresh', 15)}Повторить</button>`;
    $('#retry-connection').onclick = refresh;
    $('#project-summary').textContent = 'Ожидание соединения';
  }
  function schedulePoll() { clearTimeout(pollTimer); pollTimer = setTimeout(async () => { await refresh(); schedulePoll(); }, document.hidden ? 10000 : 2200); }

  function render() {
    if (!state) return;
    $('#app-version').textContent = state.version;
    const buildTag = $('#build-tag');
    if (buildTag) buildTag.textContent = state.build ? `v${state.version} · ${state.build}` : `v${state.version}`;
    $('#all-count').textContent = state.projects.length;
    $('#running-count').textContent = state.active;
    $('#version-count').textContent = allInstances().length;
    const titles = { all: ['Все проекты', 'Проекты', ''], running: ['Запущенные', 'Запущенные', ''], versions: ['Версии проектов', 'Версии', ''] };
    const [title, crumb, description] = titles[view];
    $('#page-title').textContent = language || title;
    $('#breadcrumb-current').textContent = crumb;
    $('#page-description').textContent = description;
    $$('.main-nav [data-view]').forEach(button => button.classList.toggle('active', button.dataset.view === view));
    const languages = [...new Set(state.projects.map(p => p.language))].sort();
    const languageKey = languages.map(l => `${l}:${state.projects.filter(p => p.language === l).length}`).join('|') + language;
    if (languageKey !== lastLanguageKey) {
      $('#language-nav').innerHTML = languages.map(lang => `<button class="nav-item${language === lang ? ' active' : ''}" data-language="${esc(lang)}"><span class="language-symbol">${languageMark(lang)}</span><span>${esc(lang)}</span><span class="nav-count">${state.projects.filter(p => p.language === lang).length}</span></button>`).join('');
      lastLanguageKey = languageKey;
    }
    const isRunning = state.sync.status === 'running';
    const syncFailed = state.sync.status === 'error';
    $('#sync-indicator').className = `sync-indicator${isRunning ? ' busy' : syncFailed ? ' error' : ''}`;
    $('#sync-title').textContent = isRunning ? 'Синхронизация…' : syncFailed ? 'Ошибка синхронизации' : state.tokenSet ? 'GitHub подключён' : 'Локальный режим';
    $('#sync-subtitle').textContent = isRunning || syncFailed ? state.sync.message : state.tokenSet ? `@${state.githubAccount} · каждые ${state.settings.syncMinutes} мин` : 'Файлы хранятся локально';
    $('#sync-card').title = state.sync.message || 'Настройки синхронизации';
    $('#sync-button').disabled = isRunning;
    $('#sync-button').classList.toggle('spinning', isRunning);
    $('#preview-label').textContent = state.settings.autoPreview ? 'Автопревью включено' : 'Автопревью выключено';
    $('#preview-settings .status-dot').classList.toggle('green', state.settings.autoPreview);
    renderGallery();
    if (viewer) updateViewer();
  }
  function selectedEntries() {
    let entries = [];
    for (const p of state.projects) {
      for (const i of p.instances) {
        if (view === 'all' && !i.primary) continue;
        if (view === 'running' && i.runtime.status !== 'running') continue;
        if (language && p.language !== language) continue;
        const haystack = `${p.name} ${p.description} ${p.repo || ''} ${p.language} ${i.branch} ${i.name}`.toLowerCase();
        if (query && !haystack.includes(query.toLowerCase())) continue;
        entries.push({ p, i });
      }
    }
    entries.sort((a, b) => sort === 'name' ? a.p.name.localeCompare(b.p.name, 'ru') : sort === 'language' ? a.p.language.localeCompare(b.p.language) || a.p.name.localeCompare(b.p.name) : (b.p.lastSync || b.p.createdAt) - (a.p.lastSync || a.p.createdAt) || a.p.name.localeCompare(b.p.name));
    return entries;
  }
  function renderGallery() {
    const entries = selectedEntries();
    const grid = $('#project-grid');
    grid.classList.toggle('list', layout === 'list');
    $$('[data-layout]').forEach(b => b.classList.toggle('active', b.dataset.layout === layout));
    $('#heading-count').textContent = entries.length;
    $('#filter-label').textContent = query ? `НАЙДЕНО: ${entries.length}` : language ? language.toUpperCase() : view === 'versions' ? 'ВСЕ ВЕРСИИ' : view === 'running' ? 'СЕЙЧАС РАБОТАЮТ' : 'ВСЕ ПРОЕКТЫ';
    const key = entries.map(e => e.i.id).join('|') + layout;
    if (key !== lastGridKey) {
      const wanted = new Set(entries.map(e => e.i.id));
      for (const child of [...grid.children]) if (!wanted.has(child.dataset.instance)) child.remove();
      for (const { p, i } of entries) {
        let node = cards.get(i.id);
        if (!node) { node = createCard(i.id); cards.set(i.id, node); }
        grid.append(node);
      }
      lastGridKey = key;
      setupObserver();
    }
    for (const { p, i } of entries) updateCard(cards.get(i.id), p, i);
    $('#empty-state').hidden = entries.length > 0;
    if (!entries.length) {
      const filtered = query || language || view === 'running';
      $('#empty-state').innerHTML = `<div class="empty-icon">${I(filtered ? 'search' : 'box', 26)}</div><h2>${query ? 'Ничего не нашлось' : view === 'running' ? 'Нет запущенных проектов' : language ? 'Здесь пока нет проектов' : 'Нет проектов'}</h2><p>${query ? 'Попробуйте другое название, язык или ветку.' : view === 'running' ? 'Откройте проект, чтобы запустить сервер.' : 'Добавьте проект из GitHub или локальной папки.'}</p><button class="button ${filtered ? '' : 'primary'}" id="empty-action">${I(filtered ? 'grid' : 'plus', 15)}${filtered ? 'Показать все проекты' : 'Добавить проект'}</button>`;
      $('#empty-action').onclick = () => filtered ? resetFilters() : openAdd();
    }
    const total = view === 'versions' ? allInstances().length : state.projects.length;
    $('#project-summary').textContent = query || language || view === 'running' ? `${entries.length} из ${total}` : plural(total, view === 'versions' ? ['версия', 'версии', 'версий'] : undefined);
  }
  function createCard(id) {
    const node = document.createElement('article');
    node.className = 'project-card'; node.tabIndex = 0; node.dataset.instance = id;
    node.innerHTML = '<div class="card-preview"></div><div class="card-info"></div><div class="card-footer"></div>';
    node.setAttribute('role', 'button');
    return node;
  }
  function updateCard(node, p, i) {
    if (!node) return;
    const r = i.runtime, [label, color] = statusInfo(r);
    node.setAttribute('aria-label', `${p.name}: ${label}. Открыть проект`);
    const title = view === 'versions' && !i.primary ? `${p.name} / ${i.name}` : p.name;
    const description = p.description || p.repo || (p.source === 'demo' ? 'Демонстрационный проект' : 'Локальный проект');
    const info = $('.card-info', node);
    const syncWarning = p.syncError
      ? `<button type="button" class="icon-button sync-warning" data-sync-project aria-label="Повторить синхронизацию проекта ${esc(p.name)}" title="Ошибка синхронизации: ${esc(p.syncError)}. Нажмите, чтобы повторить.">${I('refresh', 13)}</button>`
      : '';
    const content = `<div class="card-title-row"><h2>${esc(title)}</h2>${p.source === 'demo' ? '<span class="demo-tag">DEMO</span>' : ''}${syncWarning}<button class="icon-button card-menu" data-menu="${esc(p.id)}" title="Действия с проектом" aria-label="Действия с проектом">${I('more', 17)}</button></div><p class="card-description">${esc(description)}</p><div class="card-meta"><span class="branch">${I('branch', 12)}<span>${esc(i.branch)}</span></span><span class="language"><i class="language-dot ${languageClass(p.language)}"></i>${esc(p.language)}</span><span class="updated">${relativeTime(p.lastSync || p.createdAt)}</span></div>`;
    if (info._content !== content) { info.innerHTML = content; info._content = content; }
    const port = r.port ? ` <span class="mono">:${r.port}</span>` : '';
    const status = r.status === 'error'
      ? `<button type="button" class="card-status card-error" data-card-logs aria-label="Открыть журнал ошибки проекта ${esc(p.name)}" title="${esc(r.message || 'Открыть журнал ошибки')}"><i class="status-dot ${color}"></i>${esc(label)}${port}<span class="error-log-link">${I('terminal', 11)}Журнал</span></button>`
      : `<span class="card-status"><i class="status-dot ${color}"></i>${esc(label)}${port}</span>`;
    const footer = `${status}<span class="card-versions" title="Количество версий">${I('layers', 12)} ${p.instances.length}</span>`;
    if (node.lastElementChild._content !== footer) { node.lastElementChild.innerHTML = footer; node.lastElementChild._content = footer; }
    const preview = $('.card-preview', node);
    const previewKey = `${r.status}:${i.hasPreview}`;
    if (preview.dataset.key !== previewKey) {
      preview.dataset.key = previewKey;
      if (r.status === 'running') {
        if (!$('iframe', preview)) {
          const fallback = i.hasPreview
            ? `<img class="preview-fallback" src="/preview/${i.id}/__labs_preview__" alt="Последнее сохранённое превью ${esc(p.name)}" loading="lazy">`
            : `<div class="preview-placeholder preview-loading"><span class="placeholder-mark">${languageMark(p.language)}</span><span class="spinner"></span><span>Загрузка превью…</span></div>`;
          preview.innerHTML = `${fallback}<iframe title="Превью ${esc(p.name)}" sandbox="allow-scripts allow-same-origin allow-forms allow-modals allow-popups allow-downloads" loading="lazy" referrerpolicy="no-referrer"></iframe><span class="preview-live"><i></i>LIVE</span><span class="preview-open">${I('external', 13)}</span>`;
          const frame = $('iframe', preview);
          frame.addEventListener('load', () => {
            frame.classList.add('loaded');
            $('.preview-fallback, .preview-loading', preview)?.remove();
          }, { once: true });
          const fallbackImage = $('.preview-fallback', preview);
          if (fallbackImage) fallbackImage.onerror = () => {
            fallbackImage.outerHTML = `<div class="preview-placeholder preview-loading"><span class="placeholder-mark">${languageMark(p.language)}</span><span class="spinner"></span><span>Загрузка превью…</span></div>`;
          };
          frame.src = previewBase(`/preview/${i.id}/`);
        }
      } else if (i.hasPreview) {
        preview.innerHTML = `<img src="/preview/${i.id}/__labs_preview__" alt="Превью ${esc(p.name)}" loading="lazy"><span class="preview-open">${I('play', 13)}</span>`;
        $('img', preview).onerror = () => { preview.innerHTML = placeholder(p); };
      } else { preview.innerHTML = `${placeholder(p)}<span class="preview-open">${I(r.status === 'error' ? 'terminal' : 'play', 13)}</span>`; }
    }
  }
  function placeholder(p) { return `<div class="preview-placeholder"><span class="placeholder-mark">${languageMark(p.language)}</span></div>`; }
  function setupObserver() {
    observer?.disconnect(); visible.clear();
    observer = new IntersectionObserver(entries => {
      for (const entry of entries) entry.isIntersecting ? visible.add(entry.target.dataset.instance) : visible.delete(entry.target.dataset.instance);
      clearTimeout(visibleTimer); visibleTimer = setTimeout(sendVisible, 350);
    }, { rootMargin: '60px', threshold: 0.15 });
    $$('#project-grid .project-card').forEach(node => observer.observe(node));
  }
  function sendVisible() {
    if (!state || document.hidden || viewer || modal) return;
    api('/api/visible', { body: { ids: [...visible] } }).catch(() => {});
  }
  function resetFilters() { view = 'all'; language = ''; query = ''; $('#search').value = ''; lastGridKey = ''; render(); }

  /* Context menus: every action is reachable with a mouse. */
  function closeMenu() { $('#context-root').innerHTML = ''; menuActions = []; }
  function showMenu(x, y, title, items) {
    closeMenu();
    menuActions = items.filter(i => i.action);
    $('#context-root').innerHTML = `<div class="context-menu" role="menu"><div class="context-title">${esc(title)}</div>${items.map(item => item.separator ? '<div class="context-separator"></div>' : `<button class="context-item${item.danger ? ' danger' : ''}" role="menuitem" data-menu-index="${menuActions.indexOf(item)}">${I(item.icon || 'chevron', 15)}<span>${esc(item.label)}</span>${item.trailing ? `<span class="trailing">${esc(item.trailing)}</span>` : ''}</button>`).join('')}</div>`;
    const menu = $('.context-menu');
    menu.style.left = `${Math.max(8, Math.min(x, innerWidth - 234))}px`;
    menu.style.top = `${Math.max(8, Math.min(y, innerHeight - menu.offsetHeight - 10))}px`;
    $$('.context-item', menu).forEach(button => button.onclick = async () => { const item = menuActions[Number(button.dataset.menuIndex)]; closeMenu(); if (item) await action(item.action, button); });
    $('.context-item', menu)?.focus({ preventScroll: true });
  }
  function projectMenu(id, x, y, instanceId) {
    const p = project(id); if (!p) return;
    const i = p.instances.find(i => i.id === instanceId) || primary(p); const r = i.runtime;
    showMenu(x, y, p.name, [
      { icon: 'play', label: 'Открыть проект', action: () => openViewer(id, i.id) },
      { icon: r.status === 'running' ? 'stop' : 'play', label: r.status === 'running' ? 'Остановить сервер' : 'Запустить сервер', action: () => r.status === 'running' ? stopInstance(i.id) : startInstance(i.id) },
      { icon: 'refresh', label: 'Перезапустить', action: () => restartInstance(i.id) },
      { separator: true },
      { icon: 'branch', label: 'Ветки и версии…', action: () => openBranches(id) },
      { icon: 'copy', label: 'Создать копию…', action: () => openBranches(id, 'create') },
      { icon: 'compare', label: 'Сравнить версии', action: () => openViewer(id, i.id, true) },
      { separator: true },
      { icon: 'refresh', label: p.syncError ? 'Повторить синхронизацию' : 'Синхронизировать', action: () => syncProject(id) },
      { icon: 'check', label: 'Автообновление', trailing: p.autoSync ? 'Вкл' : 'Выкл', action: async () => { await api(`/api/projects/${id}/settings`, { body: { autoSync: !p.autoSync } }); await refresh(); } },
      { icon: 'folder', label: 'Показать в папке', action: () => api(`/api/instances/${i.id}/reveal`, { body: {} }) },
      { icon: 'terminal', label: 'Журнал сервера', action: () => openViewer(id, i.id, false, true) },
      { separator: true },
      ...(!i.primary ? [{ icon: 'pin', label: 'Обновлять эту версию', trailing: i.autoUpdate ? 'Вкл' : 'Фикс.', action: async () => { await api(`/api/instances/${i.id}/settings`, { body: { autoUpdate: !i.autoUpdate } }); await refresh(); } }, { icon: 'trash', label: 'Удалить версию…', danger: true, action: () => confirmRemoveInstance(i.id) }, { separator: true }] : []),
      { icon: 'trash', label: 'Убрать из хаба…', danger: true, action: () => confirmRemoveProject(id) }
    ]);
  }

  /* Modal helpers */
  function openModal(type, title, subtitle, body, footer = '', wide = false) {
    closeMenu(); modal = { type }; modalBusy = false;
    $('#modal-root').innerHTML = `<div class="overlay modal-overlay"><section class="modal${wide ? ' wide' : ''}" role="dialog" aria-modal="true" aria-labelledby="modal-title"><header class="modal-header"><div><h2 id="modal-title">${esc(title)}</h2>${subtitle ? `<p>${esc(subtitle)}</p>` : ''}</div><button class="icon-button" id="modal-close" aria-label="Закрыть">${I('x', 18)}</button></header>${body}${footer ? `<footer class="modal-footer">${footer}</footer>` : ''}</section></div>`;
    $('#modal-close').onclick = closeModal;
    document.body.style.overflow = 'hidden';
    setTimeout(() => $('.modal input:not([type=checkbox]):not([type=radio]), .modal select, .modal .button')?.focus({ preventScroll: true }), 50);
  }
  function closeModal() {
    if (modalBusy) return;
    $('#modal-root').innerHTML = ''; modal = null;
    if (!viewer) document.body.style.overflow = '';
  }
  function modalError(message) {
    let node = $('#modal-error');
    if (!node) { node = document.createElement('div'); node.id = 'modal-error'; node.className = 'form-error'; $('.modal-body')?.prepend(node); }
    node.textContent = message; node.hidden = false; node.scrollIntoView({ block: 'nearest', behavior: 'smooth' });
  }
  function setModalBusy(busy, button, text = 'Сохранить') {
    modalBusy = busy;
    $$('.modal button, .modal input, .modal select').forEach(el => {
      if (busy) { el.dataset.labsWasDisabled = el.disabled ? '1' : ''; el.disabled = true; }
      else { if (el.dataset.labsWasDisabled !== '1') el.disabled = false; delete el.dataset.labsWasDisabled; }
    });
    if (button) button.innerHTML = busy ? '<span class="spinner"></span>Подождите…' : text;
  }
  const cancelButton = '<button class="button" id="modal-cancel">Отмена</button>';
  function bindCancel() { $('#modal-cancel')?.addEventListener('click', closeModal); }
  function toggle(name, title, description, checked, extra = '') {
    return `<div class="toggle-row"><div><strong>${title}</strong><p>${description}</p></div>${extra || `<label class="switch"><input type="checkbox" name="${name}" ${checked ? 'checked' : ''} aria-label="${title}"><span></span></label>`}</div>`;
  }

  function openSettings() {
    const s = state.settings;
    const body = `<form id="settings-form"><div class="modal-body"><div id="modal-error" class="form-error" hidden></div><section class="settings-section"><h3 class="section-heading">${I('github', 17)} GitHub</h3>${state.tokenSet ? `<div class="connected-account">${I('check', 15)} Подключён как <strong>@${esc(state.githubAccount)}</strong><span class="token-fingerprint" title="Отпечаток сохранённого токена">ключ ${esc(state.tokenFingerprint)}</span><button type="button" class="text-button" id="check-github">Проверить доступ</button><button type="button" class="text-button" id="clear-token">Отключить</button></div><p class="field-help" id="github-check-result" hidden></p>` : ''}<div class="field"><label for="github-token">${state.tokenSet ? 'Новый токен (необязательно)' : 'Personal access token'}</label><div class="input-action"><input id="github-token" name="token" type="password" autocomplete="off" spellcheck="false" placeholder="${state.tokenSet ? 'Пусто = текущий токен сохранится' : 'github_pat_… или ghp_…'}"><button type="button" class="icon-button" id="show-token" title="Показать токен" aria-label="Показать токен">${I('eye', 15)}</button></div><p class="field-help"><a href="https://github.com/settings/personal-access-tokens/new" target="_blank" rel="noopener noreferrer">Создать fine-grained токен</a> с доступом к нужным репозиториям и правом <strong>Contents: Read-only</strong>. Для списка репозиториев добавьте <strong>Metadata: Read-only</strong>.<br>${esc(state.tokenStorage)}. Ключ не передаётся в браузер после сохранения.</p><p class="field-help">Приватные репозитории не видны? У fine-grained токена проверьте <strong>Repository access</strong> и <strong>Metadata: Read-only</strong>; для classic нужен scope <strong>repo</strong>. Приватный репозиторий можно добавить по ссылке в окне добавления проекта.</p></div>${toggle('autoImport', 'Автоматически добавлять репозитории', 'Новые доступные репозитории появятся в галерее.', s.autoImport)}${toggle('privateOnly', 'Только приватные репозитории', 'Публичные можно добавить вручную в любой момент.', s.privateOnly)}<div class="field"><label for="github-owner">Владелец или организация</label><input id="github-owner" name="githubOwner" value="${esc(s.githubOwner)}" placeholder="Все доступные владельцы" autocomplete="off"><p class="field-help">Необязательно. Например, ваш логин GitHub — чтобы не импортировать чужие репозитории.</p></div></section><section class="settings-section"><h3 class="section-heading">${I('refresh', 17)} Синхронизация и версии</h3>${toggle('autoUpdate', 'Автообновление проектов', 'Только остановленные версии без локальных изменений. Fast-forward, без сброса вашей работы.', s.autoUpdate)}<div class="toggle-row"><div><strong>Интервал проверки</strong><p>Как часто спрашивать GitHub об обновлениях</p></div><select class="settings-number" name="syncMinutes" aria-label="Интервал проверки">${[1, 5, 15, 30, 60].map(n => `<option value="${n}" ${s.syncMinutes === n ? 'selected' : ''}>${n} мин</option>`).join('')}</select></div></section><section class="settings-section"><h3 class="section-heading">${I('eye', 17)} Живые превью</h3>${toggle('autoPreview', 'Автозапуск видимых проектов', 'Превью запускается, когда карточка появляется на экране. Можно выключить и запускать проекты кликом.', s.autoPreview)}<div class="toggle-row"><div><strong>Одновременно запущено</strong><p>Общий лимит серверов, включая сравнение версий</p></div><select class="settings-number" name="maxRunning" aria-label="Лимит серверов">${[1, 2, 3, 4, 6, 8].map(n => `<option value="${n}" ${s.maxRunning === n ? 'selected' : ''}>${n}</option>`).join('')}</select></div><div class="toggle-row"><div><strong>Останавливать после простоя</strong><p>Когда проект не открыт и не виден в галерее</p></div><select class="settings-number" name="idleMinutes" aria-label="Простой до остановки">${[5, 15, 30, 60].map(n => `<option value="${n}" ${s.idleMinutes === n ? 'selected' : ''}>${n} мин</option>`).join('')}</select></div></section><section class="settings-section"><h3 class="section-heading">${I('server', 17)}Локальное пространство</h3><div class="system-info">Проекты, общие зависимости и журнал хранятся в одной папке:<div class="system-path">${esc(state.dataDir)}</div><div class="tool-list">${Object.entries(state.tools).map(([name, version]) => `<span title="${esc(version || 'Не найден в PATH')}">${I(version ? 'check' : 'x', 12)}${esc(name)}</span>`).join('')}</div></div><p class="notice">Хаб запускает код ваших проектов с правами текущего пользователя. Добавляйте только репозитории, которым доверяете. Токен нужен только для чтения GitHub.</p></section></div></form>`;
    openModal('settings', 'Настройки', 'Локальные настройки хаба.', body, `<span class="footer-note">${I('lock', 12)} Только на этом устройстве</span>${cancelButton}<button class="button primary" type="submit" form="settings-form" id="save-settings">Сохранить</button>`, true);
    bindCancel();
    let clearToken = false;
    $('#show-token').onclick = () => { const input = $('#github-token'); input.type = input.type === 'password' ? 'text' : 'password'; };
    $('#clear-token')?.addEventListener('click', () => { clearToken = !clearToken; $('#clear-token').textContent = clearToken ? 'Отменить отключение' : 'Отключить'; $('#github-token').disabled = clearToken; });
    $('#check-github')?.addEventListener('click', event => action(async () => {
      const result = await api('/api/github/status', { timeout: 120000 });
      const node = $('#github-check-result'); if (!node) return;
      node.hidden = false;
      node.innerHTML = `${I('check', 12)} Токен сохранён (${esc(result.storage)}). Аккаунт @${esc(result.account)}. Доступно репозиториев: ${result.total}, приватных: ${result.private}.` + (result.private === 0 ? ' Если вы ожидали приватные, проверьте Repository access и Metadata: Read-only у токена.' : '');
    }, event.currentTarget));
    $('#settings-form').onsubmit = async event => {
      event.preventDefault(); const form = new FormData(event.target); const token = String(form.get('token') || '').trim();
      const settings = { autoImport: form.has('autoImport'), privateOnly: form.has('privateOnly'), githubOwner: String(form.get('githubOwner') || '').trim(), autoUpdate: form.has('autoUpdate'), syncMinutes: Number(form.get('syncMinutes')), autoPreview: form.has('autoPreview'), maxRunning: Number(form.get('maxRunning')), idleMinutes: Number(form.get('idleMinutes')) };
      const button = $('#save-settings'); setModalBusy(true, button);
      try {
        state = await api('/api/settings', { body: { settings, token, clearToken } });
        setModalBusy(false); closeModal(); render(); toast('Настройки сохранены');
        if (token && settings.autoImport) { await api('/api/sync', { body: {} }); await refresh(); }
      } catch (error) { setModalBusy(false); modalError(error.message); }
    };
  }

  function openAdd(tab = 'github') {
    addTab = tab;
    const tabs = `<div class="tabs"><button class="tab${tab === 'github' ? ' active' : ''}" data-add-tab="github">${I('github', 15)}Из GitHub</button><button class="tab${tab === 'local' ? ' active' : ''}" data-add-tab="local">${I('folder', 15)}Локальная папка</button></div>`;
    let body;
    if (tab === 'local') {
      body = `<form id="local-form"><div class="modal-body"><div class="form-error" id="modal-error" hidden></div><div class="field"><label for="local-path">Путь к проекту</label><input id="local-path" name="path" required placeholder="C:\\Users\\you\\projects\\my-experiment" autocomplete="off"><p class="field-help">Папка остаётся на месте. Хаб не копирует и не изменяет исходные файлы.</p></div><div class="field"><label for="local-name">Название в галерее</label><input id="local-name" name="name" placeholder="Название папки" maxlength="80"></div><p class="notice">HTML / JS работает без установки. Для Node.js, Python, Rust, Go и других языков хаб определит команду запуска. Нестандартный проект? Добавьте <span class="mono">labs.hub.json</span>.</p></div></form>`;
    } else if (!state.tokenSet) {
      body = `<div class="modal-body"><div class="github-connect">${I('github', 35)}<h3>Ваши репозитории. На вашем компьютере.</h3><p>Подключите приватный GitHub один раз. Хаб найдёт проекты, клонирует их и будет следить за обновлениями.</p><button class="button primary" id="connect-github">${I('plus', 15)}Подключить GitHub</button></div><p class="notice">${I('lock', 12)} Токен хранится локально и используется только для чтения. Можно начать с локальной папки без ключа.</p></div>`;
    } else {
      body = `<form id="github-form"><div class="modal-body"><div class="form-error" id="modal-error" hidden></div><div class="field"><label for="repo-select">Репозиторий</label><div class="input-action"><select id="repo-select" name="repo" required><option value="">Загрузка…</option></select><button type="button" class="icon-button" id="refresh-repos" title="Обновить список" aria-label="Обновить список">${I('refresh', 15)}</button></div></div><div class="field"><label for="branch-select">Ветка</label><select id="branch-select" name="branch"><option value="">Основная ветка</option></select></div><details class="manual-repo"><summary>Нет в списке? Добавить по ссылке</summary><input id="repo-input" placeholder="owner/repository или https://github.com/…" autocomplete="off" spellcheck="false"></details></div></form>`;
    }
    const footer = tab === 'local' ? `${cancelButton}<button class="button primary" form="local-form" type="submit" id="import-project">${I('plus', 15)}Добавить</button>` : state.tokenSet && tab === 'github' ? `${cancelButton}<button class="button primary" form="github-form" type="submit" id="import-project">Добавить</button>` : '';
    openModal('add', 'Добавить проект', '', tabs + body, footer);
    bindCancel();
    $$('[data-add-tab]').forEach(button => button.onclick = () => openAdd(button.dataset.addTab));
    $('#connect-github')?.addEventListener('click', openSettings);
    $('#local-form')?.addEventListener('submit', async event => {
      event.preventDefault(); const form = new FormData(event.target); const button = $('#import-project'); setModalBusy(true, button);
      try { await api('/api/projects/local', { body: Object.fromEntries(form), timeout: 30000 }); setModalBusy(false); closeModal(); resetFilters(); await refresh(); toast('Проект добавлен'); }
      catch (error) { setModalBusy(false); modalError(error.message); }
    });
    if ($('#github-form')) {
      const repoSelect = $('#repo-select'), branchSelect = $('#branch-select'), manual = $('#repo-input');
      const setBranches = (branches, preferred) => {
        branchSelect.innerHTML = '<option value="">Основная ветка</option>' + branches.map(b => `<option value="${esc(b)}">${esc(b)}</option>`).join('');
        if (preferred && branches.includes(preferred)) branchSelect.value = preferred;
        branchSelect.disabled = false;
      };
      const loadBranches = async repo => {
        if (!repo) { setBranches([]); return; }
        branchSelect.disabled = true; branchSelect.innerHTML = '<option value="">Загрузка веток…</option>';
        try {
          const result = await api(`/api/github/branches?repo=${encodeURIComponent(repo)}`, { timeout: 120000 });
          if (!branchSelect.isConnected) return;
          const preferred = repoCache.find(r => r.fullName.toLowerCase() === repo.toLowerCase())?.branch;
          setBranches(result.branches || [], preferred);
        } catch (error) {
          if (!branchSelect.isConnected) return;
          setBranches([]); branchSelect.title = error.message;
        }
      };
      const loadRepos = async () => {
        repoSelect.disabled = true; repoSelect.innerHTML = '<option value="">Загрузка…</option>';
        try {
          repoCache = await api('/api/repositories', { timeout: 120000 });
          if (!repoSelect.isConnected) return;
          const option = r => `<option value="${esc(r.fullName)}">${esc(r.fullName)}</option>`;
          const priv = repoCache.filter(r => r.private), pub = repoCache.filter(r => !r.private);
          repoSelect.innerHTML = '<option value="">Выберите репозиторий</option>'
            + (priv.length ? `<optgroup label="Private">${priv.map(option).join('')}</optgroup>` : '')
            + (pub.length ? `<optgroup label="Public">${pub.map(option).join('')}</optgroup>` : '');
          repoSelect.disabled = false;
          if (repoCache.length === 1) { repoSelect.value = repoCache[0].fullName; loadBranches(repoSelect.value); }
        } catch (error) {
          if (!repoSelect.isConnected) return;
          repoSelect.innerHTML = '<option value="">Не удалось загрузить</option>'; repoSelect.disabled = false; modalError(error.message);
        }
      };
      repoSelect.onchange = () => { manual.value = ''; loadBranches(repoSelect.value); };
      manual.onchange = () => { const value = manual.value.trim(); if (value) { repoSelect.value = ''; loadBranches(value); } };
      $('#refresh-repos').onclick = loadRepos;
      $('#github-form').onsubmit = async event => {
        event.preventDefault(); const button = $('#import-project');
        const repo = manual.value.trim() || repoSelect.value;
        if (!repo) { modalError('Выберите репозиторий'); return; }
        const branch = branchSelect.value;
        setModalBusy(true, button);
        try { await api('/api/projects', { body: { repo, branch: branch || undefined }, timeout: 960000 }); setModalBusy(false); closeModal(); resetFilters(); await refresh(); toast('Репозиторий клонирован'); }
        catch (error) { setModalBusy(false); modalError(error.message); }
      };
      loadRepos();
    }
  }

  async function openBranches(projectId, mode = 'create', selectedBranch) {
    const p = project(projectId); if (!p) return;
    branchProject = projectId;
    openModal('branches', 'Ветки и версии', `${p.name} · новая идея не должна ломать предыдущую.`, '<div class="modal-body"><div class="loading-row"><span class="spinner"></span>Чтение веток и последних коммитов…</div></div>');
    try {
      const info = await api(`/api/projects/${projectId}/branches${selectedBranch ? `?branch=${encodeURIComponent(selectedBranch)}` : ''}`, { timeout: 200000 });
      if (modal?.type !== 'branches' || branchProject !== projectId) return;
      branchData = info;
      const branch = selectedBranch || info.current || p.branch;
      const body = `<form id="branch-form"><div class="modal-body"><div class="form-error" id="modal-error" hidden></div><div class="form-row"><label class="radio-card"><input type="radio" name="mode" value="create" ${mode === 'create' ? 'checked' : ''}><span><strong>Отдельная копия</strong><small>Своя папка и сервер. Удобно сравнивать с основной версией.</small></span></label><label class="radio-card"><input type="radio" name="mode" value="checkout" ${mode === 'checkout' ? 'checked' : ''} ${info.dirty ? 'disabled' : ''}><span><strong>Переключить основную</strong><small>Остановить сервер и выбрать другую ветку или коммит.</small></span></label></div>${info.dirty ? '<p class="notice warning">В основной версии есть локальные изменения. Переключение недоступно, но отдельную копию создать можно.</p>' : ''}<div class="field" style="margin-top:20px"><label for="branch-select">Ветка</label><select id="branch-select" name="branch">${info.branches.map(b => `<option value="${esc(b)}" ${b === branch ? 'selected' : ''}>${esc(b)}</option>`).join('')}</select></div><div class="field"><label for="commit-select">Начальная точка</label><select id="commit-select" name="commit"><option value="">Последний коммит ветки</option>${info.commits.map(c => `<option value="${esc(c.hash)}">${esc(c.hash.slice(0, 7))} · ${esc(c.message)}</option>`).join('')}</select><p class="field-help">Можно вернуться к любому из 25 последних коммитов. Копия с выбранным коммитом фиксируется и не автообновляется.</p></div><div class="field" id="version-name-field"><label for="version-name">Название версии</label><input id="version-name" name="name" maxlength="60" placeholder="Например, новый интерфейс"></div><p class="notice">${I('layers', 13)} Git worktree использует общую историю репозитория. Зависимости с одинаковым lockfile тоже переиспользуются.</p></div></form>`;
      openModal('branches', 'Ветки и версии', `${p.name} · основная версия: ${info.current}`, body, `${cancelButton}<button class="button primary" type="submit" form="branch-form" id="apply-branch">Создать версию</button>`);
      bindCancel();
      const updateMode = () => { const create = $('#branch-form input[name=mode]:checked').value === 'create'; $('#version-name-field').hidden = !create; $('#apply-branch').textContent = create ? 'Создать версию' : 'Переключить ветку'; };
      $$('input[name=mode]').forEach(input => input.onchange = updateMode); updateMode();
      $('#branch-select').onchange = async event => {
        const chosen = event.target.value; const commitSelect = $('#commit-select'); commitSelect.disabled = true;
        try { const next = await api(`/api/projects/${projectId}/branches?branch=${encodeURIComponent(chosen)}`, { timeout: 200000 }); if ($('#branch-select')?.value !== chosen) return; branchData.commits = next.commits; commitSelect.innerHTML = `<option value="">Последний коммит ветки</option>${next.commits.map(c => `<option value="${esc(c.hash)}">${esc(c.hash.slice(0, 7))} · ${esc(c.message)}</option>`).join('')}`; }
        catch (error) { modalError(error.message); } finally { if (commitSelect.isConnected) commitSelect.disabled = false; }
      };
      $('#branch-form').onsubmit = async event => {
        event.preventDefault(); const form = new FormData(event.target); const values = Object.fromEntries(form); const create = values.mode === 'create'; const button = $('#apply-branch'); const label = button.textContent; setModalBusy(true, button);
        try {
          const result = await api(`/api/projects/${projectId}/${create ? 'instances' : 'checkout'}`, { body: values, timeout: 200000 });
          setModalBusy(false); closeModal(); await refresh();
          if (viewer?.projectId === projectId) { if (create) viewer.leftId = result.instance.id; viewer.versionKey = ''; updateViewer(); await startInstance(viewer.leftId); }
          toast(create ? 'Отдельная версия создана' : 'Ветка основной версии переключена');
        } catch (error) { setModalBusy(false); modalError(error.message); button.textContent = label; }
      };
    } catch (error) { if (modal?.type === 'branches') { $('.modal-body').innerHTML = `<div class="form-error">${esc(error.message)}</div>`; } else toast(error.message, true); }
  }
  function confirmRemoveProject(id) {
    const p = project(id); if (!p) return;
    openModal('confirm', 'Убрать проект из хаба?', 'Это действие не удаляет исходные файлы.', `<div class="modal-body"><p style="font-size:12px;line-height:1.8;margin:0;color:#839674"><span class="confirm-name">${esc(p.name)}</span> исчезнет из галереи, его серверы остановятся. Репозиторий, версии и общие зависимости останутся на диске.</p><p class="notice">Проект не будет импортироваться автоматически повторно. Его можно добавить снова вручную.</p></div>`, `${cancelButton}<button class="button danger" id="confirm-remove">Убрать из хаба</button>`);
    bindCancel(); $('#confirm-remove').onclick = () => action(async () => { await api(`/api/projects/${id}`, { method: 'DELETE' }); if (viewer?.projectId === id) closeViewer(); closeModal(); lastGridKey = ''; await refresh(); toast('Проект убран. Файлы сохранены.'); }, $('#confirm-remove'));
  }
  function confirmRemoveInstance(id) {
    const i = instance(id); if (!i) return;
    openModal('confirm', 'Удалить отдельную версию?', 'Основная версия останется нетронутой.', `<div class="modal-body"><p style="font-size:12px;line-height:1.8;color:#839674">Версия <span class="confirm-name">${esc(i.name)}</span> будет остановлена и удалена из Git worktree.</p><p class="notice warning">Если в этой версии есть незакоммиченные изменения, хаб откажется её удалять. Сначала сохраните свою работу.</p></div>`, `${cancelButton}<button class="button danger" id="confirm-remove">Удалить версию</button>`);
    bindCancel(); $('#confirm-remove').onclick = () => action(async () => { await api(`/api/instances/${id}`, { method: 'DELETE', timeout: 30000 }); if (viewer?.leftId === id) viewer.leftId = primary(project(i.projectId)).id; if (viewer?.rightId === id) viewer.rightId = null; closeModal(); lastGridKey = ''; await refresh(); toast('Версия удалена'); }, $('#confirm-remove'));
  }

  /* Project viewer and side-by-side comparison */
  async function startInstance(id) { await api(`/api/instances/${id}/start`, { body: {} }); await refresh(); }
  async function stopInstance(id) { await api(`/api/instances/${id}/stop`, { body: {} }); await refresh(); }
  async function restartInstance(id) { await api(`/api/instances/${id}/restart`, { body: {} }); await refresh(); }
  async function syncProject(id) {
    await api(`/api/projects/${id}/sync`, { body: {} });
    await refresh();
    toast('Проверка обновлений запущена');
  }
  function openViewer(projectId, instanceId, compare = false, logs = false) {
    const p = project(projectId); if (!p) return;
    closeMenu();
    const leftId = instanceId || primary(p).id;
    const rightId = compare ? p.instances.find(i => i.id !== leftId)?.id || null : null;
    viewer = { projectId, leftId, rightId, compare, logs, versionKey: '', detailKey: '' };
    document.body.style.overflow = 'hidden';
    renderViewer();
    if (!logs) {
      action(() => startInstance(leftId)).catch(() => {});
      if (rightId) action(() => startInstance(rightId)).catch(() => {});
    }
    loadDetails(leftId);
  }
  function closeViewer() { $('#viewer-root').innerHTML = ''; viewer = null; if (!modal) document.body.style.overflow = ''; sendVisible(); }
  function versionOptions(p, selected, empty = false) {
    return `${empty ? '<option value="">Выбрать версию…</option>' : ''}${p.instances.map(i => `<option value="${esc(i.id)}" ${selected === i.id ? 'selected' : ''}>${esc(i.name)} · ${esc(i.branch)}</option>`).join('')}<option value="__new">＋ Создать версию…</option><option value="__branches">Ветки и коммиты…</option>`;
  }
  function paneHtml(side) {
    return `<section class="preview-pane" data-pane="${side}"><div class="pane-bar"><span class="pane-letter">${side === 'left' ? 'A' : 'B'}</span><strong class="pane-name"></strong>${side === 'right' ? '<select class="right-version" aria-label="Версия для сравнения"></select>' : '<span class="pane-branch"></span>'}<button class="icon-button pane-reload" title="Обновить превью" aria-label="Обновить превью">${I('refresh', 13)}</button></div><div class="pane-placeholder"></div></section>`;
  }
  function renderViewer() {
    if (!viewer) return;
    const p = project(viewer.projectId); if (!p) { closeViewer(); return; }
    $('#viewer-root').innerHTML = `<section class="viewer-overlay" role="dialog" aria-modal="true" aria-label="Просмотр ${esc(p.name)}"><header class="viewer-header"><button class="viewer-back" id="viewer-close" title="Вернуться в галерею">${I('back', 17)}<span>Проекты</span></button><span class="viewer-divider"></span><div class="viewer-project"><span class="viewer-project-icon">${I('box', 16)}</span><div><strong>${esc(p.name)}</strong><small>${esc(p.repo || 'Локальный проект')}</small></div></div><select class="version-select" id="left-version" aria-label="Версия проекта">${versionOptions(p, viewer.leftId)}</select><div class="viewer-header-actions"><button class="button" id="viewer-run"></button><button class="button" id="viewer-restart" title="Перезапустить сервер" aria-label="Перезапустить сервер">${I('refresh', 14)}</button><button class="button${viewer.logs ? ' active' : ''}" id="viewer-logs" title="Журнал сервера">${I('terminal', 14)}<span class="optional-label">Журнал</span></button><button class="button${viewer.compare ? ' active' : ''}" id="viewer-compare" title="Сравнить версии">${I('compare', 15)}<span class="button-label">Сравнить</span></button><a class="button" id="viewer-external" target="_blank" rel="noopener noreferrer" title="Открыть в браузере" aria-label="Открыть в браузере">${I('external', 14)}</a><button class="icon-button" id="viewer-exit" title="Закрыть просмотр" aria-label="Закрыть просмотр">${I('x', 18)}</button></div></header><div class="viewer-address"><div class="address-field">${I('lock', 11)}<span id="viewer-url"></span></div><span class="viewer-status" id="viewer-status"></span></div><div class="viewer-stage${viewer.compare ? ' compare' : ' single'}">${paneHtml('left')}${viewer.compare ? paneHtml('right') : ''}</div><section class="logs-panel" id="logs-panel" ${viewer.logs ? '' : 'hidden'}><header class="logs-header">${I('terminal', 14)}Журнал сервера <span class="muted">· версия A</span><button class="icon-button" id="logs-close" aria-label="Закрыть журнал">${I('x', 14)}</button></header><div class="logs-output" id="logs-output">Журнал пока пуст.</div></section><footer class="viewer-footer"><span id="viewer-command">${I('terminal', 12)}<span></span></span><span id="viewer-shared">${I('layers', 12)}<span></span></span><span class="commit" id="viewer-commit"></span></footer></section>`;
    $('#viewer-close').onclick = closeViewer; $('#viewer-exit').onclick = closeViewer;
    $('#viewer-run').onclick = event => { const i = instance(viewer.leftId); return action(() => i.runtime.status === 'running' ? stopInstance(i.id) : startInstance(i.id), event.currentTarget); };
    $('#viewer-restart').onclick = event => action(() => restartInstance(viewer.leftId), event.currentTarget);
    $('#viewer-logs').onclick = () => { viewer.logs = !viewer.logs; $('#logs-panel').hidden = !viewer.logs; $('#viewer-logs').classList.toggle('active', viewer.logs); if (viewer.logs) loadDetails(viewer.leftId); };
    $('#logs-close').onclick = () => { viewer.logs = false; $('#logs-panel').hidden = true; $('#viewer-logs').classList.remove('active'); };
    $('#viewer-compare').onclick = () => {
      viewer.compare = !viewer.compare;
      if (viewer.compare && !viewer.rightId) viewer.rightId = p.instances.find(i => i.id !== viewer.leftId)?.id || null;
      viewer.versionKey = ''; renderViewer();
      if (viewer.compare && viewer.rightId) action(() => startInstance(viewer.rightId)).catch(() => {});
    };
    $('#left-version').onchange = event => chooseVersion('left', event.target.value);
    $('.right-version')?.addEventListener('change', event => chooseVersion('right', event.target.value));
    $$('.pane-reload').forEach(button => button.onclick = () => { const frame = $('iframe', button.closest('.preview-pane')); if (frame) frame.src = frame.src; else { const side = button.closest('.preview-pane').dataset.pane; action(() => startInstance(side === 'left' ? viewer.leftId : viewer.rightId)); } });
    viewer.versionKey = ''; updateViewer();
  }
  function chooseVersion(side, id) {
    if (!id || id === '__new' || id === '__branches') { $('#left-version').value = viewer.leftId; if ($('.right-version')) $('.right-version').value = viewer.rightId || ''; openBranches(viewer.projectId); return; }
    if (side === 'left') { viewer.leftId = id; loadDetails(id); } else viewer.rightId = id;
    action(() => startInstance(id)).catch(() => {}); updateViewer();
  }
  function updateViewer() {
    if (!viewer || !state) return;
    const p = project(viewer.projectId); if (!p) { closeViewer(); return; }
    const key = p.instances.map(i => `${i.id}:${i.name}:${i.branch}`).join('|') + viewer.leftId + viewer.rightId + viewer.compare;
    if (key !== viewer.versionKey) {
      $('#left-version').innerHTML = versionOptions(p, viewer.leftId);
      if ($('.right-version')) $('.right-version').innerHTML = versionOptions(p, viewer.rightId, true);
      viewer.versionKey = key;
    }
    updatePane('left', viewer.leftId);
    if (viewer.compare) updatePane('right', viewer.rightId);
    const left = instance(viewer.leftId); const r = left?.runtime;
    if (r) {
      const [label, color] = statusInfo(r);
      $('#viewer-status').innerHTML = `<i class="status-dot ${color}"></i>${esc(label)}`;
      $('#viewer-url').textContent = `labs / ${p.name} / ${left.branch}${r.port ? ` · :${r.port}` : ''}`;
      $('#viewer-external').href = previewBase(`/preview/${left.id}/`);
      const run = $('#viewer-run'); const runState = r.status === 'running' ? 'stop' : 'play';
      if (run.dataset.state !== runState) { run.innerHTML = `${I(runState, 13)}<span class="button-label">${runState === 'stop' ? 'Остановить' : 'Запустить'}</span>`; run.dataset.state = runState; run.title = runState === 'stop' ? 'Остановить сервер' : 'Запустить сервер'; }
      $('#viewer-command span').textContent = (r.command || 'Команда запуска определяется автоматически').slice(0, 110);
      $('#viewer-shared span').textContent = r.static ? 'Без зависимостей' : r.shared ? 'Общие npm-модули' : 'Общий кэш пакетов';
    }
  }
  function updatePane(side, id) {
    const pane = $(`[data-pane="${side}"]`); if (!pane) return;
    const placeholderNode = $('.pane-placeholder', pane);
    const clearFrames = () => {
      $$('iframe', pane).forEach(frame => frame.remove());
      $('.pane-fallback', pane)?.remove();
      frameIds.forEach(key => { if (key.startsWith(`${side}:`)) frameIds.delete(key); });
    };
    const i = instance(id);
    if (!i) {
      clearFrames();
      $('.pane-name', pane).textContent = 'Версия для сравнения';
      placeholderNode.hidden = false;
      placeholderNode.classList.remove('error');
      if (placeholderNode.dataset.key !== 'empty') {
        placeholderNode.dataset.key = 'empty';
        placeholderNode.innerHTML = `<div class="compare-empty">${I('compare', 28)}<h3>Две версии. Один взгляд.</h3><p>Создайте копию другой ветки или выберите существующую версию в меню выше.</p><button class="button" id="create-comparison">${I('plus', 14)}Создать версию</button></div>`;
        $('#create-comparison').onclick = () => openBranches(viewer.projectId);
      }
      return;
    }
    const r = i.runtime; const [label] = statusInfo(r);
    $('.pane-name', pane).textContent = i.name;
    const branchLabel = $('.pane-branch', pane); if (branchLabel) branchLabel.textContent = `· ${i.branch}`;
    if (r.status === 'running') {
      const frameKey = `${side}:${id}`;
      let frame = $('iframe', pane);
      if (!frameIds.has(frameKey) || !frame) {
        clearFrames();
        if (i.hasPreview) {
          const poster = document.createElement('img');
          poster.className = 'pane-fallback';
          poster.alt = `Последнее сохранённое превью ${project(i.projectId).name}`;
          poster.src = `/preview/${id}/__labs_preview__`;
          poster.onerror = () => poster.remove();
          pane.append(poster);
        }
        frame = document.createElement('iframe');
        frame.title = `${project(i.projectId).name} — ${i.name}`;
        frame.setAttribute('sandbox', 'allow-scripts allow-same-origin allow-forms allow-modals allow-popups allow-downloads allow-popups-to-escape-sandbox');
        frame.setAttribute('referrerpolicy', 'no-referrer');
        frame.addEventListener('load', () => {
          if (!pane.isConnected || $('iframe', pane) !== frame) return;
          frame.classList.add('loaded');
          $('.pane-fallback', pane)?.remove();
          placeholderNode.hidden = true;
        }, { once: true });
        frame.src = previewBase(`/preview/${id}/`);
        pane.append(frame);
        frameIds.add(frameKey);
      }
      if (frame.classList.contains('loaded')) {
        placeholderNode.hidden = true;
      } else {
        placeholderNode.hidden = false;
        placeholderNode.classList.remove('error');
        if (placeholderNode.dataset.key !== `loading:${id}`) {
          placeholderNode.dataset.key = `loading:${id}`;
          placeholderNode.innerHTML = `<span class="spinner large"></span><h3>Открываем превью</h3><p>Сервер запущен. Страница загружается…</p>`;
        }
      }
    } else {
      clearFrames();
      placeholderNode.hidden = false;
      placeholderNode.classList.toggle('error', r.status === 'error');
      const key = `${id}:${r.status}:${r.message}`;
      if (placeholderNode.dataset.key !== key) {
        placeholderNode.dataset.key = key;
        placeholderNode.innerHTML = `${['installing', 'starting', 'stopping'].includes(r.status) ? '<span class="spinner large"></span>' : I(r.status === 'error' ? 'help' : 'play', 27)}<h3>${esc(r.status === 'error' ? 'Не удалось запустить проект' : label)}</h3><p>${esc(r.message || 'Запустите проект, чтобы открыть превью.')}</p>${r.status === 'error' ? '<div class="pane-actions"><button class="button pane-show-logs">Открыть журнал</button><button class="button primary pane-retry">Повторить</button></div>' : r.status === 'stopped' ? '<button class="button pane-start">Запустить проект</button>' : '<button class="button pane-stop">Отменить</button>'}`;
        $('.pane-show-logs', placeholderNode)?.addEventListener('click', () => {
          if (side === 'right') { [viewer.leftId, viewer.rightId] = [viewer.rightId, viewer.leftId]; viewer.versionKey = ''; }
          viewer.logs = true;
          $('#logs-panel').hidden = false;
          $('#viewer-logs').classList.add('active');
          loadDetails(viewer.leftId);
          updateViewer();
        });
        $('.pane-retry', placeholderNode)?.addEventListener('click', event => action(() => startInstance(id), event.currentTarget));
        $('.pane-start', placeholderNode)?.addEventListener('click', event => action(() => startInstance(id), event.currentTarget));
        $('.pane-stop', placeholderNode)?.addEventListener('click', event => action(() => stopInstance(id), event.currentTarget));
      }
    }
  }
  async function loadDetails(id) {
    if (!id) return;
    const currentViewer = viewer;
    try { const details = await api(`/api/instances/${id}`); detailsCache[id] = details;
      if (viewer !== currentViewer || viewer.leftId !== id) return;
      $('#viewer-commit').textContent = `${details.dirty ? '● изменения · ' : ''}${details.commit?.slice(0, 7) || ''}`;
      if (viewer.logs) {
        const output = $('#logs-output'); const atBottom = output.scrollHeight - output.scrollTop - output.clientHeight < 50;
        output.innerHTML = details.runtime.logs.length ? details.runtime.logs.map(line => `<div><span class="log-time">${new Date(line.time * 1000).toLocaleTimeString('ru-RU')}</span>${esc(line.text)}</div>`).join('') : 'Журнал пока пуст. Здесь появятся установка зависимостей и вывод сервера.';
        if (atBottom) output.scrollTop = output.scrollHeight;
      }
    } catch (error) {
      if (viewer === currentViewer && viewer?.leftId === id && viewer?.logs) {
        $('#logs-output').textContent = `Не удалось открыть журнал: ${error.message}`;
      }
    }
  }

  function openHelp() {
    openModal('help', 'Ваш маленький центр экспериментов', 'Всё управляется мышкой. Ничего лишнего.', `<div class="modal-body"><div class="help-step"><span>01</span><div><strong>Добавьте идею</strong><p>Подключите GitHub в настройках или добавьте локальную папку. Новые приватные репозитории могут импортироваться автоматически.</p></div></div><div class="help-step"><span>02</span><div><strong>Откройте карточку</strong><p>Хаб установит зависимости, выделит порт и покажет проект прямо в галерее. Кнопка со стрелкой откроет его в отдельной вкладке.</p></div></div><div class="help-step"><span>03</span><div><strong>Попробуйте другую версию</strong><p>Правый клик по карточке → «Создать копию». Выберите ветку или коммит, затем «Сравнить» — две версии работают рядом.</p></div></div><div class="help-step"><span>04</span><div><strong>Для любого языка</strong><p>Добавьте в корень проекта labs.hub.json. Команда получает свободный порт через {port} или переменную PORT. Сервер должен слушать 0.0.0.0.</p></div></div><pre class="code-example" id="config-example">{\n  "install": "npm install",\n  "run": "npm run dev -- --port {port}",\n  "env": { "MY_FLAG": "true" }\n}</pre><button class="button small" id="copy-config">${I('copy', 13)}Скопировать пример</button><p class="notice">Проекты выполняются с правами вашего пользователя. Добавляйте только доверенный код. Автообновление никогда не сбрасывает локальные изменения и не обновляет запущенный сервер.</p></div>`, '<button class="button primary" id="help-done">Понятно</button>', true);
    $('#help-done').onclick = closeModal;
    $('#copy-config').onclick = async () => { try { await navigator.clipboard.writeText($('#config-example').textContent); toast('Пример скопирован'); } catch { const range = document.createRange(); range.selectNodeContents($('#config-example')); const selection = window.getSelection(); selection.removeAllRanges(); selection.addRange(range); toast('Пример выделен — скопируйте его'); } };
  }

  /* Event delegation keeps live iframes intact across state updates. */
  $('#project-grid').addEventListener('click', event => {
    const card = event.target.closest('.project-card'); if (!card) return;
    const i = instance(card.dataset.instance); if (!i) return;
    if (event.target.closest('.card-menu')) { const rect = event.target.closest('.card-menu').getBoundingClientRect(); projectMenu(i.projectId, rect.right - 220, rect.bottom + 5, i.id); }
    else if (event.target.closest('[data-card-logs]')) { event.preventDefault(); event.stopPropagation(); openViewer(i.projectId, i.id, false, true); }
    else if (event.target.closest('[data-sync-project]')) { event.preventDefault(); event.stopPropagation(); action(() => syncProject(i.projectId), event.target.closest('[data-sync-project]')); }
    else openViewer(i.projectId, i.id);
  });
  $('#project-grid').addEventListener('contextmenu', event => { const card = event.target.closest('.project-card'); if (!card) return; event.preventDefault(); const i = instance(card.dataset.instance); if (i) projectMenu(i.projectId, event.clientX, event.clientY, i.id); });
  $('#project-grid').addEventListener('keydown', event => { if ((event.key === 'Enter' || event.key === ' ') && event.target.matches('.project-card')) { event.preventDefault(); const i = instance(event.target.dataset.instance); if (i) openViewer(i.projectId, i.id); } });
  $$('.main-nav [data-view]').forEach(button => button.onclick = () => { view = button.dataset.view; language = ''; lastGridKey = ''; render(); });
  $('#language-nav').onclick = event => { const button = event.target.closest('[data-language]'); if (!button) return; language = language === button.dataset.language ? '' : button.dataset.language; view = 'all'; lastGridKey = ''; lastLanguageKey = ''; render(); };
  $('#search').oninput = event => { query = event.target.value.trim(); lastGridKey = ''; renderGallery(); };
  $('#sort').value = sort;
  $('#sort').onchange = event => { sort = event.target.value; try { localStorage.setItem('labs-sort', sort); } catch {} lastGridKey = ''; renderGallery(); };
  $$('[data-layout]').forEach(button => button.onclick = () => { layout = button.dataset.layout; try { localStorage.setItem('labs-layout', layout); } catch {} lastGridKey = ''; renderGallery(); });
  $('#add-project').onclick = () => openAdd();
  $('#settings-button').onclick = openSettings; $('#preview-settings').onclick = openSettings; $('#sync-card').onclick = openSettings;
  $('#help-button').onclick = openHelp;
  $('#sync-button').onclick = event => action(async () => { if (!state.tokenSet) { openSettings(); toast('Для синхронизации подключите GitHub'); return; } await api('/api/sync', { body: {} }); await refresh(); toast('Проверка обновлений запущена'); }, event.currentTarget);
  document.addEventListener('pointerdown', event => { if (!event.target.closest('.context-menu') && !event.target.closest('.card-menu')) closeMenu(); });
  $('#modal-root').onclick = event => { if (event.target.classList.contains('modal-overlay')) closeModal(); };
  window.addEventListener('resize', closeMenu);
  window.addEventListener('scroll', () => { closeMenu(); }, { passive: true });
  document.addEventListener('keydown', event => {
    if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === 'k') { event.preventDefault(); if (!modal && !viewer) $('#search').focus(); }
    if (event.key === 'Escape') { if ($('#context-root').children.length) closeMenu(); else if (modal) closeModal(); else if (viewer) closeViewer(); }
    if (event.key === 'Tab' && (modal || viewer)) {
      const root = modal ? $('.modal') : $('.viewer-overlay');
      const focusable = $$('button:not(:disabled),a[href],input:not(:disabled),select:not(:disabled),[tabindex="0"]', root).filter(el => el.offsetParent !== null);
      const first = focusable[0], last = focusable.at(-1);
      if (event.shiftKey && document.activeElement === first) { event.preventDefault(); last?.focus(); }
      else if (!event.shiftKey && document.activeElement === last) { event.preventDefault(); first?.focus(); }
    }
  });
  document.addEventListener('visibilitychange', () => { if (document.hidden) { api('/api/visible', { body: { ids: [] } }).catch(() => {}); } else { refresh(); sendVisible(); } schedulePoll(); });
  setInterval(() => { if (viewer && !document.hidden) { if (viewer.leftId) api(`/api/instances/${viewer.leftId}/touch`, { body: {} }).catch(() => {}); if (viewer.compare && viewer.rightId) api(`/api/instances/${viewer.rightId}/touch`, { body: {} }).catch(() => {}); loadDetails(viewer.leftId); } else sendVisible(); }, 10000);
  window.addEventListener('beforeunload', () => { observer?.disconnect(); });
  fillIcons();
  refresh().then(() => { sendVisible(); schedulePoll(); });
})();
