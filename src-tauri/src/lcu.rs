use crate::models::*;
use crate::static_data::StaticData;
use regex::Regex;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const CLIENT_PROCESS: &str = "LeagueClientUx.exe";
pub const RUNE_PAGE_PREFIX: &str = "Companion";

#[derive(Clone, Debug)]
pub struct Credentials {
    pub port: u16,
    pub token: String,
}

impl Credentials {
    pub fn base_url(&self) -> String {
        format!("https://127.0.0.1:{}", self.port)
    }
}

fn fallback_lockfiles() -> [PathBuf; 2] {
    [
        PathBuf::from(r"C:\Riot Games\League of Legends\lockfile"),
        PathBuf::from(r"D:\Riot Games\League of Legends\lockfile"),
    ]
}

fn creds_from_lockfile(path: &Path) -> Option<Credentials> {
    let text = std::fs::read_to_string(path).ok()?;
    let parts: Vec<&str> = text.trim().split(':').collect();
    if parts.len() < 4 {
        return None;
    }
    let port: u16 = parts[2].parse().ok()?;
    Some(Credentials { port, token: parts[3].to_string() })
}

pub fn find_credentials() -> Option<Credentials> {
    static PORT_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"--app-port=(\d+)").unwrap());
    static TOKEN_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"--remoting-auth-token=([\w-]+)").unwrap());

    // 1) start from a persistent sysinfo System; refresh all processes
    let mut sys = sysinfo::System::new_all();
    sys.refresh_all();
    for (_pid, proc_) in sys.processes() {
        let pname = proc_.name().to_string_lossy();
        if pname != CLIENT_PROCESS {
            continue;
        }
        // command line (works when we have the same privileges as the client)
        let cmd: String = proc_
            .cmd()
            .iter()
            .map(|s| s.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(" ");
        if let (Some(p), Some(t)) = (PORT_RE.captures(&cmd), TOKEN_RE.captures(&cmd)) {
            if let Ok(port) = p.get(1).unwrap().as_str().parse::<u16>() {
                return Some(Credentials {
                    port,
                    token: t.get(1).unwrap().as_str().to_string(),
                });
            }
        }
        // 2) lockfile next to the executable, then well-known install paths
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Some(exe) = proc_.exe() {
            if let Some(dir) = exe.parent() {
                candidates.push(dir.join("lockfile"));
            }
        }
        candidates.extend(fallback_lockfiles());
        for path in candidates {
            if let Some(c) = creds_from_lockfile(&path) {
                return Some(c);
            }
        }
    }
    // 3) fallback paths even without a visible process entry
    for path in fallback_lockfiles() {
        if let Some(c) = creds_from_lockfile(&path) {
            return Some(c);
        }
    }
    None
}

fn scalar_string(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn as_i64(v: &Value) -> i64 {
    match v {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)).unwrap_or(0),
        Value::String(s) => s.parse::<i64>().unwrap_or(0),
        _ => 0,
    }
}

fn as_f64(v: &Value) -> f64 {
    match v {
        Value::Number(n) => n.as_f64().unwrap_or(0.0),
        Value::String(s) => s.parse::<f64>().unwrap_or(0.0),
        _ => 0.0,
    }
}

fn as_str<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(|x| x.as_str()).unwrap_or("")
}

fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Number(n)) => n.as_i64().map(|x| x != 0).unwrap_or(true),
        _ => true,
    }
}

pub fn normalize_position(value: &str) -> Option<String> {
    let v = value.trim().to_lowercase();
    let out = match v.as_str() {
        "top" => "top",
        "jungle" => "jungle",
        "middle" | "mid" => "middle",
        "bottom" | "bot" | "adc" => "bottom",
        "utility" | "support" | "sup" => "utility",
        _ => return None,
    };
    Some(out.to_string())
}

