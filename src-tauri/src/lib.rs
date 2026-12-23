mod fetcher;
mod lcu;
mod models;
mod riot;
mod scraper;
mod static_data;

use fetcher::Fetcher;
use lcu::{
    enrich_game, parse_game, parse_live_game, parse_live_timers, parse_selection, LcuClient,
};
use models::*;
use serde::Serialize;
use serde_json::{json, Value};
use static_data::StaticData;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};

// --------------------------------------------------------------------------- //
// Shared state
// --------------------------------------------------------------------------- //

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct StatusInfo {
    pub state: String,
    pub text: String,
}

#[derive(Clone, Default, Serialize)]
pub struct MonitorSnapshot {
    pub status: StatusInfo,
    pub selection: Option<Selection>,
    pub game: Option<GameInfo>,
}

#[derive(Clone, Serialize)]
pub struct ImportResult {
    pub ok: bool,
    pub message: String,
    pub champion_id: i64,
    pub role: Option<String>,
    pub mode: String,
}

type StaticCell = Arc<(Mutex<Option<Result<Arc<StaticData>, String>>>, Condvar)>;

pub struct Shared {
    client: Arc<LcuClient>,
    fetcher: Arc<Fetcher>,
    static_cell: StaticCell,
    snapshot: Arc<Mutex<MonitorSnapshot>>,
    scout_cache: Mutex<HashMap<String, (Instant, ScoutInfo)>>,
    settings: Mutex<Settings>,
    last_postgame_id: Mutex<i64>,
    cache_root: PathBuf,
}

impl Shared {
    fn new(cache_root: PathBuf, settings: Settings) -> Shared {
        Shared {
            client: Arc::new(LcuClient::new()),
            fetcher: Arc::new(Fetcher::new(cache_root.clone())),
            static_cell: Arc::new((Mutex::new(None), Condvar::new())),
            snapshot: Arc::new(Mutex::new(MonitorSnapshot::default())),
            scout_cache: Mutex::new(HashMap::new()),
            settings: Mutex::new(settings),
            last_postgame_id: Mutex::new(0),
            cache_root,
        }
    }

    /// Rank + name for a player, cached for 10 minutes.
    fn scout_lookup(&self, puuid: &str, summoner_id: &str) -> ScoutInfo {
        let key = if !puuid.is_empty() {
            puuid.to_string()
        } else if !summoner_id.is_empty() {
            summoner_id.to_string()
        } else {
            return ScoutInfo::default();
        };
        if let Ok(map) = self.scout_cache.lock() {
            if let Some((at, info)) = map.get(&key) {
                if at.elapsed().as_secs() < 600 {
                    return info.clone();
                }
            }
        }
        let mut info = self.client.ranked_info(puuid, summoner_id);
        info.name = self.client.summoner_name(puuid, summoner_id);
        if let Ok(mut map) = self.scout_cache.lock() {
            if map.len() > 400 {
                map.clear();
            }
            map.insert(key, (Instant::now(), info.clone()));
        }
        info
    }

    fn enrich_selection(&self, sel: &mut Selection) {
        if !self.client.connected() {
            return;
        }
        for sp in &mut sel.scout {
            let info = self.scout_lookup(&sp.puuid, &sp.summoner_id);
            if sp.name.is_empty() {
                sp.name = info.name;
            }
            sp.rank = info.rank;
            sp.win_rate = info.win_rate;
            sp.games = info.games;
        }
    }

    fn enrich_scout_game(&self, game: &mut GameInfo) {
        if !self.client.connected() {
            return;
        }
        for p in &mut game.players {
            if p.puuid.is_empty() {
                continue;
            }
            let info = self.scout_lookup(&p.puuid, "");
            p.rank = info.rank;
            p.win_rate = info.win_rate;
            p.games = info.games;
        }
    }

    /// Blocks until Data Dragon data has been loaded (from disk cache or network).
    fn wait_static(&self) -> Result<Arc<StaticData>, String> {
        let (lock, cv) = &*self.static_cell;
        let mut guard = lock.lock().map_err(|_| "Static data lock poisoned.".to_string())?;
        loop {
            if let Some(res) = guard.as_ref() {
                return res.clone();
            }
            guard = cv.wait(guard).map_err(|_| "Static data wait failed.".to_string())?;
        }
    }

