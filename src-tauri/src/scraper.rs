use crate::models::*;
use crate::static_data::{Champion, StaticData};
use regex::Regex;
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::sync::LazyLock;

pub const FLASH_ID: i64 = 4;

pub const OPGG_POSITIONS: &[(&str, &str)] = &[
    ("top", "top"),
    ("jungle", "jungle"),
    ("middle", "mid"),
    ("bottom", "adc"),
    ("utility", "support"),
];

pub fn opgg_pos(role: Option<&str>) -> Option<&'static str> {
    let r = role?;
    OPGG_POSITIONS.iter().find(|(k, _)| *k == r).map(|(_, v)| *v)
}

pub fn slug(champ: &Champion) -> String {
    let lower = champ.id.to_lowercase();
    match lower.as_str() {
        "monkeyking" => "wukong".to_string(),
        _ => lower,
    }
}

pub fn build_url(mode: &str, champ: &Champion, role: Option<&str>, enemy: Option<&Champion>) -> String {
    let s = slug(champ);
    match normalize_mode(mode) {
        "aram" => format!("https://www.op.gg/lol/modes/aram/{s}/build"),
        "aram_mayhem" => format!("https://www.op.gg/lol/modes/aram-mayhem/{s}/build"),
        _ => {
            let pos_part = opgg_pos(role).map(|p| format!("/{p}")).unwrap_or_default();
            let mut url = format!(
                "https://www.op.gg/champions/{s}/build{pos_part}?region=global&tier=emerald_plus"
            );
            if let Some(e) = enemy {
                url.push_str(&format!("&enemy={}", slug(e)));
            }
            url
        }
    }
}

pub fn counters_url(champ: &Champion, role: Option<&str>) -> String {
    let pos_part = opgg_pos(role).map(|p| format!("/{p}")).unwrap_or_default();
    format!(
        "https://www.op.gg/champions/{}/counters{pos_part}?region=global&tier=emerald_plus",
        slug(champ)
    )
}

pub fn synergy_url(champ: &Champion, role: Option<&str>) -> String {
    let pos_part = opgg_pos(role).map(|p| format!("/{p}")).unwrap_or_default();
    format!(
        "https://www.op.gg/champions/{}/synergy{pos_part}?region=global&tier=emerald_plus",
        slug(champ)
    )
}

// ---------------------------------------------------------------------------
// Flight stream helpers
// ---------------------------------------------------------------------------
pub fn flight_text(html: &str) -> String {
    let mut out = String::new();
    let marker = "self.__next_f.push([1,\"";
    let end_marker = "\"])";
    let mut pos = 0usize;
    while let Some(rel) = html[pos..].find(marker) {
        let start = pos + rel + marker.len();
        let Some(rel_end) = html[start..].find(end_marker) else {
            break;
        };
        let chunk = &html[start..start + rel_end];
        let quoted = format!("\"{chunk}\"");
        if let Ok(decoded) = serde_json::from_str::<String>(&quoted) {
            out.push_str(&decoded);
        }
        pos = start + rel_end + end_marker.len();
    }
    out
}

fn is_hex(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_hexdigit())
}

fn ref_id(s: &str) -> Option<String> {
    let rest = s.strip_prefix('$')?;
    let rest = rest.strip_prefix('L').unwrap_or(rest);
    if is_hex(rest) {
        Some(rest.to_string())
    } else {
        None
    }
}

pub struct FlightTree {
    rows: Vec<(String, Value)>,
    index: HashMap<String, usize>,
    memo: HashMap<String, Value>,
}

impl FlightTree {
    pub fn new(text: &str) -> FlightTree {
        let mut rows: Vec<(String, Value)> = Vec::new();
        let mut index: HashMap<String, usize> = HashMap::new();
        for line in text.split('\n') {
            let Some(colon) = line.find(':') else { continue };
            let rid = &line[..colon];
            if !is_hex(rid) {
                continue;
            }
            let payload = &line[colon + 1..];
            if payload.starts_with("I[") {
                continue;
            }
            let value = if payload.starts_with('T') {
                if let Some(comma) = payload.find(',') {
                    if is_hex(&payload[1..comma]) {
                        Value::String(payload[comma + 1..].to_string())
                    } else {
                        continue;
                    }
                } else {
                    continue;
                }
            } else {
                match serde_json::from_str::<Value>(payload) {
                    Ok(v) => v,
                    Err(_) => continue,
                }
            };
            if let Some(&idx) = index.get(rid) {
                rows[idx].1 = value;
            } else {
                index.insert(rid.to_string(), rows.len());
                rows.push((rid.to_string(), value));
            }
        }
        FlightTree { rows, index, memo: HashMap::new() }
    }