// ---------------------------------------------------------------------------
// Champ select parsing
// ---------------------------------------------------------------------------
pub fn parse_selection(session: &Value, queue_id: i64) -> Selection {
    let cell = session.get("localPlayerCellId").map(as_i64).unwrap_or(-1);
    let my_team = session.get("myTeam").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    let their_team = session.get("theirTeam").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    let me = my_team.iter().find(|p| p.get("cellId").map(as_i64) == Some(cell));
    let position = me
        .and_then(|p| p.get("assignedPosition").and_then(|v| v.as_str()))
        .and_then(normalize_position);
    let my_cell_ids: HashSet<i64> = my_team.iter().filter_map(|p| p.get("cellId").map(as_i64)).collect();

    let mut champion_id: i64 = 0;
    let mut locked = false;
    if let Some(groups) = session.get("actions").and_then(|v| v.as_array()) {
        for group in groups {
            if let Some(actions) = group.as_array() {
                for action in actions {
                    if action.get("actorCellId").map(as_i64) == Some(cell)
                        && as_str(action, "type") == "pick"
                        && action.get("championId").map(as_i64).unwrap_or(0) > 0
                    {
                        champion_id = action.get("championId").map(as_i64).unwrap_or(0);
                        locked = action.get("completed").and_then(|v| v.as_bool()).unwrap_or(false);
                    }
                }
            }
        }
    }
    if champion_id == 0 {
        if let Some(me) = me {
            let cid = me.get("championId").map(as_i64).unwrap_or(0);
            let intent = me.get("championPickIntent").map(as_i64).unwrap_or(0);
            champion_id = if cid != 0 { cid } else { intent };
            locked = cid != 0;
        }
    }

    let mut enemies: Vec<i64> = Vec::new();
    let mut seen: HashSet<i64> = HashSet::new();
    for p in &their_team {
        let cid = {
            let a = p.get("championId").map(as_i64).unwrap_or(0);
            if a != 0 { a } else { p.get("championPickIntent").map(as_i64).unwrap_or(0) }
        };
        if cid != 0 && seen.insert(cid) {
            enemies.push(cid);
        }
    }
    if let Some(groups) = session.get("actions").and_then(|v| v.as_array()) {
        for group in groups {
            if let Some(actions) = group.as_array() {
                for action in actions {
                    if as_str(action, "type") == "pick"
                        && action.get("championId").map(as_i64).unwrap_or(0) > 0
                        && !my_cell_ids.contains(&action.get("actorCellId").map(as_i64).unwrap_or(-1))
                    {
                        let cid = action.get("championId").map(as_i64).unwrap_or(0);
                        if seen.insert(cid) {
                            enemies.push(cid);
                        }
                    }
                }
            }
        }
    }

    let mut scout: Vec<ScoutPlayer> = Vec::new();
    for (team, is_ally) in [(&my_team, true), (&their_team, false)] {
        for p in team {
            let pc = p.get("cellId").map(as_i64).unwrap_or(-1);
            let cid = p.get("championId").map(as_i64).unwrap_or(0);
            let intent = p.get("championPickIntent").map(as_i64).unwrap_or(0);
            scout.push(ScoutPlayer {
                champion_id: if cid != 0 { cid } else { intent },
                position: p
                    .get("assignedPosition")
                    .and_then(|v| v.as_str())
                    .and_then(normalize_position),
                name: String::new(),
                is_ally,
                is_me: is_ally && pc == cell,
                puuid: as_str(p, "puuid").to_string(),
                summoner_id: scalar_string(p.get("summonerId").unwrap_or(&Value::Null)).unwrap_or_default(),
                rank: String::new(),
                win_rate: None,
                games: 0,
            });
        }
    }

    Selection {
        champion_id,
        position,
        locked,
        enemies,
        queue_id,
        mode: mode_for_queue(queue_id).to_string(),
        scout,
    }
}

/// Live-client timers derived from game events (seconds of game time).
pub fn parse_live_timers(live: &Value) -> Option<GameTimers> {
    let gd = live.get("gameData")?;
    let game_time = gd.get("gameTime").and_then(|v| v.as_f64())?;
    let mut last_dragon: Option<f64> = None;
    let mut last_baron: Option<f64> = None;
    let mut herald_killed = false;
    if let Some(events) = live.get("events").and_then(|v| v.as_array()) {
        for ev in events {
            let name = ev.get("EventName").and_then(|v| v.as_str()).unwrap_or("");
            let t = ev.get("EventTime").and_then(|v| v.as_f64()).unwrap_or(0.0);
            match name {
                "DragonKill" => {
                    last_dragon = Some(last_dragon.map(|p| p.max(t)).unwrap_or(t));
                }
                "BaronKill" => {
                    last_baron = Some(last_baron.map(|p| p.max(t)).unwrap_or(t));
                }
                "HeraldKill" => herald_killed = true,
                _ => {}
            }
        }
    }
    let dragon_at = Some(last_dragon.map(|t| t + 300.0).unwrap_or(300.0));
    let baron_at = Some(last_baron.map(|t| t + 360.0).unwrap_or(1200.0));
    let herald_at = if herald_killed || game_time > 1200.0 { None } else { Some(840.0) };
    let grubs_at = if game_time > 840.0 { None } else { Some(300.0) };
    Some(GameTimers {
        game_time,
        dragon_at,
        baron_at,
        herald_at,
        grubs_at,
    })
}