    fn try_static(&self) -> Option<Arc<StaticData>> {
        let (lock, _) = &*self.static_cell;
        lock.lock()
            .ok()
            .and_then(|g| g.as_ref().and_then(|r| r.as_ref().ok().cloned()))
    }
}

fn cache_root() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("LoLCompanion")
}

fn settings_path(root: &std::path::Path) -> PathBuf {
    root.join("settings.json")
}

fn load_settings(root: &std::path::Path) -> Settings {
    std::fs::read_to_string(settings_path(root))
        .ok()
        .and_then(|t| serde_json::from_str::<Settings>(&t).ok())
        .unwrap_or_default()
}

fn flip_overlay(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("overlay") {
        let visible = win.is_visible().unwrap_or(false);
        if visible {
            let _ = win.hide();
        } else {
            let _ = win.show();
            let _ = win.set_focus();
        }
    }
}

fn apply_hotkey(app: &AppHandle, s: &Settings) {
    use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut};
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();
    let key = s.overlay_hotkey.trim();
    if key.is_empty() {
        return;
    }
    if let Ok(sc) = key.parse::<Shortcut>() {
        let _ = gs.register(sc);
    }
}

fn build_post_game(shared: &Shared) -> Result<PostGameAnalysis, String> {
    if !shared.client.connected() && !shared.client.connect() {
        return Err("League client not connected.".to_string());
    }
    let games = shared.client.get_match_history()?;
    let Some(latest) = games.first() else {
        return Err("No matches in the client history yet.".to_string());
    };
    let mut game = latest.clone();
    if game.champion_name.is_empty() {
        if let Some(d) = shared.try_static() {
            if let Some(c) = d.champion(game.champion_id) {
                game.champion_name = c.name.clone();
            }
        }
    }
    let minutes = game.duration_sec.max(1) as f64 / 60.0;
    let kda = (game.kills + game.assists) as f64 / game.deaths.max(1) as f64;
    let cs_min = game.cs as f64 / minutes;
    let dmg_min = game.damage as f64 / minutes;
    let vis_min = game.vision as f64 / minutes;
    let prev: Vec<&MatchResult> = games.iter().skip(1).take(5).collect();
    let n = prev.len() as f64;
    let avg_kda = if n > 0.0 {
        prev.iter()
            .map(|m| (m.kills + m.assists) as f64 / m.deaths.max(1) as f64)
            .sum::<f64>()
            / n
    } else {
        kda
    };
    let avg_cs = if n > 0.0 {
        prev.iter()
            .map(|m| m.cs as f64 / (m.duration_sec.max(1) as f64 / 60.0))
            .sum::<f64>()
            / n
    } else {
        cs_min
    };
    let avg_dmg = if n > 0.0 {
        prev.iter()
            .map(|m| m.damage as f64 / (m.duration_sec.max(1) as f64 / 60.0))
            .sum::<f64>()
            / n
    } else {
        dmg_min
    };
    let avg_vis = if n > 0.0 {
        prev.iter()
            .map(|m| m.vision as f64 / (m.duration_sec.max(1) as f64 / 60.0))
            .sum::<f64>()
            / n
    } else {
        vis_min
    };
    let mut suggestions: Vec<String> = Vec::new();
    if cs_min < 5.0 {
        suggestions.push(format!(
            "CS/min is {:.1}. Aim for 6.0+ by last-hitting every wave.",
            cs_min
        ));
    } else if n > 0.0 && cs_min + 1.0 < avg_cs {
        suggestions.push(format!(
            "CS/min is below your recent average ({:.1} vs {:.1}).",
            cs_min, avg_cs
        ));
    }
    if game.deaths >= 6 {
        suggestions.push(format!(
            "You died {} times. Play safer and track the enemy jungler.",
            game.deaths
        ));
    }
    if n > 0.0 && kda + 0.5 < avg_kda {
        suggestions.push(format!(
            "KDA {:.2} is lower than your last-{} average of {:.2}.",
            kda,
            prev.len(),
            avg_kda
        ));
    }
    if vis_min < 0.8 {
        suggestions.push(format!(
            "Vision score per minute is {:.2}. Buy control wards on base visits.",
            vis_min
        ));
    }
    if n > 0.0 && dmg_min < avg_dmg * 0.8 {
        suggestions.push(format!(
            "Damage per minute ({:.0}) is below your recent average ({:.0}).",
            dmg_min, avg_dmg
        ));
    }
    if !game.win {
        suggestions.push(
            "Review this loss: check your death timeline and enemy vision around objectives."
                .to_string(),
        );
    }
    if suggestions.is_empty() {
        suggestions
            .push("Solid game. Keep your CS, deaths and vision at this level.".to_string());
    }
    Ok(PostGameAnalysis {
        game,
        kda,
        cs_per_min: cs_min,
        damage_per_min: dmg_min,
        vision_per_min: vis_min,
        averages: PostGameAverages {
            kda: avg_kda,
            cs_per_min: avg_cs,
            damage_per_min: avg_dmg,
            vision_per_min: avg_vis,
        },
        compared_games: prev.len() as i64,
        suggestions,
    })
}