    fn resolve_value(&mut self, v: &Value, stack: &mut Vec<String>) -> Value {
        match v {
            Value::String(s) => {
                if let Some(rid) = ref_id(s) {
                    if let Some(&idx) = self.index.get(&rid) {
                        if let Some(m) = self.memo.get(&rid) {
                            return m.clone();
                        }
                        if stack.iter().any(|x| x == &rid) {
                            return Value::Null;
                        }
                        stack.push(rid.clone());
                        let row = self.rows[idx].1.clone();
                        let out = self.resolve_value(&row, stack);
                        stack.pop();
                        self.memo.insert(rid, out.clone());
                        return out;
                    }
                }
                v.clone()
            }
            Value::Array(a) => {
                Value::Array(a.iter().map(|x| self.resolve_value(x, stack)).collect())
            }
            Value::Object(o) => Value::Object(
                o.iter()
                    .map(|(k, x)| (k.clone(), self.resolve_value(x, stack)))
                    .collect(),
            ),
            _ => v.clone(),
        }
    }

    fn resolve_row(&mut self, idx: usize) -> Value {
        let row = self.rows[idx].1.clone();
        let mut stack = Vec::new();
        self.resolve_value(&row, &mut stack)
    }

    pub fn tables(&mut self) -> Vec<Table> {
        let mut out: Vec<Table> = Vec::new();
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
        let n = self.rows.len();
        for idx in 0..n {
            let resolved = self.resolve_row(idx);
            let mut els: Vec<&Value> = Vec::new();
            collect_els(&resolved, &mut els);
            for el in els {
                let props = &el.as_array().unwrap()[3];
                let Some(children) = props.get("children") else { continue };
                let Some(ch) = children.as_array() else { continue };
                let Some(first) = ch.first() else { continue };
                if !is_el_type(first, "caption") {
                    continue;
                }
                let key = el.as_array().unwrap()[2].as_str().map(|s| s.to_string());
                let caption = node_text(first).trim().to_string();
                let sig = table_signature(&key, children, &caption);
                if !seen.insert(sig) {
                    continue;
                }
                out.push(Table { key, caption, children: children.clone() });
            }
        }
        out
    }
}

pub struct Table {
    pub key: Option<String>,
    pub caption: String,
    pub children: Value,
}

fn table_signature(key: &Option<String>, children: &Value, caption: &str) -> String {
    let mut sig = format!("{:?}|{}", key, caption);
    for (rk, _tr, metas) in table_rows_raw(children) {
        sig.push('|');
        sig.push_str(&format!("{:?}:{:?}", rk, metas));
    }
    sig
}

fn is_el(v: &Value) -> bool {
    match v.as_array() {
        Some(a) => a.len() >= 4 && a[0].as_str() == Some("$"),
        None => false,
    }
}

fn is_el_type(v: &Value, ty: &str) -> bool {
    match v.as_array() {
        Some(a) => a.len() >= 4 && a[0].as_str() == Some("$") && a[1].as_str() == Some(ty),
        None => false,
    }
}

fn el_props(v: &Value) -> Option<&serde_json::Map<String, Value>> {
    let a = v.as_array()?;
    if a.len() < 4 {
        return None;
    }
    a[3].as_object()
}

fn collect_els<'a>(v: &'a Value, out: &mut Vec<&'a Value>) {
    if is_el(v) {
        out.push(v);
        if let Some(p) = el_props(v) {
            if let Some(ch) = p.get("children") {
                collect_els(ch, out);
            }
        }
    } else if let Some(a) = v.as_array() {
        for x in a {
            collect_els(x, out);
        }
    } else if let Some(o) = v.as_object() {
        if let Some(ch) = o.get("children") {
            collect_els(ch, out);
        }
    }
}

fn collect_props<'a>(v: &'a Value, out: &mut Vec<&'a serde_json::Map<String, Value>>) {
    if is_el(v) {
        if let Some(p) = el_props(v) {
            out.push(p);
            if let Some(ch) = p.get("children") {
                collect_props(ch, out);
            }
        }
    } else if let Some(a) = v.as_array() {
        for x in a {
            collect_props(x, out);
        }
    } else if let Some(o) = v.as_object() {
        if let Some(ch) = o.get("children") {
            collect_props(ch, out);
        }
    }
}

