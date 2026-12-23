use crate::models::*;
use crate::scraper::{build_url, counters_url, parse_build, parse_matchup_entries, synergy_url};
use crate::static_data::StaticData;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Fresh build data is reused for 2 hours; stale copies are kept as an
/// offline / op.gg-outage fallback.
const BUILD_TTL_SECS: u64 = 2 * 60 * 60;
/// Matchup (counters + synergy) freshness window.
const MATCHUP_TTL_SECS: u64 = 60 * 60;
const MAX_MEM_ENTRIES: usize = 160;

const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn safe_part(s: &str) -> String {
    let out: String = s
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' })
        .collect();
    if out.is_empty() {
        "auto".to_string()
    } else {
        out
    }
}

fn read_disk<T: for<'de> Deserialize<'de>>(path: &Path) -> Option<T> {
    let text = fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

fn write_disk<T: Serialize>(path: &Path, value: &T) {
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    if let Ok(text) = serde_json::to_string(value) {
        let _ = fs::write(path, text);
    }
}

#[derive(Serialize, Deserialize)]
struct DiskBuild {
    saved_at: u64,
    build: Build,
}

#[derive(Serialize, Deserialize)]
struct DiskMatchup {
    saved_at: u64,
    data: MatchupData,
}

struct MemEntry<T> {
    at: Instant,
    value: T,
}

pub struct Fetcher {
    http: reqwest::blocking::Client,
    cache_root: PathBuf,
    builds: Mutex<HashMap<String, MemEntry<Build>>>,
    matchups: Mutex<HashMap<String, MemEntry<MatchupData>>>,
}

impl Fetcher {
    pub fn new(cache_root: PathBuf) -> Fetcher {
        let http = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(15))
            .connect_timeout(Duration::from_secs(6))
            .pool_max_idle_per_host(8)
            .pool_idle_timeout(Duration::from_secs(90))
            .user_agent(UA)
            .build()
            .expect("build op.gg http client");
        Fetcher {
            http,
            cache_root,
            builds: Mutex::new(HashMap::new()),
            matchups: Mutex::new(HashMap::new()),
        }
    }

    pub fn cache_root(&self) -> &Path {
        &self.cache_root
    }

    /// Downloads an op.gg page with a short retry for transient 5xx errors.
    fn download(&self, url: &str) -> Result<String, String> {
        let mut last_err = String::from("Network error");
        for attempt in 0..3 {
            if attempt > 0 {
                thread::sleep(Duration::from_millis(500 * attempt as u64));
            }
            match self
                .http
                .get(url)
                .header(reqwest::header::ACCEPT, "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8")
                .header(reqwest::header::ACCEPT_LANGUAGE, "en-US,en;q=0.9")
                .send()
            {
                Ok(r) => {
                    let code = r.status().as_u16();
                    if code == 403 || code == 429 {
                        return Err(format!("Stats site refused the request (HTTP {code})."));
                    }
                    if r.status().is_success() {
                        return r.text().map_err(|e| format!("Could not read stats page: {e}"));
                    }
                    last_err = format!("Stats site returned HTTP {code} for {url}");
                    if code < 500 {
                        break;
                    }
                }
                Err(e) => {
                    last_err = format!("Network error: {}", e.without_url());
                }
            }
        }
        Err(last_err)
    }

    fn remember_build(&self, key: String, build: &Build) {
        if let Ok(mut map) = self.builds.lock() {
            if map.len() >= MAX_MEM_ENTRIES && !map.contains_key(&key) {
                map.clear();
            }
            map.insert(key, MemEntry { at: Instant::now(), value: build.clone() });
        }
    }

    fn remember_matchup(&self, key: String, data: &MatchupData) {
        if let Ok(mut map) = self.matchups.lock() {
            if map.len() >= MAX_MEM_ENTRIES && !map.contains_key(&key) {
                map.clear();
            }
            map.insert(key, MemEntry { at: Instant::now(), value: data.clone() });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn build_cached(
        &self,
        data: &StaticData,
        champion_id: i64,
        role: Option<&str>,
        mode: &str,
        enemy_id: Option<i64>,
        url: &str,
        force: bool,
    ) -> Result<Build, String> {
        // Enemy-specific builds only exist on the 5v5 (rift) pages.
        let enemy_key = if mode == "rift" { enemy_id } else { None };
        let role_key = safe_part(role.unwrap_or("auto"));
        let mem_key = format!("{mode}|{champion_id}|{role_key}|{}", enemy_key.map(|e| e.to_string()).unwrap_or_default());
        let file_name = match enemy_key {
            Some(e) => format!("{mode}_{champion_id}_{role_key}_vs_{e}.json"),
            None => format!("{mode}_{champion_id}_{role_key}.json"),
        };
        let disk_path = self.cache_root.join("builds").join(file_name);
        let now = now_secs();

        if !force {
            if let Ok(map) = self.builds.lock() {
                if let Some(entry) = map.get(&mem_key) {
                    if entry.at.elapsed().as_secs() < BUILD_TTL_SECS {
                        return Ok(entry.value.clone());
                    }
                }
            }
            if let Some(d) = read_disk::<DiskBuild>(&disk_path) {
                if now.saturating_sub(d.saved_at) < BUILD_TTL_SECS {
                    self.remember_build(mem_key, &d.build);
                    return Ok(d.build);
                }
            }
        }

        let fetched = self
            .download(url)
            .and_then(|html| parse_build(&html, champion_id, role.map(|r| r.to_string()), mode, url, data));

        match fetched {
            Ok(build) => {
                write_disk(&disk_path, &DiskBuild { saved_at: now, build: build.clone() });
                self.remember_build(mem_key, &build);
                Ok(build)
            }
            Err(err) => {
                // Serve any stale cached copy rather than failing outright.
                if let Some(d) = read_disk::<DiskBuild>(&disk_path) {
                    self.remember_build(mem_key, &d.build);
                    return Ok(d.build);
                }
                Err(err)
            }
        }
    }

    pub fn get_build(
        &self,
        data: &StaticData,
        champion_id: i64,
        role: Option<&str>,
        mode: &str,
        force: bool,
    ) -> Result<Build, String> {
        let mode = normalize_mode(mode);
        let champ = data
            .champion(champion_id)
            .ok_or_else(|| format!("Unknown champion id {champion_id}"))?;
        let url = build_url(mode, champ, role, None);
        self.build_cached(data, champion_id, role, mode, None, &url, force)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn get_matchup_build(
        &self,
        data: &StaticData,
        champion_id: i64,
        enemy_id: i64,
        role: Option<&str>,
        mode: &str,
        force: bool,
    ) -> Result<Build, String> {
        let mode = normalize_mode(mode);
        let champ = data
            .champion(champion_id)
            .ok_or_else(|| format!("Unknown champion id {champion_id}"))?;
        let enemy = data
            .champion(enemy_id)
            .ok_or_else(|| format!("Unknown enemy champion id {enemy_id}"))?;
        let url = build_url(mode, champ, role, Some(enemy));
        self.build_cached(data, champion_id, role, mode, Some(enemy_id), &url, force)
    }

    pub fn get_matchups(
        &self,
        data: &StaticData,
        champion_id: i64,
        role: Option<&str>,
        mode: &str,
        force: bool,
    ) -> Result<MatchupData, String> {
        let mode = normalize_mode(mode);
        let champ = data
            .champion(champion_id)
            .ok_or_else(|| format!("Unknown champion id {champion_id}"))?;
        let role_owned = role.map(|r| r.to_string());
        if mode != "rift" {
            // op.gg only publishes 5v5 counter / synergy stats; ARAM modes use
            // their own build pages instead.
            return Ok(MatchupData {
                our_champion_id: champion_id,
                role: role_owned,
                counters: Vec::new(),
                synergy: Vec::new(),
                source_url: String::new(),
            });
        }

        let role_key = safe_part(role.unwrap_or("auto"));
        let mem_key = format!("{champion_id}|{role_key}");
        let disk_path = self.cache_root.join("matchups").join(format!("{champion_id}_{role_key}.json"));
        let now = now_secs();

        if !force {
            if let Ok(map) = self.matchups.lock() {
                if let Some(entry) = map.get(&mem_key) {
                    if entry.at.elapsed().as_secs() < MATCHUP_TTL_SECS {
                        return Ok(entry.value.clone());
                    }
                }
            }
            if let Some(d) = read_disk::<DiskMatchup>(&disk_path) {
                if now.saturating_sub(d.saved_at) < MATCHUP_TTL_SECS {
                    self.remember_matchup(mem_key, &d.data);
                    return Ok(d.data);
                }
            }
        }

        let counters_url = counters_url(champ, role);
        let synergy_url = synergy_url(champ, role);
        let fetched: Result<MatchupData, String> = thread::scope(|scope| {
            let h1 = scope.spawn(|| self.download(&counters_url));
            let h2 = scope.spawn(|| self.download(&synergy_url));
            let c = h1.join().map_err(|_| "Counters download thread panicked.".to_string())?;
            let s = h2.join().map_err(|_| "Synergy download thread panicked.".to_string())?;
            let (c_html, s_html) = (c?, s?);
            let counters = parse_matchup_entries(&c_html, data);
            let synergy = parse_matchup_entries(&s_html, data);
            if counters.is_empty() && synergy.is_empty() {
                return Err("No matchup data found on the op.gg pages.".to_string());
            }
            Ok(MatchupData {
                our_champion_id: champion_id,
                role: role_owned.clone(),
                counters,
                synergy,
                source_url: counters_url.clone(),
            })
        });

        match fetched {
            Ok(m) => {
                write_disk(&disk_path, &DiskMatchup { saved_at: now, data: m.clone() });
                self.remember_matchup(mem_key, &m);
                Ok(m)
            }
            Err(err) => {
                if let Some(d) = read_disk::<DiskMatchup>(&disk_path) {
                    self.remember_matchup(mem_key, &d.data);
                    return Ok(d.data);
                }
                Err(err)
            }
        }
    }
}
