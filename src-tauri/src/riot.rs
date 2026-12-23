use crate::lcu::normalize_position;
use crate::models::*;
use serde_json::Value;
use std::collections::HashMap;
use std::time::Duration;

fn as_str<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(|x| x.as_str()).unwrap_or("")
}

fn as_i64(v: &Value, key: &str) -> i64 {
    match v.get(key) {
        Some(Value::Number(n)) => n
            .as_i64()
            .or_else(|| n.as_f64().map(|f| f as i64))
            .unwrap_or(0),
        Some(Value::String(s)) => s.parse().unwrap_or(0),
        _ => 0,
    }
}

fn status_error(what: &str, r: reqwest::blocking::Response) -> String {
    let code = r.status().as_u16();
    let body = r.text().unwrap_or_default();
    let short: String = body.chars().take(140).collect();
    match code {
        400 => format!("{what}: bad request (HTTP 400). Check the Riot ID and platform."),
        401 => format!("{what}: Riot API key is missing or invalid (HTTP 401). Update it in Settings."),
        403 => format!("{what}: Riot API refused the request (HTTP 403). The key may be expired. {short}"),
        404 => format!("{what}: not found (HTTP 404). Check the Riot ID and platform."),
        429 => format!("{what}: rate limited by Riot (HTTP 429). Wait a moment and try again."),
        _ => format!("{what}: HTTP {code}. {short}"),
    }
}

fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

fn kda(k: i64, d: i64, a: i64) -> f64 {
    (k + a) as f64 / d.max(1) as f64
}

fn per_min(value: i64, duration_sec: i64) -> f64 {
    let minutes = duration_sec.max(1) as f64 / 60.0;
    value as f64 / minutes
}