pub fn node_text(v: &Value) -> String {
    fn rec(v: &Value, out: &mut String) {
        match v {
            Value::String(s) => {
                if !s.is_empty() && !s.starts_with('$') {
                    out.push_str(s);
                }
            }
            Value::Array(a) => {
                if a.len() >= 4 && a[0].as_str() == Some("$") {
                    if let Some(p) = a[3].as_object() {
                        if let Some(ch) = p.get("children") {
                            rec(ch, out);
                        }
                    }
                } else {
                    for x in a {
                        rec(x, out);
                    }
                }
            }
            Value::Object(o) => {
                if let Some(ch) = o.get("children") {
                    rec(ch, out);
                }
            }
            _ => {}
        }
    }
    let mut out = String::new();
    rec(v, &mut out);
    out
}

fn meta_id_string(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// Raw: (row_key, row_element, [(meta_type, meta_id)])
fn table_rows_raw<'a>(
    children: &'a Value,
) -> Vec<(Option<String>, &'a Value, Vec<(String, String)>)> {
    let mut els: Vec<&Value> = Vec::new();
    collect_els(children, &mut els);
    let mut rows = Vec::new();
    for tr in els {
        if !is_el_type(tr, "tr") {
            continue;
        }
        let mut props: Vec<&serde_json::Map<String, Value>> = Vec::new();
        collect_props(tr, &mut props);
        let mut metas = Vec::new();
        for p in props {
            let mt = p.get("metaType").and_then(|v| v.as_str());
            let mid = p.get("metaId").and_then(meta_id_string);
            if let (Some(mt), Some(mid)) = (mt, mid) {
                if !mt.is_empty() {
                    metas.push((mt.to_string(), mid));
                }
            }
        }
        let key = tr.as_array().unwrap()[2].as_str().map(|s| s.to_string());
        rows.push((key, tr, metas));
    }
    rows
}

fn parse_int(s: &str) -> Option<i64> {
    s.trim().replace(',', "").parse::<i64>().ok()
}

static STAT_FULL_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(\d+(?:\.\d+)?)%\s*([\d,]+)\s*games?\s*(\d+(?:\.\d+)?)%").unwrap());
static STAT_PICK_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(\d+(?:\.\d+)?)%\s*([\d,]+)\s*games?").unwrap());
static SHARD_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#""id":(50\d\d),"name":"([^"]+)","image_url":"(https://[^"]+/perkShard/\d+\.png)""#)
        .unwrap()
});
static HEADER_STATS: LazyLock<Vec<(&'static str, Regex)>> = LazyLock::new(|| {
    vec![
        ("win_rate", Regex::new(r">Win rate</em><b[^>]*>\s*(\d+(?:\.\d+)?)%").unwrap()),
        ("pick_rate", Regex::new(r">Pick rate</em><b[^>]*>\s*(\d+(?:\.\d+)?)%").unwrap()),
        ("ban_rate", Regex::new(r">Ban rate</em><b[^>]*>\s*(\d+(?:\.\d+)?)%").unwrap()),
    ]
});
static TIER_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"text-blue-500">([^<]*Tier)</span>"#).unwrap());
static TIER_FALLBACK_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r">(\d+\s*Tier)</(?:span|p)>").unwrap());
static AUGMENT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"<img[^>]*?alt="([^"]+)"[^>]*?src="(https://[^"]*/aram-augment/[^"]+)""#).unwrap()
});

fn stat_dict(txt: &str) -> Option<StatValues> {
    let m = STAT_FULL_RE.captures(txt)?;
    Some(StatValues {
        pick_rate: m.get(1)?.as_str().parse().ok()?,
        games: parse_int(m.get(2)?.as_str())?,
        win_rate: m.get(3)?.as_str().parse().ok()?,
    })
}

#[derive(Default, Clone, Copy)]
struct StatValues {
    pick_rate: f64,
    games: i64,
    win_rate: f64,
}