fn join_err(e: impl std::fmt::Display) -> String {
    format!("Background task failed: {e}")
}

// --------------------------------------------------------------------------- //
// Tauri commands
// --------------------------------------------------------------------------- //

#[tauri::command]
async fn bootstrap(state: State<'_, Arc<Shared>>) -> Result<static_data::BootstrapStatic, String> {
    let shared = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let data = shared.wait_static()?;
        Ok::<_, String>(data.bootstrap())
    })
    .await
    .map_err(join_err)?
}

#[tauri::command]
async fn get_build(
    state: State<'_, Arc<Shared>>,
    champion_id: i64,
    role: Option<String>,
    mode: Option<String>,
    force: Option<bool>,
) -> Result<Build, String> {
    let shared = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let data = shared.wait_static()?;
        let mode = mode.unwrap_or_else(|| "rift".to_string());
        let mut build = shared
            .fetcher
            .get_build(&data, champion_id, role.as_deref(), &mode, force.unwrap_or(false))?;
        data.apply_build_tags(&mut build);
        Ok(build)
    })
    .await
    .map_err(join_err)?
}

#[tauri::command]
async fn get_matchup_build(
    state: State<'_, Arc<Shared>>,
    champion_id: i64,
    enemy_id: i64,
    role: Option<String>,
    mode: Option<String>,
    force: Option<bool>,
) -> Result<Build, String> {
    let shared = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let data = shared.wait_static()?;
        let mode = mode.unwrap_or_else(|| "rift".to_string());
        let mut build = shared.fetcher.get_matchup_build(
            &data,
            champion_id,
            enemy_id,
            role.as_deref(),
            &mode,
            force.unwrap_or(false),
        )?;
        data.apply_build_tags(&mut build);
        Ok(build)
    })
    .await
    .map_err(join_err)?
}

#[tauri::command]
async fn get_matchups(
    state: State<'_, Arc<Shared>>,
    champion_id: i64,
    role: Option<String>,
    mode: Option<String>,
    force: Option<bool>,
) -> Result<MatchupData, String> {
    let shared = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let data = shared.wait_static()?;
        let mode = mode.unwrap_or_else(|| "rift".to_string());
        shared
            .fetcher
            .get_matchups(&data, champion_id, role.as_deref(), &mode, force.unwrap_or(false))
    })
    .await
    .map_err(join_err)?
}

#[tauri::command]
async fn get_match_history(state: State<'_, Arc<Shared>>) -> Result<Vec<MatchResult>, String> {
    let shared = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        if !shared.client.connected() && !shared.client.connect() {
            return Err("League client not connected.".to_string());
        }
        shared.client.get_match_history()
    })
    .await
    .map_err(join_err)?
}

#[tauri::command]
async fn get_champion_details(
    state: State<'_, Arc<Shared>>,
    champion_id: i64,
) -> Result<ChampionDetails, String> {
    let shared = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let data = shared.wait_static()?;
        data.champion_details(champion_id)
    })
    .await
    .map_err(join_err)?
}

#[tauri::command]
async fn get_post_game_analysis(state: State<'_, Arc<Shared>>) -> Result<PostGameAnalysis, String> {
    let shared = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || build_post_game(&shared))
        .await
        .map_err(join_err)?
}

#[tauri::command]
async fn get_profile(
    state: State<'_, Arc<Shared>>,
    query: String,
) -> Result<RiotProfile, String> {
    let shared = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let s = shared
            .settings
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();
        riot::get_profile(&s.riot_api_key, &s.region, &s.platform, &query)
    })
    .await
    .map_err(join_err)?
}

