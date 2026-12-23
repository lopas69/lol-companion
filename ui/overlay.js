/* LoL Companion — transparent overlay window (timers + champion + enemies). */
(function () {
  'use strict';

  const tauri = window.__TAURI__;
  const invoke = tauri && tauri.core ? tauri.core.invoke : null;
  const listen = tauri && tauri.event ? tauri.event.listen : null;

  const ROLE_SHORT = { top: 'Top', jungle: 'JGL', middle: 'Mid', bottom: 'ADC', utility: 'Sup' };

  const O = {
    status: null,
    sel: null,
    game: null,
    champs: {},
    timers: null,
    timerInterval: null,
  };

  const $ = (id) => document.getElementById(id);
  const esc = (v) => String(v == null ? '' : v).replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));

  function champOf(id) {
    return O.champs[String(id)] || { name: 'Champion ' + id, icon: '' };
  }

  function fmtClock(sec) {
    const s = Math.max(0, Math.floor(sec));
    return Math.floor(s / 60) + ':' + String(s % 60).padStart(2, '0');
  }

  function timerChip(label, at, now) {
    if (at == null) return '';
    const left = Number(at) - now;
    const up = left <= 0;
    return '<span class="ov-chip' + (up ? ' up' : '') + '"><span class="lbl">' + label + '</span><b>' + (up ? 'UP' : fmtClock(left)) + '</b></span>';
  }

  function renderTimers() {
    const box = $('ov-body');
    if (!box || !O.timers) return;
    const now = Number(O.timers.data.game_time || 0) + (Date.now() - O.timers.receivedAt) / 1000;
    const d = O.timers.data;
    const row = $('ov-timers');
    if (!row) return;
    row.innerHTML =
      '<span class="ov-chip clock"><span class="lbl">Game</span><b>' + fmtClock(now) + '</b></span>' +
      timerChip('Dragon', d.dragon_at, now) +
      timerChip('Baron', d.baron_at, now) +
      timerChip('Herald', d.herald_at, now) +
      timerChip('Grubs', d.grubs_at, now);
  }

  function render() {
    const dot = $('ov-dot');
    if (dot) dot.dataset.state = (O.status && O.status.state) || 'disconnected';

    const body = $('ov-body');
    if (!body) return;

    let champId = 0;
    let roleTxt = '';
    let enemies = [];
    let timers = null;

    if (O.game && O.game.me) {
      champId = O.game.me.champion_id;
      roleTxt = ROLE_SHORT[O.game.me.position || ''] || 'In game';
      enemies = O.game.players.filter((p) => !p.is_ally && !p.is_me).map((p) => p.champion_id);
      timers = O.game.timers || null;
    } else if (O.sel && O.sel.champion_id) {
      champId = O.sel.champion_id;
      roleTxt = ROLE_SHORT[O.sel.position || ''] || '';
      enemies = O.sel.enemies || [];
    }

    if (!champId && !timers) {
      body.innerHTML = '<div class="ov-idle">' + esc((O.status && O.status.text) || 'Waiting for champion select…') + '</div>';
      return;
    }

    const champ = champOf(champId);
    let html = '';
    if (champId) {
      html += '<div class="ov-champ">' +
        '<div class="ov-icon">' + (champ.icon ? '<img src="' + esc(champ.icon) + '" alt="">' : '') + '</div>' +
        '<div><div class="ov-name">' + esc(champ.name) + '</div><div class="ov-role">' + esc(roleTxt) + '</div></div>' +
        '</div>';
    }
    if (timers) html += '<div class="ov-timers" id="ov-timers"></div>';
    if (enemies.length) {
      html += '<div class="ov-enemies">' + enemies.slice(0, 5).map((eid) => {
        const c = champOf(eid);
        return '<div class="ov-enemy" title="' + esc(c.name) + '">' + (c.icon ? '<img src="' + esc(c.icon) + '" alt="">' : '') + '</div>';
      }).join('') + '</div>';
    }
    body.innerHTML = html;

    if (timers) {
      O.timers = { data: timers, receivedAt: Date.now() };
      renderTimers();
      if (!O.timerInterval) O.timerInterval = setInterval(renderTimers, 1000);
    } else {
      O.timers = null;
      if (O.timerInterval) { clearInterval(O.timerInterval); O.timerInterval = null; }
    }
  }

  async function init() {
    if (!invoke) {
      $('ov-body').innerHTML = '<div class="ov-idle">Overlay needs the desktop app.</div>';
      return;
    }
    try {
      const settings = await invoke('get_settings');
      const root = $('ov-root');
      if (root && settings && settings.overlay_opacity) {
        root.style.opacity = String(settings.overlay_opacity);
      }
    } catch (e) { /* ignore */ }

    try {
      const boot = await invoke('bootstrap');
      for (const c of boot.champions || []) O.champs[String(c.key)] = c;
    } catch (e) {
      $('ov-body').innerHTML = '<div class="ov-idle">Loading game data…</div>';
    }

    if (listen) {
      try {
        await listen('status', (e) => { O.status = e.payload; render(); });
        await listen('selection', (e) => { O.sel = e.payload; render(); });
        await listen('game', (e) => { O.game = e.payload; render(); });
      } catch (e) { console.error(e); }
    }

    try {
      const snap = await invoke('get_snapshot');
      if (snap) {
        O.status = snap.status || null;
        O.sel = snap.selection || null;
        O.game = snap.game || null;
      }
    } catch (e) { /* ignore */ }
    render();
  }

  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', init);
  else init();
})();
