use std::collections::{HashMap, HashSet};

use mod_api::{MobCategory, ServerHost, SpawnLimits, Text};

use crate::config::InfoConfig;
use crate::util::{i18n, text};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MobCapSlot {
    pub current: i32,
    pub cap: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DimensionMobCaps {
    pub slots: [MobCapSlot; 8],
    pub spawnable_chunks: i32,
}

/// Reads effective `(tps, mspt)` from the Horizon server host.
pub fn read_tps_mspt(host: &dyn ServerHost) -> (f64, f64) {
    let (tick_rate_raw, mspt_raw) = host.tick_stats();
    let mspt = if mspt_raw.is_finite() && mspt_raw >= 0.0 {
        mspt_raw
    } else {
        0.0
    };
    if tick_rate_raw.is_finite() && tick_rate_raw == 0.0 {
        return (0.0, mspt);
    }
    let target_rate = if tick_rate_raw.is_finite() && tick_rate_raw > 0.0 {
        f64::from(tick_rate_raw)
    } else {
        20.0
    };
    let tps = if mspt > 0.0 {
        (1000.0 / mspt).min(target_rate)
    } else {
        target_rate
    };
    (tps.clamp(0.0, target_rate), mspt)
}

/// Computes Carpet/vanilla-compatible 8-category mobcaps for every dimension with online players.
pub fn compute_dimension_mobcaps(host: &dyn ServerHost) -> HashMap<String, DimensionMobCaps> {
    let mut out = HashMap::new();
    for level in host.levels().list_levels() {
        let Some(dim_id) = level.dimension().id(host) else {
            continue;
        };
        let Some(players) = level.online_players(host) else {
            continue;
        };
        if players.is_empty() {
            continue;
        }

        let mut player_chunks = HashSet::with_capacity(players.len());
        for p in &players {
            if p.is_spectator(host).unwrap_or(false) {
                continue;
            }
            if let Some(pos) = p.entity().position(host)
                && pos[0].is_finite()
                && pos[2].is_finite()
            {
                let cx0 = (pos[0].floor() as i32).div_euclid(16);
                let cz0 = (pos[2].floor() as i32).div_euclid(16);
                player_chunks.insert((cx0, cz0));
            }
        }
        let mut visited_chunks = HashSet::with_capacity(player_chunks.len().min(16) * 289);
        let mut spawnable_chunks = 0i32;
        for (cx0, cz0) in player_chunks {
            for dx in -8..=8 {
                for dz in -8..=8 {
                    let key = (cx0.saturating_add(dx), cz0.saturating_add(dz));
                    if visited_chunks.insert(key)
                        && level
                            .can_spawn_entities_in_chunk(host, [key.0, key.1])
                            .unwrap_or(false)
                    {
                        spawnable_chunks += 1;
                    }
                }
            }
        }
        let limits = level.spawn_limits(host).unwrap_or(SpawnLimits::VANILLA);
        let mut counts = [0i32; 8];
        if let Some(entities) = level.all_entities(host) {
            for ent in entities {
                if let Some(cat) = ent.classification(host) {
                    counts[category_ordinal(cat)] += 1;
                }
            }
        }
        out.insert(dim_id, build_mobcaps(&counts, spawnable_chunks, &limits));
    }
    out
}

pub fn category_ordinal(cat: MobCategory) -> usize {
    match cat {
        MobCategory::Monster => 0,
        MobCategory::Creature => 1,
        MobCategory::Ambient => 2,
        MobCategory::Axolotls => 3,
        MobCategory::UndergroundWaterCreature => 4,
        MobCategory::WaterCreature => 5,
        MobCategory::WaterAmbient => 6,
        MobCategory::Misc => 7,
        _ => 7,
    }
}

pub fn build_mobcaps(
    counts: &[i32; 8],
    spawnable_chunks: i32,
    limits: &SpawnLimits,
) -> DimensionMobCaps {
    let limit_vals = [
        limits.monster as i32,
        limits.creature as i32,
        limits.ambient as i32,
        limits.axolotls as i32,
        limits.underground_water_creature as i32,
        limits.water_creature as i32,
        limits.water_ambient as i32,
        -1,
    ];

    let chunks = spawnable_chunks.max(0);
    let mut slots = [MobCapSlot { current: 0, cap: 0 }; 8];
    for idx in 0..8 {
        let cap = if limit_vals[idx] < 0 {
            -((chunks / 289).max(1))
        } else {
            ((limit_vals[idx] as i64 * chunks as i64) / 289).max(0) as i32
        };
        slots[idx] = MobCapSlot {
            current: counts[idx],
            cap,
        };
    }

    DimensionMobCaps {
        slots,
        spawnable_chunks: chunks,
    }
}

pub fn tps_color(tps: f64) -> &'static str {
    if tps >= 19.5 {
        "green"
    } else if tps >= 15.0 {
        "yellow"
    } else {
        "red"
    }
}

pub fn mspt_color(mspt: f64) -> &'static str {
    if mspt <= 40.0 {
        "green"
    } else if mspt <= 50.0 {
        "yellow"
    } else {
        "red"
    }
}

pub fn mobcap_current_color(current: i32, cap: i32) -> &'static str {
    if cap == 0 {
        return if current > 0 { "light_purple" } else { "green" };
    }
    if cap < 0 {
        return "green";
    }
    if current >= cap {
        "light_purple"
    } else if f64::from(current) >= f64::from(cap) * 0.85 {
        "red"
    } else if f64::from(current) >= f64::from(cap) * 0.65 {
        "yellow"
    } else {
        "green"
    }
}