// ---------------------------------------------------------------------------
// In-game parsing
// ---------------------------------------------------------------------------
#[derive(Clone)]
struct Entry {
    summoner_id: Option<String>,
    puuid: Option<String>,
    side: Option<i64>,
    team: Option<Value>,
    champion_id: i64,
    position: Option<String>,
    name: String,
}

pub fn parse_game(session: Option<&Value>, summoner: Option<&Value>) -> Option<GameInfo> {
    let session = session?;
    if !session.is_object() {
        return None;
    }
    let data = match session.get("gameData") {
        Some(v) if v.is_object() => v,
        _ => session,
    };
    let queue = match data.get("queue") {
        Some(v) if v.is_object() => v,
        _ => match session.get("queue") {
            Some(v) if v.is_object() => v,
            _ => &Value::Null,
        },
    };
    let queue_id = queue.get("id").map(as_i64).unwrap_or(0);
    let game_id = data.get("gameId").map(as_i64).unwrap_or(0);

    let mut entries: Vec<Entry> = Vec::new();
    let mut sid_map: HashMap<String, usize> = HashMap::new();
    let mut puuid_map: HashMap<String, usize> = HashMap::new();

    fn touch(
        p: &Value,
        side: Option<i64>,
        entries: &mut Vec<Entry>,
        sid_map: &mut HashMap<String, usize>,
        puuid_map: &mut HashMap<String, usize>,
    ) {
        if !p.is_object() {
            return;
        }
        let sid = p.get("summonerId").and_then(scalar_string);
        let pu = p.get("puuid").and_then(scalar_string);
        let mut idx: Option<usize> = None;
        if let Some(s) = &sid {
            idx = sid_map.get(s).copied();
        }
        if idx.is_none() {
            if let Some(u) = &pu {
                idx = puuid_map.get(u).copied();
            }
        }
        let idx = match idx {
            Some(i) => i,
            None => {
                entries.push(Entry {
                    summoner_id: None,
                    puuid: None,
                    side: None,
                    team: None,
                    champion_id: 0,
                    position: None,
                    name: String::new(),
                });
                entries.len() - 1
            }
        };
        let e = &mut entries[idx];
        if let Some(s) = &sid {
            if e.summoner_id.is_none() {
                e.summoner_id = Some(s.clone());
            }
            sid_map.insert(s.clone(), idx);
        }
        if let Some(u) = &pu {
            if e.puuid.is_none() {
                e.puuid = Some(u.clone());
            }
            puuid_map.insert(u.clone(), idx);
        }
        if e.side.is_none() && side.is_some() {
            e.side = side;
        }
        if let Some(team) = p.get("team") {
            if !team.is_null() && e.team.is_none() {
                e.team = Some(team.clone());
            }
        }
        let cid = p.get("championId").map(as_i64).unwrap_or(0);
        if cid > 0 {
            e.champion_id = cid;
        }
        let pos = p
            .get("assignedPosition")
            .and_then(|v| v.as_str())
            .and_then(normalize_position)
            .or_else(|| {
                p.get("selectedPosition")
                    .and_then(|v| v.as_str())
                    .and_then(normalize_position)
            });
        if pos.is_some() {
            e.position = pos;
        }
        if e.name.is_empty() {
            for key in ["summonerName", "gameName", "riotId", "displayName"] {
                if let Some(s) = p.get(key).and_then(|v| v.as_str()) {
                    if !s.is_empty() {
                        e.name = s.to_string();
                        break;
                    }
                }
            }
        }
    }

    for p in data.get("teamOne").and_then(|v| v.as_array()).into_iter().flatten() {
        touch(p, Some(1), &mut entries, &mut sid_map, &mut puuid_map);
    }
    for p in data.get("teamTwo").and_then(|v| v.as_array()).into_iter().flatten() {
        touch(p, Some(2), &mut entries, &mut sid_map, &mut puuid_map);
    }
    for p in data
        .get("playerChampionSelections")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
    {
        touch(p, None, &mut entries, &mut sid_map, &mut puuid_map);
    }

    let summ = summoner.filter(|s| s.is_object());
    let me_sid = summ.and_then(|s| s.get("summonerId")).and_then(scalar_string);
    let me_puuid = summ.map(|s| as_str(s, "puuid").to_string()).unwrap_or_default();
    let mut me_names: HashSet<String> = HashSet::new();
    if let Some(s) = summ {
        for key in ["gameName", "displayName"] {
            let n = as_str(s, key).trim().to_lowercase();
            if !n.is_empty() {
                me_names.insert(n);
            }
        }
    }

    let mut me_key: Option<usize> = None;
    if let Some(sid) = &me_sid {
        me_key = sid_map.get(sid).copied();
    }
    if me_key.is_none() && !me_puuid.is_empty() {
        me_key = puuid_map.get(&me_puuid).copied();
    }
    if me_key.is_none() && !me_names.is_empty() {
        for (i, e) in entries.iter().enumerate() {
            let n = e.name.to_lowercase();
            if !n.is_empty() {
                let base = n.split('#').next().unwrap_or("").to_string();
                if me_names.contains(&n) || me_names.contains(&base) {
                    me_key = Some(i);
                    break;
                }
            }
        }
    }

    let my_side = me_key.and_then(|k| entries[k].side);
    let my_team = me_key.and_then(|k| entries[k].team.clone());
    let mut my_side = my_side;
    if my_side.is_none() {
        if let Some(team) = &my_team {
            for e in &entries {
                if e.side.is_some() && e.team.as_ref() == Some(team) {
                    my_side = e.side;
                    break;
                }
            }
        }
    }

    let mut players: Vec<GamePlayer> = Vec::new();
    let mut me_player: Option<GamePlayer> = None;
    for (i, e) in entries.iter().enumerate() {
        if e.champion_id == 0 {
            continue;
        }
        let ally = if e.side.is_some() && my_side.is_some() {
            e.side == my_side
        } else if e.team.is_some() && my_team.is_some() {
            e.team == my_team
        } else {
            false
        };
        let is_me = Some(i) == me_key;
        let p = GamePlayer {
            champion_id: e.champion_id,
            position: e.position.clone(),
            is_ally: ally || is_me,
            is_me,
            name: e.name.clone(),
            puuid: e.puuid.clone().unwrap_or_default(),
            rank: String::new(),
            win_rate: None,
            games: 0,
        };
        if is_me {
            me_player = Some(p.clone());
        }
        players.push(p);
    }
    if players.is_empty() {
        return None;
    }
    players.sort_by_key(|p| (!p.is_me, !p.is_ally));
    Some(GameInfo {
        game_id,
        queue_id,
        mode: mode_for_queue(queue_id).to_string(),
        me: me_player,
        players,
        timers: None,
    })
}

