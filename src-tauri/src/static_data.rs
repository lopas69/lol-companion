use crate::models::*;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const DDRAGON: &str = "https://ddragon.leagueoflegends.com";

#[derive(Clone, Debug)]
pub struct Champion {
    pub key: i64,
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct ChampionInfo {
    pub key: i64,
    pub id: String,
    pub name: String,
    pub icon: String,
    pub splash: String,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct SpellInfo {
    pub name: String,
    pub icon: String,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct RuneInfo {
    pub name: String,
    pub icon: Option<String>,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct StyleInfo {
    pub name: String,
    pub icon: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct ItemStats {
    pub ad: f64,
    pub ap: f64,
    pub hp: f64,
    pub armor: f64,
    pub mr: f64,
    pub crit: f64,
    pub lethality: f64,
}

pub struct StaticData {
    pub cache_dir: PathBuf,
    pub version: String,
    pub champions: HashMap<i64, Champion>,
    pub champions_by_slug: HashMap<String, i64>,
    pub items: HashMap<i64, String>,
    pub item_stats: HashMap<i64, ItemStats>,
    pub spells: HashMap<i64, (String, String)>, // id -> (ddragon id, name)
    pub runes: HashMap<i64, String>,
    pub rune_icons: HashMap<i64, String>,
    pub styles: HashMap<i64, String>,
    pub style_icons: HashMap<i64, String>,
}

fn norm(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

impl StaticData {
    pub fn load(cache_root: &Path) -> Result<StaticData, String> {
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(20))
            .build()
            .map_err(|e| e.to_string())?;
        let dd_dir = cache_root.join("ddragon");
        let version = fetch_version(&client, &dd_dir)?;
        let data = |name: &str| -> Result<Value, String> {
            load_or_fetch_json(&client, &dd_dir.join(&version), name)
        };

        let mut champions = HashMap::new();
        let mut champions_by_slug = HashMap::new();
        let champ_json = data("champion.json")?;
        if let Some(obj) = champ_json.get("data").and_then(|v| v.as_object()) {
            for c in obj.values() {
                let id = c.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let name = c.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let key: i64 = c
                    .get("key")
                    .and_then(|v| v.as_str().and_then(|s| s.parse().ok()).or_else(|| v.as_i64()))
                    .unwrap_or(0);
                if key == 0 || id.is_empty() {
                    continue;
                }
                champions_by_slug.insert(norm(&id), key);
                champions_by_slug.insert(norm(&name), key);
                champions.insert(key, Champion { key, id, name });
            }
        }
        if champions.is_empty() {
            return Err("Champion data is empty (Data Dragon layout may have changed).".into());
        }

        let mut items = HashMap::new();
        let mut item_stats: HashMap<i64, ItemStats> = HashMap::new();
        if let Some(obj) = data("item.json")?.get("data").and_then(|v| v.as_object()) {
            for (id, it) in obj {
                if let Ok(iid) = id.parse::<i64>() {
                    let name = it.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    items.insert(iid, name);
                    let st = it.get("stats").cloned().unwrap_or(Value::Null);
                    // Data Dragon keys changed across versions (`...Mod` suffix);
                    // accept both spellings.
                    let num = |k: &str| {
                        st.get(k)
                            .or_else(|| st.get(&format!("{k}Mod")))
                            .or_else(|| st.get(&format!("{k}PoolMod")))
                            .and_then(|v| v.as_f64())
                            .unwrap_or(0.0)
                    };
                    item_stats.insert(
                        iid,
                        ItemStats {
                            ad: num("FlatPhysicalDamage"),
                            ap: num("FlatMagicDamage"),
                            hp: num("FlatHP"),
                            armor: num("FlatArmor"),
                            mr: num("FlatSpellBlock"),
                            crit: num("FlatCritChance"),
                            lethality: num("FlatPhysicalLethality"),
                        },
                    );
                }
            }
        }

        let mut spells = HashMap::new();
        if let Some(obj) = data("summoner.json")?.get("data").and_then(|v| v.as_object()) {
            for s in obj.values() {
                let key: i64 = s
                    .get("key")
                    .and_then(|v| v.as_str().and_then(|x| x.parse().ok()).or_else(|| v.as_i64()))
                    .unwrap_or(0);
                let id = s.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let name = s.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
                if key != 0 && !id.is_empty() {
                    spells.insert(key, (id, name));
                }
            }
        }

        let mut runes = HashMap::new();
        let mut rune_icons = HashMap::new();
        let mut styles = HashMap::new();
        let mut style_icons = HashMap::new();
        if let Some(arr) = data("runesReforged.json")?.as_array() {
            for style in arr {
                let sid = style.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
                let sname = style.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
                if sid != 0 {
                    styles.insert(sid, sname);
                    if let Some(icon) = style.get("icon").and_then(|v| v.as_str()) {
                        style_icons.insert(sid, format!("{DDRAGON}/cdn/img/{icon}"));
                    }
                }
                if let Some(slots) = style.get("slots").and_then(|v| v.as_array()) {
                    for slot in slots {
                        if let Some(rs) = slot.get("runes").and_then(|v| v.as_array()) {
                            for rune in rs {
                                let rid = rune.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
                                let rname = rune.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
                                if rid != 0 {
                                    runes.insert(rid, rname);
                                    if let Some(icon) = rune.get("icon").and_then(|v| v.as_str()) {
                                        rune_icons.insert(rid, format!("{DDRAGON}/cdn/img/{icon}"));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        Ok(StaticData {
            cache_dir: dd_dir.join(&version),
            version,
            champions,
            champions_by_slug,
            items,
            item_stats,
            spells,
            runes,
            rune_icons,
            styles,
            style_icons,
        })
    }

    pub fn champion(&self, key: i64) -> Option<&Champion> {
        self.champions.get(&key)
    }

    /// Classifies a set of items into buildstyle tags (AP / AD / Bruiser /
    /// Tank / Crit / Hybrid) from aggregated Data Dragon item stats.
    pub fn classify_items(&self, ids: &[i64]) -> Vec<String> {
        let (mut ad, mut ap, mut hp, mut armor, mut mr, mut crit) = (0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64);
        for &id in ids {
            if let Some(s) = self.item_stats.get(&id) {
                ad += s.ad + s.lethality * 1.5;
                ap += s.ap;
                hp += s.hp;
                armor += s.armor;
                mr += s.mr;
                crit += s.crit;
            }
        }
        let resists = armor + mr;
        let bruiserish = hp >= 600.0 && resists >= 40.0;
        let mut tags: Vec<String> = Vec::new();
        if hp >= 1100.0 && resists >= 140.0 && ad < 120.0 && ap < 120.0 {
            tags.push("Tank".to_string());
            return tags;
        }
        if ap >= 60.0 && ad >= 60.0 {
            tags.push("Hybrid".to_string());
        } else if ap >= 50.0 && ap >= ad * 1.3 {
            tags.push("AP".to_string());
            if bruiserish {
                tags.push("Bruiser".to_string());
            }
        } else if ad >= 50.0 && ad >= ap * 1.3 {
            tags.push("AD".to_string());
            if crit >= 0.30 {
                tags.push("Crit".to_string());
            }
            if bruiserish {
                tags.push("Bruiser".to_string());
            }
        } else if ap >= 50.0 {
            tags.push("AP".to_string());
        } else if ad >= 50.0 {
            tags.push("AD".to_string());
        }
        if tags.is_empty() && resists >= 100.0 && hp >= 500.0 {
            tags.push("Tank".to_string());
        }
        tags
    }

    /// Fills `tags` on the build itself (from its primary core) and on every
    /// core-build variant, so the UI can offer 2–3 distinct build choices.
    pub fn apply_build_tags(&self, build: &mut Build) {
        for opt in build.core_builds.iter_mut() {
            if opt.tags.is_empty() {
                opt.tags = self.classify_items(&opt.item_ids);
            }
        }
        if build.core_builds.is_empty() && !build.core_items.is_empty() {
            build.tags = self.classify_items(&build.core_items);
        } else if let Some(first) = build.core_builds.first() {
            build.tags = first.tags.clone();
        }
    }

    pub fn find_champion(&self, text: &str) -> Option<(i64, Champion)> {
        let n = norm(text);
        if n.is_empty() {
            return None;
        }
        self.champions_by_slug.get(&n).and_then(|k| self.champions.get(k).map(|c| (*k, c.clone())))
    }

    pub fn champion_icon(&self, key: i64) -> Option<String> {
        self.champion(key)
            .map(|c| format!("{DDRAGON}/cdn/{}/img/champion/{}.png", self.version, c.id))
    }

    pub fn champion_splash(&self, key: i64) -> Option<String> {
        self.champion(key)
            .map(|c| format!("{DDRAGON}/cdn/img/champion/splash/{}_0.jpg", c.id))
    }

    pub fn item_name(&self, id: i64) -> String {
        self.items.get(&id).cloned().unwrap_or_else(|| format!("Item {id}"))
    }

    pub fn item_icon(&self, id: i64) -> String {
        format!("{DDRAGON}/cdn/{}/img/item/{}.png", self.version, id)
    }

    pub fn spell_name(&self, id: i64) -> String {
        self.spells.get(&id).map(|s| s.1.clone()).unwrap_or_else(|| format!("Spell {id}"))
    }

    pub fn spell_icon(&self, id: i64) -> Option<String> {
        self.spells
            .get(&id)
            .map(|(did, _)| format!("{DDRAGON}/cdn/{}/img/spell/{}.png", self.version, did))
    }

    pub fn rune_icon(&self, id: i64) -> Option<String> {
        self.rune_icons.get(&id).cloned()
    }

    pub fn style_icon(&self, id: i64) -> Option<String> {
        self.style_icons.get(&id).cloned()
    }

    pub fn rune_name(&self, id: i64) -> String {
        self.runes.get(&id).cloned().unwrap_or_else(|| format!("Rune {id}"))
    }

    pub fn shard_name(&self, id: i64) -> String {
        self.runes
            .get(&id)
            .cloned()
            .unwrap_or_else(|| shard_default_name(id).to_string())
    }

    /// Full champion info (abilities, stats, lore) from Data Dragon.
    pub fn champion_details(&self, key: i64) -> Result<ChampionDetails, String> {
        let champ = self
            .champion(key)
            .ok_or_else(|| format!("Unknown champion id {key}"))?;
        let path = self.cache_dir.join(format!("details_{}.json", champ.id));
        let text = if let Ok(t) = fs::read_to_string(&path) {
            t
        } else {
            let client = reqwest::blocking::Client::builder()
                .timeout(Duration::from_secs(15))
                .build()
                .map_err(|e| e.to_string())?;
            let url = format!(
                "{DDRAGON}/cdn/{}/data/en_US/champion/{}.json",
                self.version, champ.id
            );
            let r = client
                .get(&url)
                .send()
                .map_err(|e| format!("Data Dragon request failed: {e}"))?;
            if !r.status().is_success() {
                return Err(format!("Data Dragon returned HTTP {} for {}", r.status(), champ.id));
            }
            let t = r.text().map_err(|e| e.to_string())?;
            let _ = fs::create_dir_all(&self.cache_dir);
            let _ = fs::write(&path, &t);
            t
        };
        let json: Value = serde_json::from_str(&text).map_err(|e| format!("Invalid champion JSON: {e}"))?;
        let d = json
            .get("data")
            .and_then(|v| v.get(&champ.id))
            .ok_or_else(|| "Champion data not found in Data Dragon response.".to_string())?;
        let version = &self.version;
        let ability = |a: &Value, kind: &str| -> AbilityInfo {
            let image = a
                .get("image")
                .and_then(|i| i.get("full"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            AbilityInfo {
                name: a.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                description: clean_html(a.get("description").and_then(|v| v.as_str()).unwrap_or("")),
                icon: if image.is_empty() {
                    String::new()
                } else {
                    format!("{DDRAGON}/cdn/{version}/img/{kind}/{image}")
                },
                cooldown: a
                    .get("cooldown")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|x| x.as_f64().or_else(|| x.as_str().and_then(|s| s.parse().ok())))
                            .map(|f| if (f.fract()).abs() < 0.001 { format!("{}", f as i64) } else { format!("{f:.1}") })
                            .collect::<Vec<_>>()
                            .join("/")
                    })
                    .unwrap_or_default(),
                cost: a
                    .get("cost")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|x| x.as_i64().or_else(|| x.as_f64().map(|f| f as i64)))
                            .map(|n| n.to_string())
                            .collect::<Vec<_>>()
                            .join("/")
                    })
                    .unwrap_or_default(),
                max_rank: a.get("maxrank").and_then(|v| v.as_i64()).unwrap_or(0),
            }
        };
        let passive = d.get("passive").map(|p| ability(p, "passive")).unwrap_or_default();
        let spells = d
            .get("spells")
            .and_then(|v| v.as_array())
            .map(|arr| arr.iter().map(|s| ability(s, "spell")).collect())
            .unwrap_or_default();
        let st = d.get("stats").cloned().unwrap_or(Value::Null);
        let num = |k: &str| st.get(k).and_then(|v| v.as_f64()).unwrap_or(0.0);
        let stats = ChampionStats {
            hp: num("hp"),
            hp_per_level: num("hpperlevel"),
            mp: num("mp"),
            mp_per_level: num("mpperlevel"),
            armor: num("armor"),
            armor_per_level: num("armorperlevel"),
            mr: num("spellblock"),
            mr_per_level: num("spellblockperlevel"),
            attack_damage: num("attackdamage"),
            attack_damage_per_level: num("attackdamageperlevel"),
            attack_speed: num("attackspeed"),
            move_speed: num("movespeed"),
            range: num("attackrange"),
            difficulty: d.get("info").and_then(|i| i.get("difficulty")).and_then(|v| v.as_i64()).unwrap_or(0),
        };
        let str_list = |k: &str| -> Vec<String> {
            d.get(k)
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str())
                        .map(|s| clean_html(s))
                        .filter(|s| !s.is_empty())
                        .collect()
                })
                .unwrap_or_default()
        };
        Ok(ChampionDetails {
            key,
            id: champ.id.clone(),
            name: d.get("name").and_then(|v| v.as_str()).unwrap_or(&champ.name).to_string(),
            title: d.get("title").and_then(|v| v.as_str()).unwrap_or("").to_string(),
            lore: d.get("lore").and_then(|v| v.as_str()).unwrap_or("").to_string(),
            tags: d
                .get("tags")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str()).map(|s| s.to_string()).collect())
                .unwrap_or_default(),
            partype: d.get("partype").and_then(|v| v.as_str()).unwrap_or("").to_string(),
            icon: format!("{DDRAGON}/cdn/{version}/img/champion/{}.png", champ.id),
            splash: format!("{DDRAGON}/cdn/img/champion/splash/{}_0.jpg", champ.id),
            passive,
            spells,
            stats,
            tips: str_list("enemytips"),
            ally_tips: str_list("allytips"),
        })
    }

    pub fn bootstrap(&self) -> BootstrapStatic {
        let mut champions: Vec<ChampionInfo> = self
            .champions
            .values()
            .map(|c| ChampionInfo {
                key: c.key,
                id: c.id.clone(),
                name: c.name.clone(),
                icon: format!("{DDRAGON}/cdn/{}/img/champion/{}.png", self.version, c.id),
                splash: format!("{DDRAGON}/cdn/img/champion/splash/{}_0.jpg", c.id),
            })
            .collect();
        champions.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));

        let items: BTreeMap<String, String> =
            self.items.iter().map(|(k, v)| (k.to_string(), v.clone())).collect();
        let spells: BTreeMap<String, SpellInfo> = self
            .spells
            .iter()
            .map(|(k, (did, name))| {
                (
                    k.to_string(),
                    SpellInfo {
                        name: name.clone(),
                        icon: format!("{DDRAGON}/cdn/{}/img/spell/{}.png", self.version, did),
                    },
                )
            })
            .collect();
        let runes: BTreeMap<String, RuneInfo> = self
            .runes
            .iter()
            .map(|(k, name)| {
                (
                    k.to_string(),
                    RuneInfo { name: name.clone(), icon: self.rune_icons.get(k).cloned() },
                )
            })
            .collect();
        let styles: BTreeMap<String, StyleInfo> = self
            .styles
            .iter()
            .map(|(k, name)| {
                (
                    k.to_string(),
                    StyleInfo { name: name.clone(), icon: self.style_icons.get(k).cloned() },
                )
            })
            .collect();
        let mut shards = BTreeMap::new();
        for id in [5001, 5002, 5003, 5005, 5007, 5008, 5010, 5011, 5012, 5013] {
            shards.insert(id.to_string(), self.shard_name(id));
        }
        BootstrapStatic {
            patch: self.version.clone(),
            champions,
            items,
            spells,
            runes,
            styles,
            shards,
            item_icon_tpl: format!("{DDRAGON}/cdn/{}/img/item/{{id}}.png", self.version),
            splash_tpl: format!("{DDRAGON}/cdn/img/champion/splash/{{id}}_0.jpg"),
        }
    }
}

fn clean_html(input: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => {
                in_tag = true;
                out.push(' ');
            }
            '>' => in_tag = false,
            _ => {
                if !in_tag {
                    out.push(ch);
                }
            }
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn shard_default_name(id: i64) -> &'static str {
    match id {
        5001 => "Health Scaling",
        5002 => "Armor",
        5003 => "Magic Resist",
        5005 => "Attack Speed",
        5007 => "Ability Haste",
        5008 => "Adaptive Force",
        5010 => "Move Speed",
        5011 => "Health",
        5012 => "Magic Resist",
        5013 => "Tenacity and Slow Resist",
        _ => "Stat Shard",
    }
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct BootstrapStatic {
    pub patch: String,
    pub champions: Vec<ChampionInfo>,
    pub items: BTreeMap<String, String>,
    pub spells: BTreeMap<String, SpellInfo>,
    pub runes: BTreeMap<String, RuneInfo>,
    pub styles: BTreeMap<String, StyleInfo>,
    pub shards: BTreeMap<String, String>,
    pub item_icon_tpl: String,
    pub splash_tpl: String,
}

fn fetch_version(client: &reqwest::blocking::Client, dd_dir: &Path) -> Result<String, String> {
    // Keep the Data Dragon version cache for 6 hours; when offline or when the
    // request fails, fall back to the newest version already on disk.
    let vfile = dd_dir.join("version.txt");
    let cached = fs::read_to_string(&vfile)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    if let Some(v) = &cached {
        let fresh = fs::metadata(&vfile)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .map(|e| e.as_secs() < 6 * 3600)
            .unwrap_or(false);
        if fresh {
            return Ok(v.clone());
        }
    }
    match client.get(format!("{DDRAGON}/api/versions.json")).send() {
        Ok(r) if r.status().is_success() => {
            let versions: Vec<String> = r.json().map_err(|e| format!("versions.json: {e}"))?;
            if let Some(first) = versions.first() {
                let _ = fs::create_dir_all(dd_dir);
                let _ = fs::write(&vfile, first);
                return Ok(first.clone());
            }
            if let Some(v) = cached {
                return Ok(v);
            }
            Err("versions.json was empty".into())
        }
        _ => {
            if let Some(v) = cached {
                return Ok(v);
            }
            if let Ok(rd) = fs::read_dir(dd_dir) {
                let mut names: Vec<String> = rd
                    .filter_map(|e| e.ok())
                    .filter(|e| e.path().is_dir())
                    .filter_map(|e| e.file_name().into_string().ok())
                    .collect();
                names.sort();
                if let Some(last) = names.pop() {
                    return Ok(last);
                }
            }
            Err("Could not load Data Dragon version list (offline and no cache).".into())
        }
    }
}

fn load_or_fetch_json(
    client: &reqwest::blocking::Client,
    version_dir: &Path,
    name: &str,
) -> Result<Value, String> {
    let path: PathBuf = version_dir.join(name);
    if let Ok(text) = fs::read_to_string(&path) {
        if let Ok(v) = serde_json::from_str::<Value>(&text) {
            return Ok(v);
        }
    }
    let url = format!("{DDRAGON}/cdn/{}/data/en_US/{name}", version_dir.file_name().and_then(|x| x.to_str()).unwrap_or(""));
    let r = client.get(&url).send().map_err(|e| format!("Data Dragon request failed: {e}"))?;
    if !r.status().is_success() {
        return Err(format!("Data Dragon returned HTTP {} for {name}", r.status()));
    }
    let text = r.text().map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_str(&text).map_err(|e| format!("Invalid JSON in {name}: {e}"))?;
    if let Err(e) = fs::create_dir_all(version_dir) {
        return Err(format!("Could not create cache dir: {e}"));
    }
    let _ = fs::write(&path, &text);
    Ok(v)
}
