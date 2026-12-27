(() => {
  /* RuSteam entry inside Steam's top-left "Steam" menu (the "Steam Root Menu" popup window).
     It sits between the backup item and Settings, found by position (Settings is second to last,
     Exit is last) because the labels are translated and the class names change with every build.
     The click is sent to the main window through a same-origin BroadcastChannel.
     Note: this file uses no line comments (double slash); the script must be embeddable on a single line. */
  if (window.__rusteamMenu && window.__rusteamMenu.destroy) window.__rusteamMenu.destroy();
  const ID = 'rusteam-menuitem';
  const chan = new BroadcastChannel('rusteam-ui');
  let sep = null;

  const hide = () => {
    try { window.SteamClient.Window.HideWindow(); } catch (e) { /* the menu closes when it loses focus anyway */ }
  };

  const remove = () => {
    const item = document.getElementById(ID);
    if (item) item.remove();
    if (sep) { sep.remove(); sep = null; }
  };

  const mount = () => {
    if (document.getElementById(ID)) return;
    const items = document.querySelectorAll('#popup_target [role="menuitem"]');
    if (items.length < 3) return;
    const settings = items[items.length - 2];
    const line = settings.previousElementSibling;
    if (!line || line.tagName !== 'HR') return;
    const item = settings.cloneNode(false);
    item.id = ID;
    item.textContent = 'RuSteam';
    item.addEventListener('click', (e) => { e.stopPropagation(); chan.postMessage('toggle'); hide(); });
    sep = line.cloneNode(false);
    settings.before(item, sep);
  };

  /* Steam's menu has no keyboard navigation of its own, so the arrows are handled here for every entry. */
  const style = document.createElement('style');
  style.textContent = '#popup_target [role="menuitem"]:focus { background: #dcdedf !important; color: #171d25 !important; outline: none; }';
  (document.head || document.documentElement).append(style);

  const onKey = (e) => {
    const items = [...document.querySelectorAll('#popup_target [role="menuitem"]')];
    if (!items.length) return;
    const at = items.indexOf(document.activeElement);
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      const next = e.key === 'ArrowDown' ? items[(at + 1) % items.length] : items[at > 0 ? at - 1 : items.length - 1];
      next.setAttribute('tabindex', '-1');
      next.focus();
    } else if ((e.key === 'Enter' || e.key === ' ') && at >= 0) {
      items[at].blur();
      items[at].click();
    } else {
      return;
    }
    e.preventDefault();
  };

  /* The menu window is reused: a highlight left behind would show the next time it opens. */
  const onHide = () => {
    if (document.visibilityState === 'hidden' && document.activeElement) document.activeElement.blur();
  };
  document.addEventListener('keydown', onKey);
  document.addEventListener('visibilitychange', onHide);

  const observer = new MutationObserver(mount);
  observer.observe(document.documentElement, { childList: true, subtree: true });
  mount();

  window.__rusteamMenu = {
    destroy: () => {
      observer.disconnect();
      document.removeEventListener('keydown', onKey);
      document.removeEventListener('visibilitychange', onHide);
      style.remove();
      chan.close();
      remove();
      delete window.__rusteamMenu;
    },
  };
})()