pub fn parse_live_game(live: Option<&Value>, summoner: Option<&Value>, data: &StaticData) -> Option<GameInfo> {
    let live = live?;
    let raw_players = live.get("allPlayers")?.as_array()?;
    if raw_players.is_empty() {
        return None;
    }
    struct P {
        cid: i64,
        pos: Option<String>,
        team: String,
        riot: String,
        name: String,
    }
    let mut parsed: Vec<P> = Vec::new();
    for p in raw_players {
        if !p.is_object() {
            continue;
        }
        let cname = as_str(p, "championName");
        if cname.is_empty() {
            continue;
        }
        let Some((cid, _)) = data.find_champion(cname) else { continue };
        parsed.push(P {
            cid,
            pos: normalize_position(as_str(p, "position")),
            team: as_str(p, "team").to_string(),
            riot: as_str(p, "riotId").to_string(),
            name: as_str(p, "summonerName").to_string(),
        });
    }
    if parsed.is_empty() {
        return None;
    }
    let summ = summoner.filter(|s| s.is_object());
    let active = live.get("activePlayer").filter(|v| v.is_object());
    let mut my_riot = active.map(|a| as_str(a, "riotId").to_string()).unwrap_or_default();
    if my_riot.is_empty() {
        let gname = summ.map(|s| as_str(s, "gameName").to_string()).filter(|s| !s.is_empty())
            .or_else(|| summ.map(|s| as_str(s, "displayName").to_string()).filter(|s| !s.is_empty()))
            .unwrap_or_default();
        let tag = summ.map(|s| as_str(s, "tagLine").to_string()).unwrap_or_default();
        if !gname.is_empty() && !tag.is_empty() {
            my_riot = format!("{gname}#{tag}");
        }
    }
    let my_name = active
        .map(|a| as_str(a, "summonerName").to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| summ.map(|s| as_str(s, "displayName").to_string()).filter(|s| !s.is_empty()))
        .or_else(|| summ.map(|s| as_str(s, "gameName").to_string()).filter(|s| !s.is_empty()))
        .unwrap_or_default();

    let mut me_idx: Option<usize> = None;
    if !my_riot.is_empty() {
        me_idx = parsed.iter().position(|x| !x.riot.is_empty() && x.riot == my_riot);
    }
    if me_idx.is_none() && !my_name.is_empty() {
        let low = my_name.to_lowercase();
        me_idx = parsed.iter().position(|x| !x.name.is_empty() && x.name.to_lowercase() == low);
    }
    let my_team = me_idx.map(|i| parsed[i].team.clone()).unwrap_or_default();

    let mut players: Vec<GamePlayer> = Vec::new();
    let mut me_player: Option<GamePlayer> = None;
    for (i, x) in parsed.iter().enumerate() {
        let is_me = Some(i) == me_idx;
        let ally = !my_team.is_empty() && x.team == my_team;
        let p = GamePlayer {
            champion_id: x.cid,
            position: x.pos.clone(),
            is_ally: ally || is_me,
            is_me,
            name: x.name.clone(),
            puuid: String::new(),
            rank: String::new(),
            win_rate: None,
            games: 0,
        };
        if is_me {
            me_player = Some(p.clone());
        }
        players.push(p);
    }
    players.sort_by_key(|p| (!p.is_me, !p.is_ally));
    let game_id = live.get("gameData").and_then(|g| g.get("gameId")).map(as_i64).unwrap_or(0);
    Some(GameInfo {
        game_id,
        queue_id: 0,
        mode: mode_for_queue(0).to_string(),
        me: me_player,
        players,
        timers: None,
    })
}

