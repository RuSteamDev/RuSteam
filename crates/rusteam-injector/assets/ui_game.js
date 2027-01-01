  /* Game page tools: technical info (PCGamingWiki), saves, updates and artwork (SteamGridDB).
     This file is inserted into ui.js, inside its closure, at its GAME_TOOLS marker; it uses the
     helpers h, call, fmtMB, t, open and the dictionary from i18n.js.
     Note: no line comments (double slash) are used; the script must be embeddable on a single line. */
  const GAME_CSS = `
  #rusteam-modal { position: fixed; inset: 0; z-index: 2147483500; background: rgba(0,0,0,.66); display: flex;
    align-items: center; justify-content: center; font-family: "Motiva Sans", Arial, sans-serif; font-size: 14px; color: #c7d5e0; }
  #rusteam-modal * { box-sizing: border-box; }
  #rusteam-modal .rs-box { width: min(900px, 94vw); max-height: 88vh; overflow-y: auto; background: #1b2838; border-radius: 4px;
    padding: 18px 22px 24px; box-shadow: 0 10px 40px rgba(0,0,0,.7); }
  #rusteam-modal h1 { font-size: 20px; color: #fff; margin: 0 0 12px; font-weight: 600; display: flex; justify-content: space-between; }
  #rusteam-modal .rs-x { background: none; border: 0; color: #8f98a0; font-size: 22px; cursor: pointer; line-height: 1; }
  #rusteam-modal .rs-tabs { display: flex; gap: 6px; margin-bottom: 14px; border-bottom: 1px solid rgba(255,255,255,.1); flex-wrap: wrap; }
  #rusteam-modal .rs-tab { background: none; border: 0; color: #8f98a0; padding: 8px 14px; cursor: pointer; font-size: 14px; border-bottom: 3px solid transparent; }
  #rusteam-modal .rs-tab.on { color: #fff; border-bottom-color: #1a9fff; }
  #rusteam-modal .rs-desc { color: #8f98a0; font-size: 12px; margin: 4px 0; }
  #rusteam-modal .rs-err { color: #ff6b6b; margin: 8px 0; }
  #rusteam-modal .rs-ok { color: #8fd18f; } #rusteam-modal .rs-warn { color: #ffc82c; }
  #rusteam-modal button.rs-btn { background: linear-gradient(90deg, #06bfff, #2d73ff); color: #fff; border: 0; border-radius: 2px;
    padding: 7px 14px; font-size: 13px; cursor: pointer; margin: 2px 6px 2px 0; font-family: inherit; }
  #rusteam-modal button.rs-btn.sec { background: #3d4450; }
  #rusteam-modal button.rs-btn:disabled { opacity: .5; cursor: default; }
  #rusteam-modal input[type=text], #rusteam-modal input[type=password] { width: min(520px, 100%); background: #0e141b; color: #dcdedf;
    border: 1px solid #3d4450; padding: 7px 9px; border-radius: 2px; font-family: inherit; font-size: 13px; }
  #rusteam-modal .rs-badges { display: flex; flex-wrap: wrap; gap: 8px; margin: 10px 0; }
  #rusteam-modal .rs-badge { background: #16202d; border-radius: 3px; padding: 6px 10px; min-width: 130px; }
  #rusteam-modal .rs-badge b { display: block; font-weight: 600; margin-top: 2px; }
  #rusteam-modal .rs-yes b { color: #8fd18f; } #rusteam-modal .rs-no b { color: #ff6b6b; }
  #rusteam-modal .rs-mid b { color: #ffc82c; } #rusteam-modal .rs-na b { color: #8f98a0; }
  #rusteam-modal .rs-list { margin: 8px 0; padding: 0; list-style: none; }
  #rusteam-modal .rs-list li { padding: 6px 0; border-top: 1px solid rgba(255,255,255,.07); display: flex; gap: 10px; align-items: center; justify-content: space-between; }
  #rusteam-modal .rs-path { color: #acb2b8; word-break: break-all; font-size: 12px; }
  #rusteam-modal .rs-grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(150px, 1fr)); gap: 10px; margin-top: 10px; }
  #rusteam-modal .rs-art { background: #0e141b; border: 2px solid transparent; border-radius: 3px; padding: 4px; cursor: pointer; text-align: center; }
  #rusteam-modal .rs-art:hover { border-color: #1a9fff; }
  #rusteam-modal .rs-art img { width: 100%; height: 110px; object-fit: contain; display: block; background: #060a0e; }
  #rusteam-modal .rs-art span { display: block; font-size: 11px; color: #8f98a0; margin-top: 3px; }
  #rusteam-modal .rs-row2 { display: flex; align-items: center; gap: 10px; flex-wrap: wrap; margin: 8px 0; }
  #rusteam-modal .rs-bar { display: inline-block; width: 160px; height: 8px; background: #0e141b; border-radius: 4px; overflow: hidden; }
  #rusteam-modal .rs-bar i { display: block; height: 100%; background: linear-gradient(90deg, #06bfff, #2d73ff); }
  #rusteam-modal input[type=number] { width: 70px; background: #0e141b; color: #dcdedf; border: 1px solid #3d4450; padding: 5px 7px; border-radius: 2px; font-family: inherit; }
  .rs-ctx:hover, .rs-ctx:focus { background: #dcdedf !important; color: #171d25 !important; }
  `;

  const SUPPORT_KEY = { yes: 's_yes', no: 's_no', hackable: 's_hackable', limited: 's_limited', always_on: 's_always_on', not_applicable: 's_na', unknown: 's_unknown' };
  const SUPPORT_CLASS = { yes: 'rs-yes', no: 'rs-no', hackable: 'rs-mid', limited: 'rs-mid', always_on: 'rs-na', not_applicable: 'rs-na', unknown: 'rs-na' };
  const KIND_KEYS = [['portrait', 'k_portrait'], ['landscape', 'k_landscape'], ['hero', 'k_hero'], ['logo', 'k_logo']];

  let gameTimer = null;
  let gameTickBusy = false;
  let currentApp = null;
  let modal = null;
  let modalApp = null;
  let acBadge = null;
  let badgeApp = null;
  const badgeKinds = new Map();

  /* Shown only when something was detected: no badge is not a promise that a game has no anti-cheat. */
  const hideAcBadge = () => { if (acBadge) { acBadge.remove(); acBadge = null; } };
  async function showAcBadge(appId) {
    if (appId === badgeApp) return;
    badgeApp = appId;
    hideAcBadge();
    if (!appId) return;
    try {
      if (!badgeKinds.has(appId)) badgeKinds.set(appId, (await call('anticheat', { app_id: appId })).kinds);
    } catch (e) { badgeApp = null; return; }
    const kinds = badgeKinds.get(appId);
    if (badgeApp !== appId || !kinds.length) return;
    hideAcBadge();
    acBadge = h('div', { id: 'rusteam-ac', role: 'status' }, t('ac_badge', { kinds: kinds.join(', ') }));
    document.body.append(acBadge);
  }

  /* HowLongToBeat times and the FPS estimate, in the free space of the game page's play bar. The Rust side
     answers only what the user turned on. */
  let extraData = null;
  let extraApp = null;
  const gameExtras = new Map();
  const hideExtras = () => { extraData = null; document.querySelectorAll('.rusteam-extra').forEach((e) => e.remove()); };
  function resetGameExtras() { gameExtras.clear(); extraApp = null; hideExtras(); }
  async function showExtras(appId) {
    if (appId === extraApp) return;
    extraApp = appId;
    hideExtras();
    if (!appId) return;
    try {
      if (!gameExtras.has(appId)) gameExtras.set(appId, await call('game_extras', { app_id: appId }));
    } catch (e) { extraApp = null; return; }
    if (extraApp !== appId) return;
    extraData = gameExtras.get(appId);
    mountExtras();
  }

  function extraBlock(title, value, hint, note, noteClass) {
    return h('div', { title: hint }, h('b', null, title), h('span', null, value), note ? h('span', { class: noteClass }, note) : null);
  }

  function extraBox() {
    const { hltb, fps } = extraData;
    const hours = (v) => (v ? t('hours', { n: v }) : '?');
    const speed = (v) => (v > 240 ? '240+' : v ? '~' + v : '?');
    const kids = [];
    if (hltb) {
      const text = t('hltb_badge', { main: hours(hltb.main), extra: hours(hltb.extra), complete: hours(hltb.complete) });
      kids.push(extraBlock('HOWLONGTOBEAT', text, text));
    }
    if (fps) {
      const text = t('fps_badge', { low: speed(fps.low), high: speed(fps.high) });
      const known = ['yes', 'likely', 'borderline', 'no'].includes(fps.status);
      kids.push(extraBlock(t('fps_title'), text, t('fps_hint', { gpu: fps.gpu.toUpperCase() }),
        known ? t('fps_st_' + fps.status) : null, 'rs-st-' + fps.status));
    }
    return h('div', { class: 'rusteam-extra' }, ...kids);
  }

  /* React redraws the play bar at will, so this runs on every tick. Class names are build hashes and are
     not matched: the bar is the wide flex row holding Steam's own tooltip panels. */
  function mountExtras() {
    if (!extraData || (!extraData.hltb && !extraData.fps)) return;
    for (const panel of document.querySelectorAll('.tool-tip-source > .Panel')) {
      const row = panel.parentElement.parentElement.parentElement;
      if (row.clientWidth < 400 || row.querySelector(':scope > .rusteam-extra') || getComputedStyle(row).display !== 'flex') continue;
      row.append(extraBox());
    }
  }

  /* The Steam app id of the page that is open right now. The Rust side reads it from Steam's own page
     URLs (library: /library/app/ID, store: /app/ID), which is exact and independent of timing, artwork,
     game type or what happens to be on screen. */
  async function gameTick() {
    if (modal || gameTickBusy || document.hidden) return;
    gameTickBusy = true;
    try {
      const r = await call('current_app');
      currentApp = r && r.app_id ? r.app_id : null;
    } catch (e) {
      currentApp = null;
    }
    gameTickBusy = false;
    showAcBadge(currentApp);
    showExtras(currentApp);
    mountExtras();
  }

  function startGameTools() {
    gameTimer = setInterval(gameTick, 1000);
    gameTick();
  }

  function stopGameTools() {
    if (gameTimer) { clearInterval(gameTimer); gameTimer = null; }
    closeModal();
    hideAcBadge();
    hideExtras();
    document.querySelectorAll('#rusteam-modal, .rs-ctx').forEach((e) => e.remove());
  }

  /* Steam draws the library right-click menu in this window. The game id comes from the React data behind a
     row (overview.appid); labels are translated and class names are build hashes, so neither is matched.
     Only the root menu has submenu arrows, and its last row is Properties: the entry goes right above it. */
  function menuAppId(row) {
    const key = Object.keys(row).find((k) => k.startsWith('__reactFiber'));
    for (let fiber = key && row[key], depth = 0; fiber && depth < 12; depth++, fiber = fiber.return) {
      const overview = fiber.memoizedProps && fiber.memoizedProps.overview;
      if (overview && overview.appid) return overview.appid;
    }
    return null;
  }

  function mountContextEntry() {
    for (const arrow of document.querySelectorAll('.contextMenuItem .SVGIcon_DownArrowContextMenu')) {
      const menu = arrow.closest('.contextMenuItem').parentElement;
      const last = menu.lastElementChild;
      if (menu.querySelector('.rs-ctx') || !last || last.getAttribute('role') !== 'menuitem') continue;
      const appId = menuAppId(last);
      if (!appId) continue;
      const item = last.cloneNode(false);
      item.classList.add('rs-ctx');
      item.setAttribute('tabindex', '0');
      item.textContent = t('gt_button');
      const run = (e) => {
        e.preventDefault();
        e.stopPropagation();
        /* Escape is how the menu is closed; it must happen before the window below exists. */
        item.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', code: 'Escape', keyCode: 27, bubbles: true }));
        openGameModal(appId);
      };
      item.addEventListener('click', run);
      item.addEventListener('keydown', (e) => { if (e.key === 'Enter') run(e); });
      last.before(item);
    }
  }

  /* Called after the language changed or was loaded: re-render an open window. */
  function refreshGameToolsLanguage() {
    if (modal && modalApp) openGameModal(modalApp);
  }

  function closeModal() {
    if (modal) { modal.remove(); modal = null; modalApp = null; }
  }

  async function openGameModal(appId) {
    const previousTab = modal ? modal.getAttribute('data-tab') : null;
    closeModal();
    await ensureLang();
    closeModal();
    modalApp = appId;
    const content = h('div');
    const tabsBar = h('div', { class: 'rs-tabs' });
    const box = h('div', { class: 'rs-box' },
      h('h1', null, t('gt_title', { id: appId }), h('button', { class: 'rs-x', title: t('gt_close'), 'aria-label': t('gt_close'), onclick: closeModal }, '×')),
      tabsBar, content);
    modal = h('div', { id: 'rusteam-modal', role: 'dialog', 'aria-modal': 'true' }, box);
    modal.addEventListener('click', (e) => { if (e.target === modal) closeModal(); });
    document.body.append(modal);
    const closeBtn = box.querySelector('.rs-x');
    if (closeBtn) closeBtn.focus();

    const tabs = [['info', 'gt_tab_info', renderInfo], ['saves', 'gt_tab_saves', renderSaves], ['upd', 'gt_tab_update', renderUpdate], ['art', 'gt_tab_art', renderArt], ['launch', 'gt_tab_launch', renderLaunch]];
    const show = (key) => {
      modal.setAttribute('data-tab', key);
      tabsBar.replaceChildren(...tabs.map(([k, label]) =>
        h('button', { class: 'rs-tab' + (k === key ? ' on' : ''), onclick: () => show(k) }, t(label))));
      const pane = h('div', null, h('div', { class: 'rs-desc' }, t('loading')));
      content.replaceChildren(pane);
      const render = tabs.find(([k]) => k === key)[2];
      render(pane, appId).catch((e) => pane.replaceChildren(h('div', { class: 'rs-err' }, e.message || String(e))));
    };
    show(previousTab || 'info');
  }

  function setKids(root, ...kids) {
    root.replaceChildren(...kids.filter((k) => k !== null && k !== undefined && k !== false));
  }

  function badge(label, support) {
    const key = support || 'unknown';
    return h('div', { class: 'rs-badge ' + (SUPPORT_CLASS[key] || 'rs-na') }, label, h('b', null, t(SUPPORT_KEY[key] || 's_unknown')));
  }

  async function renderInfo(root, appId) {
    const info = await call('game_info', { app_id: appId });
    if (!info.found) {
      setKids(root, h('div', { class: 'rs-desc' }, t('info_none')));
      return;
    }
    const v = info.video || {};
    setKids(root,
      h('div', { class: 'rs-desc' }, t('info_source', { page: info.page })),
      h('div', { class: 'rs-badges' },
        badge(t('b_wide'), v.widescreen), badge(t('b_ultra'), v.ultrawide), badge(t('b_fov'), v.fov),
        badge(t('b_60'), v.fps60), badge(t('b_120'), v.fps120), badge(t('b_border'), v.borderless),
        badge(t('b_vsync'), v.vsync), badge(t('b_hdr'), v.hdr)),
      h('div', { class: 'rs-desc' }, t('info_fps_hint')),
      v.fov_notes ? h('div', { class: 'rs-desc' }, t('info_fov', { text: v.fov_notes })) : null,
      v.fps60_notes ? h('div', { class: 'rs-desc' }, t('info_fps60', { text: v.fps60_notes })) : null,
      h('button', { class: 'rs-btn sec', onclick: () => call('open_url', { url: info.page_url }).catch(() => {}) }, t('info_open')));
  }

  const fmtSize = (bytes) => (bytes && bytes < 1048576 ? Math.ceil(bytes / 1024) + ' KB' : fmtMB(bytes / 1048576));

  async function renderSaves(root, appId, notice) {
    const info = await call('game_info', { app_id: appId });
    const msg = h('div', { class: 'rs-desc' + (notice ? ' rs-ok' : ''), role: 'status' }, notice || '');
    const say = (text, cls) => { msg.className = 'rs-desc ' + (cls || ''); msg.textContent = text; };
    const act = (label, fn, cls) => h('button', { class: 'rs-btn ' + (cls || ''), onclick: async (e) => {
      e.target.disabled = true;
      try { await fn(); } catch (err) { say(err.message || String(err), 'rs-err'); }
      e.target.disabled = false;
    } }, label);

    const dirInput = h('input', { type: 'text', placeholder: t('sv_dir_ph'), value: (info.backup && info.backup.dir) || '' });
    const autoInput = h('input', { type: 'checkbox', checked: !!(info.backup && info.backup.auto) });
    const saveDir = async (dir) => { await call('set_backup_dir', { dir }); say(t('sv_dir_saved'), 'rs-ok'); await renderSaves(root, appId); };
    autoInput.addEventListener('change', async () => {
      try { await call('set_setting', { key: 'backup_auto', value: autoInput.checked }); say(t('sv_setting_saved'), 'rs-ok'); }
      catch (e) { autoInput.checked = !autoInput.checked; say(e.message || String(e), 'rs-err'); }
    });

    const saves = (info.found && info.saves) || [];
    const items = (info.backup && info.backup.items) || [];
    const stamp = (secs) => new Date(secs * 1000).toLocaleString();
    const list = h('ul', { class: 'rs-list' });
    const largest = Math.max(1, ...items.map((b) => b.size));
    for (const b of items) {
      let armed = false;
      const restoreBtn = h('button', { class: 'rs-btn sec' }, t('sv_restore'));
      restoreBtn.addEventListener('click', async () => {
        if (!armed) { armed = true; restoreBtn.textContent = t('sv_confirm'); return; }
        restoreBtn.disabled = true;
        try {
          const r = await call('restore_backup', { app_id: appId, name: b.name });
          await renderSaves(root, appId, t('sv_restored', { n: r.files_written }));
          return;
        } catch (e) { say(e.message || String(e), 'rs-err'); }
        armed = false; restoreBtn.textContent = t('sv_restore'); restoreBtn.disabled = false;
      });
      const bar = h('span', { class: 'rs-bar', 'aria-hidden': 'true' }, h('i', { style: 'width:' + Math.round(100 * b.size / largest) + '%' }));
      list.append(h('li', null, h('span', null, stamp(b.created) + ' · ' + fmtSize(b.size)), bar, restoreBtn));
    }

    const pruneInput = h('input', { type: 'checkbox', checked: !!(info.backup && info.backup.prune) });
    const keepInput = h('input', { type: 'number', min: 1, max: 100, value: (info.backup && info.backup.keep) || 10, 'aria-label': t('sv_prune') });
    pruneInput.addEventListener('change', async () => {
      try { await call('set_setting', { key: 'backup_prune', value: pruneInput.checked }); say(t('sv_setting_saved'), 'rs-ok'); }
      catch (e) { pruneInput.checked = !pruneInput.checked; say(e.message || String(e), 'rs-err'); }
    });
    keepInput.addEventListener('change', async () => {
      try { await call('set_backup_keep', { keep: Number(keepInput.value) }); say(t('sv_setting_saved'), 'rs-ok'); }
      catch (e) { say(e.message || String(e), 'rs-err'); }
    });
    const total = items.reduce((sum, b) => sum + b.size, 0);
    const usage = info.backup && info.backup.dir
      ? h('div', { class: 'rs-desc' }, t('sv_total', { game: fmtSize(total), all: fmtSize(info.backup.all_bytes || 0) }))
      : null;

    setKids(root,
      info.found ? h('div', { class: 'rs-desc' }, t('sv_from', { page: info.page })) : h('div', { class: 'rs-warn' }, t('sv_no_data')),
      saves.length ? h('ul', { class: 'rs-list' }, ...saves.map((s) => h('li', null, h('span', { class: 'rs-path' }, s.path)))) : h('div', { class: 'rs-desc' }, t('sv_none_disk')),
      h('div', { class: 'rs-row2' },
        act(t('sv_open'), async () => { await call('open_saves', { app_id: appId }); say(t('sv_opened'), 'rs-ok'); }),
        act(t('sv_backup_now'), async () => { const r = await call('backup_now', { app_id: appId }); say(t('sv_backed_up', { name: r.name }), 'rs-ok'); await renderSaves(root, appId); }, '')),
      h('div', { class: 'rs-desc' }, t('sv_dir_desc')),
      h('div', { class: 'rs-row2' }, dirInput,
        act(t('sv_browse'), async () => { const r = await call('pick_folder'); if (r.dir) await saveDir(r.dir); }, 'sec'),
        act(t('sv_save'), () => saveDir(dirInput.value), 'sec')),
      h('label', { class: 'rs-row2' }, autoInput, t('sv_auto')),
      h('div', { class: 'rs-row2' }, h('label', { class: 'rs-row2' }, pruneInput, t('sv_prune')), keepInput),
      usage,
      items.length ? h('div', { class: 'rs-desc' }, t('sv_list')) : null,
      items.length ? list : null,
      msg);
  }

  async function renderUpdate(root, appId) {
    const info = await call('game_info', { app_id: appId });
    const msg = h('div', { class: 'rs-desc' });
    const say = (text, cls) => { msg.className = 'rs-desc ' + (cls || ''); msg.textContent = text; };
    const box = h('input', { type: 'checkbox', checked: !!info.frozen });
    box.addEventListener('change', async () => {
      box.disabled = true;
      try {
        const r = await call(box.checked ? 'freeze_app' : 'unfreeze_app', { app_id: appId });
        say(box.checked ? (r.steam_setting_applied ? t('up_done') : t('up_partial')) : t('up_undone'), 'rs-ok');
      } catch (e) { box.checked = !box.checked; say(e.message || String(e), 'rs-err'); }
      box.disabled = false;
    });
    setKids(root,
      h('div', { class: 'rs-desc' }, t('up_desc')),
      h('label', { class: 'rs-row2' }, box, t('up_check')),
      h('div', { class: 'rs-warn' }, t('up_warn')),
      msg);
  }

  async function renderLaunch(root, appId) {
    const r = await call('launch_options', { app_id: appId });
    const msg = h('div', { class: 'rs-desc', role: 'status' });
    const current = h('div', { class: 'rs-path' });
    const draw = (options) => { current.textContent = options || t('lo_empty'); };
    draw(r.options);
    const rows = r.flags.map((f) => {
      const box = h('input', { type: 'checkbox', checked: f.on });
      box.addEventListener('change', async () => {
        box.disabled = true;
        try { draw((await call('set_launch_option', { app_id: appId, flag: f.flag, value: box.checked })).options); msg.textContent = ''; }
        catch (e) { box.checked = !box.checked; msg.className = 'rs-err'; msg.textContent = e.message || String(e); }
        box.disabled = false;
      });
      return h('label', { class: 'rs-row2' }, box, f.flag);
    });
    setKids(root, h('div', { class: 'rs-desc' }, t('lo_desc')), h('div', { class: 'rs-desc' }, r.engine ? t('lo_engine', { engine: r.engine }) : t('lo_generic')), ...rows, current, msg);
  }

  async function renderArt(root, appId, forceKey) {
    const status = await call('status');
    const msg = h('div', { class: 'rs-desc' });
    const say = (text, cls) => { msg.className = 'rs-desc ' + (cls || ''); msg.textContent = text; };
    if (forceKey || !status.sgdb || !status.sgdb.configured) {
      const keyInput = h('input', { type: 'password', placeholder: t('ar_key_ph'), autocomplete: 'off' });
      setKids(root,
        h('div', { class: 'rs-desc' }, t('ar_key_desc')),
        h('div', { class: 'rs-row2' },
          h('button', { class: 'rs-btn sec', onclick: () => call('open_url', { url: 'https://www.steamgriddb.com/profile/preferences/api' }).catch(() => {}) }, t('ar_key_where'))),
        h('div', { class: 'rs-row2' }, keyInput,
          h('button', { class: 'rs-btn', onclick: async (e) => {
            e.target.disabled = true; say(t('ar_key_checking'), '');
            try { await call('sgdb_set_key', { key: keyInput.value }); await renderArt(root, appId); }
            catch (err) { say(err.message || String(err), 'rs-err'); }
            e.target.disabled = false;
          } }, t('sv_save'))),
        msg);
      return;
    }
    const grid = h('div', { class: 'rs-grid' });
    let kind = 'hero';
    const kindBar = h('div', { class: 'rs-row2' });
    let loadSeq = 0;
    const load = async () => {
      const mine = ++loadSeq;
      kindBar.replaceChildren(...KIND_KEYS.map(([k, label]) =>
        h('button', { class: 'rs-btn' + (k === kind ? '' : ' sec'), onclick: () => { kind = k; load(); } }, t(label))),
        h('button', { class: 'rs-btn sec', onclick: async () => {
          try { await call('art_clear', { app_id: appId, kind }); say(t('ar_reset_done'), 'rs-ok'); } catch (e) { say(e.message || String(e), 'rs-err'); }
        } }, t('ar_reset')),
        h('button', { class: 'rs-btn sec', onclick: () => renderArt(root, appId, true) }, t('ar_key_change')));
      grid.replaceChildren(h('div', { class: 'rs-desc' }, t('ar_searching')));
      try {
        const r = await call('sgdb_assets', { app_id: appId, kind });
        if (mine !== loadSeq) return;
        if (!r.assets.length) { grid.replaceChildren(h('div', { class: 'rs-desc' }, t('ar_none'))); return; }
        grid.replaceChildren(...r.assets.map((a) => {
          const card = h('div', { class: 'rs-art', title: a.style || '' },
            h('img', { src: a.thumb, loading: 'lazy' }), h('span', null, a.width + '×' + a.height));
          card.setAttribute('role', 'button');
          card.setAttribute('tabindex', '0');
          card.addEventListener('keydown', (e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); card.click(); } });
          card.addEventListener('click', async () => {
            say(t('ar_applying'), '');
            try { await call('art_apply', { app_id: appId, kind, url: a.url }); say(t('ar_applied'), 'rs-ok'); }
            catch (e) { say(e.message || String(e), 'rs-err'); }
          });
          return card;
        }));
      } catch (e) { if (mine === loadSeq) grid.replaceChildren(h('div', { class: 'rs-err' }, e.message || String(e))); }
    };
    setKids(root, h('div', { class: 'rs-desc' }, t('ar_pick')), kindBar, msg, grid);
    await load();
  }
