(() => {
  /* Palette engine: remaps the color values (hex/rgb/rgba) in Steam's stylesheets in HSL space.
     Because the Steam UI writes colors as literal values rather than CSS variables, and class names change with
     every update, the theme is applied by color rather than by class.
     Reversible: revert() restores all values to their originals.
     Note: end-of-line comments (double slash) are not used; the script may be embedded on a single line. */
  if (window.__rusteamPalette) {
    if (window.__rusteamPalette.remapText) return;
    window.__rusteamPalette.revert();
  }

  const COLOR_RE = /#([0-9a-f]{8}|[0-9a-f]{6}|[0-9a-f]{4}|[0-9a-f]{3})(?![0-9a-z])|rgba?\(\s*([\d.]+)\s*[, ]\s*([\d.]+)\s*[, ]\s*([\d.]+)\s*(?:[,/]\s*([\d.]+%?))?\s*\)/gi;
  const clamp01 = (x) => (x < 0 ? 0 : x > 1 ? 1 : x);

  const rgbToHsl = (r, g, b) => {
    r /= 255; g /= 255; b /= 255;
    const max = Math.max(r, g, b); const min = Math.min(r, g, b);
    const l = (max + min) / 2;
    if (max === min) return [0, 0, l];
    const d = max - min;
    const s = l > 0.5 ? d / (2 - max - min) : d / (max + min);
    let h;
    if (max === r) h = (g - b) / d + (g < b ? 6 : 0);
    else if (max === g) h = (b - r) / d + 2;
    else h = (r - g) / d + 4;
    return [h * 60, s, l];
  };

  const hslToRgb = (h, s, l) => {
    h = ((h % 360) + 360) % 360 / 360;
    if (s === 0) { const v = Math.round(l * 255); return [v, v, v]; }
    const q = l < 0.5 ? l * (1 + s) : l + s - l * s;
    const p = 2 * l - q;
    const f = (t) => {
      if (t < 0) t += 1; if (t > 1) t -= 1;
      if (t < 1 / 6) return p + (q - p) * 6 * t;
      if (t < 1 / 2) return q;
      if (t < 2 / 3) return p + (q - p) * (2 / 3 - t) * 6;
      return p;
    };
    return [Math.round(f(h + 1 / 3) * 255), Math.round(f(h) * 255), Math.round(f(h - 1 / 3) * 255)];
  };

  const parseHex = (hex) => {
    let h = hex;
    if (h.length === 3 || h.length === 4) h = h.split('').map((c) => c + c).join('');
    const r = parseInt(h.slice(0, 2), 16); const g = parseInt(h.slice(2, 4), 16); const b = parseInt(h.slice(4, 6), 16);
    const a = h.length === 8 ? parseInt(h.slice(6, 8), 16) / 255 : 1;
    return [r, g, b, a];
  };

  /* Color role: dark, unsaturated surfaces (background/panel) or the Steam-blue accent. Everything else (text, green
     PLAY button, red warnings, etc.) is left as is. */
  const makeTransform = (p) => {
    const surf = p.surface || null;
    const acc = p.accent || null;
    const maxLight = surf && surf.max_light != null ? surf.max_light : 0.42;
    return (r, g, b) => {
      const [h, s, l] = rgbToHsl(r, g, b);
      const bluish = h >= 190 && h <= 260;
      if (surf && l <= maxLight && (s <= 0.18 || (bluish && s <= 0.6))) {
        const h2 = surf.hue != null ? surf.hue : h;
        const s2 = surf.sat != null ? (s < 0.02 && surf.sat === 0 ? 0 : surf.sat) : s;
        const l2 = clamp01(l * (surf.light_scale != null ? surf.light_scale : 1) + (surf.light_offset || 0));
        return hslToRgb(h2, clamp01(s2), l2);
      }
      if (acc && s >= 0.5 && h >= 195 && h <= 225 && l > 0.2 && l < 0.8) {
        const h2 = acc.hue != null ? acc.hue : h;
        const s2 = acc.sat != null ? acc.sat : s;
        const l2 = clamp01(l * (acc.light_scale != null ? acc.light_scale : 1));
        return hslToRgb(h2, clamp01(s2), l2);
      }
      return null;
    };
  };

  const state = {
    transform: null,
    changes: [],
    seen: new WeakSet(),
    timer: null,
  };

  const remapValue = (value) => value.replace(COLOR_RE, (match, hex, r, g, b, a) => {
    let rgba;
    if (hex) rgba = parseHex(hex);
    else {
      let alpha = 1;
      if (a != null) alpha = a.endsWith('%') ? parseFloat(a) / 100 : parseFloat(a);
      rgba = [parseFloat(r), parseFloat(g), parseFloat(b), alpha];
    }
    const out = state.transform(rgba[0], rgba[1], rgba[2]);
    if (!out) return match;
    return rgba[3] >= 1 ? 'rgb(' + out[0] + ', ' + out[1] + ', ' + out[2] + ')'
      : 'rgba(' + out[0] + ', ' + out[1] + ', ' + out[2] + ', ' + rgba[3] + ')';
  });

  const processStyle = (rule, log) => {
    const style = rule.style;
    if (!style) return;
    for (let i = 0; i < style.length; i++) {
      const name = style[i];
      const value = style.getPropertyValue(name);
      if (!value || (value.indexOf('#') < 0 && value.indexOf('rgb') < 0)) continue;
      COLOR_RE.lastIndex = 0;
      const next = remapValue(value);
      if (next !== value) {
        const priority = style.getPropertyPriority(name);
        log.push([rule, name, value, priority]);
        style.setProperty(name, next, priority);
      }
    }
  };

  const processRules = (rules, log) => {
    if (!rules) return;
    for (const rule of rules) {
      if (rule.style) processStyle(rule, log);
      if (rule.cssRules) processRules(rule.cssRules, log);
    }
  };

  /* Remaps a stylesheet given as text and returns the new text, or null when it must be left alone. Used for
     sheets this page may not read (other origin): the injector reads and writes their text through the CSS domain
     of the debugger. The browser parses the text, so selectors that look like colors are never touched. */
  const remapText = (text) => {
    if (!state.transform || text.indexOf('@import') >= 0) return null;
    const sheet = new CSSStyleSheet();
    sheet.replaceSync(text);
    processRules(sheet.cssRules, []);
    return Array.from(sheet.cssRules, (r) => r.cssText).join('\n');
  };

  const processSheets = () => {
    if (!state.transform) return;
    const sheets = [...document.styleSheets, ...(document.adoptedStyleSheets || [])];
    for (const sheet of sheets) {
      if (state.seen.has(sheet)) continue;
      let rules = null;
      try { rules = sheet.cssRules; } catch (e) { state.seen.add(sheet); continue; }
      if (!rules || (rules.length === 0 && sheet.ownerNode && sheet.ownerNode.tagName === 'LINK')) continue;
      state.seen.add(sheet);
      processRules(rules, state.changes);
    }
  };

  /* Cheap polling for new stylesheets: scans only when the sheet count changes (no DOM observer, CPU-friendly). */
  let lastCount = -1;
  const check = () => {
    const count = document.styleSheets.length + (document.adoptedStyleSheets ? document.adoptedStyleSheets.length : 0);
    if (count !== lastCount) { lastCount = count; processSheets(); }
  };
  const onLoad = () => { lastCount = -1; check(); };

  const revert = () => {
    if (state.timer) { clearInterval(state.timer); state.timer = null; }
    document.removeEventListener('load', onLoad, true);
    for (let i = state.changes.length - 1; i >= 0; i--) {
      const [rule, name, value, priority] = state.changes[i];
      try { rule.style.setProperty(name, value, priority); } catch (e) { /* the rule may have been removed */ }
    }
    state.changes = [];
    state.seen = new WeakSet();
    state.transform = null;
    lastCount = -1;
  };

  const apply = (palette) => {
    revert();
    if (!palette) return;
    state.transform = makeTransform(palette);
    check();
    state.timer = setInterval(check, 1500);
    document.addEventListener('load', onLoad, true);
  };

  window.__rusteamPalette = { apply, revert, remapText, stats: () => ({ changes: state.changes.length }) };
})()