pub fn enrich_game(mut base: GameInfo, live: GameInfo) -> GameInfo {
    if base.me.is_none() {
        if live.me.is_some() {
            return live;
        }
    }
    let mut pos_by_id: HashMap<i64, String> = HashMap::new();
    for p in &live.players {
        if let Some(pos) = &p.position {
            pos_by_id.insert(p.champion_id, pos.clone());
        }
    }
    if pos_by_id.is_empty() {
        return base;
    }
    let mut changed = false;
    for p in &mut base.players {
        if p.position.is_none() {
            if let Some(pos) = pos_by_id.get(&p.champion_id) {
                p.position = Some(pos.clone());
                changed = true;
            }
        }
    }
    if !changed {
        return base;
    }
    base.players.sort_by_key(|p| (!p.is_me, !p.is_ally));
    base.me = base.players.iter().find(|p| p.is_me).cloned().or(base.me);
    if base.queue_id == 0 {
        base.queue_id = live.queue_id;
    }
    base.mode = mode_for_queue(base.queue_id).to_string();
    base
}

// ---------------------------------------------------------------------------
// Client
// ---------------------------------------------------------------------------
pub struct LcuClient {
    creds: Mutex<Option<Credentials>>,
    http: reqwest::blocking::Client,
}

impl LcuClient {
    pub fn new() -> LcuClient {
        let http = reqwest::blocking::Client::builder()
            .danger_accept_invalid_certs(true)
            .timeout(Duration::from_secs(5))
            .pool_max_idle_per_host(4)
            .build()
            .expect("LCU http client");
        LcuClient { creds: Mutex::new(None), http }
    }

    pub fn connected(&self) -> bool {
        self.creds.lock().map(|c| c.is_some()).unwrap_or(false)
    }

    pub fn connect(&self) -> bool {
        let creds = find_credentials();
        let ok = creds.is_some();
        if let Ok(mut c) = self.creds.lock() {
            *c = creds;
        }
        ok
    }

    fn creds(&self) -> Option<Credentials> {
        self.creds.lock().ok().and_then(|c| c.clone())
    }

    fn clear_creds(&self) {
        if let Ok(mut c) = self.creds.lock() {
            *c = None;
        }
    }

    pub fn request(&self, method: reqwest::Method, path: &str, body: Option<&Value>, timeout: Duration) -> Result<reqwest::blocking::Response, String> {
        let creds = self.creds().ok_or_else(|| "League client not connected".to_string())?;
        let url = format!("{}{}", creds.base_url(), path);
        let mut req = self.http.request(method, url).basic_auth("riot", Some(creds.token.clone())).timeout(timeout);
        if let Some(b) = body {
            req = req.json(b);
        }
        match req.send() {
            Ok(r) => Ok(r),
            Err(e) => {
                self.clear_creds();
                Err(format!("Lost connection to League client ({})", e.without_url()))
            }
        }
    }