fn page_stats(page: &Value) -> (Option<f64>, Option<f64>, i64) {
    let pk = page.get("pick_rate").and_then(|v| v.as_f64().or_else(|| v.as_str().and_then(|s| s.parse().ok())));
    let wr = page.get("win_rate").and_then(|v| v.as_f64().or_else(|| v.as_str().and_then(|s| s.parse().ok())));
    let play = page
        .get("play")
        .or_else(|| page.get("games"))
        .and_then(|v| {
            v.as_i64()
                .or_else(|| v.as_f64().map(|f| f as i64))
                .or_else(|| v.as_str().and_then(parse_int))
        })
        .unwrap_or(0);
    let pick = pk.map(|v| if v <= 1.0 { v * 100.0 } else { v });
    let win = wr.map(|v| if v <= 1.0 { v * 100.0 } else { v });
    (pick, win, play)
}

fn active_ids(rows: Option<&Value>) -> Vec<i64> {
    let mut out = Vec::new();
    let Some(Value::Array(rows)) = rows else { return out };
    for row in rows {
        match row {
            Value::Array(inner) => {
                for r in inner {
                    if r.get("isActive").and_then(|v| v.as_bool()) == Some(true) {
                        if let Some(id) = r.get("id").and_then(|v| v.as_i64()) {
                            out.push(id);
                        }
                    }
                }
            }
            Value::Object(_) => {
                if row.get("isActive").and_then(|v| v.as_bool()) == Some(true) {
                    if let Some(id) = row.get("id").and_then(|v| v.as_i64()) {
                        out.push(id);
                    }
                }
            }
            _ => {}
        }
    }
    out
}

fn ids_from_import(imp: &Value) -> Option<(i64, i64, Vec<i64>)> {
    let ids: Vec<i64> = imp
        .get("selectedPerkIds")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_i64().or_else(|| x.as_str().and_then(parse_int))).collect())
        .unwrap_or_default();
    let primary = imp.get("primaryStyleId").and_then(|v| v.as_i64()).unwrap_or(0);
    let sub = imp.get("subStyleId").and_then(|v| v.as_i64()).unwrap_or(0);
    if ids.len() == 9 && primary != 0 && sub != 0 {
        Some((primary, sub, ids))
    } else {
        None
    }
}

fn parse_rune_pages(text: &str) -> Result<(i64, i64, Vec<i64>, (Option<f64>, Option<f64>, i64)), String> {
    static RUNE_PAGES_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#""rune_pages"\s*:\s*\["#).unwrap());
    let m = RUNE_PAGES_RE.find(text).ok_or_else(|| "No rune_pages found.".to_string())?;
    let bracket = text[m.start()..].find('[').map(|i| m.start() + i).ok_or("No rune_pages found.")?;
    let mut de = serde_json::Deserializer::from_str(&text[bracket..]);
    let pages = Value::deserialize(&mut de).map_err(|e| format!("rune_pages JSON: {e}"))?;
    let Some(pages) = pages.as_array() else { return Err("rune_pages is not a list.".into()) };
    for page in pages {
        if !page.is_object() {
            continue;
        }
        let stats = page_stats(page);
        let imp = page.get("importClientData").filter(|v| v.is_object()).or_else(|| {
            page.get("builds").and_then(|b| b.as_array()).and_then(|bs| {
                bs.iter().find_map(|b| {
                    let c = b.get("importClientData")?;
                    if c.is_object() && !c.is_null() {
                        Some(c)
                    } else {
                        None
                    }
                })
            })
        });
        if let Some(imp) = imp {
            if let Some((p, s, ids)) = ids_from_import(imp) {
                return Ok((p, s, ids, stats));
            }
        }
        if let Some(builds) = page.get("builds").and_then(|v| v.as_array()) {
            for b in builds {
                let mut ids = active_ids(b.get("main_runes"));
                ids.extend(active_ids(b.get("sub_runes")));
                ids.extend(active_ids(b.get("shards")));
                if ids.len() == 9 {
                    let p = b.get("primary_perk_style").and_then(|v| v.get("id")).and_then(|v| v.as_i64()).unwrap_or(0);
                    let s = b.get("perk_sub_style").and_then(|v| v.get("id")).and_then(|v| v.as_i64()).unwrap_or(0);
                    if p != 0 && s != 0 {
                        return Ok((p, s, ids, page_stats(b)));
                    }
                }
            }
        }
    }
    Err("No rune data found on page - layout may have changed.".into())
}