#[tauri::command]
fn get_settings(state: State<'_, Arc<Shared>>) -> Settings {
    state
        .inner()
        .settings
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default()
}

#[tauri::command]
async fn save_settings(
    app: AppHandle,
    state: State<'_, Arc<Shared>>,
    settings: Settings,
) -> Result<Settings, String> {
    let shared = state.inner().clone();
    let mut s = settings;
    s.overlay_opacity = if s.overlay_opacity.is_nan() {
        0.92
    } else {
        s.overlay_opacity.clamp(0.2, 1.0)
    };
    s.overlay_hotkey = s.overlay_hotkey.trim().to_string();
    s.platform = s.platform.trim().to_lowercase();
    s.region = s.region.trim().to_lowercase();
    let text = serde_json::to_string_pretty(&s).map_err(|e| e.to_string())?;
    std::fs::write(settings_path(&shared.cache_root), text)
        .map_err(|e| format!("Could not save settings: {e}"))?;
    if let Ok(mut guard) = shared.settings.lock() {
        *guard = s.clone();
    }
    apply_hotkey(&app, &s);
    if let Some(win) = app.get_webview_window("overlay") {
        let _ = win.set_always_on_top(s.overlay_always_on_top);
    }
    Ok(s)
}

#[tauri::command]
fn toggle_overlay(app: AppHandle) {
    flip_overlay(&app);
}

#[tauri::command]
async fn get_snapshot(state: State<'_, Arc<Shared>>) -> Result<MonitorSnapshot, String> {
    let shared = state.inner().clone();
    let snap = shared
        .snapshot
        .lock()
        .map_err(|_| "Snapshot lock poisoned.".to_string())?
        .clone();
    Ok(snap)
}

fn item_entries(ids: &[i64]) -> Vec<Value> {
    ids.iter()
        .map(|id| json!({"id": id.to_string(), "count": 1}))
        .collect()
}

fn option_union(options: &[ItemOption]) -> Vec<i64> {
    let mut items: Vec<i64> = Vec::new();
    for opt in options {
        for id in &opt.item_ids {
            if *id > 0 && !items.contains(id) {
                items.push(*id);
            }
        }
    }
    items
}

/// In-game item set blocks (mirrors the import layout of the original app).
fn item_set_blocks(build: &Build) -> Vec<Value> {
    let mut blocks: Vec<Value> = Vec::new();
    let mut push = |title: &str, ids: &[i64]| {
        if !ids.is_empty() {
            blocks.push(json!({"type": title, "items": item_entries(ids)}));
        }
    };
    push("Full Build", &build.full_items());
    push("Starting Items", &build.starting_items);
    push("Starter Options", &option_union(&build.starter_options));
    push("Core Builds", &option_union(&build.core_builds));
    push("Boots Options", &option_union(&build.boots_options));
    push("4th Item Options", &option_union(&build.fourth_items));
    push("5th Item Options", &option_union(&build.fifth_items));
    push("6th Item Options", &option_union(&build.sixth_items));
    push("Core Items", &build.core_items);
    push("Boots", &build.boots);
    blocks
}