    pub fn get_json(&self, path: &str) -> Result<Option<Value>, String> {
        let r = self.request(reqwest::Method::GET, path, None, Duration::from_secs(4))?;
        if r.status().as_u16() == 404 {
            return Ok(None);
        }
        if !r.status().is_success() {
            return Err(format!("GET {path} -> HTTP {}", r.status().as_u16()));
        }
        r.json::<Value>().map(Some).map_err(|e| format!("Invalid JSON from {path}: {e}"))
    }

    pub fn gameflow_phase(&self) -> String {
        match self.get_json("/lol-gameflow/v1/gameflow-phase") {
            Ok(Some(Value::String(s))) => s,
            _ => "None".to_string(),
        }
    }

    pub fn champ_select_session(&self) -> Option<Value> {
        self.get_json("/lol-champ-select/v1/session").ok().flatten()
    }

    pub fn gameflow_session(&self) -> Option<Value> {
        self.get_json("/lol-gameflow/v1/session").ok().flatten()
    }

    pub fn live_client_data(&self) -> Option<Value> {
        let r = self
            .http
            .get("https://127.0.0.1:2999/liveclientdata/allgamedata")
            .timeout(Duration::from_secs(2))
            .send()
            .ok()?;
        if !r.status().is_success() {
            return None;
        }
        r.json::<Value>().ok()
    }

    pub fn get_current_summoner(&self) -> Option<Value> {
        self.get_json("/lol-summoner/v1/current-summoner").ok().flatten()
    }

    pub fn set_spells(&self, spell1: i64, spell2: i64) -> Result<(), String> {
        let body = json!({"spell1Id": spell1, "spell2Id": spell2});
        let r = self.request(
            reqwest::Method::PATCH,
            "/lol-champ-select/v1/session/my-selection",
            Some(&body),
            Duration::from_secs(4),
        )?;
        if !r.status().is_success() {
            return Err(format!(
                "Could not set spells (HTTP {}) - only possible during champion select",
                r.status().as_u16()
            ));
        }
        Ok(())
    }

    pub fn import_runes(&self, name: &str, primary_style: i64, sub_style: i64, perk_ids: &[i64]) -> Result<(), String> {
        let pages = self.get_json("/lol-perks/v1/pages").ok().flatten();
        if let Some(Value::Array(pages)) = pages {
            for page in pages {
                let pname = as_str(&page, "name");
                let deletable = page.get("isDeletable").and_then(|v| v.as_bool()).unwrap_or(true);
                if pname.starts_with(RUNE_PAGE_PREFIX) && deletable {
                    if let Some(id) = page.get("id").and_then(scalar_string) {
                        let _ = self.request(
                            reqwest::Method::DELETE,
                            &format!("/lol-perks/v1/pages/{id}"),
                            None,
                            Duration::from_secs(4),
                        );
                    }
                }
            }
        }
        let short_name: String = format!("{RUNE_PAGE_PREFIX} {name}").chars().take(25).collect();
        let body = json!({
            "name": short_name,
            "primaryStyleId": primary_style,
            "subStyleId": sub_style,
            "selectedPerkIds": perk_ids,
            "current": true,
        });
        let r = self.request(reqwest::Method::POST, "/lol-perks/v1/pages", Some(&body), Duration::from_secs(5))?;
        if !r.status().is_success() {
            let status = r.status().as_u16();
            let detail = r
                .json::<Value>()
                .ok()
                .and_then(|v| v.get("message").and_then(|m| m.as_str()).map(|s| s.to_string()))
                .unwrap_or_else(|| "unknown error".to_string());
            return Err(format!("Rune import failed (HTTP {status}): {detail}"));
        }
        Ok(())
    }