/// Looks up a player by Riot ID (Name#TAG) through the official Riot Games API.
pub fn get_profile(
    api_key: &str,
    region: &str,
    platform: &str,
    query: &str,
) -> Result<RiotProfile, String> {
    let key = api_key.trim();
    if key.is_empty() {
        return Err(
            "Riot API key not set. Open Settings and paste your key from developer.riotgames.com."
                .to_string(),
        );
    }
    let q = query.trim();
    let Some(hash) = q.rfind('#') else {
        return Err("Enter the Riot ID as Name#TAG (for example Faker#KR1).".to_string());
    };
    let game_name = q[..hash].trim();
    let tag_line = q[hash + 1..].trim();
    if game_name.is_empty() || tag_line.is_empty() {
        return Err("Enter the Riot ID as Name#TAG.".to_string());
    }
    let region = region.trim().to_lowercase();
    let platform = platform.trim().to_lowercase();
    if region.is_empty() || platform.is_empty() {
        return Err("Region or platform is not set in Settings.".to_string());
    }

    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| e.to_string())?;
    let get = |url: String, what: &str| -> Result<Value, String> {
        let r = client
            .get(&url)
            .header("X-Riot-Token", key)
            .send()
            .map_err(|e| format!("{what}: network error ({e})"))?;
        if !r.status().is_success() {
            return Err(status_error(what, r));
        }
        r.json::<Value>()
            .map_err(|e| format!("{what}: invalid JSON ({e})"))
    };

    // 1. Account by Riot ID.
    let account = get(
        format!(
            "https://{region}.api.riotgames.com/riot/account/v1/accounts/by-riot-id/{}/{}",
            url_encode(game_name),
            url_encode(tag_line)
        ),
        "Account lookup",
    )?;
    let puuid = as_str(&account, "puuid").to_string();
    if puuid.is_empty() {
        return Err("Account lookup returned no puuid.".to_string());
    }

    // 2. Summoner profile.
    let summoner = get(
        format!("https://{platform}.api.riotgames.com/lol/summoner/v4/summoners/by-puuid/{puuid}"),
        "Summoner lookup",
    )?;

    // 3. Ranked entries.
    let mut ranks: Vec<ProfileRank> = Vec::new();
    if let Ok(Value::Array(entries)) = get(
        format!("https://{platform}.api.riotgames.com/lol/league/v4/entries/by-puuid/{puuid}"),
        "Ranked lookup",
    ) {
        for e in entries {
            let qt = as_str(&e, "queueType");
            let queue = match qt {
                "RANKED_SOLO_5x5" => "Ranked Solo/Duo",
                "RANKED_FLEX_SR" => "Ranked Flex",
                _ => continue,
            };
            let tier = as_str(&e, "tier");
            if tier.is_empty() {
                continue;
            }
            let mut t = tier.to_lowercase();
            if let Some(c) = t.get_mut(0..1) {
                c.make_ascii_uppercase();
            }
            ranks.push(ProfileRank {
                queue: queue.to_string(),
                tier: t,
                division: as_str(&e, "rank").to_string(),
                lp: as_i64(&e, "leaguePoints"),
                wins: as_i64(&e, "wins"),
                losses: as_i64(&e, "losses"),
            });
        }
    }

    // 4. Recent match ids.
    let ids_val = get(
        format!(
            "https://{region}.api.riotgames.com/lol/match/v5/matches/by-puuid/{puuid}/ids?start=0&count=10"
        ),
        "Match list",
    )?;
    let ids: Vec<String> = ids_val
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str())
                .map(|s| s.to_string())
                .collect()
        })
        .unwrap_or_default();

    let mut recent: Vec<MatchResult> = Vec::new();
    let mut per_champ: HashMap<i64, ChampionPerf> = HashMap::new();
    for id in &ids {
        let Ok(m) = get(
            format!("https://{region}.api.riotgames.com/lol/match/v5/matches/{id}"),
            "Match details",
        ) else {
            continue;
        };
        let info = m.get("info").cloned().unwrap_or(Value::Null);
        let duration = info.get("gameDuration").and_then(|v| v.as_i64()).unwrap_or(0);
        let queue_id = info.get("queueId").and_then(|v| v.as_i64()).unwrap_or(0);
        let Some(parts) = info.get("participants").and_then(|v| v.as_array()) else {
            continue;
        };
        let Some(p) = parts.iter().find(|x| as_str(x, "puuid") == puuid) else {
            continue;
        };
        let kills = as_i64(p, "kills");
        let deaths = as_i64(p, "deaths");
        let assists = as_i64(p, "assists");
        let cs = as_i64(p, "totalMinionsKilled") + as_i64(p, "neutralMinionsKilled");
        let win = p.get("win").and_then(|v| v.as_bool()).unwrap_or(false);
        let champ_id = as_i64(p, "championId");
        let champ_name = as_str(p, "championName").to_string();
        let items = vec![
            as_i64(p, "item0"),
            as_i64(p, "item1"),
            as_i64(p, "item2"),
            as_i64(p, "item3"),
            as_i64(p, "item4"),
            as_i64(p, "item5"),
            as_i64(p, "item6"),
        ];
        let spells = vec![as_i64(p, "spell1Id"), as_i64(p, "spell2Id")];
        recent.push(MatchResult {
            game_id: 0,
            game_type: format!("Queue {queue_id}"),
            duration_sec: duration,
            win,
            champion_id: champ_id,
            kills,
            deaths,
            assists,
            items,
            spells,
            runes: Vec::new(),
            date: String::new(),
            cs,
            gold: as_i64(p, "goldEarned"),
            damage: as_i64(p, "totalDamageDealtToChampions"),
            vision: as_i64(p, "visionScore"),
            queue_id,
            position: normalize_position(as_str(p, "teamPosition")),
            champion_name: champ_name.clone(),
        });
        let entry = per_champ
            .entry(champ_id)
            .or_insert_with(|| ChampionPerf {
                champion_id: champ_id,
                champion_name: champ_name,
                ..Default::default()
            });
        entry.games += 1;
        if win {
            entry.wins += 1;
        }
        entry.kills += kills;
        entry.deaths += deaths;
        entry.assists += assists;
        entry.cs_per_min += per_min(cs, duration);
    }

    let mut champions: Vec<ChampionPerf> = per_champ.into_values().collect();
    for c in &mut champions {
        c.kda = kda(c.kills, c.deaths, c.assists);
        c.cs_per_min /= c.games.max(1) as f64;
    }
    champions.sort_by(|a, b| b.games.cmp(&a.games).then(b.wins.cmp(&a.wins)));

    let total_games = recent.len() as i64;
    let total_wins = recent.iter().filter(|m| m.win).count() as i64;
    let total_losses = total_games - total_wins;
    let win_rate = if total_games > 0 {
        Some(total_wins as f64 / total_games as f64 * 100.0)
    } else {
        None
    };
    let n = recent.len().max(1) as f64;
    let avg_kda = recent
        .iter()
        .map(|m| kda(m.kills, m.deaths, m.assists))
        .sum::<f64>()
        / n;
    let avg_cs = recent
        .iter()
        .map(|m| per_min(m.cs, m.duration_sec))
        .sum::<f64>()
        / n;
    let avg_dmg = recent
        .iter()
        .map(|m| per_min(m.damage, m.duration_sec))
        .sum::<f64>()
        / n;

    Ok(RiotProfile {
        game_name: as_str(&account, "gameName").to_string(),
        tag_line: as_str(&account, "tagLine").to_string(),
        puuid,
        summoner_level: as_i64(&summoner, "summonerLevel"),
        profile_icon_id: as_i64(&summoner, "profileIconId"),
        ranks,
        champions,
        recent_matches: recent,
        total_games,
        total_wins,
        total_losses,
        win_rate,
        avg_kda,
        avg_cs_per_min: avg_cs,
        avg_damage_per_min: avg_dmg,
    })
}