#[tauri::command]
async fn import_build(
    state: State<'_, Arc<Shared>>,
    champion_id: i64,
    role: Option<String>,
    mode: Option<String>,
) -> Result<ImportResult, String> {
    let shared = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let data = shared.wait_static()?;
        let mode = mode.unwrap_or_else(|| "rift".to_string());
        let norm = normalize_mode(&mode).to_string();
        let build = shared
            .fetcher
            .get_build(&data, champion_id, role.as_deref(), &mode, false)?;
        let champ_name = data
            .champion(champion_id)
            .map(|c| c.name.clone())
            .unwrap_or_else(|| format!("Champion {champion_id}"));

        if !shared.client.connected() && !shared.client.connect() {
            return Ok(ImportResult {
                ok: false,
                message: "League client not connected".to_string(),
                champion_id,
                role,
                mode: norm,
            });
        }

        let mut notes: Vec<String> = Vec::new();

        // Summoner spells (Flash goes into the second slot, like the original app).
        if build.spell_ids.len() == 2 {
            let mut ids = build.spell_ids.clone();
            if ids[0] == 4 {
                ids.swap(0, 1);
            }
            match shared.client.set_spells(ids[0], ids[1]) {
                Ok(()) => notes.push("Spells equipped".to_string()),
                Err(e) => notes.push(format!("Spells skipped: {e}")),
            }
        } else {
            notes.push("Spells skipped: no spell data".to_string());
        }

        // Rune page.
        if build.perk_ids.len() == 9 && build.primary_style != 0 && build.sub_style != 0 {
            if let Err(e) = shared.client.import_runes(
                &champ_name,
                build.primary_style,
                build.sub_style,
                &build.perk_ids,
            ) {
                return Ok(ImportResult {
                    ok: false,
                    message: format!("Rune import failed: {e}"),
                    champion_id,
                    role,
                    mode: norm,
                });
            }
            notes.push("rune page updated".to_string());
        } else {
            notes.push("Runes skipped: no rune data for this mode".to_string());
        }

        // Item set.
        let blocks = item_set_blocks(&build);
        if blocks.is_empty() {
            notes.push("Item set skipped: no items in build".to_string());
        } else {
            match shared.client.import_item_set(&champ_name, build.champion_id, blocks) {
                Ok(()) => notes.push("item set updated".to_string()),
                Err(e) => notes.push(format!("Item set skipped: {e}")),
            }
        }

        Ok(ImportResult {
            ok: true,
            message: notes.join("; "),
            champion_id,
            role,
            mode: norm,
        })
    })
    .await
    .map_err(join_err)?
}

// --------------------------------------------------------------------------- //
// LCU monitor
// --------------------------------------------------------------------------- //

fn queue_id_from_session(session: &Value) -> Option<i64> {
    let gd = session.get("gameData");
    let queue = gd
        .and_then(|g| g.get("queue"))
        .or_else(|| session.get("queue"))?;
    queue.get("id").and_then(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.parse().ok())))
}

