/* LoL Companion — frontend controller (vanilla JS, no bundler).
   Talks to the Rust backend through window.__TAURI__ (withGlobalTauri: true). */
(function () {
  'use strict';

  const $ = (id) => document.getElementById(id);
  const hasTauri = !!(window.__TAURI__ && window.__TAURI__.core && window.__TAURI__.core.invoke);
  const invoke = hasTauri ? window.__TAURI__.core.invoke : null;
  const listen = hasTauri && window.__TAURI__.event ? window.__TAURI__.event.listen : null;

  // ------------------------------------------------------------------ consts
  const ROLE_LABELS = { top: 'Top', jungle: 'Jungle', middle: 'Mid', bottom: 'Bottom (ADC)', utility: 'Support' };
  const ROLE_SHORT = { top: 'Top', jungle: 'JGL', middle: 'Mid', bottom: 'ADC', utility: 'Sup' };
  const QUEUE_NAMES = {
    400: 'Normal Draft', 420: 'Ranked Solo/Duo', 430: 'Normal Blind', 440: 'Ranked Flex',
    450: 'ARAM', 490: 'Quickplay', 700: 'Clash', 720: 'ARAM Mayhem', 900: 'URF',
    1700: 'Arena', 1900: 'URF', 2400: 'ARAM: Mayhem', 65: 'ARAM', 67: 'ARAM Co-op', 100: 'Butcher\'s Bridge',
  };
  const MODE_LABELS = { rift: '5v5 · Ranked / Classic', aram: 'ARAM', aram_mayhem: 'ARAM: Mayhem' };
  const PAGE_TITLES = { build: 'Build', matchups: 'Matchups', live: 'Live Game', matches: 'Match History', champions: 'Champions', profile: 'Profile', postgame: 'Post-Game', settings: 'Settings' };
  const PAGE_SUBS = {
    build: 'Runes, items and skill order for your champion',
    matchups: 'Who counters you and who pairs well with you',
    live: 'Everyone in your current match',
    matches: 'Your latest games from the League client',
    champions: 'All champions, abilities, stats and recommended builds',
    profile: 'Search any player by Riot ID',
    postgame: 'Match result, KDA, CS, damage, vision and suggestions',
    settings: 'Riot API key, region and overlay options',
  };
  const DEBOUNCE_MS = 700;

  // ------------------------------------------------------------------ state
  const S = {
    ready: false,
    page: 'build',
    connected: false,
    latestSel: null,
    latestGame: null,
    inGame: false,
    gameKey: null,
    shownKey: null,
    enemyKey: '',
    token: 0,
    debounce: null,
    build: null,
    activeSel: null,
    champ: null,
    matchup: null,
    mode: 'rift',
    autoImport: true,
    importing: false,
    lastAutoImportKey: null,
    allBuildsText: null,
    modal: null,
    gameTimers: null,
    timerInterval: null,
    variantIdx: 0,
  };

  // ------------------------------------------------------------ static data
  const B = {
    ready: false,
    patch: '',
    champs: {},
    items: {},
    spells: {},
    runes: {},
    styles: {},
    shards: {},
    itemIconTpl: '',
    splashTpl: '',
  };

  function applyBootstrap(boot) {
    B.ready = true;
    B.patch = boot.patch || '';
    B.itemIconTpl = boot.item_icon_tpl || '';
    B.splashTpl = boot.splash_tpl || '';
    B.items = boot.items || {};
    B.spells = boot.spells || {};
    B.runes = boot.runes || {};
    B.styles = boot.styles || {};
    B.shards = boot.shards || {};
    B.champsList = boot.champions || [];
    for (const c of boot.champions || []) B.champs[String(c.key)] = c;
  }

  function champOf(id) {
    return B.champs[String(id)] || { key: Number(id), id: '', name: 'Champion ' + id, icon: '', splash: '' };
  }

  const itemIcon = (id) => (B.ready && id ? B.itemIconTpl.replace('{id}', String(id)) : '');
  const itemName = (id) => B.items[String(id)] || ('Item ' + id);

  function spellName(id) { const s = B.spells[String(id)]; return s ? s.name : 'Spell ' + id; }
  function spellIcon(id) { const s = B.spells[String(id)]; return s ? s.icon : ''; }
  function runeName(id) { const r = B.runes[String(id)]; return r ? r.name : 'Rune ' + id; }
  function runeIcon(id) { const r = B.runes[String(id)]; return r && r.icon ? r.icon : ''; }
  function styleName(id) { const s = B.styles[String(id)]; return s ? s.name : '?'; }
  function styleIcon(id) { const s = B.styles[String(id)]; return s && s.icon ? s.icon : ''; }
  function shardName(build, id) {
    return (build.shard_names && build.shard_names[String(id)]) || B.shards[String(id)] || ('Shard ' + id);
  }
  function shardIcon(build, id) {
    return (build.shard_images && build.shard_images[String(id)]) || '';
  }

  // --------------------------------------------------------------- helpers
  function esc(v) {
    return String(v == null ? '' : v).replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
  }

  function fmtInt(n) { return Number(n || 0).toLocaleString('en-US'); }
  function fmtPct(v, digits) { return (v == null || v === '' || isNaN(Number(v))) ? '—' : Number(v).toFixed(digits == null ? 1 : digits) + '%'; }
  function shortGames(g) {
    const n = Number(g || 0);
    if (n >= 1000000) return (n / 1000000).toFixed(1) + 'M';
    if (n >= 1000) return (n / 1000).toFixed(1) + 'k';
    return String(n);
  }

  function statLine(pick, win, games) {
    const parts = [];
    if (pick != null) parts.push(Number(pick).toFixed(1) + '% pick');
    if (games) parts.push(fmtInt(games) + ' games');
    if (win != null) parts.push(Number(win).toFixed(1) + '% WR');
    return parts.join('  ·  ');
  }

  function optStats(opt) {
    const parts = [];
    if (opt.pick_rate) parts.push(Number(opt.pick_rate).toFixed(1) + '% pick');
    if (opt.win_rate != null) parts.push(Number(opt.win_rate).toFixed(1) + '% WR');
    if (opt.games) parts.push(fmtInt(opt.games) + ' games');
    return parts.join('  ·  ');
  }

  function optLine(opts) {
    if (!opts || !opts.length) return '';
    const o = opts[0];
    return statLine(o.pick_rate || null, o.win_rate, o.games);
  }

  function modeLabel(mode) { return MODE_LABELS[mode] || mode || '5v5 · Ranked / Classic'; }

  function buildKey(build) {
    return [build.mode || 'rift', build.champion_id, build.role || ''].join('|');
  }

  function findChampByName(name) {
    const n = String(name || '').toLowerCase();
    for (const k in B.champs) {
      if (B.champs[k].name.toLowerCase() === n || B.champs[k].id.toLowerCase() === n) return B.champs[k];
    }
    return null;
  }

  // ------------------------------------------------------------ tile markup
  function imgHtml(url) {
    return url
      ? '<img src="' + esc(url) + '" alt="" loading="lazy" onerror="this.parentElement.classList.add(\'broken\');this.remove()">'
      : '';
  }

  function tile(img, name, size, opts) {
    size = size || 44;
    opts = opts || {};
    const cls = 'tile' + (opts.cls ? ' ' + opts.cls : '');
    return '<div class="' + cls + '" style="--size:' + size + 'px" title="' + esc(name) + '">' +
      '<div class="tile-img' + (img ? '' : ' broken') + '">' + imgHtml(img) + '</div>' +
      (opts.noName ? '' : '<div class="tile-name">' + esc(name) + '</div>') +
      (opts.sub ? '<div class="tile-sub">' + esc(opts.sub) + '</div>' : '') +
      '</div>';
  }

  function miniTile(img) {
    return '<div class="mini-tile' + (img ? '' : ' broken') + '">' + imgHtml(img) + '</div>';
  }

  function card(title, hint, body, opts) {
    opts = opts || {};
    return '<section class="card' + (opts.cls ? ' ' + opts.cls : '') + '">' +
      '<div class="card-head"><h3>' + esc(title) + '</h3>' +
      (hint ? '<span class="card-hint">' + esc(hint) + '</span>' : '') + '</div>' +
      '<div class="card-body">' + body + '</div></section>';
  }

  // -------------------------------------------------- full build computation
  function computeFullItems(build, variantIdx) {
    const out = [];
    const add = (ids) => {
      for (const raw of ids || []) {
        const id = Number(raw);
        if (id > 0 && out.indexOf(id) === -1 && out.length < 6) out.push(id);
      }
    };
    const variants = build.core_builds && build.core_builds.length ? build.core_builds : null;
    const vi = variants && variantIdx >= 0 && variantIdx < variants.length ? variantIdx : 0;
    const coreOpts = variants ? variants[vi].item_ids : (build.core_items || []);
    const bootOpts = build.boots_options && build.boots_options.length ? build.boots_options[0].item_ids : (build.boots || []);
    add(bootOpts);
    add(coreOpts);
    for (const bag of [build.fourth_items, build.fifth_items, build.sixth_items]) {
      for (const opt of bag || []) {
        const before = out.length;
        add(opt.item_ids || []);
        if (out.length > before) break;
      }
    }
    // ARAM: Mayhem pages have no 4th/5th/6th item tables — top the build up
    // to 6 slots from the remaining core-build variants (skipping starters).
    if (out.length < 6) {
      const starters = new Set((build.starting_items || []).map(Number));
      for (const opt of variants || []) {
        for (const raw of opt.item_ids || []) {
          const id = Number(raw);
          if (!starters.has(id) && id > 0 && out.indexOf(id) === -1 && out.length < 6) out.push(id);
        }
        if (out.length >= 6) break;
      }
    }
    return out;
  }

  // Up to 3 selectable build choices: the most popular core first, then
  // variants with a different primary style (AP / AD / Bruiser / Tank ...).
  function variantChoices(build) {
    const variants = (build.core_builds || []).filter((v) => v && v.item_ids && v.item_ids.length);
    if (variants.length < 2) return [];
    const choices = [{ idx: 0, label: 'Popular' }];
    const seen = new Set();
    const firstTags = variants[0].tags || [];
    if (firstTags.length) seen.add(firstTags[0]);
    for (let i = 1; i < variants.length && choices.length < 3; i++) {
      const t = variants[i].tags || [];
      const primary = t.length ? t[0] : '';
      if (primary && seen.has(primary)) continue;
      if (primary) seen.add(primary);
      choices.push({ idx: i, label: '' });
    }
    // Still offer up to 3 choices even when every variant shares one style.
    for (let i = 1; i < variants.length && choices.length < 3; i++) {
      if (!choices.some((c) => c.idx === i)) choices.push({ idx: i, label: '' });
    }
    const usedLabels = new Set();
    return choices.map((c) => {
      const tags = variants[c.idx].tags || [];
      const tagLabel = tags.join(' · ');
      let label = c.label ? c.label + (tagLabel ? ' · ' + tagLabel : '') : (tagLabel || 'Build ' + (c.idx + 1));
      if (usedLabels.has(label)) label = label + ' ' + (c.idx + 1);
      usedLabels.add(label);
      return { idx: c.idx, label: label };
    });
  }

  function tagsHtml(tags) {
    if (!tags || !tags.length) return '';
    return tags.map((t) =>
      '<span class="btag btag-' + esc(t.toLowerCase().replace(/[^a-z]/g, '')) + '">' + esc(t) + '</span>').join('');
  }

  // --------------------------------------------------- detailed build blocks
  function optionRows(options, size, max) {
    const opts = (options || []).filter((o) => o && o.item_ids && o.item_ids.length).slice(0, max);
    if (!opts.length) return '<div class="muted pad">—</div>';
    return opts.map((opt) => {
      const tiles = opt.item_ids.slice(0, 4).map((id) => tile(itemIcon(id), itemName(id), size)).join('');
      return '<div class="opt-row"><div class="tile-row">' + tiles + '</div><div class="opt-stats">' + esc(optStats(opt)) + '</div></div>';
    }).join('');
  }

  function depthRow(title, options) {
    const opts = (options || []).filter((o) => o && o.item_ids && o.item_ids.length).slice(0, 5);
    if (!opts.length) return '';
    const tiles = opts.map((opt) => {
      const id = opt.item_ids[0];
      let sub = '';
      if (opt.pick_rate || opt.games) {
        sub = opt.games ? Math.round(Number(opt.pick_rate || 0)) + '% · ' + shortGames(opt.games) : Number(opt.pick_rate).toFixed(1) + '%';
      }
      return tile(itemIcon(id), itemName(id), 38, { sub: sub });
    }).join('');
    return '<div class="depth-row"><div class="depth-label">' + esc(title) + '</div><div class="tile-row">' + tiles + '</div></div>';
  }

  function runeDetails(build) {
    const ids = build.perk_ids || [];
    if (!ids.length) {
      return '<div class="muted pad">No rune data for this mode' +
        (build.mode === 'aram_mayhem' ? ' — ARAM: Mayhem builds use augments (shown above when available).' : '.') + '</div>';
    }
    const styleHead = (id) =>
      '<div class="style-head"><div class="tile-img">' + imgHtml(styleIcon(id)) + '</div><span>' + esc(styleName(id)) + '</span></div>';

    let html = '';
    html += '<div class="rune-row">' + styleHead(build.primary_style) +
      '<div class="tile-row">' + ids.slice(0, 4).map((pid, i) => tile(runeIcon(pid), runeName(pid), i === 0 ? 44 : 32, i === 0 ? { cls: 'keystone' } : {})).join('') + '</div></div>';
    html += '<div class="rune-row">' + styleHead(build.sub_style) +
      '<div class="tile-row">' + ids.slice(4, 6).map((pid) => tile(runeIcon(pid), runeName(pid), 30)).join('') + '</div></div>';
    html += '<div class="shard-row"><div class="mini-label">Stat shards</div><div class="tile-row">' +
      ids.slice(6, 9).map((sid) => tile(shardIcon(build, sid), shardName(build, sid), 22, { cls: 'wide' })).join('') + '</div></div>';
    return html;
  }

  function skillDetails(build) {
    const pri = (build.skill_priority || []).join('  ›  ') || 'n/a';
    let html = '<div class="skill-priority"><span class="mini-label">Priority</span><span class="skill-pri">' + esc(pri) + '</span></div>';
    if (build.skill_order && build.skill_order.length) {
      html += '<div class="skill-chips">' + build.skill_order.slice(0, 18).map((s, i) =>
        '<div class="skill-chip' + (s === 'R' ? ' r' : '') + '"><b>' + esc(s) + '</b><span>' + (i + 1) + '</span></div>').join('') + '</div>';
    }
    return html;
  }

  function renderBuildDetails(build, interactive) {
    let html = '';
    const choices = interactive ? variantChoices(build) : [];
    if (S.variantIdx < 0 || (build.core_builds || []).every((v, i) => i !== S.variantIdx)) S.variantIdx = 0;
    const final = computeFullItems(build, interactive ? S.variantIdx : 0);
    const finalItems = final.length ? final : (build.core_items || []);

    if (finalItems.length) {
      let body = '';
      if (choices.length > 1) {
        body += '<div class="variant-pills">' + choices.map((c) =>
          '<button type="button" class="vpill' + (c.idx === S.variantIdx ? ' active' : '') + '" data-action="build-variant" data-idx="' + c.idx + '">' + esc(c.label) + '</button>').join('') + '</div>';
      }
      body += '<div class="tile-row">' + finalItems.map((id) => tile(itemIcon(id), itemName(id), 48)).join('') + '</div>';
      html += card('Final Build', finalItems.length + ' items · boots + core + situational', body,
        { cls: 'card-accent' });
    }

    if (build.augments && build.augments.length) {
      html += card('Augments', 'ARAM: Mayhem',
        '<div class="augment-row">' + build.augments.map((a) =>
          '<div class="augment" title="' + esc(a.name) + '"><div class="augment-img' + (a.image_url ? '' : ' broken') + '">' + imgHtml(a.image_url) + '</div><span>' + esc(a.name) + '</span></div>').join('') + '</div>');
    }

    const coreOpts = build.core_builds && build.core_builds.length ? build.core_builds
      : (build.core_items && build.core_items.length ? [{ item_ids: build.core_items }] : []);
    if (coreOpts.length) html += card('Core Build Variants', 'most popular first', optionRows(coreOpts, 40, 5));

    const starterOpts = build.starter_options && build.starter_options.length ? build.starter_options
      : (build.starting_items && build.starting_items.length ? [{ item_ids: build.starting_items }] : []);
    if (starterOpts.length) html += card('Starting Items', '', optionRows(starterOpts, 38, 3));

    const bootsOpts = build.boots_options && build.boots_options.length ? build.boots_options
      : (build.boots && build.boots.length ? [{ item_ids: build.boots }] : []);
    if (bootsOpts.length) html += card('Boots', '', optionRows(bootsOpts, 38, 3));

    if ((build.fourth_items && build.fourth_items.length) || (build.fifth_items && build.fifth_items.length) ||
        (build.sixth_items && build.sixth_items.length)) {
      html += card('Situational Items', 'pick rate by slot',
        depthRow('4th', build.fourth_items) + depthRow('5th', build.fifth_items) + depthRow('6th', build.sixth_items));
    }

    if (build.spell_ids && build.spell_ids.length) {
      html += card('Summoner Spells', statLine(build.spell_pick_rate, build.spell_win_rate, build.spell_games),
        '<div class="tile-row">' + build.spell_ids.map((id) => tile(spellIcon(id), spellName(id), 44)).join('') + '</div>');
    }

    html += card('Runes', statLine(build.rune_pick_rate, build.rune_win_rate, build.rune_games), runeDetails(build));
    html += card('Skill Order', statLine(build.skill_pick_rate, build.skill_win_rate, build.skill_games), skillDetails(build));
    return html;
  }

  // ------------------------------------------------------------- hero / cards
  function setHeroSplash(url) {
    const splash = $('hero-splash');
    splash.style.backgroundImage = url ? 'url("' + url + '")' : '';
    $('hero').classList.toggle('has-splash', !!url);
  }

  function showHeroChampion(champ, roleText) {
    $('champ-name').textContent = champ.name;
    $('champ-role').textContent = roleText;
    const icon = $('hero-icon');
    if (champ.icon) {
      icon.className = 'hero-icon';
      icon.innerHTML = '<img src="' + esc(champ.icon) + '" alt="" onerror="this.parentElement.classList.add(\'broken\');this.parentElement.textContent=\'?\'">';
    } else {
      icon.className = 'hero-icon broken';
      icon.textContent = '?';
    }
    setHeroSplash(champ.splash || '');
  }

  function setStats(stats) {
    $('stat-wr').textContent = stats && stats.wr != null ? stats.wr : '—';
    $('stat-pk').textContent = stats && stats.pk != null ? stats.pk : '—';
    $('stat-bn').textContent = stats && stats.bn != null ? stats.bn : '—';
  }

  function updateQueuePill(sel) {
    const pill = $('queue-pill');
    if (!sel) { pill.classList.add('hidden'); return; }
    const mode = sel.mode || 'rift';
    const qn = sel.queue_id ? QUEUE_NAMES[sel.queue_id] : null;
    let text = '';
    if (qn) text = qn;
    else if (mode !== 'rift') text = modeLabel(mode);
    if (!text) { pill.classList.add('hidden'); return; }
    pill.textContent = text;
    pill.classList.remove('hidden');
  }

  function fillSummary(build) {
    const hint = (id, text) => { const e = $(id); if (e) e.textContent = text || ''; };
    hint('hint-spells', statLine(build.spell_pick_rate, build.spell_win_rate, build.spell_games));
    hint('hint-runes', statLine(build.rune_pick_rate, build.rune_win_rate, build.rune_games));
    hint('hint-core', optLine(build.core_builds));
    hint('hint-start', optLine(build.starter_options));
    hint('hint-boots', optLine(build.boots_options));
    hint('hint-skill', statLine(build.skill_pick_rate, build.skill_win_rate, build.skill_games));

    $('sum-spells').innerHTML = (build.spell_ids || []).length
      ? build.spell_ids.map((id) => tile(spellIcon(id), spellName(id), 44)).join('')
      : '<span class="muted">—</span>';
    $('sum-runes').innerHTML = runeDetails(build).replace(/tile-name/g, 'tile-name').replace('<div class="card-head">', '');
    $('sum-core').innerHTML = (build.core_items || []).length
      ? build.core_items.map((id) => tile(itemIcon(id), itemName(id), 48)).join('')
      : '<span class="muted">—</span>';
    $('sum-start').innerHTML = (build.starting_items || []).length
      ? build.starting_items.map((id) => tile(itemIcon(id), itemName(id), 40)).join('')
      : '<span class="muted">—</span>';
    $('sum-boots').innerHTML = (build.boots || []).length
      ? build.boots.map((id) => tile(itemIcon(id), itemName(id), 40)).join('')
      : '<span class="muted">—</span>';
    $('sum-skills').innerHTML = skillSummary(build);
  }

  function runeSummary(build) {
    const ids = build.perk_ids || [];
    if (!ids.length) {
      return '<div class="muted pad">No rune data for this mode' +
        (build.mode === 'aram_mayhem' ? ' — augments are shown in the full build above.' : '.') + '</div>';
    }
    const styleHead = (id) =>
      '<div class="style-head"><div class="tile-img">' + imgHtml(styleIcon(id)) + '</div><span>' + esc(styleName(id)) + '</span></div>';
    let html = '';
    html += '<div class="rune-row">' + styleHead(build.primary_style) + '<div class="tile-row">' +
      ids.slice(0, 4).map((pid, i) => tile(runeIcon(pid), runeName(pid), i === 0 ? 38 : 30)).join('') + '</div></div>';
    html += '<div class="rune-row">' + styleHead(build.sub_style) + '<div class="tile-row">' +
      ids.slice(4, 6).map((pid) => tile(runeIcon(pid), runeName(pid), 28)).join('') + '</div></div>';
    html += '<div class="shard-row"><div class="mini-label">Stat shards</div><div class="tile-row">' +
      ids.slice(6, 9).map((sid) => tile(shardIcon(build, sid), shardName(build, sid), 22, { cls: 'wide' })).join('') + '</div></div>';
    return html;
  }

  function skillSummary(build) {
    const pri = (build.skill_priority || []).join('  ›  ') || '—';
    let html = '<div class="skill-pri">' + esc(pri) + '</div>';
    if (build.skill_order && build.skill_order.length) {
      html += '<div class="skill-levels"><b>Levels 1–9:</b> ' + esc(build.skill_order.slice(0, 9).join('  ')) + '</div>';
    }
    return html;
  }

  function fillEnemies(sel) {
    const enemies = (sel && sel.enemies) || [];
    const row = $('enemy-row');
    if (!enemies.length) {
      row.innerHTML = '<div class="muted">Enemy champions appear here once they lock in.</div>';
      return;
    }
    const counterMap = {};
    if (S.matchup && S.matchup.counters) {
      for (const c of S.matchup.counters) counterMap[c.champion_id] = c.win_rate;
    }
    row.innerHTML = enemies.slice(0, 5).map((eid) => {
      const champ = champOf(eid);
      const wr = counterMap[eid];
      const sc = scoutOf(sel, eid, false);
      const scLine = sc ? [sc.name, sc.rank].filter(Boolean).join(' · ') : '';
      return '<div class="enemy-tile">' +
        '<div class="tile-img' + (champ.icon ? '' : ' broken') + '" style="--size:42px">' + imgHtml(champ.icon) + '</div>' +
        '<div class="enemy-name">' + esc(champ.name) + '</div>' +
        (scLine ? '<div class="enemy-rank">' + esc(scLine) + '</div>' : '') +
        '<div class="enemy-wr ' + (wr != null ? 'loss' : 'muted') + '">' + (wr != null ? Math.round(wr) + '% WR vs you' : 'vs') + '</div>' +
        '<button class="btn primary tiny" type="button" data-action="matchup-build" data-champ="' + eid + '">Build vs</button>' +
        '</div>';
    }).join('');
  }

  function scoutOf(sel, championId, wantAlly) {
    const list = (sel && sel.scout) || [];
    for (const s of list) {
      if (!!s.is_ally === wantAlly && Number(s.champion_id) === Number(championId)) return s;
    }
    return null;
  }

  function scoutLine(s) {
    if (!s) return '';
    const parts = [];
    if (s.rank) parts.push(s.rank);
    if (s.win_rate != null) parts.push(Number(s.win_rate).toFixed(0) + '% WR');
    else if (s.games) parts.push(fmtInt(s.games) + ' games');
    return parts.join('  ·  ');
  }

  function scoutTile(s) {
    const champ = s.champion_id ? champOf(s.champion_id) : null;
    const icon = champ ? champ.icon : '';
    const cname = champ ? champ.name : '';
    const role = ROLE_SHORT[s.position || ''] || '';
    const tag = s.is_me ? 'YOU' : (s.is_ally ? 'ALLY' : 'ENEMY');
    const name = s.name || cname || '—';
    const line = scoutLine(s);
    const sub = [cname && cname !== name ? cname : '', role].filter(Boolean).join(' · ') || 'No champion yet';
    return '<div class="scout-tile ' + (s.is_me ? 'you' : (s.is_ally ? 'ally' : 'enemy')) + '">' +
      '<div class="tile-img' + (icon ? '' : ' broken') + '" style="--size:36px">' + imgHtml(icon) + '</div>' +
      '<div class="scout-info">' +
        '<div class="scout-name">' + esc(name) + ' <span class="scout-tag ' + (s.is_ally ? 'ally' : 'enemy') + '">' + tag + '</span></div>' +
        '<div class="scout-sub">' + esc(sub) + '</div>' +
        (line ? '<div class="scout-sub">' + esc(line) + '</div>' : '') +
      '</div>' +
      '</div>';
  }

  function fillScout(sel) {
    const box = $('scout-grid');
    if (!box) return;
    const list = (sel && sel.scout) || [];
    if (!list.length) {
      box.innerHTML = '<div class="muted">Players appear here in champion select.</div>';
      return;
    }
    const allies = list.filter((s) => s.is_ally).slice(0, 5);
    const enemies = list.filter((s) => !s.is_ally).slice(0, 5);
    box.innerHTML = allies.map(scoutTile).join('') + enemies.map(scoutTile).join('');
  }

  function fillMatchups() {
    const hint = $('matchup-hint');
    const counters = (S.matchup && S.matchup.counters ? S.matchup.counters : []).slice(0, 8);
    const synergy = (S.matchup && S.matchup.synergy ? S.matchup.synergy : []).slice(0, 8);
    if (S.champ && (counters.length || synergy.length)) hint.textContent = 'Counters and synergy for ' + S.champ.name;
    else if (S.mode !== 'rift') hint.textContent = 'Matchups are based on 5v5 ranked data and are not available for this game mode.';
    else hint.textContent = 'No matchup data yet — hover a champion in champion select.';

    const tileHtml = (e, kind) => {
      const icon = e.image_url || (champOf(e.champion_id).icon || '');
      const stats = (e.win_rate != null ? Number(e.win_rate).toFixed(1) + '% WR' : '—') +
        (e.games ? '  ·  ' + fmtInt(e.games) + ' games' : '');
      const btn = kind === 'counters'
        ? '<button class="btn primary tiny" type="button" data-action="matchup-build" data-champ="' + e.champion_id + '">Build vs</button>'
        : '<button class="btn ghost tiny" type="button" data-action="ally-build" data-champ="' + e.champion_id + '">Ally build</button>';
      return '<div class="matchup-tile">' +
        '<div class="tile-img' + (icon ? '' : ' broken') + '" style="--size:44px">' + imgHtml(icon) + '</div>' +
        '<div class="matchup-info"><div class="matchup-name">' + esc(e.name) + '</div><div class="matchup-stats">' + esc(stats) + '</div></div>' +
        btn + '</div>';
    };

    $('counters-box').innerHTML = counters.length ? counters.map((e) => tileHtml(e, 'counters')).join('') : '<div class="muted pad">No counter data.</div>';
    $('synergy-box').innerHTML = synergy.length ? synergy.map((e) => tileHtml(e, 'synergy')).join('') : '<div class="muted pad">No synergy data.</div>';
  }

  function clearSummary(message) {
    ['hint-spells', 'hint-runes', 'hint-core', 'hint-start', 'hint-boots', 'hint-skill'].forEach((id) => { $(id).textContent = ''; });
    ['sum-spells', 'sum-runes', 'sum-core', 'sum-start', 'sum-boots', 'sum-skills'].forEach((id) => { $(id).innerHTML = '<span class="muted">—</span>'; });
    $('full-inline').innerHTML = '<div class="inline-hint">' + esc(message || 'Loading full build…') + '</div>';
    const badge = $('mode-badge');
    badge.classList.add('hidden');
    badge.textContent = '';
    const tagsEl = $('build-tags');
    if (tagsEl) tagsEl.innerHTML = '';
    S.variantIdx = 0;
  }

  function resetChampionView() {
    S.build = null;
    S.matchup = null;
    S.activeSel = null;
    S.champ = null;
    S.mode = 'rift';
    $('champ-name').textContent = 'No champion selected';
    $('champ-role').textContent = 'Enter champion select and hover a champion';
    const icon = $('hero-icon');
    icon.className = 'hero-icon broken';
    icon.textContent = '?';
    setHeroSplash('');
    setStats(null);
    $('mode-badge').classList.add('hidden');
    $('queue-pill').classList.add('hidden');
    clearSummary('Full build loads automatically once a champion is selected.');
    $('enemy-row').innerHTML = '<div class="muted">Enemy champions appear here once they lock in.</div>';
    fillScout(null);
    fillMatchups();
  }

  // --------------------------------------------------------------- champions
  function renderChampions() {
    const grid = $('champ-grid');
    if (!grid) return;
    if (!B.ready) { grid.innerHTML = '<div class="muted pad">Loading champions…</div>'; return; }
    const q = ($('champ-search').value || '').trim().toLowerCase();
    const list = (B.champsList || []).filter((c) => !q || c.name.toLowerCase().includes(q) || c.id.toLowerCase().includes(q));
    if (!list.length) { grid.innerHTML = '<div class="muted pad">No champions match your search.</div>'; return; }
    grid.innerHTML = list.map((c) =>
      '<button class="champ-card" type="button" data-action="open-champ" data-champ="' + c.key + '">' +
        '<div class="tile-img champ-card-img' + (c.icon ? '' : ' broken') + '">' + imgHtml(c.icon) + '</div>' +
        '<span class="champ-card-name">' + esc(c.name) + '</span>' +
      '</button>').join('');
  }

  function renderChampionDetails(champ, d) {
    if (!d) return '';
    const ab = (a, kind) => '<div class="ability">' +
      '<div class="ability-icon' + (a.icon ? '' : ' broken') + '">' + (a.icon ? '<img src="' + esc(a.icon) + '" alt="">' : '') + '</div>' +
      '<div class="ability-info">' +
        '<div class="ability-name">' + esc(a.name) + (kind ? ' <span class="ability-kind">' + esc(kind) + '</span>' : '') + '</div>' +
        '<div class="ability-desc">' + esc(a.description) + '</div>' +
        '<div class="ability-meta">' + [
          a.cooldown ? 'Cooldown ' + a.cooldown + 's' : '',
          a.cost && a.cost !== '0' ? 'Cost ' + a.cost : '',
          a.max_rank ? 'Max rank ' + a.max_rank : '',
        ].filter(Boolean).map(esc).join('  ·  ') + '</div>' +
      '</div></div>';
    const st = d.stats || {};
    const stat = (label, value, sub) => '<div class="pg-stat"><span class="stat-label">' + esc(label) + '</span><b>' + esc(value) + '</b>' +
      (sub ? '<span class="pg-sub">' + esc(sub) + '</span>' : '') + '</div>';
    const num = (v) => (v == null ? '—' : (Math.round(Number(v) * 100) / 100).toString());
    let html = '<div class="champ-hero">' +
      '<div class="hero-icon">' + (d.icon ? '<img src="' + esc(d.icon) + '" alt="">' : '?') + '</div>' +
      '<div><div class="champ-title">' + esc(d.title || champ.name) + '</div>' +
      '<div class="champ-tags">' + (d.tags || []).map((t) => '<span class="pill">' + esc(t) + '</span>').join('') + '</div></div></div>';
    html += card('Abilities', '', ab(d.passive, 'Passive') + (d.spells || []).map((s) => ab(s, '')).join(''));
    html += card('Base Stats', 'level 1 / per level', '<div class="pg-grid">' +
      stat('Health', num(st.hp), '+' + num(st.hp_per_level) + ' / lvl') +
      stat('Mana', num(st.mp), '+' + num(st.mp_per_level) + ' / lvl') +
      stat('Armor', num(st.armor), '+' + num(st.armor_per_level) + ' / lvl') +
      stat('Magic Resist', num(st.mr), '+' + num(st.mr_per_level) + ' / lvl') +
      stat('Attack Damage', num(st.attack_damage), '+' + num(st.attack_damage_per_level) + ' / lvl') +
      stat('Attack Speed', num(st.attack_speed), '') +
      stat('Move Speed', num(st.move_speed), '') +
      stat('Range', num(st.range), '') +
      stat('Difficulty', num(st.difficulty), '') +
      '</div>');
    if (d.lore) html += card('Lore', '', '<div class="champ-lore">' + esc(d.lore) + '</div>');
    if (d.ally_tips && d.ally_tips.length) {
      html += card('Tips', '', '<ul class="pg-suggestions">' + d.ally_tips.slice(0, 5).map((t) => '<li>' + esc(t) + '</li>').join('') + '</ul>');
    }
    return html;
  }

  async function openChampionModal(champ) {
    if (!invoke) return;
    const role = $('champ-role').value || null;
    openModal({
      title: champ.name,
      subtitle: 'Champion details' + (role ? '  ·  ' + ROLE_LABELS[role] : ''),
      kind: 'champion',
      wide: true,
      bodyHtml: '<div id="champ-details"><div class="all-loading"><span class="spinner"></span>Loading champion data…</div></div>',
    });
    let details = null;
    let build = null;
    try {
      const res = await Promise.all([
        invoke('get_champion_details', { championId: champ.key }).catch(() => null),
        invoke('get_build', { championId: champ.key, role: role, mode: 'rift', force: false }).catch(() => null),
      ]);
      details = res[0];
      build = res[1];
    } catch (e) { /* shown below */ }
    if (!S.modal || S.modal.kind !== 'champion') return;
    const box = $('champ-details');
    if (!box) return;
    let html = renderChampionDetails(champ, details);
    if (build) {
      html += '<div class="champ-build-head"><h3>Recommended build' + (role ? '  ·  ' + esc(ROLE_LABELS[role]) : '') + '</h3>' +
        '<button class="btn primary small" type="button" data-action="champ-import" data-champ="' + champ.key + '" data-role="' + esc(role || '') + '">Import Runes, Spells &amp; Items</button></div>' +
        renderBuildDetails(build);
    } else {
      html += '<div class="inline-hint">Recommended build is not available for this champion right now.</div>';
    }
    box.innerHTML = html;
  }

  async function runChampionImport(championId, role) {
    if (!invoke) return;
    report('Importing build…', 'muted');
    try {
      const res = await invoke('import_build', { championId: championId, role: role || null, mode: 'rift' });
      const ok = !!(res && res.ok);
      notify((ok ? '✓ ' : '✗ ') + ((res && res.message) || ''), ok ? 'win' : 'loss');
    } catch (e) {
      notify('Import failed: ' + String(e), 'loss');
    }
  }

  // ----------------------------------------------------------------- profile
  function profileIcon(id) {
    return B.patch && id ? 'https://ddragon.leagueoflegends.com/cdn/' + B.patch + '/img/profileicon/' + id + '.png' : '';
  }

  function renderProfile(p) {
    const rankRows = (p.ranks || []).map((r) => {
      const total = (r.wins || 0) + (r.losses || 0);
      const wr = total ? Math.round((r.wins / total) * 100) : 0;
      return '<div class="rank-row"><span class="rank-queue">' + esc(r.queue) + '</span>' +
        '<b>' + esc(r.tier + ' ' + (r.division || '')) + ' · ' + (r.lp || 0) + ' LP</b>' +
        '<span class="muted">' + (r.wins || 0) + 'W ' + (r.losses || 0) + 'L · ' + wr + '%</span></div>';
    }).join('') || '<div class="muted pad">No ranked data for this player.</div>';

    const stat = (label, value) => '<div class="pg-stat"><span class="stat-label">' + esc(label) + '</span><b>' + esc(value) + '</b></div>';
    let html = '<section class="card card-accent"><div class="card-body profile-head">' +
      '<div class="tile-img profile-icon" style="--size:56px">' + imgHtml(profileIcon(p.profile_icon_id)) + '</div>' +
      '<div><div class="profile-name">' + esc(p.game_name) + '#' + esc(p.tag_line) + '</div>' +
      '<div class="muted">Level ' + (p.summoner_level || '?') + ' · last ' + (p.total_games || 0) + ' matches analysed</div></div></div></section>';
    html += '<div class="pg-grid">' +
      stat('Win Rate', p.win_rate != null ? Number(p.win_rate).toFixed(1) + '%' : '—') +
      stat('Wins / Losses', (p.total_wins || 0) + ' / ' + (p.total_losses || 0)) +
      stat('Avg KDA', Number(p.avg_kda || 0).toFixed(2)) +
      stat('Avg CS / min', Number(p.avg_cs_per_min || 0).toFixed(1)) +
      stat('Avg Damage / min', fmtInt(Math.round(p.avg_damage_per_min || 0))) +
      '</div>';
    html += card('Ranked', '', rankRows);
    const champs = (p.champions || []).map((c) => {
      const champ = champOf(c.champion_id);
      const wr = c.games ? Math.round((c.wins / c.games) * 100) : 0;
      return '<div class="match-card"><div class="tile-img" style="--size:36px">' + imgHtml(champ.icon) + '</div>' +
        '<div class="match-info"><div class="match-name">' + esc(c.champion_name || champ.name) + '</div>' +
        '<div class="match-sub">' + c.games + ' games · ' + c.wins + 'W ' + (c.games - c.wins) + 'L · ' + wr + '% WR · ' + Number(c.kda || 0).toFixed(2) + ' KDA · ' + Number(c.cs_per_min || 0).toFixed(1) + ' CS/min</div></div></div>';
    }).join('');
    if (champs) html += card('Champion Performance', 'recent games', champs);
    const matches = (p.recent_matches || []).map((m) => {
      const champ = champOf(m.champion_id);
      const mins = Math.floor((m.duration_sec || 0) / 60);
      const secs = (m.duration_sec || 0) % 60;
      const dur = String(mins).padStart(2, '0') + ':' + String(secs).padStart(2, '0');
      return '<div class="match-card"><div class="tile-img" style="--size:36px">' + imgHtml(champ.icon) + '</div>' +
        '<div class="match-info"><div class="match-name">' + esc(m.champion_name || champ.name) + '</div>' +
        '<div class="match-sub">' + dur + ' · ' + (m.kills || 0) + '/' + (m.deaths || 0) + '/' + (m.assists || 0) + ' · ' + (m.cs || 0) + ' CS · ' + fmtInt(m.damage || 0) + ' dmg</div></div>' +
        '<span class="match-result ' + (m.win ? 'win' : 'loss') + '">' + (m.win ? 'WIN' : 'LOSS') + '</span></div>';
    }).join('');
    if (matches) html += card('Recent Matches', 'last 10', matches);
    return html;
  }

  async function searchProfile() {
    if (!invoke) return;
    const q = ($('profile-input').value || '').trim();
    const status = $('profile-status');
    const result = $('profile-result');
    if (!q) { status.textContent = 'Enter the Riot ID as Name#TAG.'; return; }
    if (q.indexOf('#') < 0) { status.textContent = 'Riot ID must look like Name#TAG.'; return; }
    status.textContent = 'Searching ' + q + '…';
    try {
      const p = await invoke('get_profile', { query: q });
      status.textContent = 'Loaded ' + p.game_name + '#' + p.tag_line;
      result.innerHTML = renderProfile(p);
    } catch (e) {
      const msg = String(e);
      status.textContent = msg;
      result.innerHTML = msg.indexOf('API key') >= 0
        ? '<div class="empty-state">Add your Riot API key in Settings first. <button class="btn primary small" type="button" data-page-link="settings">Open Settings</button></div>'
        : '';
    }
  }

  // ---------------------------------------------------------------- postgame
  function renderPostGame(a) {
    const g = a.game;
    const champ = champOf(g.champion_id);
    const mins = Math.floor((g.duration_sec || 0) / 60);
    const secs = (g.duration_sec || 0) % 60;
    const dur = String(mins).padStart(2, '0') + ':' + String(secs).padStart(2, '0');
    const stat = (label, value, sub) => '<div class="pg-stat"><span class="stat-label">' + esc(label) + '</span><b>' + esc(value) + '</b>' +
      (sub ? '<span class="pg-sub">' + esc(sub) + '</span>' : '') + '</div>';
    const cmp = (val, avg, fmt) => a.compared_games ? (fmt(val) + '  vs  ' + fmt(avg) + ' avg') : '';
    let html = '<section class="card card-accent"><div class="card-body profile-head">' +
      '<div class="tile-img" style="--size:56px">' + imgHtml(champ.icon) + '</div>' +
      '<div><div class="profile-name">' + esc(g.champion_name || champ.name) + ' <span class="match-result ' + (g.win ? 'win' : 'loss') + '">' + (g.win ? 'WIN' : 'LOSS') + '</span></div>' +
      '<div class="muted">' + dur + '  ·  ' + (g.kills || 0) + '/' + (g.deaths || 0) + '/' + (g.assists || 0) + (g.position ? '  ·  ' + esc(ROLE_LABELS[g.position] || g.position) : '') + '</div></div></div></section>';
    html += '<div class="pg-grid">' +
      stat('KDA', Number(a.kda || 0).toFixed(2), cmp(a.kda, a.averages.kda, (v) => Number(v).toFixed(2))) +
      stat('CS', String(g.cs || 0), cmp(a.cs_per_min, a.averages.cs_per_min, (v) => Number(v).toFixed(1) + '/min')) +
      stat('Damage', fmtInt(g.damage || 0), cmp(a.damage_per_min, a.averages.damage_per_min, (v) => Math.round(v) + '/min')) +
      stat('Vision', String(g.vision || 0), cmp(a.vision_per_min, a.averages.vision_per_min, (v) => Number(v).toFixed(2) + '/min')) +
      stat('Gold', fmtInt(g.gold || 0), '') +
      '</div>';
    const items = (g.items || []).filter((id) => id > 0);
    html += card('Items', '', items.length ? '<div class="tile-row">' + items.map((id) => tile(itemIcon(id), itemName(id), 44)).join('') + '</div>' : '<div class="muted pad">—</div>');
    html += card('Improvement Suggestions', a.compared_games ? 'compared with ' + a.compared_games + ' previous games' : 'first game sample',
      '<ul class="pg-suggestions">' + (a.suggestions || []).map((s) => '<li>' + esc(s) + '</li>').join('') + '</ul>');
    return html;
  }

  async function loadPostGame(silent) {
    if (!invoke) return;
    const box = $('pg-result');
    if (!box) return;
    if (!silent) box.innerHTML = '<div class="all-loading"><span class="spinner"></span>Loading last game…</div>';
    try {
      const a = await invoke('get_post_game_analysis');
      box.innerHTML = renderPostGame(a);
    } catch (e) {
      if (!silent) box.innerHTML = '<div class="empty-state">' + esc(String(e)) + '</div>';
      if (!silent) notify('Post-game: ' + String(e), 'warn');
    }
  }

  // ---------------------------------------------------------------- settings
  async function loadSettingsForm() {
    if (!invoke) return;
    try {
      const s = await invoke('get_settings');
      $('set-api-key').value = s.riot_api_key || '';
      $('set-platform').value = s.platform || 'euw1';
      $('set-region').value = s.region || 'europe';
      $('set-hotkey').value = s.overlay_hotkey || 'F8';
      $('set-opacity').value = s.overlay_opacity != null ? s.overlay_opacity : 0.92;
      $('set-on-top').checked = !!s.overlay_always_on_top;
      $('set-auto-import').checked = !!s.auto_import;
      S.autoImport = !!s.auto_import;
      const ai = $('auto-import');
      if (ai) ai.checked = S.autoImport;
    } catch (e) { /* ignore */ }
  }

  async function saveSettingsForm() {
    if (!invoke) return;
    const msg = $('set-msg');
    const payload = {
      riot_api_key: $('set-api-key').value.trim(),
      platform: $('set-platform').value,
      region: $('set-region').value,
      overlay_hotkey: $('set-hotkey').value.trim(),
      overlay_opacity: Number($('set-opacity').value) || 0.92,
      auto_import: $('set-auto-import').checked,
      overlay_always_on_top: $('set-on-top').checked,
    };
    try {
      const s = await invoke('save_settings', { settings: payload });
      msg.textContent = 'Settings saved';
      msg.className = 'import-label win';
      S.autoImport = !!s.auto_import;
      notify('Settings saved', 'win');
    } catch (e) {
      msg.textContent = String(e);
      msg.className = 'import-label loss';
    }
  }

  // ---------------------------------------------------------------- toast etc.
  let toastTimer = null;
  function notify(text, kind) {
    const t = $('toast');
    t.textContent = text;
    t.className = 'toast show ' + (kind || 'info');
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => { t.classList.remove('show'); }, 4200);
  }

  function setImportLabel(text, kind) {
    const l = $('import-label');
    l.textContent = text || '';
    l.className = 'import-label ' + (kind || 'muted');
  }

  function report(text, kind) {
    setImportLabel(text, kind);
    if (S.page !== 'build') notify(text, kind);
  }

  function setStatus(status) {
    if (!status) return;
    S.connected = status.state !== 'disconnected';
    const dot = $('status-dot');
    dot.dataset.state = status.state || 'disconnected';
    $('status-text').textContent = status.text || '';
  }

  function showPage(name) {
    S.page = name;
    document.querySelectorAll('.page').forEach((p) => p.classList.toggle('active', p.id === 'page-' + name));
    document.querySelectorAll('.nav-btn').forEach((b) => b.classList.toggle('active', b.dataset.page === name));
    $('page-title').textContent = PAGE_TITLES[name] || name;
    $('page-sub').textContent = PAGE_SUBS[name] || '';
    $('content').scrollTop = 0;
    if (name === 'champions') renderChampions();
    if (name === 'settings') loadSettingsForm();
  }

  function updateNavLive() {
    const b = document.querySelector('.nav-btn[data-page="live"]');
    if (b) b.classList.toggle('live', S.inGame);
  }

  function clearDebounce() {
    if (S.debounce) { clearTimeout(S.debounce); S.debounce = null; }
  }

  // --------------------------------------------------------- selection flow
  function handleSelection(sel) {
    S.latestSel = sel || null;
    if (!sel) {
      S.token++;
      clearDebounce();
      S.lastAutoImportKey = null;
      S.enemyKey = '';
      if (S.inGame) return;
      S.shownKey = null;
      resetChampionView();
      return;
    }
    if (!S.ready || !sel.champion_id) return;
    if (S.inGame) return;

    const key = sel.champion_id + '|' + (sel.position || '');
    const ekey = JSON.stringify(sel.enemies || []);
    if (key === S.shownKey) {
      if (ekey !== S.enemyKey) {
        S.enemyKey = ekey;
        fillScout(S.latestSel || sel);
        if (S.build) fillEnemies(S.latestSel || sel);
      }
      return;
    }

    S.shownKey = key;
    S.enemyKey = ekey;
    S.build = null;
    S.matchup = null;
    S.activeSel = null;
    S.champ = champOf(sel.champion_id);
    S.mode = sel.mode || 'rift';

    const roleTxt = S.mode === 'rift' ? (ROLE_LABELS[sel.position] || 'Role: auto') : modeLabel(S.mode);
    showHeroChampion(S.champ, roleTxt + ' · loading build…');
    setStats(null);
    updateQueuePill(sel);
    clearSummary('Loading full build…');
    fillMatchups();
    fillScout(S.latestSel || sel);
    fillEnemies(S.latestSel || sel);

    clearDebounce();
    const token = ++S.token;
    S.debounce = setTimeout(() => {
      S.debounce = null;
      loadBuild(sel, token);
    }, DEBOUNCE_MS);
  }

  async function loadBuild(sel, token) {
    if (!invoke) return;
    const mode = sel.mode || 'rift';
    const role = sel.position || null;

    // Matchups load independently so the build never waits on them.
    if (mode === 'rift') {
      invoke('get_matchups', { championId: sel.champion_id, role: role, mode: 'rift', force: false })
        .then((m) => {
          if (token !== S.token) return;
          S.matchup = m;
          if (S.build && S.activeSel) { fillMatchups(); fillEnemies(S.activeSel); }
        })
        .catch(() => {
          if (token !== S.token) return;
          S.matchup = null;
        });
    }

    try {
      const build = await invoke('get_build', { championId: sel.champion_id, role: role, mode: mode, force: false });
      if (token !== S.token) return;
      applyBuild(sel, build);
    } catch (e) {
      if (token !== S.token) return;
      const champ = champOf(sel.champion_id);
      $('champ-name').textContent = champ.name;
      $('champ-role').textContent = 'Could not load build: ' + String(e);
      clearSummary('Could not load the full build.');
      fillMatchups();
    }
  }

  function applyBuild(sel, build) {
    // Prefer the newest selection snapshot (enemies may have updated while loading).
    let live = sel;
    const latest = S.latestSel;
    if (!S.inGame && latest && latest.champion_id === sel.champion_id &&
        (latest.position || null) === (sel.position || null)) {
      live = latest;
    }

    S.build = build;
    S.variantIdx = 0;
    S.activeSel = live;
    S.mode = build.mode || live.mode || 'rift';
    S.champ = champOf(sel.champion_id);

    showHeroChampion(S.champ, '');
    let roleTxt = S.mode === 'rift'
      ? (ROLE_LABELS[live.position] || 'Role: auto-detected by stats site')
      : modeLabel(S.mode);
    if (build.tier) roleTxt += '  ·  ' + build.tier;
    $('champ-role').textContent = roleTxt;

    const badge = $('mode-badge');
    badge.textContent = modeLabel(S.mode);
    badge.className = 'badge mode-' + S.mode;

    const tagsEl = $('build-tags');
    if (tagsEl) tagsEl.innerHTML = tagsHtml(build.tags);

    updateQueuePill({ queue_id: live.queue_id || 0, mode: S.mode, position: live.position });
    setStats({
      wr: fmtPct(build.win_rate),
      pk: fmtPct(build.pick_rate),
      bn: fmtPct(build.ban_rate),
    });

    fillSummary(build);
    $('full-inline').innerHTML = renderBuildDetails(build, true);
    fillEnemies(live);
    fillMatchups();

    // Auto-import once per new build (matches the original app's behaviour).
    if (!S.inGame && S.autoImport && S.build) {
      const key = buildKey(build);
      if (key !== S.lastAutoImportKey && !S.importing) startAutoImport(key);
    }
  }

  // ------------------------------------------------------------------ import
  function startAutoImport(key) {
    if (S.inGame || !S.build || S.importing) return;
    runImport(key, true);
  }

  async function runImport(key, auto) {
    if (S.inGame || !S.build || S.importing || !invoke) return;
    const build = S.build;
    const mode = build.mode || S.mode;
    const role = build.role == null ? null : build.role;
    S.importing = true;
    $('import-btn').disabled = true;
    setImportLabel('Importing…', 'muted');
    let ok = false;
    let message = '';
    try {
      const res = await invoke('import_build', { championId: build.champion_id, role: role, mode: mode });
      ok = !!(res && res.ok);
      message = (res && res.message) || '';
    } catch (e) {
      ok = false;
      message = String(e);
    }
    S.importing = false;
    if (!S.inGame) $('import-btn').disabled = false;
    S.lastAutoImportKey = key;

    const text = (ok ? '✓ ' : '✗ ') + message;
    setImportLabel(text, ok ? 'win' : 'loss');
    if (!auto || S.page !== 'build') notify(text, ok ? 'win' : 'loss');

    // A newer champion / mode was selected while this import was running.
    if (!S.inGame && S.autoImport && S.build && !S.importing) {
      const cur = buildKey(S.build);
      if (cur !== key && cur !== S.lastAutoImportKey) startAutoImport(cur);
    }
  }

  function manualImport() {
    if (S.inGame) { report("Runes, spells and item sets can't be changed during a game.", 'warn'); return; }
    if (!S.build) { report('Nothing to import yet - hover a champion first.', 'warn'); return; }
    if (S.importing) return;
    runImport(buildKey(S.build), false);
  }

  // --------------------------------------------------------------- in-game UI
  function setAllBuildsBtn(loading, text) {
    const b = $('all-builds-btn');
    if (loading) { b.disabled = true; b.textContent = 'All Builds …'; }
    else { b.disabled = false; b.textContent = text || 'All Builds'; }
  }

  function fmtClock(sec) {
    const s = Math.max(0, Math.floor(sec));
    return Math.floor(s / 60) + ':' + String(s % 60).padStart(2, '0');
  }

  function timerChip(label, at, now) {
    if (at == null) return '<span class="timer-chip done"><span class="timer-label">' + label + '</span><b>—</b></span>';
    const left = Number(at) - now;
    const up = left <= 0;
    return '<span class="timer-chip' + (up ? ' up' : '') + '"><span class="timer-label">' + label + '</span><b>' + (up ? 'UP' : fmtClock(left)) + '</b></span>';
  }

  function renderGameTimers() {
    const box = $('game-timers');
    if (!box) return;
    const t = S.gameTimers;
    if (!t) { box.classList.add('hidden'); box.innerHTML = ''; return; }
    const elapsed = (Date.now() - t.receivedAt) / 1000;
    const now = Number(t.data.game_time || 0) + elapsed;
    const d = t.data;
    box.innerHTML =
      '<span class="timer-chip clock"><span class="timer-label">Game</span><b>' + fmtClock(now) + '</b></span>' +
      timerChip('Dragon', d.dragon_at, now) +
      timerChip('Baron', d.baron_at, now) +
      timerChip('Herald', d.herald_at, now) +
      timerChip('Grubs', d.grubs_at, now);
    box.classList.remove('hidden');
  }

  function stopGameTimers() {
    if (S.timerInterval) { clearInterval(S.timerInterval); S.timerInterval = null; }
    S.gameTimers = null;
    renderGameTimers();
  }

  function setGameTimers(timers) {
    if (!timers) { stopGameTimers(); return; }
    S.gameTimers = { data: timers, receivedAt: Date.now() };
    renderGameTimers();
    if (!S.timerInterval) S.timerInterval = setInterval(renderGameTimers, 1000);
  }

  function renderGameRow(game) {
    const row = $('game-row');
    row.innerHTML = game.players.map((p, i) => {
      const champ = champOf(p.champion_id);
      const tag = p.is_me ? 'you' : (p.is_ally ? 'ally' : 'enemy');
      const role = ROLE_SHORT[p.position || ''] || '—';
      const name = p.name || (p.is_me ? 'You' : (p.is_ally ? 'Ally' : 'Enemy'));
      const rank = p.rank && p.rank !== 'Unranked'
        ? p.rank + (p.win_rate != null ? ' · ' + Number(p.win_rate).toFixed(0) + '% WR' : '')
        : '';
      const sub = [role, name, rank].filter(Boolean).join(' · ');
      return '<button class="game-player ' + tag + '" type="button" data-action="player-build" data-index="' + i + '" title="' + esc(champ.name) + '">' +
        '<div class="tile-img gp-icon' + (champ.icon ? '' : ' broken') + '">' + imgHtml(champ.icon) + '</div>' +
        '<div class="gp-info"><span class="gp-name">' + esc(champ.name) + '</span><span class="gp-sub">' + esc(sub) + '</span></div>' +
        '</button>';
    }).join('');
  }

  function handleGame(game) {
    S.latestGame = game || null;

    if (!game) {
      if (!S.inGame) return;
      S.inGame = false;
      S.token++;
      clearDebounce();
      closeModal();
      S.gameKey = null;
      S.shownKey = null;
      S.enemyKey = '';
      S.allBuildsText = null;
      stopGameTimers();
      setAllBuildsBtn(false, 'All Builds');
      $('game-frame').classList.add('hidden');
      $('live-placeholder').classList.remove('hidden');
      $('game-row').innerHTML = '';
      $('import-btn').disabled = false;
      $('auto-import').disabled = false;
      updateNavLive();
      if (S.page === 'live') showPage('build');
      if (S.latestSel) handleSelection(S.latestSel);
      else { S.shownKey = null; resetChampionView(); }
      return;
    }

    const mode = game.mode || 'rift';
    if (!S.inGame) {
      clearDebounce();
      S.inGame = true;
      S.shownKey = null;
      S.gameKey = null;
      S.enemyKey = '';
      S.allBuildsText = null;
      $('live-placeholder').classList.add('hidden');
      $('game-frame').classList.remove('hidden');
      $('import-btn').disabled = true;
      $('auto-import').disabled = true;
      setAllBuildsBtn(false, 'All Builds');
      updateNavLive();
      showPage('live');
      const qname = QUEUE_NAMES[game.queue_id] || 'In Game';
      $('game-title').textContent = 'In Game · ' + qname;
      report('In game · ' + game.players.length + ' players detected · imports are disabled during a match', 'muted');
    }

    updateQueuePill({ queue_id: game.queue_id || 0, mode: mode });
    setGameTimers(game.timers || null);

    if (!S.ready) {
      $('champ-name').textContent = 'In game';
      $('champ-role').textContent = 'Loading game data…';
      return;
    }

    const gkey = (game.game_id || 0) + '|' + game.players.map((p) =>
      [p.champion_id, p.position || '', p.is_ally ? 1 : 0, p.is_me ? 1 : 0, p.name || '', p.rank || ''].join(',')).join(';');
    if (gkey !== S.gameKey) {
      S.gameKey = gkey;
      renderGameRow(game);
    }

    const me = game.me;
    if (!me) {
      $('champ-name').textContent = 'In game';
      $('champ-role').textContent = 'Could not detect your champion — check Live Game or All Builds.';
      return;
    }

    const enemies = game.players.filter((p) => !p.is_ally && !p.is_me).map((p) => p.champion_id);
    const sel = {
      champion_id: me.champion_id,
      position: me.position || null,
      locked: true,
      enemies: enemies,
      queue_id: game.queue_id || 0,
      mode: mode,
    };
    const key = 'game|' + (game.game_id || 0) + '|' + me.champion_id + '|' + (me.position || '');
    if (key === S.shownKey) {
      const ekey = JSON.stringify(enemies);
      if (ekey !== S.enemyKey) {
        S.enemyKey = ekey;
        if (S.build) fillEnemies(Object.assign({}, sel));
      }
      return;
    }

    S.shownKey = key;
    S.enemyKey = JSON.stringify(enemies);
    S.build = null;
    S.matchup = null;
    S.activeSel = null;
    S.champ = champOf(me.champion_id);
    S.mode = mode;

    const loadingRole = mode === 'rift'
      ? ((ROLE_LABELS[me.position || ''] || 'Role: auto') + ' · in game — loading build…')
      : (modeLabel(mode) + ' · in game — loading build…');
    showHeroChampion(S.champ, loadingRole);
    setStats(null);
    clearSummary('Loading full build…');
    fillMatchups();

    const token = ++S.token;
    loadBuild(sel, token);
  }

  // ----------------------------------------------------------------- modals
  function openModal(opts) {
    closeModal();
    const root = $('modal-root');
    root.innerHTML = '<div class="modal-backdrop">' +
      '<div class="modal' + (opts.wide ? ' wide' : '') + '" role="dialog" aria-modal="true">' +
        '<div class="modal-head"><div><h2>' + esc(opts.title) + '</h2>' +
          (opts.subtitle ? '<p>' + esc(opts.subtitle) + '</p>' : '') + '</div>' +
          '<button class="modal-x" type="button" data-action="close-modal" aria-label="Close">✕</button></div>' +
        '<div class="modal-body" id="modal-body">' + (opts.bodyHtml || '') + '</div>' +
        '<div class="modal-foot"><button class="btn ghost" type="button" data-action="close-modal">Close</button></div>' +
      '</div></div>';
    root.classList.add('open');
    S.modal = { title: opts.title, subtitle: opts.subtitle || '', kind: opts.kind || 'detail', onClose: opts.onClose || null };
    root.querySelector('.modal-x').focus();
  }

  function closeModal() {
    const root = $('modal-root');
    if (!root.classList.contains('open')) return;
    const cb = S.modal && S.modal.onClose;
    S.modal = null;
    root.classList.remove('open');
    root.innerHTML = '';
    if (cb) { try { cb(); } catch (e) { console.error(e); } }
  }

  function openBuildModal(title, subtitle, build, kind) {
    openModal({ title: title, subtitle: subtitle, kind: kind || 'detail', bodyHtml: renderBuildDetails(build) });
  }

  function showFullBuild() {
    if (!S.build || !S.champ) { report('No build to show yet - hover a champion first.', 'warn'); return; }
    const sel = S.activeSel || S.latestSel;
    const roleTxt = S.mode === 'rift'
      ? (ROLE_LABELS[(sel && sel.position) || ''] || 'Role: auto')
      : modeLabel(S.mode);
    let html = '';
    if (S.matchup && ((S.matchup.counters && S.matchup.counters.length) || (S.matchup.synergy && S.matchup.synergy.length))) {
      let rec = '';
      if (S.matchup.counters && S.matchup.counters.length) {
        const c = S.matchup.counters[0];
        rec += '<div class="rec win">Strong vs &nbsp;<b>' + esc(c.name) + '</b> &nbsp;·&nbsp; ' + Number(c.win_rate).toFixed(1) + '% WR</div>';
      }
      if (S.matchup.synergy && S.matchup.synergy.length) {
        const sy = S.matchup.synergy[0];
        rec += '<div class="rec gold">Best with &nbsp;<b>' + esc(sy.name) + '</b> &nbsp;·&nbsp; ' + Number(sy.win_rate).toFixed(1) + '% WR</div>';
      }
      rec += '<div class="muted small" style="padding:4px 2px 0">Open the Matchups tab for the full counter and synergy lists.</div>';
      html += card('Matchup Recommendations', '', rec);
    }
    html += renderBuildDetails(S.build);
    openModal({ title: S.champ.name + '  ·  Full Build', subtitle: roleTxt, kind: 'full', bodyHtml: html });
  }

  async function openMatchupBuild(enemyId) {
    const sel = S.activeSel || S.latestSel;
    if (!S.champ || !sel || !invoke) return;
    const our = S.champ;
    const mode = S.mode || 'rift';
    const role = sel.position || null;
    const enemy = champOf(enemyId);
    report('Loading build vs ' + enemy.name + '…', 'muted');
    try {
      const build = await invoke('get_matchup_build', {
        championId: our.key, enemyId: Number(enemyId), role: role, mode: mode, force: false,
      });
      report('Build vs ' + enemy.name + ' loaded', 'muted');
      const sub = [our.name, 'vs ' + enemy.name, mode === 'rift' ? (ROLE_LABELS[role] || '') : modeLabel(mode)]
        .filter(Boolean).join('  ·  ');
      openBuildModal('Build vs ' + enemy.name, sub, build, 'matchup');
    } catch (e) {
      report('Build vs enemy failed: ' + String(e), 'loss');
    }
  }

  async function openAllyBuild(champId) {
    const sel = S.activeSel || S.latestSel;
    if (!invoke) return;
    const champ = champOf(champId);
    const mode = S.mode || 'rift';
    const role = sel ? (sel.position || null) : null;
    report('Loading ' + champ.name + ' build…', 'muted');
    try {
      const build = await invoke('get_build', { championId: Number(champId), role: role, mode: mode, force: false });
      report('Loaded build: ' + champ.name, 'muted');
      const roleTxt = mode === 'rift' ? (ROLE_LABELS[role] || '') : modeLabel(mode);
      openBuildModal(champ.name + ' Build', [champ.name, roleTxt].filter(Boolean).join('  ·  '), build, 'ally');
    } catch (e) {
      report('Could not load ally build: ' + String(e), 'loss');
    }
  }

  async function openPlayerBuild(index) {
    const game = S.latestGame;
    if (!game || !game.players) return;
    const p = game.players[index];
    if (!p) return;
    if (!S.ready) { report('Game data is still loading…', 'muted'); return; }
    const champ = champOf(p.champion_id);
    const mode = game.mode || 'rift';
    report('Loading ' + champ.name + ' build…', 'muted');
    try {
      const build = await invoke('get_build', { championId: p.champion_id, role: p.position || null, mode: mode, force: false });
      const role = ROLE_LABELS[p.position || ''] || 'Role: auto';
      const tag = p.is_me ? 'You' : (p.is_ally ? 'Ally' : 'Enemy');
      report('Loaded build: ' + champ.name + ' · ' + role, 'muted');
      openBuildModal(champ.name + ' Build', tag + '  ·  ' + (mode === 'rift' ? role : modeLabel(mode)), build, 'player');
    } catch (e) {
      report('Could not load player build: ' + String(e), 'loss');
    }
  }

  // ------------------------------------------------------------- all builds
  async function mapLimit(items, limit, fn) {
    const out = new Array(items.length);
    let next = 0;
    const worker = async () => {
      while (next < items.length) {
        const idx = next++;
        out[idx] = await fn(items[idx], idx);
      }
    };
    await Promise.all(Array.from({ length: Math.min(limit, items.length) }, () => worker()));
    return out;
  }

  function miniGroup(title, imgs) {
    return '<div class="mini-group"><div class="mini-label">' + esc(title) + '</div><div class="mini-row">' +
      imgs.map((img) => miniTile(img)).join('') + '</div></div>';
  }

  function renderAllBuildCard(result, index) {
    const p = result.p;
    const build = result.build;
    const champ = champOf(p.champion_id);
    const tag = p.is_me ? 'you' : (p.is_ally ? 'ally' : 'enemy');
    const tagLabel = p.is_me ? 'YOU' : (p.is_ally ? 'ALLY' : 'ENEMY');
    const role = ROLE_LABELS[p.position || ''] || 'Role: auto';
    const sub = role + (p.name ? '  ·  ' + p.name : '');

    let html = '<div class="all-card ' + tag + '">' +
      '<div class="all-head"><div class="all-champ">' +
        '<div class="tile-img' + (champ.icon ? '' : ' broken') + '">' + imgHtml(champ.icon) + '</div>' +
        '<div><div class="all-name">' + esc(champ.name) + '</div><div class="all-sub">' + esc(sub) + '</div></div>' +
      '</div><span class="all-tags">' + tagsHtml(build && build.tags) + '</span><span class="tag ' + tag + '">' + tagLabel + '</span></div>';

    if (!build) {
      html += '<div class="muted" style="color:var(--loss);padding:2px 0 4px">Could not load build: ' + esc(result.err || 'unknown error') + '</div></div>';
      return html;
    }

    const final = computeFullItems(build);
    const finalIds = final.length ? final : (build.core_items || []);
    if (finalIds.length) {
      html += '<div class="mini-label">Final build</div><div class="tile-row">' +
        finalIds.map((id) => tile(itemIcon(id), itemName(id), 38)).join('') + '</div>';
    }

    const starter = (build.starter_options && build.starter_options[0] && build.starter_options[0].item_ids) || build.starting_items || [];
    const boots = (build.boots_options && build.boots_options[0] && build.boots_options[0].item_ids) || build.boots || [];
    let groups = '';
    groups += miniGroup('Start', starter.slice(0, 4).map((id) => itemIcon(id)));
    groups += miniGroup('Boots', boots.slice(0, 2).map((id) => itemIcon(id)));
    groups += miniGroup('Spells', (build.spell_ids || []).slice(0, 2).map((id) => spellIcon(id)));
    if (build.perk_ids && build.perk_ids.length) {
      groups += miniGroup('Runes', build.perk_ids.slice(0, 9).map((id) => runeIcon(id)));
    } else if (build.augments && build.augments.length) {
      groups += miniGroup('Augments', build.augments.slice(0, 5).map((a) => a.image_url));
    }
    html += '<div class="mini-groups">' + groups + '</div>';

    if (build.perk_ids && build.perk_ids.length) {
      const ks = build.perk_ids[0];
      const shardTxt = build.perk_ids.slice(6, 9).map((sid) => shardName(build, sid)).join('  ·  ');
      html += '<div class="mini-text"><b>' + esc(runeName(ks)) + '</b>  ·  ' + esc(styleName(build.primary_style)) + ' / ' + esc(styleName(build.sub_style)) +
        (shardTxt ? '<br>' + esc(shardTxt) : '') + '</div>';
    }

    let skills = 'Skills  ' + ((build.skill_priority || []).join('  ›  ') || 'n/a');
    if (build.skill_order && build.skill_order.length) skills += '     ·     Levels 1–9:  ' + build.skill_order.slice(0, 9).join(' ');
    html += '<div class="all-skills">' + esc(skills) + '</div>';
    html += '</div>';
    return html;
  }

  async function openAllBuilds() {
    if (!S.ready || !S.latestGame || !S.latestGame.players || !S.latestGame.players.length) {
      report('No in-game players to show yet.', 'muted');
      return;
    }
    if (!invoke) return;
    const game = S.latestGame;
    const players = game.players;
    const mode = game.mode || 'rift';
    const ticket = {};
    S.allBuildsTicket = ticket;

    setAllBuildsBtn(true);
    report('Loading builds for every player in the game…', 'muted');
    openModal({
      title: 'All Builds – In Game',
      subtitle: 'Loading builds for all players…',
      bodyHtml: '<div class="all-loading"><span class="spinner"></span>Loading builds for all players…</div>',
      wide: true,
      kind: 'all-builds',
      onClose: function () { if (S.allBuildsTicket === ticket) S.allBuildsTicket = null; setAllBuildsBtn(false, S.allBuildsText || 'All Builds'); },
    });

    const results = await mapLimit(players.map((p, i) => ({ p: p, i: i })), 4, async (item) => {
      try {
        const build = await invoke('get_build', { championId: item.p.champion_id, role: item.p.position || null, mode: mode, force: false });
        return { p: item.p, index: item.i, build: build, err: null };
      } catch (e) {
        return { p: item.p, index: item.i, build: null, err: String(e) };
      }
    });

    const ok = results.filter((r) => r.build).length;
    S.allBuildsText = 'All Builds (' + results.length + ')';
    if (S.inGame) setAllBuildsBtn(false, S.allBuildsText);
    report('Loaded ' + ok + '/' + results.length + ' builds for this game.', 'muted');

    if (!S.modal || S.modal.kind !== 'all-builds') return;
    S.modal.subtitle = ok + '/' + results.length + ' players loaded  ·  click a player on the Live Game page for details';
    const subEl = document.querySelector('.modal-head p');
    if (subEl) subEl.textContent = S.modal.subtitle;
    const body = $('modal-body');
    if (body) body.innerHTML = results.map((r) => renderAllBuildCard(r, r.index)).join('');
  }

  // ------------------------------------------------------------ match history
  function renderMatches(matches) {
    const list = $('mh-list');
    const empty = $('mh-empty');
    if (!matches || !matches.length) {
      list.innerHTML = '';
      empty.textContent = 'No matches found.';
      empty.classList.remove('hidden');
      return;
    }
    empty.classList.add('hidden');
    list.innerHTML = matches.slice(0, 8).map((m) => {
      const champ = champOf(m.champion_id);
      const total = Number(m.duration_sec || 0);
      const mins = Math.floor(total / 60);
      const secs = total % 60;
      const dur = String(mins).padStart(2, '0') + ':' + String(secs).padStart(2, '0');
      return '<div class="match-card">' +
        '<div class="tile-img' + (champ.icon ? '' : ' broken') + '" style="--size:38px">' + imgHtml(champ.icon) + '</div>' +
        '<div class="match-info"><div class="match-name">' + esc(champ.name) + '</div>' +
        '<div class="match-sub">' + dur + '  ·  ' + (m.kills || 0) + '/' + (m.deaths || 0) + '/' + (m.assists || 0) + '  ·  ' + esc(m.game_type || 'Unknown') + '</div></div>' +
        '<span class="match-result ' + (m.win ? 'win' : 'loss') + '">' + (m.win ? 'WIN' : 'LOSS') + '</span>' +
        '</div>';
    }).join('');
  }

  async function refreshMatchHistory() {
    if (!S.connected) { report('League client not connected.', 'warn'); return; }
    if (!invoke) return;
    const btn = $('mh-refresh');
    btn.disabled = true;
    report('Loading match history…', 'muted');
    try {
      const matches = await invoke('get_match_history');
      btn.disabled = false;
      report((matches ? matches.length : 0) + ' recent matches', 'muted');
      renderMatches(matches || []);
    } catch (e) {
      btn.disabled = false;
      report('Match history error: ' + String(e), 'loss');
    }
  }

  // -------------------------------------------------------------- global clicks
  document.addEventListener('click', function (ev) {
    const target = ev.target;
    if (target && target.classList && target.classList.contains('modal-backdrop')) {
      closeModal();
      return;
    }
    const pageLink = target && target.closest ? target.closest('[data-page-link]') : null;
    if (pageLink) { showPage(pageLink.dataset.pageLink); return; }
    const btn = target && target.closest ? target.closest('[data-action]') : null;
    if (!btn) return;
    const action = btn.dataset.action;
    if (action === 'close-modal') { closeModal(); return; }
    const champId = btn.dataset.champ ? Number(btn.dataset.champ) : 0;
    if (action === 'open-champ' && champId) {
      const champ = (B.champsList || []).find((c) => Number(c.key) === champId) || champOf(champId);
      openChampionModal(champ);
      return;
    }
    if (action === 'champ-import' && champId) { runChampionImport(champId, btn.dataset.role || null); return; }
    if (action === 'matchup-build' && champId) { openMatchupBuild(champId); return; }
    if (action === 'ally-build' && champId) { openAllyBuild(champId); return; }
    if (action === 'player-build') { openPlayerBuild(Number(btn.dataset.index)); return; }
    if (action === 'build-variant') { switchVariant(Number(btn.dataset.idx)); return; }
  });

  // Switches the displayed final build between the 2–3 core choices
  // (Popular / AP / AD / Bruiser ...) and refreshes the summary core items.
  function switchVariant(idx) {
    if (!S.build || isNaN(idx)) return;
    S.variantIdx = idx;
    $('full-inline').innerHTML = renderBuildDetails(S.build, true);
    const variants = S.build.core_builds || [];
    const opt = variants[idx];
    if (opt && opt.item_ids && opt.item_ids.length) {
      $('sum-core').innerHTML = opt.item_ids.map((id) => tile(itemIcon(id), itemName(id), 48)).join('');
      $('hint-core').textContent = statLine(opt.pick_rate, opt.win_rate, opt.games);
    }
    const tagsEl = $('build-tags');
    if (tagsEl && opt) tagsEl.innerHTML = tagsHtml(opt.tags && opt.tags.length ? opt.tags : S.build.tags);
  }

  document.addEventListener('keydown', function (ev) {
    if (ev.key === 'Escape') closeModal();
  });

  // ------------------------------------------------------------------- wiring
  function wireUi() {
    document.querySelectorAll('.nav-btn').forEach((b) => {
      b.addEventListener('click', () => showPage(b.dataset.page));
    });
    $('import-btn').addEventListener('click', manualImport);
    $('full-btn').addEventListener('click', showFullBuild);
    $('mh-refresh').addEventListener('click', refreshMatchHistory);
    $('all-builds-btn').addEventListener('click', openAllBuilds);
    $('auto-import').addEventListener('change', function () {
      S.autoImport = this.checked;
      if (S.autoImport && S.build && !S.inGame && !S.importing) {
        const cur = buildKey(S.build);
        if (cur !== S.lastAutoImportKey) startAutoImport(cur);
      }
    });
    const champSearch = $('champ-search');
    if (champSearch) champSearch.addEventListener('input', renderChampions);
    const profileBtn = $('profile-btn');
    if (profileBtn) profileBtn.addEventListener('click', searchProfile);
    const profileInput = $('profile-input');
    if (profileInput) profileInput.addEventListener('keydown', function (ev) { if (ev.key === 'Enter') searchProfile(); });
    const pgRefresh = $('pg-refresh');
    if (pgRefresh) pgRefresh.addEventListener('click', function () { loadPostGame(false); });
    const setSave = $('set-save');
    if (setSave) setSave.addEventListener('click', saveSettingsForm);
    const overlayBtn = $('overlay-btn');
    if (overlayBtn) overlayBtn.addEventListener('click', async function () {
      if (!invoke) return;
      try { await invoke('toggle_overlay'); } catch (e) { notify(String(e), 'loss'); }
    });
  }

  async function registerEvents() {
    if (!listen) return;
    try {
      await listen('status', (e) => setStatus(e.payload));
      await listen('selection', (e) => handleSelection(e.payload));
      await listen('game', (e) => handleGame(e.payload));
      await listen('postgame', (e) => {
        if (S.page === 'postgame' && e.payload) {
          $('pg-result').innerHTML = renderPostGame(e.payload);
        }
        notify('Post-game analysis ready', 'win');
      });
    } catch (e) {
      console.error('Failed to register Tauri event listeners', e);
    }
  }

  async function init() {
    wireUi();
    resetChampionView();

    if (!hasTauri) {
      $('patch-pill').textContent = 'Desktop shell required';
      $('champ-role').textContent = 'Open the app through LoL Companion.exe (Tauri shell) to load builds.';
      return;
    }

    await registerEvents();

    try {
      const boot = await invoke('bootstrap');
      applyBootstrap(boot);
      $('patch-pill').textContent = 'Patch ' + boot.patch;
      S.ready = true;
      renderChampions();
      loadSettingsForm();

      const snap = await invoke('get_snapshot');
      if (snap) {
        if (snap.status) setStatus(snap.status);
        S.latestSel = snap.selection || null;
        S.latestGame = snap.game || null;
      }
      if (S.latestGame) handleGame(S.latestGame);
      else if (S.latestSel) handleSelection(S.latestSel);

      // In case a selection arrived between the snapshot and now.
      if (S.ready && !S.inGame && S.latestSel && S.shownKey === null) handleSelection(S.latestSel);
    } catch (e) {
      $('patch-pill').textContent = 'Data failed';
      $('champ-name').textContent = 'Could not load game data';
      $('champ-role').textContent = String(e);
      setImportLabel('Could not load game data: ' + String(e), 'loss');
    }
  }

  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', init);
  else init();
})();
