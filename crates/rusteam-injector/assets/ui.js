(() => {
  /* RuSteam interface inside Steam. Bridge: window.rusteamBridge (CDP binding).
     Note: this file uses no line comments (double slash); the script must be embeddable on a single line. */
  const VERSION = '__UI_VERSION__';
  if (window.__rusteamUi && window.__rusteamUi.version === VERSION) return;
  if (window.__rusteamUi && window.__rusteamUi.destroy) window.__rusteamUi.destroy();
  /* Remove leftovers (panel, style, and the tab of RuSteam 0.1.1 and older) from a previous RuSteam that exited abruptly. */
  const removeStale = () => document.querySelectorAll('#rusteam-tab, #rusteam-panel, #rusteam-ui-style, #rusteam-banner, #rusteam-dice, #rusteam-dice-menu, #rusteam-ac, .rusteam-extra, #rusteam-modal, #rusteam-onboard, #rusteam-toast, #rusteam-update, .rs-ctx').forEach((e) => e.remove());
  removeStale();
  const ui = (window.__rusteamUi = { seq: 0, pending: new Map(), version: VERSION });
  const cleanups = [];
  let panel = null;
  let popup = null;
  let nav = null;
  let open = false;
  let pollTimer = null;
  let rafPending = false;
  let pendingSave = null;
  let pendingTimer = null;
  const flushPending = () => {
    clearTimeout(pendingTimer);
    const save = pendingSave;
    pendingSave = null;
    if (save) save();
  };

  /*__I18N__*/

  const CSS = `
  #rusteam-panel { position: fixed; left: 0; right: 0; bottom: 0; z-index: 2147483000; overflow-y: auto;
    background: #171d25; color: #c7d5e0; font-family: "Motiva Sans", Arial, sans-serif; font-size: 14px; }
  #rusteam-panel * { box-sizing: border-box; }
  #rusteam-panel .rs-wrap { max-width: 1100px; margin: 0 auto; padding: 24px 28px 48px; }
  #rusteam-panel h1 { font-size: 26px; font-weight: 600; color: #fff; margin: 0 0 4px; }
  #rusteam-panel .rs-sub { color: #8f98a0; margin-bottom: 20px; }
  #rusteam-panel .rs-body { display: flex; gap: 20px; align-items: flex-start; }
  #rusteam-panel .rs-nav { flex: none; width: 210px; position: sticky; top: 0; display: flex; flex-direction: column; gap: 2px; }
  #rusteam-panel .rs-nav button { text-align: left; background: none; border: 0; border-left: 3px solid transparent; color: #8f98a0;
    padding: 10px 12px; font: inherit; cursor: pointer; }
  #rusteam-panel .rs-nav button:hover { color: #fff; background: rgba(255,255,255,.05); }
  #rusteam-panel .rs-nav button.on { color: #fff; background: #1b2838; border-left-color: #1a9fff; }
  #rusteam-panel .rs-main { flex: 1; min-width: 0; }
  #rusteam-panel .rs-grid { display: none; grid-template-columns: repeat(auto-fit, minmax(300px, 1fr)); gap: 16px; }
  #rusteam-panel .rs-grid.on { display: grid; }
  #rusteam-panel .rs-card { background: #1b2838; border-radius: 4px; padding: 16px 18px; }
  #rusteam-panel .rs-card.wide { grid-column: 1 / -1; }
  #rusteam-panel h2 { font-size: 13px; letter-spacing: .06em; text-transform: uppercase; color: #8bc5ff; margin: 0 0 12px; font-weight: 600; }
  #rusteam-panel .rs-row { display: flex; align-items: center; justify-content: space-between; gap: 12px; padding: 8px 0;
    border-top: 1px solid rgba(255,255,255,.06); }
  #rusteam-panel .rs-row:first-of-type { border-top: 0; }
  #rusteam-panel .rs-label { color: #dcdedf; }
  #rusteam-panel .rs-desc { color: #8f98a0; font-size: 12px; margin-top: 2px; }
  #rusteam-panel .rs-val { color: #fff; text-align: right; }
  #rusteam-panel .rs-ok { color: #8fd18f; } #rusteam-panel .rs-warn { color: #ffc82c; } #rusteam-panel .rs-bad { color: #ff6b6b; }
  #rusteam-panel .rs-big { font-size: 30px; color: #fff; font-weight: 600; }
  #rusteam-panel button.rs-btn { background: linear-gradient(90deg, #06bfff, #2d73ff); color: #fff; border: 0; border-radius: 2px;
    padding: 8px 16px; font-size: 14px; cursor: pointer; }
  #rusteam-panel button.rs-btn:disabled { opacity: .5; cursor: default; }
  #rusteam-panel .rs-switch { position: relative; width: 42px; height: 22px; flex: none; }
  #rusteam-panel .rs-switch input { opacity: 0; width: 100%; height: 100%; margin: 0; position: absolute; cursor: pointer; z-index: 1; }
  #rusteam-panel .rs-switch span { position: absolute; inset: 0; background: #3d4450; border-radius: 11px; transition: none; }
  #rusteam-panel .rs-switch span::after { content: ""; position: absolute; top: 3px; left: 3px; width: 16px; height: 16px;
    background: #fff; border-radius: 50%; }
  #rusteam-panel .rs-switch input:checked + span { background: #1a9fff; }
  #rusteam-panel .rs-switch input:checked + span::after { left: 23px; }
  #rusteam-panel input[type=number] { background: #0e141b; color: #dcdedf; border: 1px solid #3d4450; padding: 5px 7px; border-radius: 2px; }
  #rusteam-panel select.rs-select { background: #0e141b; color: #dcdedf; border: 1px solid #3d4450; padding: 6px 8px; border-radius: 2px; font-size: 14px; min-width: 190px; }
  #rusteam-panel .rs-note { color: #8f98a0; font-size: 12px; margin-top: 10px; }
  #rusteam-panel .rs-err { color: #ff6b6b; margin: 0 0 12px; }
  #rusteam-panel label.rs-radio { display: flex; align-items: center; gap: 10px; padding: 7px 0; cursor: pointer; }
  #rusteam-onboard { position: fixed; left: 12px; top: 70px; z-index: 2147483500; width: 300px; box-sizing: border-box;
    background: #1b2838; color: #c7d5e0; border: 1px solid #1a9fff; border-radius: 4px; padding: 14px 16px;
    font-family: "Motiva Sans", Arial, sans-serif; font-size: 13px; line-height: 1.4; box-shadow: 0 6px 24px rgba(0,0,0,.6); }
  #rusteam-onboard::before { content: ""; position: absolute; top: -7px; left: 22px; width: 12px; height: 12px; background: #1b2838;
    border-left: 1px solid #1a9fff; border-top: 1px solid #1a9fff; transform: rotate(45deg); }
  #rusteam-onboard .rs-onb-btns { display: flex; gap: 8px; margin-top: 12px; }
  #rusteam-onboard button { border: 0; border-radius: 2px; padding: 6px 14px; font-size: 13px; cursor: pointer; color: #fff; background: #3d4450; }
  #rusteam-onboard button.rs-onb-main { background: linear-gradient(90deg, #06bfff, #2d73ff); }
  #rusteam-update { position: fixed; right: 18px; top: 70px; z-index: 2147483500; width: 320px; box-sizing: border-box;
    background: #1b2838; color: #c7d5e0; border: 1px solid #1a9fff; border-radius: 4px; padding: 14px 16px;
    font-family: "Motiva Sans", Arial, sans-serif; font-size: 13px; line-height: 1.4; box-shadow: 0 6px 24px rgba(0,0,0,.6); }
  #rusteam-update b { display: block; color: #fff; font-size: 14px; margin-bottom: 6px; }
  #rusteam-update .rs-upd-links { display: flex; gap: 14px; margin-top: 8px; }
  #rusteam-update .rs-upd-link { background: none; border: 0; padding: 0; color: #1a9fff; cursor: pointer; font-size: 12px; text-decoration: underline; }
  #rusteam-update .rs-upd-msg { margin-top: 8px; color: #ffc82c; }
  #rusteam-update .rs-upd-btns { display: flex; gap: 8px; margin-top: 12px; }
  #rusteam-update .rs-upd-btns button { border: 0; border-radius: 2px; padding: 6px 14px; font-size: 13px; cursor: pointer; color: #fff; background: #3d4450; }
  #rusteam-update .rs-upd-btns button.rs-upd-main { background: linear-gradient(90deg, #06bfff, #2d73ff); }
  #rusteam-toast { position: fixed; left: 50%; bottom: 60px; transform: translateX(-50%); z-index: 2147483600; background: #1b2838;
    color: #fff; border: 1px solid #1a9fff; border-radius: 4px; padding: 10px 16px; font: 14px "Motiva Sans", Arial, sans-serif;
    box-shadow: 0 4px 20px rgba(0,0,0,.7); }
  html[data-rs-nonew] [data-rs-whatsnew] { display: none !important; }
  #rusteam-panel .rs-cards { display: grid; grid-template-columns: repeat(auto-fill, minmax(130px, 1fr)); gap: 10px; margin: 6px 0; }
  #rusteam-panel label.rs-tcard { position: relative; cursor: pointer; }
  #rusteam-panel .rs-tcard input { position: absolute; opacity: 0; }
  #rusteam-panel .rs-face { display: block; border: 2px solid #3d4450; border-radius: 4px; overflow: hidden; }
  #rusteam-panel .rs-tcard input:checked + .rs-face { border-color: #1a9fff; box-shadow: 0 0 0 1px #1a9fff; }
  #rusteam-panel .rs-tcard input:focus-visible + .rs-face { outline: 2px solid #fff; outline-offset: 2px; }
  #rusteam-panel .rs-swatch { display: flex; align-items: flex-end; justify-content: space-between; height: 54px; padding: 8px; }
  #rusteam-panel .rs-swatch i { display: block; width: 55%; height: 10px; border-radius: 2px; }
  #rusteam-panel .rs-swatch b { display: block; width: 18px; height: 18px; border-radius: 50%; }
  #rusteam-panel .rs-tname { display: block; padding: 6px 8px; font-size: 12px; color: #dcdedf; }
  #rusteam-panel input.rs-combo { width: 130px; text-align: center; background: #0e141b; color: #dcdedf; border: 1px solid #3d4450; padding: 5px 7px; border-radius: 2px; }
  #rusteam-ac { position: fixed; left: 150px; bottom: 12px; z-index: 2147482000; background: #1b2838;
    color: #ffc82c; border: 1px solid #ffc82c; border-radius: 3px; padding: 3px 10px; font: 12px "Motiva Sans", Arial, sans-serif; pointer-events: none; }
  .rusteam-extra { display: flex; align-self: flex-start; align-items: center; height: 46px; gap: 24px; margin-left: 24px; min-width: 0; overflow: hidden; white-space: nowrap; font-size: 12px; line-height: 15px; }
  .rusteam-extra > div { min-width: 0; overflow: hidden; }
  .rusteam-extra b, .rusteam-extra span { display: block; overflow: hidden; text-overflow: ellipsis; }
  .rusteam-extra span { opacity: .65; }
  .rusteam-extra span.rs-st-yes, .rusteam-extra span.rs-st-likely { opacity: 1; color: #8fd18f; }
  .rusteam-extra span.rs-st-borderline { opacity: 1; color: #ffc82c; }
  .rusteam-extra span.rs-st-no { opacity: 1; color: #ff6b6b; }
  #rusteam-dice { flex: none; width: 20px; height: 20px; padding: 0; margin-right: 8px; border: 0; background: none; color: #8f98a0; cursor: pointer; }
  #rusteam-dice:hover, #rusteam-dice:focus-visible { color: #fff; }
  #rusteam-dice svg { display: block; width: 100%; height: 100%; }
  #rusteam-dice-menu { position: fixed; z-index: 2147483400; min-width: 160px; background: #3d4450; box-shadow: 0 6px 24px rgba(0,0,0,.6); padding: 4px 0; }
  #rusteam-dice-menu button { display: block; width: 100%; text-align: left; border: 0; background: none; color: #dcdedf; padding: 7px 14px; font: 13px "Motiva Sans", Arial, sans-serif; cursor: pointer; }
  #rusteam-dice-menu button:hover, #rusteam-dice-menu button:focus { background: #dcdedf; color: #171d25; }
  [data-rs-dim] { color: rgb(220, 222, 223) !important; }
  [data-rs-dim]::after { display: none !important; }
  `;

  const POPUP_CSS = `
  html, body { margin: 0; background: #171d25; overflow: hidden; }
  #rusteam-titlebar { position: fixed; top: 0; left: 0; right: 0; height: 32px; box-sizing: border-box; display: flex; align-items: center;
    justify-content: space-between; padding-left: 12px; background: #0e141b; color: #8f98a0; font: 12px "Motiva Sans", Arial, sans-serif;
    -webkit-app-region: drag; user-select: none; }
  #rusteam-titlebar .rs-x { width: 46px; height: 32px; display: flex; align-items: center; justify-content: center; cursor: pointer;
    color: #c7d5e0; font-size: 14px; -webkit-app-region: no-drag; }
  #rusteam-titlebar .rs-x:hover { background: #c42b1c; color: #fff; }
  #rusteam-panel { top: 32px; z-index: auto; }
  `;

  const h = (tag, props, ...kids) => {
    const el = document.createElement(tag);
    if (props) {
      for (const [k, v] of Object.entries(props)) {
        if (k === 'class') el.className = v;
        else if (k.startsWith('on')) el.addEventListener(k.slice(2).toLowerCase(), v);
        else if (k === 'checked' || k === 'disabled') el[k] = !!v;
        else el.setAttribute(k, v);
      }
    }
    for (const kid of kids.flat()) {
      if (kid === null || kid === undefined || kid === false) continue;
      el.append(kid.nodeType ? kid : document.createTextNode(String(kid)));
    }
    return el;
  };

  const call = (cmd, args) => new Promise((resolve, reject) => {
    if (typeof window.rusteamBridge !== 'function') { reject(new Error(t('bridge_missing'))); return; }
    const id = ++ui.seq;
    ui.pending.set(id, { resolve, reject });
    setTimeout(() => {
      if (ui.pending.has(id)) { ui.pending.delete(id); reject(new Error(t('timeout'))); }
    }, ['pick_folder', 'export_settings', 'import_settings', 'update_install'].includes(cmd) ? 600000 : 30000);
    window.rusteamBridge(JSON.stringify({ id, cmd, args: args === undefined ? null : args }));
  });
  const errorText = (msg) => {
    const sep = msg.indexOf('|');
    const code = sep < 0 ? msg : msg.slice(0, sep);
    return DICT.en['err_' + code] ? t('err_' + code, { detail: sep < 0 ? '' : msg.slice(sep + 1) }) : msg;
  };
  ui.onReply = (id, ok, data) => {
    const p = ui.pending.get(id);
    if (!p) return;
    ui.pending.delete(id);
    if (ok) p.resolve(data); else p.reject(new Error(errorText(String(data))));
  };

  const sleepText = (s) => {
    if (!s || s.state === 'off') return t('sleep_off');
    if (s.state === 'idle') return t('sleep_idle');
    if (s.state === 'active') return t('sleep_active', { app: s.app_id });
    if (s.state === 'trimmed_hidden') return t('sleep_hidden');
    if (s.state === 'skipped_anticheat') return t('sleep_ac', { kinds: (s.kinds || []).join(', '), app: s.app_id });
    if (s.state === 'skipped_unknown') return t('sleep_unknown', { app: s.app_id, reason: s.reason });
    return String(s.state);
  };
  const sleepClass = (s) => (s && (s.state === 'skipped_anticheat' || s.state === 'skipped_unknown') ? 'rs-warn' : s && s.state === 'active' ? 'rs-ok' : '');
  const fmtMB = (mb) => (mb >= 1024 ? (mb / 1024).toFixed(2) + ' GB' : Math.round(mb) + ' MB');

  /* A rough preview of what a palette does to Steam's dark blue base and its accent. */
  const colors = (palette) => {
    const s = (palette && palette.surface) || {};
    const a = (palette && palette.accent) || {};
    const light = (base) => Math.min(95, base * (s.light_scale ?? 1) + 100 * (s.light_offset ?? 0));
    const surface = (base) => 'hsl(' + (s.hue ?? 213) + ',' + Math.round(100 * (s.sat ?? 0.3)) + '%,' + light(base) + '%)';
    return { back: surface(14), bar: surface(30), accent: 'hsl(' + (a.hue ?? 204) + ',' + Math.round(100 * (a.sat ?? 0.85)) + '%,55%)' };
  };

  /* The "What's New" shelf is found by Steam's own translated title and the shelf component behind it,
     so the same words elsewhere (a game page tab) are left alone. */
  const markShelf = () => {
    if (document.querySelector('[data-rs-whatsnew]')) return;
    const steam = window.opener && window.opener.LocalizationManager;
    const label = steam && steam.LocalizeString('#WhatsNew');
    if (!label) return;
    for (const leaf of document.querySelectorAll('.Panel div')) {
      if (leaf.children.length || leaf.textContent !== label) continue;
      const key = Object.keys(leaf).find((k) => k.startsWith('__reactFiber'));
      let shelf = false;
      for (let fiber = key && leaf[key], depth = 0; fiber && depth < 10 && !shelf; depth++, fiber = fiber.return) {
        const props = fiber.memoizedProps;
        shelf = !!props && props.name === label && 'bShowCloseButton' in props;
      }
      if (!shelf) continue;
      let box = leaf.closest('.Panel');
      while (box.parentElement && box.parentElement !== document.body && box.parentElement.children.length === 1) box = box.parentElement;
      box.setAttribute('data-rs-whatsnew', '');
      return;
    }
  };
  let shelfTimer = null;
  const hideWhatsNew = (on) => {
    document.documentElement.toggleAttribute('data-rs-nonew', !!on);
    if (on && !shelfTimer) { shelfTimer = setInterval(markShelf, 1000); markShelf(); }
    else if (!on && shelfTimer) { clearInterval(shelfTimer); shelfTimer = null; }
  };

  /* "What should I play?" next to the filter icons above the game list. The icon class is Steam's own
     component name, which survives its builds; the hashed classes around it do not. */
  const diceIcon = () => {
    const make = (tag, attributes) => {
      const el = document.createElementNS('http:' + '/' + '/www.w3.org/2000/svg', tag);
      for (const [name, value] of Object.entries(attributes)) el.setAttribute(name, value);
      return el;
    };
    const svg = make('svg', { viewBox: '0 0 24 24', 'aria-hidden': 'true' });
    svg.append(make('rect', { x: 3, y: 3, width: 18, height: 18, rx: 4, fill: 'none', stroke: 'currentColor', 'stroke-width': 2 }),
      ...[8, 12, 16].map((at) => make('circle', { cx: at, cy: at, r: 1.8, fill: 'currentColor' })));
    return svg;
  };
  const RANDOM_MODES = [['installed', 'rnd_installed'], ['favorites', 'rnd_favorites'], ['unplayed', 'rnd_unplayed'], ['all', 'rnd_all']];
  let diceMenu = null;
  const closeDiceMenu = () => {
    if (!diceMenu) return;
    diceMenu.remove();
    diceMenu = null;
    document.removeEventListener('mousedown', onOutsideDice, true);
  };
  const onOutsideDice = (e) => { if (!diceMenu.contains(e.target) && !e.target.closest('#rusteam-dice')) closeDiceMenu(); };
  const toggleDiceMenu = () => {
    if (diceMenu) { closeDiceMenu(); return; }
    const at = document.getElementById('rusteam-dice').getBoundingClientRect();
    diceMenu = h('div', { id: 'rusteam-dice-menu', role: 'menu', style: 'left:' + at.left + 'px;top:' + (at.bottom + 6) + 'px' },
      ...RANDOM_MODES.map(([mode, label]) => h('button', { type: 'button', role: 'menuitem', onclick: () => { closeDiceMenu(); playRandom(mode); } }, t(label))));
    diceMenu.addEventListener('keydown', (e) => { if (e.key === 'Escape') { e.stopPropagation(); closeDiceMenu(); } });
    document.body.append(diceMenu);
    document.addEventListener('mousedown', onOutsideDice, true);
    diceMenu.firstChild.focus();
  };
  const playRandom = async (mode) => {
    try {
      const r = await call('random_game', { mode });
      showToast(r.game ? t('rnd_picked', { name: r.game.name }) : t('rnd_none'));
    } catch (e) { showToast(e.message || String(e)); }
  };
  const mountRandomButton = () => {
    if (document.getElementById('rusteam-dice')) return;
    const icon = document.querySelector('.SVGIcon_ReadyToPlay');
    const holder = icon && icon.parentElement && icon.parentElement.parentElement;
    if (!holder) return;
    const button = h('button', { id: 'rusteam-dice', type: 'button', title: t('card_random'), 'aria-label': t('card_random'), onclick: toggleDiceMenu });
    button.append(diceIcon());
    holder.prepend(button);
  };

  /* ---- Find Steam's top navigation row; the panel opens right below it ---- */
  /* A navigation item is a chain of single-child wrappers around the leaf that holds the text. */
  const itemOf = (leaf) => {
    let node = leaf;
    for (let i = 0; i < 3; i++) {
      const parent = node.parentElement;
      if (parent && parent.children.length === 1) node = parent; else break;
    }
    return node;
  };

  const findNav = () => {
    const groups = new Map();
    for (const el of document.querySelectorAll('div, a, span')) {
      if (el.children.length !== 0) continue;
      const text = el.textContent.trim();
      if (text.length < 2 || text.length > 24) continue;
      const r = el.getBoundingClientRect();
      if (r.top < 0 || r.top > 90 || r.height < 14) continue;
      if (getComputedStyle(el).textTransform !== 'uppercase') continue;
      const item = itemOf(el);
      if (panel && panel.contains(item)) continue;
      const container = item.parentElement;
      if (!container) continue;
      if (!groups.has(container)) groups.set(container, []);
      if (!groups.get(container).includes(item)) groups.get(container).push(item);
    }
    let best = null;
    for (const [parent, items] of groups) {
      if (items.length >= 3 && (!best || items.length > best.items.length)) best = { parent, items };
    }
    return best;
  };

  const ensureNav = () => {
    if (nav && nav.isConnected) return;
    const found = findNav();
    if (found) nav = found.parent;
  };

  /* ---- Panel ---- */
  const section = (title, ...body) => h('div', { class: 'rs-card' }, h('h2', null, title), ...body);
  const row = (label, value, desc) => h('div', { class: 'rs-row' },
    h('div', null, h('div', { class: 'rs-label' }, label), desc ? h('div', { class: 'rs-desc' }, desc) : null),
    h('div', { class: 'rs-val' }, value));

  const quitRow = () => {
    const btn = h('button', { class: 'rs-btn' }, t('svc_quit'));
    btn.addEventListener('click', async () => {
      btn.disabled = true;
      btn.textContent = t('svc_quitting');
      try { await call('quit'); } catch (e) { showError(e); btn.disabled = false; btn.textContent = t('svc_quit'); }
    });
    return h('div', { class: 'rs-row' },
      h('div', null, h('div', { class: 'rs-label' }, t('svc_title')), h('div', { class: 'rs-desc' }, t('svc_desc'))),
      btn);
  };

  const toggleRow = (label, desc, key, value) =>
    switchRow(label, desc, value, (checked) => call('set_setting', { key, value: checked }));

  const switchRow = (label, desc, value, apply) => {
    const input = h('input', { type: 'checkbox', checked: value });
    input.addEventListener('change', async () => {
      input.disabled = true;
      try { await apply(input.checked); }
      catch (e) { input.checked = !input.checked; showError(e); }
      input.disabled = false;
    });
    return h('div', { class: 'rs-row' },
      h('div', null, h('div', { class: 'rs-label' }, label), h('div', { class: 'rs-desc' }, desc)),
      h('label', { class: 'rs-switch' }, input, h('span')));
  };

  let errorBox = null;
  const showError = (e) => {
    if (!errorBox) return;
    errorBox.textContent = e && e.message ? e.message : String(e);
    setTimeout(() => { if (errorBox) errorBox.textContent = ''; }, 6000);
  };

  let memBox = null;
  const renderMemory = (m) => {
    if (!memBox) return;
    memBox.querySelector('.rs-big').textContent = fmtMB(m.private_mb);
    memBox.querySelector('.rs-memsub').textContent = t('mem_sub', { ws: fmtMB(m.working_set_mb), n: m.processes });
  };
  const refreshMemory = async () => {
    try { renderMemory(await call('memory')); } catch (e) { /* the panel may have been closed */ }
  };

  let banner = null;
  let finishTimer = null;
  const hideBanner = () => { if (banner) { banner.remove(); banner = null; } };
  const showBanner = (secs, action) => {
    if (!banner) {
      banner = h('div', { id: 'rusteam-banner', style: 'position:fixed;left:50%;top:70px;transform:translateX(-50%);z-index:2147483600;background:#1b2838;color:#fff;border:1px solid #ffc82c;border-radius:4px;padding:12px 18px;box-shadow:0 4px 20px rgba(0,0,0,.7);font-size:14px' });
      (document.body || document.documentElement).append(banner);
    }
    const cancel = h('button', { style: 'margin-left:14px;background:#1a9fff;color:#fff;border:0;border-radius:2px;padding:5px 12px;cursor:pointer' }, t('btn_cancel'));
    cancel.addEventListener('click', async () => { try { await call('finish_cancel'); } catch (e) { /* ignore */ } hideBanner(); });
    banner.replaceChildren(t(action === 'sleep' ? 'banner_sleep' : 'banner_shutdown', { s: secs }), cancel);
  };
  const pollFinish = async () => {
    try {
      const f = await call('finish_status');
      if (f.countdown_secs !== null && f.countdown_secs !== undefined) showBanner(f.countdown_secs, f.armed);
      else hideBanner();
      if (!f.armed && f.countdown_secs === null && finishTimer) { clearInterval(finishTimer); finishTimer = null; }
      else if (!finishTimer && (f.armed || f.countdown_secs !== null)) finishTimer = setInterval(pollFinish, 3000);
    } catch (e) { /* the service may have exited */ }
  };

  /* ---- Keyboard shortcuts: set under [shortcuts] in config.toml, always with Ctrl or Alt plus one letter or digit ---- */
  let shortcuts = null;
  let toast = null;
  let toastTimer = null;
  const parseCombo = (text) => {
    if (typeof text !== 'string' || !text) return null;
    const combo = { ctrl: false, alt: false, shift: false, key: '' };
    for (const part of text.split('+').map((p) => p.trim().toLowerCase())) {
      if (part === 'ctrl' || part === 'control') combo.ctrl = true;
      else if (part === 'alt') combo.alt = true;
      else if (part === 'shift') combo.shift = true;
      else if (part.length === 1 && !combo.key) combo.key = part;
      else return null;
    }
    return (combo.ctrl || combo.alt) && combo.key ? combo : null;
  };
  const comboMatches = (e, c) => e.ctrlKey === c.ctrl && e.altKey === c.alt && e.shiftKey === c.shift && !e.metaKey
    && (String(e.key).toLowerCase() === c.key || e.code === 'Key' + c.key.toUpperCase() || e.code === 'Digit' + c.key);
  const showToast = (text) => {
    if (!toast) { toast = h('div', { id: 'rusteam-toast', role: 'status' }); (document.body || document.documentElement).append(toast); }
    toast.textContent = text;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => { if (toast) { toast.remove(); toast = null; } }, 2500);
  };
  const quickToggle = async (key, label) => {
    try {
      const on = !(await call('settings'))[key];
      await call('set_setting', { key, value: on });
      showToast(label + ': ' + t(on ? 'toast_on' : 'toast_off'));
      if (open && panel) renderPanel();
    } catch (e) { showToast(e.message || String(e)); }
  };
  const runShortcut = (e) => {
    if (!shortcuts) return;
    const actions = [
      [shortcuts.panel, () => toggle()],
      [shortcuts.potato_mode, () => quickToggle('potato_mode', t('potato'))],
      [shortcuts.sleep_mode, () => quickToggle('sleep_mode', t('sleep'))],
      [shortcuts.game_tools, () => { if (currentApp) openGameModal(currentApp); else showToast(t('sc_no_game')); }],
    ];
    for (const [text, run] of actions) {
      const combo = parseCombo(text);
      if (combo && comboMatches(e, combo)) { e.preventDefault(); e.stopPropagation(); run(); return; }
    }
  };

  /* ---- Language ---- */
  let langLoaded = false;
  const ensureLang = async () => {
    if (langLoaded) return;
    try {
      const s = await call('settings');
      setLangLocal(s.language);
      shortcuts = s.shortcuts;
      hideWhatsNew(s.hide_whats_new);
      langLoaded = true;
    } catch (e) { /* the bridge may not be ready yet; callers retry */ }
  };

  const comboInput = (key, label) => {
    const input = h('input', { class: 'rs-combo', type: 'text', readonly: '', 'aria-label': label, placeholder: t('sc_off') });
    input.value = shortcuts[key] || '';
    input.addEventListener('keydown', async (e) => {
      if (e.key === 'Tab') return;
      e.preventDefault();
      if (e.key === 'Escape') { input.blur(); return; }
      let combo = '';
      if (e.key !== 'Backspace' && e.key !== 'Delete') {
        const main = /^(?:Key|Digit)([A-Z0-9])$/.exec(e.code);
        if (!main || !(e.ctrlKey || e.altKey)) return;
        combo = (e.ctrlKey ? 'Ctrl+' : '') + (e.altKey ? 'Alt+' : '') + (e.shiftKey ? 'Shift+' : '') + main[1];
      }
      try {
        const r = await call('set_shortcut', { key, combo });
        shortcuts[key] = r.combo;
        input.value = r.combo;
      } catch (err) { showError(err); }
    });
    return input;
  };

  const languageCard = () => {
    const select = h('select', { class: 'rs-select' });
    for (const [code, name] of LANGUAGES) select.append(h('option', { value: code }, name));
    select.append(h('option', { value: '', disabled: true }, t('lang_other')));
    select.value = lang;
    select.addEventListener('change', async () => {
      const code = select.value;
      if (!code) { select.value = lang; return; }
      select.disabled = true;
      try { await call('set_language', { code }); setLangLocal(code); await refreshLanguage(); }
      catch (e) { select.value = lang; showError(e); }
      select.disabled = false;
    });
    const card = section(t('card_language'), row(t('lang_label'), select, t('lang_desc')));
    card.classList.add('wide');
    return card;
  };

  let activeTab = 'general';

  const build = async () => {
    await ensureLang();
    const [status, settings, themes, memory] = await Promise.all([
      call('status'), call('settings'), call('themes'), call('memory')]);
    setLangLocal(settings.language);
    shortcuts = settings.shortcuts;
    errorBox = h('div', { class: 'rs-err' });

    const compatClass = status.compat.state === 'ok' ? 'rs-ok' : status.compat.state === 'warn' ? 'rs-warn' : 'rs-bad';
    const compatText = status.compat.state === 'ok' ? t('compat_ok') : status.compat.state === 'warn' ? t('compat_warn') : t('compat_blocked');
    const statusCard = section(t('card_status'),
      row(t('st_version'), status.rusteam_version),
      row(t('st_steam'), status.steam_build === null ? t('unreadable') : String(status.steam_build)),
      row(t('st_compat'), h('span', { class: compatClass }, compatText)),
      row(t('st_port'), h('span', { class: status.port_open ? 'rs-warn' : 'rs-ok' }, status.port_open ? t('port_open', { port: 8080 }) : t('port_closed')),
        t('port_note')),
      status.autostart && status.autostart.supported
        ? switchRow(t('st_autostart'), t('st_autostart_desc'), status.autostart.enabled,
            (value) => call('set_autostart', { value }))
        : null,
      row(t('st_memmode'), h('span', { class: sleepClass(status.sleep) }, sleepText(status.sleep)), t('st_memmode_desc')),
      quitRow());

    const perfCard = section(t('card_perf'),
      toggleRow(t('potato'), t('potato_desc'), 'potato_mode', settings.potato_mode),
      toggleRow(t('anim'), t('anim_desc'), 'disable_animations', settings.disable_animations),
      toggleRow(t('video'), t('video_desc'), 'block_background_video', settings.block_background_video),
      toggleRow(t('sleep'), t('sleep_desc'), 'sleep_mode', settings.sleep_mode),
      toggleRow(t('trim'), t('trim_desc'), 'trim_when_hidden', settings.trim_when_hidden));

    const cleanBtn = h('button', { class: 'rs-btn' }, t('mem_clean'));
    const cleanResult = h('div', { class: 'rs-note' }, t('mem_note'));
    cleanBtn.addEventListener('click', async () => {
      cleanBtn.disabled = true; cleanBtn.textContent = t('mem_cleaning');
      try {
        const r = await call('clean_memory');
        cleanResult.textContent = t('mem_result', {
          before: fmtMB(r.before_mb), after: fmtMB(r.after_mb),
          delta: (r.after_mb <= r.before_mb ? '-' : '+') + fmtMB(Math.abs(r.before_mb - r.after_mb)),
        });
        refreshMemory();
      } catch (e) { showError(e); }
      cleanBtn.disabled = false; cleanBtn.textContent = t('mem_clean');
    });
    memBox = section(t('card_memory'),
      h('div', { class: 'rs-big' }, '...'), h('div', { class: 'rs-desc rs-memsub' }, ''),
      h('div', { style: 'margin-top:12px' }, cleanBtn), cleanResult);
    renderMemory(memory);

    const dl = await call('downloads_status');
    const finishText = h('div', { class: 'rs-desc' });
    const renderFinish = (f) => {
      if (f.countdown_secs !== null && f.countdown_secs !== undefined) finishText.textContent = t('fin_countdown', { s: f.countdown_secs });
      else if (f.armed) finishText.textContent = t(f.armed === 'sleep' ? 'fin_armed_sleep' : 'fin_armed_shutdown');
      else finishText.textContent = t('fin_off');
    };
    renderFinish(dl.finish);
    const finishBtn = (label, action) => {
      const b = h('button', { class: 'rs-btn' }, label);
      b.addEventListener('click', async () => {
        try { await call('finish_arm', { action }); renderFinish((await call('downloads_status')).finish); pollFinish(); }
        catch (e) { showError(e); }
      });
      return b;
    };
    const cancelBtn = h('button', { class: 'rs-btn' }, t('btn_cancel'));
    cancelBtn.addEventListener('click', async () => {
      try { await call('finish_cancel'); renderFinish({}); hideBanner(); } catch (e) { showError(e); }
    });
    const minutes = h('input', { type: 'number', min: '1', max: '240', value: String(dl.idle_minutes), style: 'width:64px' });
    /* "change" alone only fires on Enter or focus loss, so closing the window dropped the typed value. */
    let savedMinutes = dl.idle_minutes;
    const saveMinutes = () => {
      const value = Number(minutes.value);
      if (value === savedMinutes) return;
      call('set_idle_minutes', { value }).then(() => { savedMinutes = value; },
        (e) => { showError(e); minutes.value = String(savedMinutes); });
    };
    minutes.addEventListener('input', () => {
      clearTimeout(pendingTimer);
      const value = Number(minutes.value);
      pendingSave = Number.isInteger(value) && value >= 1 && value <= 240 ? saveMinutes : null;
      pendingTimer = setTimeout(flushPending, 600);
    });
    minutes.addEventListener('change', () => { pendingSave = saveMinutes; flushPending(); });
    const downloadCard = section(t('card_downloads'),
      toggleRow(t('dl_idle'), t('dl_idle_desc'), 'idle_only', settings.idle_only),
      row(t('dl_idle_min'), minutes),
      h('div', { class: 'rs-row' },
        h('div', null, h('div', { class: 'rs-label' }, t('dl_finish')), finishText),
        h('div', null, finishBtn(t('btn_sleep'), 'sleep'), finishBtn(t('btn_shutdown'), 'shutdown'), cancelBtn)),
      h('div', { class: 'rs-note' }, t('dl_note')));

    const seriesOut = h('div');
    const seriesMsg = h('div', { class: 'rs-note' }, t('sr_note'));
    const findBtn = h('button', { class: 'rs-btn' }, t('sr_find'));
    const removeSeriesBtn = h('button', { class: 'rs-btn' }, t('sr_remove'));
    const drawResult = (r) => {
      if (!r.groups.length) { seriesOut.replaceChildren(); seriesMsg.textContent = t('sr_none', { games: r.games }); return; }
      const boxes = r.groups.map((g) => {
        const cb = h('input', { type: 'checkbox', checked: true, value: g.name });
        return [cb, h('label', { class: 'rs-radio' }, cb, t('sr_group', { name: g.name, n: g.apps.length, titles: g.titles.join(', ') }))];
      });
      const applyBtn = h('button', { class: 'rs-btn' }, t('sr_apply'));
      applyBtn.addEventListener('click', async () => {
        applyBtn.disabled = true;
        try {
          const names = boxes.filter(([cb]) => cb.checked).map(([cb]) => cb.value);
          const res = await call('series_apply', { names });
          seriesMsg.textContent = t('sr_applied', { n: res.collections });
        } catch (e) { showError(e); }
        applyBtn.disabled = false;
      });
      seriesOut.replaceChildren(...boxes.map(([, el]) => el), h('div', { style: 'margin-top:8px' }, applyBtn));
      seriesMsg.textContent = t('sr_found', { games: r.games, n: r.groups.length });
    };
    seriesDraw = () => {
      findBtn.disabled = !!(scan && scan.running);
      if (!scan) return;
      if (scan.running) {
        seriesMsg.textContent = t('sr_scanning') + (scan.total ? ' ' + scan.done + ' / ' + scan.total : '');
        seriesOut.replaceChildren(h('progress', { 'aria-label': t('sr_scanning'), style: 'width:100%', ...(scan.total ? { max: scan.total, value: scan.done } : {}) }));
      } else if (scan.result) {
        drawResult(scan.result);
      } else {
        seriesOut.replaceChildren();
        seriesMsg.textContent = scan.error;
      }
    };
    findBtn.addEventListener('click', runScan);
    seriesDraw();
    removeSeriesBtn.addEventListener('click', async () => {
      removeSeriesBtn.disabled = true;
      try { const res = await call('series_remove'); seriesMsg.textContent = t('sr_removed', { n: res.removed }); seriesOut.replaceChildren(); }
      catch (e) { showError(e); }
      removeSeriesBtn.disabled = false;
    });
    const seriesCard = section(t('card_series'), h('div', null, findBtn, removeSeriesBtn), seriesOut, seriesMsg);

    const restartBtn = h('button', { class: 'rs-btn' }, t('lc_restart'));
    const restartNote = h('div', { class: 'rs-note' }, t('lc_note'));
    restartBtn.addEventListener('click', async () => {
      restartBtn.disabled = true;
      try { await call('restart_steam'); restartNote.textContent = t('lc_restarting'); }
      catch (e) { showError(e); restartBtn.disabled = false; }
    });
    const launchCard = section(t('card_launch'),
      toggleRow(t('lc_gpu'), t('lc_gpu_desc'), 'disable_gpu_compositing', settings.disable_gpu_compositing),
      h('div', { style: 'margin-top:12px' }, restartBtn), restartNote);

    const themeRadio = (group, current, th) => {
      const c = colors(th.palette);
      return h('label', { class: 'rs-tcard' },
        h('input', { type: 'radio', name: group, value: th.id, checked: current === (th.id || null), disabled: !!th.error }),
        h('span', { class: 'rs-face' },
          h('span', { class: 'rs-swatch', style: 'background:' + c.back }, h('i', { style: 'background:' + c.bar }), h('b', { style: 'background:' + c.accent })),
          h('span', { class: 'rs-tname' }, th.name || th.id, th.error ? h('span', { class: 'rs-bad' }, ' ' + t('th_error', { error: th.error })) : null)));
    };
    const cards = (...items) => h('div', { class: 'rs-cards' }, ...items);
    const pickCard = (title, group, command, ...children) => {
      const card = section(title, ...children);
      card.addEventListener('change', async (e) => {
        if (e.target.name !== group) return;
        try { await call(command, { name: e.target.value === '' ? null : e.target.value }); }
        catch (err) { showError(err); }
      });
      return card;
    };
    const interfaces = themes.items.filter((th) => th.interface);
    const highEnd = interfaces.filter((th) => th.high_end);
    const interfaceRadio = (th) => themeRadio('rs-interface', themes.interface, th);
    const interfaceCard = pickCard(t('card_interface'), 'rs-interface', 'set_interface',
      cards(interfaceRadio({ id: '', name: t('if_default') }), ...interfaces.filter((th) => !th.high_end).map(interfaceRadio)),
      ...(highEnd.length ? [h('div', { class: 'rs-note' }, t('if_highend')), cards(...highEnd.map(interfaceRadio))] : []));
    interfaceCard.classList.add('wide');
    const themeCard = pickCard(t('card_themes'), 'rs-theme', 'set_theme',
      cards(...[{ id: '', name: t('th_none') }, ...themes.items.filter((th) => !th.interface)].map((th) => themeRadio('rs-theme', themes.active, th))),
      h('div', { class: 'rs-note' }, t('th_dir', { dir: themes.dir })));
    themeCard.classList.add('wide');

    const shortcutRows = [['sc_panel', 'panel'], ['sc_potato', 'potato_mode'], ['sc_sleep', 'sleep_mode'], ['sc_game', 'game_tools']]
      .map(([label, key]) => row(t(label), shortcuts ? comboInput(key, t(label)) : t('sc_off')));
    const shortcutsCard = section(t('card_shortcuts'), ...shortcutRows, h('div', { class: 'rs-note' }, t('sc_note')));

    const feedbackButton = (kind, key) => {
      const btn = h('button', { class: 'rs-btn', type: 'button' }, t(key));
      btn.addEventListener('click', () => call('open_feedback', { kind }).catch(showError));
      return btn;
    };
    const diagMsg = h('div', { class: 'rs-note', role: 'status' });
    const diagBtn = h('button', { class: 'rs-btn', type: 'button' }, t('diag_copy'));
    diagBtn.addEventListener('click', async () => {
      try {
        const { text } = await call('diagnostics');
        const doc = diagBtn.ownerDocument;
        const box = doc.createElement('textarea');
        box.value = text;
        box.style.cssText = 'position:fixed;opacity:0';
        doc.body.append(box);
        box.select();
        const copied = doc.execCommand('copy');
        box.remove();
        diagMsg.textContent = t(copied ? 'diag_copied' : 'diag_failed');
      } catch (e) { showError(e); }
    });
    const feedbackCard = section(t('card_feedback'),
      h('div', { class: 'rs-desc' }, t('fb_desc')),
      h('div', { style: 'display:flex;gap:8px;flex-wrap:wrap;margin-top:12px' }, feedbackButton('bug', 'fb_bug'), feedbackButton('feature', 'fb_feature'), diagBtn), diagMsg);

    const updatesCard = section(t('card_updates'),
      toggleRow(t('upd_opt'), t('upd_opt_desc'), 'update_check', settings.update_check));

    const note = () => h('div', { class: 'rs-note', role: 'status' });
    const actionButton = (label, out, run) => {
      const btn = h('button', { class: 'rs-btn', type: 'button' }, label);
      btn.addEventListener('click', async () => {
        btn.disabled = true;
        try { await run(out); } catch (e) { showError(e); }
        btn.disabled = false;
      });
      return btn;
    };
    const buttonRow = (...buttons) => h('div', { style: 'display:flex;gap:8px;flex-wrap:wrap;margin-top:12px' }, ...buttons);

    const randomNote = note();
    const randomButton = (label, mode) => actionButton(t(label), randomNote, async (out) => {
      const r = await call('random_game', { mode });
      out.textContent = r.game ? t('rnd_picked', { name: r.game.name }) : t('rnd_none');
    });
    const randomCard = section(t('card_random'), h('div', { class: 'rs-desc' }, t('rnd_desc')),
      buttonRow(...RANDOM_MODES.map(([mode, label]) => randomButton(label, mode))), randomNote);

    let popups = null;
    try { popups = await call('popups'); } catch (e) { /* Steam did not report the setting */ }
    const popupsRow = popups ? switchRow(t('popups'), t('popups_desc'), !popups.enabled, (hidden) => call('set_popups', { value: !hidden })) : null;
    const restoreNote = note();
    const hideCard = section(t('card_hide'),
      switchRow(t('hide_new'), t('hide_new_desc'), settings.hide_whats_new, async (value) => {
        await call('set_setting', { key: 'hide_whats_new', value });
        hideWhatsNew(value);
      }),
      popupsRow, h('div', { class: 'rs-desc' }, t('restore_desc')), buttonRow(
        actionButton(t('restore'), restoreNote, async (out) => {
          const r = await call('restore_steam_settings');
          out.textContent = r.restored ? t('restore_done', { n: r.restored }) : t('restore_none');
          if (popupsRow) popupsRow.querySelector('input').checked = !(await call('popups')).enabled;
        })), restoreNote);

    const extraSwitch = (key, label) => switchRow(t(label), t(label + '_desc'), settings[key], async (value) => {
      await call('set_setting', { key, value });
      resetGameExtras();
    });
    const dataCard = section(t('card_data'), extraSwitch('show_hltb', 'hltb'), extraSwitch('show_fps', 'fps'));

    const transferNote = note();
    const transferCard = section(t('card_transfer'), h('div', { class: 'rs-desc' }, t('tx_desc')), buttonRow(
      actionButton(t('tx_export'), transferNote, async (out) => {
        const r = await call('export_settings');
        if (r.path) out.textContent = t('tx_exported');
      }),
      actionButton(t('tx_import'), transferNote, async (out) => {
        const r = await call('import_settings');
        if (!r.imported) return;
        const s = await call('settings');
        setLangLocal(s.language);
        hideWhatsNew(s.hide_whats_new);
        shortcuts = s.shortcuts;
        await refreshLanguage();
        showToast(r.skipped ? t('tx_skipped', { n: r.skipped }) : t('tx_imported'));
      })), transferNote);

    const diskOut = h('div');
    const diskMsg = h('div', { class: 'rs-note', role: 'status' });
    const diskSort = h('select', { 'aria-label': t('dk_sort') },
      h('option', { value: 'size' }, t('dk_by_size')), h('option', { value: 'last_played' }, t('dk_by_played')));
    let disk = null;
    const drawDisk = () => {
      const by = diskSort.value;
      const games = [...disk.games].sort((a, b) => b[by] - a[by]);
      const total = games.reduce((sum, g) => sum + g.size, 0);
      diskMsg.textContent = games.length ? t('dk_total', { n: games.length, size: fmtMB(total / 1048576) }) : t('dk_none');
      diskOut.replaceChildren(...games.map((g) => {
        const btn = h('button', { class: 'rs-btn', type: 'button', disabled: disk.running === g.app_id, 'aria-label': t('dk_uninstall') + ': ' + g.name }, t('dk_uninstall'));
        btn.addEventListener('click', async () => {
          try { await call('uninstall_game', { app_id: g.app_id }); diskMsg.textContent = t('dk_opened'); }
          catch (e) { showError(e); }
        });
        const played = g.last_played ? new Date(g.last_played * 1000).toLocaleDateString() : t('dk_never');
        return row(g.name, btn, fmtMB(g.size / 1048576) + ' · ' + played);
      }));
    };
    const loadDisk = async () => {
      try { disk = await call('disk_games'); drawDisk(); } catch (e) { showError(e); }
    };
    diskSort.addEventListener('change', () => { if (disk) drawDisk(); });
    const diskReload = h('button', { class: 'rs-btn', type: 'button' }, t('dk_refresh'));
    diskReload.addEventListener('click', loadDisk);
    loadDisk();
    const diskCard = section(t('card_disk'), h('div', { class: 'rs-desc' }, t('dk_desc')),
      h('div', { style: 'display:flex;gap:8px;flex-wrap:wrap;margin:8px 0' }, diskSort, diskReload), diskMsg,
      h('div', { style: 'max-height:320px;overflow-y:auto' }, diskOut));
    diskCard.classList.add('wide');

    const tabs = [
      ['general', 'nav_general', [languageCard(), statusCard, hideCard, updatesCard, shortcutsCard, transferCard, feedbackCard]],
      ['themes', 'nav_themes', [interfaceCard, themeCard]],
      ['perf', 'nav_perf', [perfCard, memBox, downloadCard, launchCard]],
      ['library', 'nav_library', [randomCard, seriesCard, dataCard, diskCard]],
    ];
    const buttons = [];
    const grids = [];
    const selectTab = (id) => {
      activeTab = id;
      buttons.forEach(([tid, b]) => { b.classList.toggle('on', tid === id); b.setAttribute('aria-current', String(tid === id)); });
      grids.forEach(([tid, g]) => g.classList.toggle('on', tid === id));
    };
    for (const [id, key, cards] of tabs) {
      const b = h('button', { type: 'button' }, t(key));
      b.addEventListener('click', () => selectTab(id));
      buttons.push([id, b]);
      grids.push([id, h('div', { class: 'rs-grid' }, ...cards)]);
    }
    selectTab(activeTab);

    return h('div', { class: 'rs-wrap' },
      h('h1', null, t('title')), h('div', { class: 'rs-sub' }, t('subtitle')),
      errorBox,
      h('div', { class: 'rs-body' },
        h('nav', { class: 'rs-nav' }, ...buttons.map(([, b]) => b)),
        h('div', { class: 'rs-main' }, ...grids.map(([, g]) => g))));
  };

  const positionPanel = () => {
    if (!panel || popup) return;
    if (!nav) { panel.style.top = '70px'; return; }
    const r = nav.getBoundingClientRect();
    panel.style.top = Math.max(r.bottom, 0) + 'px';
  };

  const renderPanel = async () => {
    try {
      const content = await build();
      if (!open || !panel) return;
      panel.replaceChildren(content);
    } catch (e) {
      if (panel) panel.replaceChildren(h('div', { class: 'rs-wrap' }, h('div', { class: 'rs-err' }, t('load_failed', { error: e.message }))));
    }
  };

  /* The series scan outlives the panel, so reopening it shows the running scan instead of starting another. */
  let scan = null;
  let seriesDraw = null;
  const runScan = async () => {
    if (scan && scan.running) return;
    const own = scan = { running: true, done: 0, total: 0, result: null, error: '' };
    seriesDraw();
    try {
      await call('series_scan');
      let since = Date.now();
      let failures = 0;
      for (;;) {
        await new Promise((r) => setTimeout(r, 500));
        if (destroyed) return;
        let r;
        try { r = await call('series_progress'); failures = 0; }
        catch (e) { if (++failures < 5) continue; throw e; }
        if (r.finished) { own.result = r; break; }
        if (r.done !== own.done) since = Date.now();
        else if (Date.now() - since > 60000) throw new Error(t('err_series_lost'));
        own.done = r.done;
        own.total = r.total;
        seriesDraw();
      }
    } catch (e) { own.error = e.message; }
    own.running = false;
    seriesDraw();
  };

  /* ---- One-time callout under the top-left Steam menu; dismissed or used once, then never shown again. ---- */
  let onboard = null;
  const hideOnboarding = () => { if (onboard) { onboard.remove(); onboard = null; } };
  const finishOnboarding = () => { hideOnboarding(); call('onboarding_done').catch(() => {}); };
  const positionOnboarding = () => {
    if (onboard) onboard.style.top = (nav ? Math.max(nav.getBoundingClientRect().bottom, 0) + 10 : 70) + 'px';
  };
  const renderOnboarding = () => {
    if (!onboard) return;
    const openBtn = h('button', { class: 'rs-onb-main', onclick: () => { finishOnboarding(); openPanel(); } }, t('onb_open'));
    const okBtn = h('button', { onclick: finishOnboarding }, t('onb_ok'));
    onboard.replaceChildren(h('div', null, t('onb_text')), h('div', { class: 'rs-onb-btns' }, openBtn, okBtn));
  };
  const showOnboarding = async () => {
    if (onboard || destroyed) return;
    try { if ((await call('onboarding_status')).shown) return; } catch (e) { return; }
    if (onboard || destroyed) return;
    onboard = h('div', { id: 'rusteam-onboard', role: 'dialog' });
    document.body.append(onboard);
    renderOnboarding();
    positionOnboarding();
  };

  /* ---- Update notice: asked once per start; Update opens the release page ---- */
  let updateBox = null;
  let updateInfo = null;
  let updateCurrent = '';
  let updateMsg = '';
  let updateChecked = false;
  let updateCanInstall = false;
  let updateRunning = false;
  const hideUpdate = () => { if (updateBox) { updateBox.remove(); updateBox = null; } };
  const openUpdateLink = (which) => {
    call('update_link', { which }).catch((e) => { updateMsg = e.message; renderUpdateNotice(); });
  };
  const installUpdate = async () => {
    if (updateRunning) return;
    if (!updateCanInstall) { openUpdateLink('release'); return; }
    updateRunning = true;
    updateMsg = t('upd_installing');
    renderUpdateNotice();
    try { await call('update_install'); }
    catch (e) { updateRunning = false; updateMsg = e.message; renderUpdateNotice(); }
  };
  const renderUpdateNotice = () => {
    if (!updateBox || !updateInfo) return;
    updateBox.replaceChildren(
      h('b', null, t('upd_title')),
      h('div', null, t('upd_text', { version: updateInfo.version, current: updateCurrent })),
      h('div', { class: 'rs-upd-links' },
        h('button', { class: 'rs-upd-link', type: 'button', onclick: () => openUpdateLink('diff') }, t('upd_diff'))),
      ...(updateMsg ? [h('div', { class: 'rs-upd-msg' }, updateMsg)] : []),
      h('div', { class: 'rs-upd-btns' },
        h('button', { class: 'rs-upd-main', type: 'button', onclick: installUpdate }, t('upd_update')),
        h('button', { type: 'button', onclick: hideUpdate }, t('upd_later'))));
  };
  const checkUpdate = async () => {
    if (updateChecked || destroyed) return;
    updateChecked = true;
    try {
      const r = await call('update_status');
      if (!r.available || destroyed) return;
      updateInfo = r.info;
      updateCurrent = r.current;
      updateCanInstall = !!r.can_install;
      updateBox = h('div', { id: 'rusteam-update', role: 'dialog' });
      document.body.append(updateBox);
      renderUpdateNotice();
    } catch (e) { /* the notice is optional */ }
  };

  /* The panel lives in its own Steam window: Community, Profile and Store pages are native views that cover
     anything drawn in this window, and Steam opens its own windows (Settings) the same way, through the
     opener window. The content is built here, so clicks run here and the bridge never leaves this window.
     Returns null when Steam refuses; the panel is then drawn inside this window instead. */
  const createPopup = () => {
    try {
      const w = window.opener.open('about:blank?createflags=4114&minwidth=640&minheight=480&centerOnBrowserID=' + window.SteamClient.Browser.GetBrowserID(),
        'RuSteamPanel', 'width=' + Math.min(1040, screen.availWidth - 60) + ',height=' + Math.min(800, screen.availHeight - 60) + ',resizeable,status=0,toolbar=0,menubar=0,location=0');
      if (!w) return null;
      w.document.write('<!DOCTYPE html><html><head><title></title></head><body></body></html>');
      w.document.close();
      w.document.title = 'RuSteam';
      const popupStyle = h('style');
      popupStyle.textContent = CSS + POPUP_CSS;
      const closeBtn = h('div', { class: 'rs-x', onclick: closePanel }, 'X');
      w.document.head.append(popupStyle);
      w.document.body.append(h('div', { id: 'rusteam-titlebar' }, 'RuSteam', closeBtn));
      w.addEventListener('keydown', onKey, true);
      w.addEventListener('pagehide', () => { if (popup === w) { popup = null; closePanel(); } });
      w.SteamClient.Window.ShowWindow();
      return w;
    } catch (e) { return null; }
  };

  const openPanel = async () => {
    if (open) return;
    open = true;
    activeTab = 'general';
    if (onboard) finishOnboarding();
    panel = h('div', { id: 'rusteam-panel' }, h('div', { class: 'rs-wrap' }, h('div', { class: 'rs-sub' }, t('loading'))));
    popup = createPopup();
    if (popup) {
      popup.document.body.append(panel);
    } else {
      dimActive(true);
      document.body.append(panel);
      positionPanel();
    }
    await renderPanel();
    if (open) {
      if (pollTimer) clearInterval(pollTimer);
      pollTimer = setInterval(refreshMemory, 3000);
    }
  };

  const closePanel = () => {
    if (!open) return;
    flushPending();
    open = false;
    dimActive(false);
    if (pollTimer) { clearInterval(pollTimer); pollTimer = null; }
    if (panel) { panel.remove(); panel = null; }
    memBox = null; errorBox = null;
    if (popup) {
      const w = popup;
      popup = null;
      try { w.SteamClient.Window.Close(); } catch (e) { /* already closed */ }
    }
  };

  /* While the panel is open, dim Steam's own active-tab highlight so it does not look like that page is showing. */
  const dimActive = (on) => {
    if (!nav) return;
    for (const el of nav.querySelectorAll(on ? 'div, a, span' : '[data-rs-dim]')) {
      if (on) {
        if (el.children.length !== 0) continue;
        if (getComputedStyle(el, '::after').content !== 'none') el.setAttribute('data-rs-dim', '');
      } else {
        el.removeAttribute('data-rs-dim');
      }
    }
  };
  const toggle = () => (open ? closePanel() : openPanel());
  const showPanel = () => {
    if (!open) { openPanel(); return; }
    try { popup.SteamClient.Window.BringToFront(); } catch (e) { closePanel(); }
  };

  /*__GAME_TOOLS__*/

  /* Re-renders every visible piece of interface after the language changed. */
  const refreshLanguage = async () => {
    if (open && panel) await renderPanel();
    renderOnboarding();
    renderUpdateNotice();
    refreshGameToolsLanguage();
    const dice = document.getElementById('rusteam-dice');
    if (dice) { dice.remove(); mountRandomButton(); }
  };

  /* ---- Setup ---- */
  let style = null;
  let observer = null;
  let booted = false;
  let destroyed = false;
  const onKey = (e) => {
    if (e.target && e.target.classList && e.target.classList.contains('rs-combo')) return;
    if (e.key !== 'Escape') { runShortcut(e); return; }
    if (diceMenu) { closeDiceMenu(); return; }
    if (modal) { closeModal(); return; }
    closePanel();
  };
  const onNavClick = (e) => { if (open && !popup && nav && nav.contains(e.target)) closePanel(); };
  const menuChannel = new BroadcastChannel('rusteam-ui');
  menuChannel.onmessage = (e) => { if (e.data === 'toggle') showPanel(); };

  /* Interface themes style these regions. Steam's class names change with every build, so they are found by structure. */
  const mark = (e, name) => { if (e && e.getAttribute('data-rs') !== name) e.setAttribute('data-rs', name); };
  const tagRegions = () => {
    let header = document.querySelector('.title-area');
    if (!header) return;
    while (header.parentElement && header.parentElement.getBoundingClientRect().height < window.innerHeight / 2) header = header.parentElement;
    const root = header.parentElement;
    if (!root) return;
    mark(header, 'header');
    mark(header.children[0], 'menubar');
    mark(header.children[1], 'navbar');
    /* The open tab is the one carrying an extra class. */
    const tabs = header.children[1] ? [...header.children[1].querySelectorAll(':scope > * > div')] : [];
    const fewest = Math.min(...tabs.map((e) => e.classList.length));
    tabs.forEach((e) => { mark(e, 'tab'); e.toggleAttribute('data-rs-on', e.classList.length > fewest); });
    mark(header.nextElementSibling, 'main');
    if (root.lastElementChild !== header.nextElementSibling) mark(root.lastElementChild, 'footer');
    let side = document.querySelector('.ReactVirtualized__Grid__innerScrollContainer');
    if (!side) return;
    while (side.parentElement && side.parentElement.getBoundingClientRect().width < window.innerWidth * 0.45) side = side.parentElement;
    mark(side, 'sidebar');
    const rest = [...side.parentElement.children].filter((e) => e !== side);
    mark(rest.sort((a, b) => b.offsetWidth - a.offsetWidth)[0], 'content');
  };

  const schedule = () => {
    if (rafPending) return;
    rafPending = true;
    requestAnimationFrame(() => { rafPending = false; if (destroyed) return; tagRegions(); ensureNav(); positionPanel(); positionOnboarding(); });
  };

  const loadLanguageWithRetry = (attempt) => {
    ensureLang().then(() => {
      if (langLoaded) { document.getElementById('rusteam-dice')?.remove(); mountRandomButton(); refreshGameToolsLanguage(); showOnboarding(); checkUpdate(); }
      else if (attempt < 8) setTimeout(() => loadLanguageWithRetry(attempt + 1), 1500);
    });
  };

  const boot = () => {
    if (booted) return;
    booted = true;
    style = h('style', { id: 'rusteam-ui-style' });
    style.textContent = CSS + GAME_CSS;
    (document.head || document.documentElement).append(style);
    observer = new MutationObserver(() => { mountContextEntry(); mountRandomButton(); schedule(); });
    observer.observe(document.documentElement, { childList: true, subtree: true });
    schedule();
    window.addEventListener('resize', positionPanel);
    window.addEventListener('keydown', onKey, true);
    document.addEventListener('click', onNavClick, true);
    startGameTools();
    loadLanguageWithRetry(0);
    pollFinish();
    schedule();
  };

  /* If the document root does not exist yet (new-document script), wait for it. */
  let bootObserver = null;
  if (document.documentElement) {
    boot();
  } else {
    bootObserver = new MutationObserver(() => {
      if (document.documentElement) { bootObserver.disconnect(); bootObserver = null; boot(); }
    });
    bootObserver.observe(document, { childList: true });
  }

  ui.destroy = () => {
    destroyed = true;
    closePanel();
    stopGameTools();
    hideOnboarding();
    hideUpdate();
    clearTimeout(toastTimer);
    hideWhatsNew(false);
    closeDiceMenu();
    if (toast) { toast.remove(); toast = null; }
    if (finishTimer) { clearInterval(finishTimer); finishTimer = null; }
    hideBanner();
    if (bootObserver) { bootObserver.disconnect(); bootObserver = null; }
    if (observer) observer.disconnect();
    window.removeEventListener('resize', positionPanel);
    window.removeEventListener('keydown', onKey, true);
    document.removeEventListener('click', onNavClick, true);
    menuChannel.close();
    if (style) style.remove();
    removeStale();
    document.querySelectorAll('[data-rs]').forEach((e) => e.removeAttribute('data-rs'));
    document.querySelectorAll('[data-rs-whatsnew]').forEach((e) => e.removeAttribute('data-rs-whatsnew'));
    cleanups.forEach((f) => { try { f(); } catch (e) { /* ignore */ } });
    delete window.__rusteamUi;
  };
})()