fn parse_shards(text: &str) -> (BTreeMap<String, String>, BTreeMap<String, String>) {
    let mut names = BTreeMap::new();
    let mut images = BTreeMap::new();
    for m in SHARD_RE.captures_iter(text) {
        let sid = m.get(1).unwrap().as_str().to_string();
        names.entry(sid.clone()).or_insert_with(|| m.get(2).unwrap().as_str().to_string());
        images.entry(sid).or_insert_with(|| m.get(3).unwrap().as_str().to_string());
    }
    (names, images)
}

fn row_items(text: &str, row_key: &str, limit: usize) -> Vec<i64> {
    let needle = format!("\"{row_key}_0\"");
    let Some(i) = text.find(&needle) else { return Vec::new() };
    let next_key = format!("\"{row_key}_1\"");
    let seg_end = text[i..].find(&next_key).map(|n| i + n).unwrap_or((i + 5000).min(text.len()));
    let seg = &text[i..seg_end];
    static ITEM_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#""metaType":"item","metaId":(\d+)"#).unwrap());
    let mut ids = Vec::new();
    for m in ITEM_RE.captures_iter(seg) {
        if let Ok(id) = m.get(1).unwrap().as_str().parse::<i64>() {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        if ids.len() >= limit {
            break;
        }
    }
    ids
}

fn parse_augments(html: &str) -> Vec<Augment> {
    let mut out: Vec<Augment> = Vec::new();
    for m in AUGMENT_RE.captures_iter(html) {
        let name = m.get(1).unwrap().as_str().to_string();
        let url = m.get(2).unwrap().as_str().to_string();
        if out.iter().any(|a| a.name == name) {
            continue;
        }
        out.push(Augment { name, image_url: url });
        if out.len() >= 12 {
            break;
        }
    }
    out
}

pub fn parse_build(
    html: &str,
    champion_id: i64,
    role: Option<String>,
    mode: &str,
    url: &str,
    data: &StaticData,
) -> Result<Build, String> {
    let mode = normalize_mode(mode);
    let head_len = html.len().min(6000);
    let head = html[..head_len].to_lowercase();
    if head.contains("just a moment") || head.contains("cf-chl") || head.contains("captcha") {
        return Err("Stats site served a bot-check page instead of the build.".into());
    }
    let flight = flight_text(html);
    let has_runes = flight.contains("\"rune_pages\"");
    if flight.is_empty() {
        return Err("No build data found on the page (blocked or layout changed).".into());
    }
    if !has_runes && mode != "aram_mayhem" {
        return Err("No rune_pages found (op.gg layout may have changed).".into());
    }

    let mut primary = 0i64;
    let mut sub = 0i64;
    let mut perks: Vec<i64> = Vec::new();
    let mut rune_stats: (Option<f64>, Option<f64>, i64) = (None, None, 0);
    if has_runes {
        let (p, s, ids, stats) = parse_rune_pages(&flight)?;
        primary = p;
        sub = s;
        perks = ids;
        rune_stats = stats;
    }
    let (shard_names, shard_images) = parse_shards(&flight);

    let mut tree = FlightTree::new(&flight);
    let all_tables = tree.tables();

    // Sort a copy for spell-table scanning (keyed tables first, like the Python parser).
    let mut spell_tables: Vec<&Table> = all_tables
        .iter()
        .filter(|t| t.caption.to_lowercase().contains("summonerspells"))
        .collect();
    spell_tables.sort_by(|a, b| {
        let ka = (a.key.is_none(), a.key.clone().unwrap_or_default());
        let kb = (b.key.is_none(), b.key.clone().unwrap_or_default());
        ka.cmp(&kb)
    });

    let mut spell_ids: Vec<i64> = Vec::new();
    let mut spell_stats: Option<StatValues> = None;
    'spells: for t in &spell_tables {
        let rows = table_rows_raw(&t.children);
        for (_rk, tr, metas) in rows {
            if metas.iter().any(|(mt, _)| mt == "spell") {
                let ids: Vec<i64> = metas
                    .iter()
                    .filter(|(mt, _)| mt == "spell")
                    .filter_map(|(_, mid)| parse_int(mid))
                    .take(2)
                    .collect();
                if ids.len() == 2 {
                    spell_ids = ids;
                    spell_stats = stat_dict(&node_text(tr));
                    break 'spells;
                }
            }
        }
    }
    if spell_ids.is_empty() {
        static SPELL_META_RE: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r#""metaId":(\d+),"metaType":"spell""#).unwrap());
        spell_ids = SPELL_META_RE
            .captures_iter(&flight)
            .filter_map(|m| parse_int(m.get(1).unwrap().as_str()))
            .take(2)
            .collect();
    }

    let mut starter_opts: Vec<ItemOption> = Vec::new();
    let mut boots_opts: Vec<ItemOption> = Vec::new();
    let mut core_opts: Vec<ItemOption> = Vec::new();
    let mut depth4: Vec<ItemOption> = Vec::new();
    let mut depth5: Vec<ItemOption> = Vec::new();
    let mut depth6: Vec<ItemOption> = Vec::new();

    fn add_opt(bucket: &mut Vec<ItemOption>, tr: &Value, metas: &[(String, String)]) {
        let ids: Vec<i64> = metas
            .iter()
            .filter(|(mt, _)| mt == "item")
            .filter_map(|(_, mid)| parse_int(mid))
            .collect();
        if ids.is_empty() || bucket.iter().any(|o| o.item_ids == ids) {
            return;
        }
        let txt = node_text(tr);
        if let Some(st) = stat_dict(&txt) {
            bucket.push(ItemOption {
                item_ids: ids,
                pick_rate: st.pick_rate,
                games: st.games,
                win_rate: Some(st.win_rate),
                ..Default::default()
            });
            return;
        }
        let m = STAT_PICK_RE.captures(&txt);
        let pick_rate = m.as_ref().and_then(|c| c.get(1)?.as_str().parse().ok()).unwrap_or(0.0);
        let games = m.as_ref().and_then(|c| parse_int(c.get(2)?.as_str())).unwrap_or(0);
        bucket.push(ItemOption { item_ids: ids, pick_rate, games, win_rate: None, ..Default::default() });
    }

    for t in &all_tables {
        for (row_key, tr, metas) in table_rows_raw(&t.children) {
            let Some(rk) = row_key else { continue };
            if rk.starts_with("starter_items_") || rk.starts_with("starting_items_") {
                add_opt(&mut starter_opts, tr, &metas);
            } else if rk.starts_with("boots_") {
                add_opt(&mut boots_opts, tr, &metas);
            } else if rk.starts_with("core_items_") {
                add_opt(&mut core_opts, tr, &metas);
            } else if let Some(rest) = rk.strip_prefix("depth_") {
                let slot = rest.chars().next();
                match slot {
                    Some('4') if rest.starts_with("4_") => add_opt(&mut depth4, tr, &metas),
                    Some('5') if rest.starts_with("5_") => add_opt(&mut depth5, tr, &metas),
                    Some('6') if rest.starts_with("6_") => add_opt(&mut depth6, tr, &metas),
                    _ => {}
                }
            }
        }
    }

    let mut core_items: Vec<i64> = if !core_opts.is_empty() {
        core_opts[0].item_ids.clone()
    } else {
        row_items(&flight, "core_items", 6)
    };
    if core_opts.is_empty() && !core_items.is_empty() {
        core_opts.push(ItemOption { item_ids: core_items.clone(), ..Default::default() });
    }
    if core_items.is_empty() && !core_opts.is_empty() {
        core_items = core_opts[0].item_ids.clone();
    }
    let mut boots: Vec<i64> = if !boots_opts.is_empty() {
        boots_opts[0].item_ids.iter().copied().take(1).collect()
    } else {
        row_items(&flight, "boots", 1)
    };
    if boots_opts.is_empty() && !boots.is_empty() {
        boots_opts.push(ItemOption { item_ids: boots.clone(), ..Default::default() });
    }
    if boots.is_empty() && !boots_opts.is_empty() {
        boots = boots_opts[0].item_ids.iter().copied().take(1).collect();
    }
    let starting_items: Vec<i64> = if !starter_opts.is_empty() {
        starter_opts[0].item_ids.clone()
    } else {
        let a = row_items(&flight, "starting_items", 3);
        if !a.is_empty() {
            a
        } else {
            row_items(&flight, "starter_items", 3)
        }
    };
    if starter_opts.is_empty() && !starting_items.is_empty() {
        starter_opts.push(ItemOption { item_ids: starting_items.clone(), ..Default::default() });
    }

    // Skills
    let mut skill_priority: Vec<String> = Vec::new();
    let mut skill_order: Vec<String> = Vec::new();
    let mut skill_stats: Option<StatValues> = None;
    for t in all_tables.iter().filter(|t| t.caption.to_lowercase().contains("skillorder")) {
        let rows = table_rows_raw(&t.children);
        let mut done = false;
        for (_rk, tr, metas) in rows {
            if !metas.iter().any(|(mt, _)| mt == "skill") {
                continue;
            }
            let mut levels: Vec<(i64, String)> = Vec::new();
            let mut els: Vec<&Value> = Vec::new();
            collect_els(tr, &mut els);
            for el in els {
                let Some(a) = el.as_array() else { continue };
                if a.len() < 4 || a[1].as_str() != Some("span") {
                    continue;
                }
                let Some(level_str) = a[2].as_str() else { continue };
                if level_str.is_empty() || !level_str.chars().all(|c| c.is_ascii_digit()) {
                    continue;
                }
                let letter = node_text(el).trim().to_string();
                if letter.chars().count() == 1 && "QWER".contains(&letter) {
                    if let Ok(level) = level_str.parse::<i64>() {
                        levels.push((level, letter));
                    }
                }
            }
            levels.sort_by_key(|(lvl, _)| *lvl);
            let order: Vec<String> = levels.into_iter().map(|(_, l)| l).collect();
            if order.len() > skill_order.len() {
                skill_order = order;
                let mut props: Vec<&serde_json::Map<String, Value>> = Vec::new();
                collect_props(tr, &mut props);
                skill_priority = props
                    .iter()
                    .filter(|p| p.get("metaType").and_then(|v| v.as_str()) == Some("skill"))
                    .filter_map(|p| p.get("extraData").and_then(|v| v.as_str()))
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_string())
                    .collect();
                skill_stats = stat_dict(&node_text(tr));
            }
            done = true;
            break;
        }
        if done && !skill_order.is_empty() {
            // keep scanning other tables too: the longest table wins
        }
    }
    if skill_priority.is_empty() {
        static SKILL_META_RE: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r#""metaType":"skill","metaId":"[^"]*","extraData":"([QWER])""#).unwrap()
        });
        for m in SKILL_META_RE.captures_iter(&flight) {
            let s = m.get(1).unwrap().as_str().to_string();
            if !skill_priority.contains(&s) {
                skill_priority.push(s);
                if skill_priority.len() == 3 {
                    break;
                }
            }
        }
    }

    // Header stats
    let mut win_rate = None;
    let mut pick_rate = None;
    let mut ban_rate = None;
    for (name, re) in HEADER_STATS.iter() {
        if let Some(m) = re.captures(html) {
            if let Ok(v) = m.get(1).unwrap().as_str().parse::<f64>() {
                match *name {
                    "win_rate" => win_rate = Some(v),
                    "pick_rate" => pick_rate = Some(v),
                    "ban_rate" => ban_rate = Some(v),
                    _ => {}
                }
            }
        }
    }
    let tier = TIER_RE
        .captures(html)
        .map(|m| m.get(1).unwrap().as_str().trim().to_string())
        .or_else(|| {
            TIER_FALLBACK_RE
                .captures(html)
                .map(|m| m.get(1).unwrap().as_str().trim().to_string())
        });

    let augments = if mode == "aram_mayhem" { parse_augments(html) } else { Vec::new() };

    let _ = data; // names are resolved on the frontend via bootstrap lookups

    Ok(Build {
        champion_id,
        role,
        mode: mode.to_string(),
        source_url: url.to_string(),
        primary_style: primary,
        sub_style: sub,
        perk_ids: perks,
        spell_ids,
        starting_items,
        skill_priority,
        skill_order,
        core_items,
        boots,
        starter_options: starter_opts,
        boots_options: boots_opts,
        core_builds: core_opts,
        fourth_items: depth4,
        fifth_items: depth5,
        sixth_items: depth6,
        shard_names,
        shard_images,
        augments,
        win_rate,
        pick_rate,
        ban_rate,
        tier,
        rune_pick_rate: rune_stats.0,
        rune_win_rate: rune_stats.1,
        rune_games: rune_stats.2,
        spell_pick_rate: spell_stats.map(|s| s.pick_rate),
        spell_win_rate: spell_stats.map(|s| s.win_rate),
        spell_games: spell_stats.map(|s| s.games).unwrap_or(0),
        skill_pick_rate: skill_stats.map(|s| s.pick_rate),
        skill_win_rate: skill_stats.map(|s| s.win_rate),
        skill_games: skill_stats.map(|s| s.games).unwrap_or(0),
        tags: Vec::new(),
    })
}