    pub fn import_item_set(&self, title: &str, champion_id: i64, blocks: Vec<Value>) -> Result<(), String> {
        let summoner = self.get_current_summoner();
        let sid = summoner
            .as_ref()
            .and_then(|s| s.get("summonerId").and_then(scalar_string).or_else(|| s.get("puuid").and_then(scalar_string)));
        let Some(sid) = sid else { return Err("Could not determine current summoner".to_string()) };
        let path = format!("/lol-item-sets/v1/item-sets/{sid}/sets");
        let existing: Vec<Value> = match self.get_json(&path) {
            Ok(Some(Value::Array(a))) => a,
            Ok(Some(Value::Object(mut o))) => match o.remove("itemSets") {
                Some(Value::Array(a)) => a,
                _ => Vec::new(),
            },
            _ => Vec::new(),
        };
        let mut kept: Vec<Value> = Vec::new();
        for s in existing {
            let sname = as_str(&s, "title");
            let champs = s.get("associatedChampions").and_then(|v| v.as_array());
            let is_ours = sname.starts_with(RUNE_PAGE_PREFIX)
                && champs
                    .map(|c| c.len() == 1 && c[0].as_i64() == Some(champion_id))
                    .unwrap_or(false);
            if !is_ours {
                kept.push(s);
            }
        }
        let set_title: String = format!("{RUNE_PAGE_PREFIX} {title}").chars().take(45).collect();
        let new_set = json!({
            "title": set_title,
            "type": "custom",
            "map": "any",
            "associatedChampions": [champion_id],
            "associatedMaps": [11],
            "sortrank": 0,
            "startedFrom": "blank",
            "blocks": blocks,
        });
        kept.push(new_set);
        let ts = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
        let payload = json!({"sets": kept, "timestamp": ts});
        let r = self.request(reqwest::Method::PUT, &path, Some(&payload), Duration::from_secs(5))?;
        if !r.status().is_success() {
            let status = r.status().as_u16();
            let detail = r
                .json::<Value>()
                .ok()
                .and_then(|v| v.get("message").and_then(|m| m.as_str()).map(|s| s.to_string()))
                .unwrap_or_else(|| "unknown error".to_string());
            return Err(format!("Item set import failed (HTTP {status}): {detail}"));
        }
        Ok(())
    }

    fn pick_queue(mut queue_map: serde_json::Map<String, Value>) -> Option<Value> {
        for key in ["RANKED_SOLO_5x5", "RANKED_FLEX_SR"] {
            if let Some(v) = queue_map.remove(key) {
                if v.is_object() {
                    return Some(v);
                }
            }
        }
        queue_map.into_values().find(|v| {
            v.get("tier")
                .and_then(|t| t.as_str())
                .map(|s| !s.is_empty())
                .unwrap_or(false)
        })
    }

    /// Ranked info for a player. Tries the puuid first, then the summoner id.
    pub fn ranked_info(&self, puuid: &str, summoner_id: &str) -> ScoutInfo {
        let mut keys: Vec<String> = Vec::new();
        if !puuid.is_empty() {
            keys.push(puuid.to_string());
        }
        if !summoner_id.is_empty() {
            keys.push(summoner_id.to_string());
        }
        for key in keys {
            let Ok(Some(data)) = self.get_json(&format!("/lol-ranked/v1/ranked-stats/{key}")) else {
                continue;
            };
            let queue = data
                .get("queueMap")
                .and_then(|v| v.as_object())
                .cloned()
                .and_then(Self::pick_queue)
                .or_else(|| data.get("RANKED_SOLO_5x5").cloned())
                .or_else(|| data.get("RANKED_FLEX_SR").cloned());
            let Some(queue) = queue else { continue };
            let tier = queue.get("tier").and_then(|v| v.as_str()).unwrap_or("");
            if tier.is_empty() {
                continue;
            }
            let division = queue.get("division").and_then(|v| v.as_str()).unwrap_or("");
            let lp = queue.get("leaguePoints").map(as_i64).unwrap_or(0);
            let wins = queue.get("wins").map(as_i64).unwrap_or(0);
            let losses = queue.get("losses").map(as_i64).unwrap_or(0);
            let mut tier_title = tier.to_lowercase();
            if let Some(c) = tier_title.get_mut(0..1) {
                c.make_ascii_uppercase();
            }
            let mut rank = tier_title;
            if !division.is_empty() {
                rank.push(' ');
                rank.push_str(division);
            }
            rank.push_str(&format!(" · {lp} LP"));
            let total = wins + losses;
            let win_rate = if total > 0 {
                Some(wins as f64 / total as f64 * 100.0)
            } else {
                None
            };
            return ScoutInfo { name: String::new(), rank, win_rate, games: total };
        }
        ScoutInfo { name: String::new(), rank: "Unranked".to_string(), win_rate: None, games: 0 }
    }

