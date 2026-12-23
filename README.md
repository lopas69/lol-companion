# LoL Companion (Rust + Tauri)

A Windows desktop companion for League of Legends, inspired by Blitz.gg.  
It detects the game automatically, shows builds, runes, matchups and player scouting during champion select, and gives a live-game dashboard with objective timers and an always-on-top overlay.

![Windows](https://img.shields.io/badge/Windows-10%20%2F%2011-0078D7?style=flat&logo=windows&logoColor=white)
![Rust](https://img.shields.io/badge/Rust-2021-000000?style=flat&logo=rust&logoColor=white)
![Tauri](https://img.shields.io/badge/Tauri-2-24C8DB?style=flat&logo=tauri&logoColor=white)

---

## Features

### Automatic game detection
- Finds the League client through its process command line or `lockfile`.
- Detects game phases: champion select, in game, reconnect, post-game.
- Detects the selected champion, role and the current game mode (5v5, ARAM, ARAM: Mayhem).
- Raises the window automatically in champion select (always on top there) and in game.
- After a match ends, loads the post-game analysis automatically.

### Champion select
- Recommended runes, summoner spells, item build and skill order (op.gg data).
- Counters and synergy for the champion and role.
- Enemy team champions with a **Build vs** button (matchup-specific build).
- Player scouting: name, rank (Solo/Duo, then Flex) and win rate for both teams.
- Auto-import: runes (rune page), summoner spells and an in-game item set.
- Auto-import can be turned off in Settings or with the Auto-Import switch.

### Live game
- Dashboard with all 10 players; click any player for their build.
- **All Builds** modal: one card per player with final build, start, boots, spells, runes and skills.
- Objective timers: game clock, Dragon, Baron, Herald, Voidgrubs (from Live Client API events).
- Rank and win rate for every player where the client provides a puuid.

### Champion database
- All champions from Data Dragon with search.
- Champion details: passive and abilities with descriptions, cooldowns, costs and icons.
- Base stats per level, lore and tips.
- Role-specific recommended build with one-click import.

### Summoner profiles (Riot Games API)
- Search by Riot ID (`Name#TAG`).
- Summoner level and icon, ranked entries (Solo/Duo, Flex), win rate, W/L.
- Recent matches (last 10) with champion, KDA, CS, damage and result.
- Champion performance over recent matches: games, wins, WR, KDA, CS/min.

### Post-game analysis
- Result, KDA, CS, CS/min, damage, damage/min, vision score, gold and items.
- Comparison against the last 5 matches (KDA, CS/min, damage/min, vision/min).
- Improvement suggestions generated from the numbers.

### Overlay
- Separate transparent, always-on-top window with skipping taskbar.
- Shows the current champion, objective timers and enemy champions.
- Movable (drag) and resizable.
- Global hotkey to show/hide (default `F8`; change it in Settings).
- Toggle also from the **Show Overlay** button in the sidebar.

### Settings
- Riot API key, platform (euw1, eun1, na1, ...) and region (europe, americas, asia, sea).
- Overlay hotkey, opacity and always-on-top.
- Auto-import on/off.
- Saved to `%LOCALAPPDATA%\LoLCompanion\settings.json`.

---

## Requirements

- Windows 10 or 11
- WebView2 runtime (already present on Windows 10/11)
- League of Legends client
- Rust toolchain (for building from source)
- Optional: Riot Games API key from [developer.riotgames.com](https://developer.riotgames.com) for profile search

---

## Installation

### Use the built app
1. Run `dist\LoL Companion.exe` (or the NSIS installer if available).
2. Start League of Legends.
3. Start LoL Companion.
4. Open **Settings** and paste a Riot API key if you want profile search.

### Build from source

Requirements: Rust (stable) and Visual Studio C++ build tools.

```
cd src-tauri
cargo build --release
```

The executable is created at:

```
src-tauri/target/release/lol-companion.exe
```

Run it from the terminal:

```
cd src-tauri
cargo run --release
```

### Build the installer (NSIS)

```
cd src-tauri
cargo tauri build
```

The installer is written to `src-tauri/target/release/bundle/nsis/`.

---

## Data sources and caching

- **Data Dragon** (`ddragon.leagueoflegends.com`): champions, items, spells, runes, champion details. Cached in `%LOCALAPPDATA%\LoLCompanion\ddragon`.
- **op.gg** public pages: builds, runes, skill order, counters, synergy. Parsed from the page's Flight data. Cached in `%LOCALAPPDATA%\LoLCompanion\builds` and `matchups` (builds 2 h, matchups 1 h). Stale cache is used when the site is unavailable.
- **League Client (LCU) local API**: game phase, champion select, current summoner, match history, rank, rune page and item set import, Live Client API on port 2999.
- **Riot Games API**: account, summoner, ranked and match data for profile search.

No statistics are invented. When data is missing, the UI shows `—` or a clear message.

---

## Configuration

Settings are stored in:

```
%LOCALAPPDATA%\LoLCompanion\settings.json
```

| Field | Meaning | Default |
|---|---|---|
| `riot_api_key` | Riot Games API key (development keys expire after 24 h) | empty |
| `platform` | Platform routing value, e.g. `euw1`, `na1`, `kr` | `euw1` |
| `region` | Regional routing value: `europe`, `americas`, `asia`, `sea` | `europe` |
| `overlay_hotkey` | Global hotkey for the overlay, e.g. `F8`, `Ctrl+Shift+O` | `F8` |
| `overlay_opacity` | Overlay opacity, 0.2 to 1.0 | `0.92` |
| `auto_import` | Auto-import runes, spells and items in champion select | `true` |
| `overlay_always_on_top` | Keep the overlay above other windows | `true` |

If the hotkey cannot be registered, another app may already use it. Pick a different one in Settings.

---

## Project structure

```
lol_companion_rs/
├── src-tauri/
│   ├── Cargo.toml
│   ├── tauri.conf.json          # main window + overlay window
│   ├── capabilities/default.json
│   ├── build.rs
│   └── src/
│       ├── main.rs               # entry point
│       ├── lib.rs                # Tauri commands, shared state, monitor loop
│       ├── models.rs             # serializable data types
│       ├── lcu.rs                # League Client API, Live Client API, parsing
│       ├── fetcher.rs            # op.gg fetching + memory/disk cache
│       ├── scraper.rs            # op.gg Flight data parser
│       ├── riot.rs               # Riot Games API client
│       └── static_data.rs        # Data Dragon data + champion details
├── ui/
│   ├── index.html                # main app window
│   ├── app.js                    # frontend controller (vanilla JS)
│   ├── styles.css                # dark Blitz-inspired theme
│   ├── overlay.html              # overlay window
│   ├── overlay.js
│   └── overlay.css
├── dist/
│   └── LoL Companion.exe         # portable build
└── README.md
```

---

## Notes

- This app uses only official or public interfaces: Riot Client local API, Riot Games API and Data Dragon. It does not read game memory, inject code, or automate gameplay.
- Riot API development keys expire every 24 hours. For long-term use, register a personal key at the Riot Developer Portal and paste it in Settings.
- op.gg page layout can change. If builds stop loading, the parser in `scraper.rs` needs an update.
- The app reuses cached builds when the internet or op.gg is unavailable.