// ---------------------------------------------------------------------------
// Matchups (legacy generic JSON extraction, ported from the Python scraper)
// ---------------------------------------------------------------------------
const LIST_KEYS: &[&str] = &[
    "runes",
    "summoner_spells",
    "summonerSpells",
    "skill_masteries",
    "skillMasteries",
    "skills",
    "core_items",
    "coreItems",
    "boots",
];

fn iter_dicts<'a>(v: &'a Value, out: &mut Vec<&'a serde_json::Map<String, Value>>) {
    match v {
        Value::Object(o) => {
            out.push(o);
            for x in o.values() {
                iter_dicts(x, out);
            }
        }
        Value::Array(a) => {
            for x in a {
                iter_dicts(x, out);
            }
        }
        _ => {}
    }
}

fn lists_from_text(text: &str) -> Vec<Value> {
    let mut found = Vec::new();
    for key in LIST_KEYS {
        let re = Regex::new(&format!(r#""{}"\s*:\s*\["#, regex::escape(key))).unwrap();
        for m in re.find_iter(text) {
            let Some(bracket) = text[m.start()..].find('[').map(|i| m.start() + i) else {
                continue;
            };
            let mut de = serde_json::Deserializer::from_str(&text[bracket..]);
            if let Ok(val) = Value::deserialize(&mut de) {
                let mut obj = serde_json::Map::new();
                obj.insert(key.to_string(), val);
                found.push(Value::Object(obj));
            }
        }
    }
    found
}

fn load_root_fragments(html: &str) -> Vec<Value> {
    static NEXT_DATA_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?s)<script id="__NEXT_DATA__"[^>]*>(.*?)</script>"#).unwrap());
    if let Some(m) = NEXT_DATA_RE.captures(html) {
        if let Ok(v) = serde_json::from_str::<Value>(m.get(1).unwrap().as_str()) {
            return vec![v];
        }
    }
    let fl = flight_text(html);
    let mut texts: Vec<String> = Vec::new();
    if !fl.is_empty() {
        texts.push(fl);
    }
    texts.push(html.replace("\\\"", "\""));
    for t in texts {
        let found = lists_from_text(&t);
        if !found.is_empty() {
            return found;
        }
    }
    Vec::new()
}

fn g<'a>(d: &'a serde_json::Map<String, Value>, names: &[&str]) -> Option<&'a Value> {
    for n in names {
        if let Some(v) = d.get(*n) {
            if !v.is_null() {
                return Some(v);
            }
        }
    }
    None
}