fn monitor_loop(app: AppHandle, shared: Arc<Shared>) {
    let mut last_status: Option<StatusInfo> = None;
    let mut last_sel: Option<Option<Selection>> = None;
    let mut last_game: Option<Option<GameInfo>> = None;
    let mut last_phase = String::new();

    loop {
        let mut status = StatusInfo {
            state: "disconnected".to_string(),
            text: "Waiting for League client…".to_string(),
        };
        let mut sel: Option<Selection> = None;
        let mut game: Option<GameInfo> = None;

        if shared.client.connected() || shared.client.connect() {
            let phase = shared.client.gameflow_phase();
            if phase != last_phase {
                let was_in_game = last_phase == "InProgress" || last_phase == "Reconnect";
                let now_in_game = phase == "InProgress" || phase == "Reconnect";
                if let Some(win) = app.get_webview_window("main") {
                    if phase == "ChampSelect" || phase == "InProgress" || phase == "Reconnect" {
                        let _ = win.show();
                        let _ = win.unminimize();
                        let _ = win.set_always_on_top(phase == "ChampSelect");
                        let _ = win.set_focus();
                    } else {
                        let _ = win.set_always_on_top(false);
                    }
                }
                if was_in_game && !now_in_game {
                    // The match just ended: fetch the result once it shows up in history.
                    let pg_shared = shared.clone();
                    let pg_handle = app.clone();
                    thread::spawn(move || {
                        for _ in 0..6 {
                            thread::sleep(Duration::from_secs(5));
                            if let Ok(analysis) = build_post_game(&pg_shared) {
                                let gid = analysis.game.game_id;
                                let already = pg_shared
                                    .last_postgame_id
                                    .lock()
                                    .map(|g| *g == gid)
                                    .unwrap_or(false);
                                if gid != 0 && !already {
                                    if let Ok(mut g) = pg_shared.last_postgame_id.lock() {
                                        *g = gid;
                                    }
                                    let _ = pg_handle.emit("postgame", analysis);
                                    break;
                                }
                            }
                        }
                    });
                }
                last_phase = phase.clone();
            }
            match phase.as_str() {
                "ChampSelect" => {
                    // The champion-select session itself has no queue id, so read
                    // it from the gameflow session to pick the right build source.
                    let session = shared.client.champ_select_session();
                    let queue_id = shared
                        .client
                        .gameflow_session()
                        .as_ref()
                        .and_then(queue_id_from_session)
                        .unwrap_or(0);
                    if let Some(s) = session.as_ref() {
                        sel = Some(parse_selection(s, queue_id));
                    }
                    if let Some(s) = &mut sel {
                        shared.enrich_selection(s);
                    }
                    status = StatusInfo {
                        state: "champ_select".to_string(),
                        text: "Connected · Champion select".to_string(),
                    };
                }
                "InProgress" | "Reconnect" => {
                    let summoner = shared.client.get_current_summoner();
                    let session = shared.client.gameflow_session();
                    let mut g = parse_game(session.as_ref(), summoner.as_ref());
                    let needs_live = match &g {
                        None => true,
                        Some(info) => info.me.is_none() || info.players.iter().any(|p| p.position.is_none()),
                    };
                    let mut timers: Option<GameTimers> = None;
                    if needs_live {
                        if let Some(data) = shared.try_static() {
                            let live_data = shared.client.live_client_data();
                            timers = live_data.as_ref().and_then(parse_live_timers);
                            if let Some(live) = parse_live_game(live_data.as_ref(), summoner.as_ref(), &data) {
                                g = Some(match g {
                                    Some(base) => enrich_game(base, live),
                                    None => live,
                                });
                            }
                        }
                    }
                    if timers.is_none() {
                        let live_data = shared.client.live_client_data();
                        timers = live_data.as_ref().and_then(parse_live_timers);
                    }
                    if let Some(info) = &mut g {
                        if timers.is_some() {
                            info.timers = timers;
                        }
                        shared.enrich_scout_game(info);
                    }
                    game = g;
                    status = StatusInfo {
                        state: "in_game".to_string(),
                        text: format!("Connected · {phase}"),
                    };
                }
                other => {
                    status = StatusInfo {
                        state: "connected".to_string(),
                        text: format!("Connected · {other}"),
                    };
                }
            }
        }

        if last_status.as_ref() != Some(&status) {
            let _ = app.emit("status", &status);
            last_status = Some(status.clone());
        }
        if last_sel.as_ref() != Some(&sel) {
            let _ = app.emit("selection", &sel);
            last_sel = Some(sel.clone());
        }
        if last_game.as_ref() != Some(&game) {
            let _ = app.emit("game", &game);
            last_game = Some(game.clone());
        }
        if let Ok(mut snap) = shared.snapshot.lock() {
            snap.status = status;
            snap.selection = sel;
            snap.game = game;
        }

        thread::sleep(Duration::from_millis(1000));
    }
}

// --------------------------------------------------------------------------- //
// Entry point
// --------------------------------------------------------------------------- //

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _shortcut, event| {
                    if event.state() == tauri_plugin_global_shortcut::ShortcutState::Pressed {
                        flip_overlay(app);
                    }
                })
                .build(),
        )
        .setup(|app| {
            let root = cache_root();
            let _ = std::fs::create_dir_all(&root);
            let settings = load_settings(&root);
            let shared = Arc::new(Shared::new(root, settings.clone()));
            apply_hotkey(app.handle(), &settings);
            if let Some(win) = app.get_webview_window("overlay") {
                let _ = win.set_always_on_top(settings.overlay_always_on_top);
            }

            // Load Data Dragon data in the background; commands wait on it.
            let loader_shared = shared.clone();
            let loader_handle = app.handle().clone();
            thread::spawn(move || {
                let res = StaticData::load(&loader_shared.cache_root).map(Arc::new);
                let ok = res.is_ok();
                {
                    let (lock, cv) = &*loader_shared.static_cell;
                    if let Ok(mut guard) = lock.lock() {
                        *guard = Some(res);
                        cv.notify_all();
                    }
                }
                let _ = loader_handle.emit("static-ready", ok);
            });

            // League client poller.
            let monitor_shared = shared.clone();
            let monitor_handle = app.handle().clone();
            thread::spawn(move || monitor_loop(monitor_handle, monitor_shared));

            app.manage(shared);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            bootstrap,
            get_build,
            get_matchup_build,
            get_matchups,
            get_match_history,
            get_champion_details,
            get_post_game_analysis,
            get_profile,
            get_settings,
            save_settings,
            toggle_overlay,
            import_build,
            get_snapshot
        ])
        .run(tauri::generate_context!())
        .expect("error while running LoL Companion");
}
