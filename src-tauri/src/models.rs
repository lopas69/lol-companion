use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct ItemOption {
    #[serde(default)]
    pub item_ids: Vec<i64>,
    #[serde(default)]
    pub pick_rate: f64,
    #[serde(default)]
    pub games: i64,
    #[serde(default)]
    pub win_rate: Option<f64>,
    /// Buildstyle tags for this option (AP / AD / Bruiser / Tank / Crit /
    /// Hybrid), computed by the backend from item stats when served.
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Augment {
    pub name: String,
    pub image_url: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Build {
    pub champion_id: i64,
    pub role: Option<String>,
    #[serde(default)]
    pub mode: String,
    pub source_url: String,
    #[serde(default)]
    pub primary_style: i64,
    #[serde(default)]
    pub sub_style: i64,
    #[serde(default)]
    pub perk_ids: Vec<i64>,
    #[serde(default)]
    pub spell_ids: Vec<i64>,
    #[serde(default)]
    pub starting_items: Vec<i64>,
    #[serde(default)]
    pub skill_priority: Vec<String>,
    #[serde(default)]
    pub skill_order: Vec<String>,
    #[serde(default)]
    pub core_items: Vec<i64>,
    #[serde(default)]
    pub boots: Vec<i64>,
    #[serde(default)]
    pub starter_options: Vec<ItemOption>,
    #[serde(default)]
    pub boots_options: Vec<ItemOption>,
    #[serde(default)]
    pub core_builds: Vec<ItemOption>,
    #[serde(default)]
    pub fourth_items: Vec<ItemOption>,
    #[serde(default)]
    pub fifth_items: Vec<ItemOption>,
    #[serde(default)]
    pub sixth_items: Vec<ItemOption>,
    #[serde(default)]
    pub shard_names: BTreeMap<String, String>,
    #[serde(default)]
    pub shard_images: BTreeMap<String, String>,
    #[serde(default)]
    pub augments: Vec<Augment>,
    #[serde(default)]
    pub win_rate: Option<f64>,
    #[serde(default)]
    pub pick_rate: Option<f64>,
    #[serde(default)]
    pub ban_rate: Option<f64>,
    #[serde(default)]
    pub tier: Option<String>,
    #[serde(default)]
    pub rune_pick_rate: Option<f64>,
    #[serde(default)]
    pub rune_win_rate: Option<f64>,
    #[serde(default)]
    pub rune_games: i64,
    #[serde(default)]
    pub spell_pick_rate: Option<f64>,
    #[serde(default)]
    pub spell_win_rate: Option<f64>,
    #[serde(default)]
    pub spell_games: i64,
    #[serde(default)]
    pub skill_pick_rate: Option<f64>,
    #[serde(default)]
    pub skill_win_rate: Option<f64>,
    #[serde(default)]
    pub skill_games: i64,
    /// Buildstyle tags computed from core item stats: AP / AD / Bruiser /
    /// Tank / Crit / Hybrid (filled in by the backend when a build is served).
    #[serde(default)]
    pub tags: Vec<String>,
}

impl Build {
    /// Complete 6-slot final build: boots + most popular core + 4th + 5th (+ 6th).
    pub fn full_items(&self) -> Vec<i64> {
        let mut out: Vec<i64> = Vec::new();
        fn add(out: &mut Vec<i64>, ids: &[i64]) {
            for &raw in ids {
                if raw > 0 && !out.contains(&raw) && out.len() < 6 {
                    out.push(raw);
                }
            }
        }
        let cores: &[i64] = self
            .core_builds
            .first()
            .map(|o| o.item_ids.as_slice())
            .unwrap_or(&self.core_items);
        let boots: &[i64] = self
            .boots_options
            .first()
            .map(|o| o.item_ids.as_slice())
            .unwrap_or(&self.boots);
        add(&mut out, boots);
        add(&mut out, cores);
        for options in [&self.fourth_items, &self.fifth_items, &self.sixth_items] {
            for opt in options {
                let before = out.len();
                add(&mut out, &opt.item_ids);
                if out.len() > before {
                    break;
                }
            }
        }
        // ARAM: Mayhem pages have no 4th/5th/6th tables — top up to 6 slots
        // from the remaining core-build variants (skipping starter items).
        if out.len() < 6 {
            for opt in self.core_builds.iter().skip(1) {
                for &raw in &opt.item_ids {
                    if raw > 0 && !self.starting_items.contains(&raw) && !out.contains(&raw) && out.len() < 6 {
                        out.push(raw);
                    }
                }
                if out.len() >= 6 {
                    break;
                }
            }
        }
        out
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct ScoutPlayer {
    pub champion_id: i64,
    pub position: Option<String>,
    pub name: String,
    pub is_ally: bool,
    pub is_me: bool,
    #[serde(default)]
    pub puuid: String,
    #[serde(default)]
    pub summoner_id: String,
    #[serde(default)]
    pub rank: String,
    #[serde(default)]
    pub win_rate: Option<f64>,
    #[serde(default)]
    pub games: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ScoutInfo {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub rank: String,
    #[serde(default)]
    pub win_rate: Option<f64>,
    #[serde(default)]
    pub games: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Selection {
    pub champion_id: i64,
    pub position: Option<String>,
    pub locked: bool,
    #[serde(default)]
    pub enemies: Vec<i64>,
    #[serde(default)]
    pub queue_id: i64,
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub scout: Vec<ScoutPlayer>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct GamePlayer {
    pub champion_id: i64,
    pub position: Option<String>,
    pub is_ally: bool,
    pub is_me: bool,
    pub name: String,
    #[serde(default)]
    pub puuid: String,
    #[serde(default)]
    pub rank: String,
    #[serde(default)]
    pub win_rate: Option<f64>,
    #[serde(default)]
    pub games: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct GameTimers {
    pub game_time: f64,
    pub dragon_at: Option<f64>,
    pub baron_at: Option<f64>,
    pub herald_at: Option<f64>,
    pub grubs_at: Option<f64>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct GameInfo {
    pub game_id: i64,
    pub queue_id: i64,
    #[serde(default)]
    pub mode: String,
    pub me: Option<GamePlayer>,
    pub players: Vec<GamePlayer>,
    #[serde(default)]
    pub timers: Option<GameTimers>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct MatchResult {
    pub game_id: i64,
    pub game_type: String,
    pub duration_sec: i64,
    pub win: bool,
    pub champion_id: i64,
    pub kills: i64,
    pub deaths: i64,
    pub assists: i64,
    pub items: Vec<i64>,
    pub spells: Vec<i64>,
    pub runes: Vec<i64>,
    pub date: String,
    #[serde(default)]
    pub cs: i64,
    #[serde(default)]
    pub gold: i64,
    #[serde(default)]
    pub damage: i64,
    #[serde(default)]
    pub vision: i64,
    #[serde(default)]
    pub queue_id: i64,
    #[serde(default)]
    pub position: Option<String>,
    #[serde(default)]
    pub champion_name: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct AbilityInfo {
    pub name: String,
    pub description: String,
    pub icon: String,
    pub cooldown: String,
    pub cost: String,
    pub max_rank: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct ChampionStats {
    pub hp: f64,
    pub hp_per_level: f64,
    pub mp: f64,
    pub mp_per_level: f64,
    pub armor: f64,
    pub armor_per_level: f64,
    pub mr: f64,
    pub mr_per_level: f64,
    pub attack_damage: f64,
    pub attack_damage_per_level: f64,
    pub attack_speed: f64,
    pub move_speed: f64,
    pub range: f64,
    pub difficulty: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct ChampionDetails {
    pub key: i64,
    pub id: String,
    pub name: String,
    pub title: String,
    pub lore: String,
    pub tags: Vec<String>,
    pub partype: String,
    pub icon: String,
    pub splash: String,
    pub passive: AbilityInfo,
    pub spells: Vec<AbilityInfo>,
    pub stats: ChampionStats,
    pub tips: Vec<String>,
    pub ally_tips: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct PostGameAverages {
    pub kda: f64,
    pub cs_per_min: f64,
    pub damage_per_min: f64,
    pub vision_per_min: f64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct PostGameAnalysis {
    pub game: MatchResult,
    pub kda: f64,
    pub cs_per_min: f64,
    pub damage_per_min: f64,
    pub vision_per_min: f64,
    pub averages: PostGameAverages,
    pub compared_games: i64,
    pub suggestions: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct ProfileRank {
    pub queue: String,
    pub tier: String,
    pub division: String,
    pub lp: i64,
    pub wins: i64,
    pub losses: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct ChampionPerf {
    pub champion_id: i64,
    pub champion_name: String,
    pub games: i64,
    pub wins: i64,
    pub kills: i64,
    pub deaths: i64,
    pub assists: i64,
    pub kda: f64,
    pub cs_per_min: f64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct RiotProfile {
    pub game_name: String,
    pub tag_line: String,
    pub puuid: String,
    pub summoner_level: i64,
    pub profile_icon_id: i64,
    pub ranks: Vec<ProfileRank>,
    pub champions: Vec<ChampionPerf>,
    pub recent_matches: Vec<MatchResult>,
    pub total_games: i64,
    pub total_wins: i64,
    pub total_losses: i64,
    pub win_rate: Option<f64>,
    pub avg_kda: f64,
    pub avg_cs_per_min: f64,
    pub avg_damage_per_min: f64,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Settings {
    pub riot_api_key: String,
    pub platform: String,
    pub region: String,
    pub overlay_hotkey: String,
    pub overlay_opacity: f64,
    pub auto_import: bool,
    pub overlay_always_on_top: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            riot_api_key: String::new(),
            platform: "euw1".to_string(),
            region: "europe".to_string(),
            overlay_hotkey: "F8".to_string(),
            overlay_opacity: 0.92,
            auto_import: true,
            overlay_always_on_top: true,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct MatchupEntry {
    pub champion_id: i64,
    pub name: String,
    pub win_rate: f64,
    pub games: i64,
    pub image_url: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct MatchupData {
    pub our_champion_id: i64,
    pub role: Option<String>,
    pub counters: Vec<MatchupEntry>,
    pub synergy: Vec<MatchupEntry>,
    pub source_url: String,
}

/// Queue id -> build mode: "rift" (5v5), "aram" or "aram_mayhem".
pub fn mode_for_queue(queue_id: i64) -> &'static str {
    match queue_id {
        // ARAM: Mayhem (2400 = ARAM: Mayhem, 720 mapped the same way as the old app)
        720 | 2400 => "aram_mayhem",
        // Classic ARAM, ARAM Co-op, Butcher's Bridge, ARAM Clash legacy
        65 | 67 | 100 | 450 => "aram",
        // Ranked Solo/Duo, Flex, Normal Draft/Blind, Quickplay, Clash, etc.
        _ => "rift",
    }
}

pub fn normalize_mode(mode: &str) -> &'static str {
    match mode {
        "aram_mayhem" => "aram_mayhem",
        "aram" => "aram",
        _ => "rift",
    }
}