pub fn mobcap_category_color(idx: usize) -> &'static str {
    match idx {
        0 => "dark_red",  // Monster
        1 => "green",     // Creature
        2 => "dark_gray", // Ambient
        3 => "white",     // Axolotls
        4 => "white",     // UndergroundWaterCreature
        5 => "dark_blue", // WaterCreature
        6 => "aqua",      // WaterAmbient
        _ => "white",     // Misc
    }
}

/// Builds the Carpet-style Tab list header (`Text::literal("")` if empty).
pub fn build_tab_header(cfg: &InfoConfig) -> Text {
    if cfg.header.is_empty() {
        Text::literal("")
    } else {
        Text::literal(&cfg.header)
    }
}

/// Builds the Carpet-style Tab list footer:
/// Line 1: `TPS: 20.0 MSPT: 12.4`
/// Line 2: `12/70,8/10,0/15,0/5,0/5,2/5,4/20,-/-1` (dynamically colored by load ratio & category)
/// Optional Line 3 (when `show_online_count = true`): localized online player count
pub fn build_tab_footer(
    cfg: &InfoConfig,
    tps: f64,
    mspt: f64,
    mobcaps: Option<&DimensionMobCaps>,
    online_count: usize,
    player_lang: &str,
) -> Text {
    let mut lines: Vec<Text> = Vec::new();

    if cfg.show_tps_mspt {
        let line = text::colored("TPS: ", "gray")
            .append(text::colored(format!("{tps:.1}"), tps_color(tps)))
            .append(text::colored(" MSPT: ", "gray"))
            .append(text::colored(format!("{mspt:.1}"), mspt_color(mspt)));
        lines.push(line);
    }

    if cfg.show_mobcaps {
        let default_caps = build_mobcaps(&[0; 8], 289, &SpawnLimits::VANILLA);
        let caps = mobcaps.unwrap_or(&default_caps);
        let mut line = Text::literal("");
        for (idx, slot) in caps.slots.iter().take(7).enumerate() {
            if idx > 0 {
                line = line.append(text::colored(",", "gray"));
            }
            line = line
                .append(text::colored(
                    slot.current.to_string(),
                    mobcap_current_color(slot.current, slot.cap),
                ))
                .append(text::colored("/", "gray"))
                .append(text::colored(slot.cap.to_string(), mobcap_category_color(idx)));
        }
        lines.push(line);
    }

    if cfg.show_online_count {
        let label = i18n::tr_for(player_lang, "在线玩家: ", "Online: ");
        let line = text::colored(label, "gray")
            .append(text::colored(online_count.to_string(), "aqua"));
        lines.push(line);
    }

    if lines.is_empty() {
        return Text::literal("");
    }

    let mut iter = lines.into_iter();
    let mut root = iter.next().unwrap_or_else(|| Text::literal(""));
    for next in iter {
        root = root.append(Text::literal("\n")).append(next);
    }
    root
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tps_mspt_and_mobcap_footer_matches_carpet_layout() {
        let cfg = InfoConfig::default();
        // Simulate 11 players' worth of chunks (3289 spawnable chunks -> 796 monster cap, etc.)
        let counts = [1402, 398, 103, 18, 41, 44, 40, 0];
        let caps = build_mobcaps(&counts, 3289, &SpawnLimits::VANILLA);
        assert_eq!(caps.slots[0], MobCapSlot { current: 1402, cap: 796 });
        assert_eq!(caps.slots[1], MobCapSlot { current: 398, cap: 113 });
        assert_eq!(caps.slots[2], MobCapSlot { current: 103, cap: 170 });
        assert_eq!(caps.slots[3], MobCapSlot { current: 18, cap: 56 });
        assert_eq!(caps.slots[4], MobCapSlot { current: 41, cap: 56 });
        assert_eq!(caps.slots[5], MobCapSlot { current: 44, cap: 56 });
        assert_eq!(caps.slots[6], MobCapSlot { current: 40, cap: 227 });
        assert_eq!(caps.slots[7], MobCapSlot { current: 0, cap: -11 });

        let footer = build_tab_footer(&cfg, 20.0, 24.7, Some(&caps), 11, "zh_cn");
        let plain = footer.plain();
        assert_eq!(
            plain,
            "TPS: 20.0 MSPT: 24.7\n1402/796,398/113,103/170,18/56,41/56,44/56,40/227"
        );
    }

    #[test]
    fn color_thresholds_and_optional_online_line_respect_language() {
        assert_eq!(tps_color(20.0), "green");
        assert_eq!(tps_color(18.0), "yellow");
        assert_eq!(tps_color(12.0), "red");
        assert_eq!(mspt_color(24.7), "green");
        assert_eq!(mspt_color(45.0), "yellow");
        assert_eq!(mspt_color(62.0), "red");
        assert_eq!(mobcap_current_color(80, 70), "light_purple");
        assert_eq!(mobcap_current_color(62, 70), "red");
        assert_eq!(mobcap_current_color(50, 70), "yellow");
        assert_eq!(mobcap_current_color(20, 70), "green");

        let mut cfg = InfoConfig::default();
        cfg.show_mobcaps = false;
        cfg.show_online_count = true;
        let zh = build_tab_footer(&cfg, 19.9, 10.2, None, 3, "zh_cn").plain();
        let en = build_tab_footer(&cfg, 19.9, 10.2, None, 3, "en_us").plain();
        assert!(zh.contains("在线玩家: 3"));
        assert!(en.contains("Online: 3"));
    }

    #[test]
    fn mobcap_zero_cap_color_highlights_nonzero_entities() {
        assert_eq!(mobcap_current_color(1, 0), "light_purple");
        assert_eq!(mobcap_current_color(0, 0), "green");
    }
}