    /// Riot ID (Name#TAG) for a player, best effort.
    pub fn summoner_name(&self, puuid: &str, summoner_id: &str) -> String {
        if !puuid.is_empty() {
            if let Ok(Some(s)) = self.get_json(&format!("/lol-summoner/v2/summoners/puuid/{puuid}")) {
                let g = s.get("gameName").and_then(|v| v.as_str()).unwrap_or("");
                let tag = s.get("tagLine").and_then(|v| v.as_str()).unwrap_or("");
                if !g.is_empty() {
                    return if tag.is_empty() { g.to_string() } else { format!("{g}#{tag}") };
                }
            }
        }
        if !summoner_id.is_empty() {
            if let Ok(Some(s)) = self.get_json(&format!("/lol-summoner/v1/summoners/{summoner_id}")) {
                let d = s.get("displayName").and_then(|v| v.as_str()).unwrap_or("");
                if !d.is_empty() {
                    return d.to_string();
                }
                let g = s.get("gameName").and_then(|v| v.as_str()).unwrap_or("");
                let tag = s.get("tagLine").and_then(|v| v.as_str()).unwrap_or("");
                if !g.is_empty() {
                    return if tag.is_empty() { g.to_string() } else { format!("{g}#{tag}") };
                }
            }
        }
        String::new()
    }

    pub fn get_match_history(&self) -> Result<Vec<MatchResult>, String> {
        let my_puuid = self
            .get_current_summoner()
            .and_then(|s| s.get("puuid").and_then(scalar_string))
            .unwrap_or_default();
        let data = self.get_json("/lol-match-history/v1/games")?.unwrap_or(Value::Null);
        let games: Vec<Value> = match &data {
            Value::Array(a) => a.clone(),
            Value::Object(o) => match o.get("games") {
                Some(Value::Array(a)) => a.clone(),
                Some(Value::Object(g)) => g.get("games").and_then(|v| v.as_array()).cloned().unwrap_or_default(),
                _ => Vec::new(),
            },
            _ => Vec::new(),
        };
        let mut out: Vec<MatchResult> = Vec::new();
        for g in games {
            if !g.is_object() {
                continue;
            }
            let participants = g.get("participants").and_then(|v| v.as_array()).cloned().unwrap_or_default();
            let me = if my_puuid.is_empty() {
                None
            } else {
                participants.iter().find(|p| as_str(p, "puuid") == my_puuid)
            };
            let me = me
                .or_else(|| {
                    participants
                        .iter()
                        .find(|p| truthy(p.get("summonerName")) || truthy(p.get("puuid")))
                })
                .or_else(|| participants.first());
            let Some(me) = me else { continue };
            let stats = me.get("stats").cloned().unwrap_or(Value::Null);
            let item = |i: usize| -> i64 {
                let key = format!("item{i}");
                stats.get(&key).map(as_i64).unwrap_or(0)
            };
            let items: Vec<i64> = (0..7).map(item).collect();
            let spells = vec![me.get("spell1Id").map(as_i64).unwrap_or(0), me.get("spell2Id").map(as_i64).unwrap_or(0)];
            let runes = vec![
                me.get("perk0").map(as_i64).unwrap_or(0),
                me.get("perk1").map(as_i64).unwrap_or(0),
                me.get("perk2").map(as_i64).unwrap_or(0),
                me.get("perk3").map(as_i64).unwrap_or(0),
            ];
            let date = match g.get("gameCreation") {
                Some(Value::String(s)) => s.clone(),
                Some(Value::Number(n)) => n.to_string(),
                _ => String::new(),
            };
            let cs = stats.get("totalMinionsKilled").map(as_i64).unwrap_or(0)
                + stats.get("neutralMinionsKilled").map(as_i64).unwrap_or(0);
            let position = me
                .get("teamPosition")
                .or_else(|| me.get("individualPosition"))
                .and_then(|v| v.as_str())
                .and_then(normalize_position);
            out.push(MatchResult {
                game_id: g.get("gameId").map(as_i64).unwrap_or(0),
                game_type: as_str(&g, "gameType").to_string(),
                duration_sec: g.get("gameDuration").map(as_i64).unwrap_or(0),
                win: stats.get("win").and_then(|v| v.as_bool()).unwrap_or(false),
                champion_id: me.get("championId").map(as_i64).unwrap_or(0),
                kills: stats.get("kills").map(as_i64).unwrap_or(0),
                deaths: stats.get("deaths").map(as_i64).unwrap_or(0),
                assists: stats.get("assists").map(as_i64).unwrap_or(0),
                items,
                spells,
                runes,
                date,
                cs,
                gold: stats.get("goldEarned").map(as_i64).unwrap_or(0),
                damage: stats.get("totalDamageDealtToChampions").map(as_i64).unwrap_or(0),
                vision: stats.get("visionScore").map(as_i64).unwrap_or(0),
                queue_id: g.get("queueId").map(as_i64).unwrap_or(0),
                position,
                champion_name: as_str(me, "championName").to_string(),
            });
        }
        Ok(out)
    }
}