fn val_to_i64(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn val_to_f64(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

pub fn parse_matchup_entries(html: &str, data: &StaticData) -> Vec<MatchupEntry> {
    let mut entries: Vec<MatchupEntry> = Vec::new();
    let roots = load_root_fragments(html);
    for root in &roots {
        let mut dicts = Vec::new();
        iter_dicts(root, &mut dicts);
        for d in dicts {
            for k in [
                "counters",
                "synergies",
                "counter_champions",
                "synergy_champions",
                "data",
                "list",
                "items",
            ] {
                let Some(Value::Array(items)) = d.get(k) else { continue };
                for item in items {
                    let Some(obj) = item.as_object() else { continue };
                    let Some(cid) = g(obj, &["championId", "champion_id", "id"]).and_then(val_to_i64) else {
                        continue;
                    };
                    let name = g(obj, &["name", "championName", "champion_name"])
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string())
                        .or_else(|| data.champion(cid).map(|c| c.name.clone()))
                        .unwrap_or_else(|| format!("Champion {cid}"));
                    let wr = g(obj, &["winRate", "win_rate", "winrate", "win_rate_percent"])
                        .and_then(val_to_f64)
                        .unwrap_or(0.0);
                    let games = g(obj, &["games", "matchCount", "match_count", "totalGames"])
                        .and_then(val_to_i64)
                        .unwrap_or(0);
                    let image_url = data.champion_icon(cid).unwrap_or_default();
                    entries.push(MatchupEntry { champion_id: cid, name, win_rate: wr, games, image_url });
                }
            }
        }
    }
    let mut seen = std::collections::HashSet::new();
    entries.retain(|e| seen.insert(e.champion_id));
    entries.truncate(15);
    entries
}
