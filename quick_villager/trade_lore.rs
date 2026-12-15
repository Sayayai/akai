use crate::util::i18n::{self, is_zh};
use mod_api::{Compound, Tag, Text};

use crate::config::QuickVillagerConfig;
use crate::util::nbt::{get_compound, get_i32, get_list, get_str};
use crate::util::text::non_italic;

pub fn build_display_name(entity_type: &str, entity_nbt: &Compound) -> Text {
    if let Some(custom_name) = get_str(entity_nbt, "CustomName") {
        let cleaned = extract_plain_name(&custom_name);
        if !cleaned.is_empty() {
            return non_italic(cleaned, "yellow");
        }
    }
    let label = match entity_type {
        "minecraft:zombie_villager" => {
            if is_baby(entity_nbt) {
                i18n::get("quick_villager.lore.baby_zombie_villager")
            } else {
                i18n::get("quick_villager.lore.zombie_villager")
            }
        }
        "minecraft:wandering_trader" => i18n::get("quick_villager.lore.wandering_trader"),
        _ => {
            if is_baby(entity_nbt) {
                i18n::get("quick_villager.lore.baby_villager")
            } else {
                let prof = villager_profession_owned(entity_nbt)
                    .filter(|p| !p.ends_with(":none") && p != "none")
                    .map(|p| format_profession_name(&p));
                return match prof {
                    Some(p) => non_italic(
                        i18n::fmt("quick_villager.lore.villager_with_prof", &[("prof", &p)]),
                        "yellow",
                    ),
                    None => non_italic(i18n::get("quick_villager.lore.villager"), "yellow"),
                };
            }
        }
    };
    non_italic(label, "yellow")
}

pub fn build_lore(
    entity_type: &str,
    entity_nbt: &Compound,
    cfg: &QuickVillagerConfig,
) -> Vec<Text> {
    let mut lines = Vec::new();
    let profession = villager_profession_owned(entity_nbt);
    if let Some(ref prof) = profession {
        let prof_name = if is_zh() {
            format_profession_name(prof)
        } else {
            format_id_title(prof)
        };
        lines.push(non_italic(
            i18n::fmt("quick_villager.lore.profession_line", &[("prof", &prof_name)]),
            "gray",
        ));
    }
    if let Some(vdata) = get_compound(entity_nbt, "VillagerData") {
        if let Some(level) = get_i32(vdata, "level") {
            lines.push(non_italic(
                i18n::fmt("quick_villager.lore.level_line", &[("level", level_title(level))]),
                "gray",
            ));
        }
        if let Some(biome) = get_str(vdata, "type") {
            let biome_name = if is_zh() {
                format_biome_name(&biome)
            } else {
                format_id_title(&biome)
            };
            lines.push(non_italic(
                i18n::fmt("quick_villager.lore.biome_line", &[("biome", &biome_name)]),
                "dark_gray",
            ));
        }
    }

    if let Some(conv) = get_i32(entity_nbt, "ConversionTime")
        && conv > 0
    {
        let secs = (conv / 20).to_string();
        lines.push(non_italic(
            i18n::fmt("quick_villager.lore.curing_line", &[("secs", &secs)]),
            "green",
        ));
    }

    if cfg.show_trade_lore && cfg.max_trade_lore_lines > 0 {
        let trades = collect_trade_previews(
            entity_type,
            profession.as_deref(),
            entity_nbt,
            cfg.filter_relevant_trades,
            cfg.max_trade_lore_lines,
        );
        if !trades.is_empty() {
            lines.push(non_italic(i18n::get("quick_villager.lore.trades_header"), "gold"));
            for trade in trades {
                lines.push(non_italic(format!("  {trade}"), "aqua"));
            }
        }
    }
    lines
}

pub fn villager_profession_owned(entity_nbt: &Compound) -> Option<String> {
    get_compound(entity_nbt, "VillagerData").and_then(|d| get_str(d, "profession"))
}

pub fn is_baby(entity_nbt: &Compound) -> bool {
    if get_i32(entity_nbt, "Age").is_some_and(|age| age < 0) {
        return true;
    }
    matches!(entity_nbt.get(&"IsBaby".into()), Some(Tag::Byte(v)) if *v != 0)
}

fn collect_trade_previews(
    entity_type: &str,
    _profession_opt: Option<&str>,
    entity_nbt: &Compound,
    filter_relevant: bool,
    max_lines: usize,
) -> Vec<String> {
    let prof_owned = villager_profession_owned(entity_nbt);
    let profession = prof_owned.as_deref().unwrap_or("");
    let Some(offers) = get_compound(entity_nbt, "Offers") else {
        return Vec::new();
    };
    let Some(recipes) = get_list(offers, "Recipes") else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for entry in recipes {
        if out.len() >= max_lines {
            break;
        }
        let Tag::Compound(recipe) = entry else {
            continue;
        };
        let Some(sell) = get_compound(recipe, "sell") else {
            continue;
        };
        let sell_id = get_str(sell, "id").unwrap_or_default();
        if filter_relevant
            && entity_type == "minecraft:villager"
            && profession == "minecraft:librarian"
            && sell_id != "minecraft:enchanted_book"
        {
            continue;
        }
        let buy_a = get_compound(recipe, "buy").map(format_item_summary);
        let buy_b = get_compound(recipe, "buyB").map(format_item_summary);
        let sell_str = format_item_summary(sell);
        let cost = match (buy_a, buy_b) {
            (Some(a), Some(b)) => format!("{a} + {b}"),
            (Some(a), None) => a,
            _ => "?".to_string(),
        };
        out.push(format!("{cost} -> {sell_str}"));
    }
    out
}

fn format_item_summary(item: &Compound) -> String {
    let id = get_str(item, "id").unwrap_or_else(|| "item".to_string());
    let count = get_i32(item, "count")
        .or_else(|| get_i32(item, "Count"))
        .unwrap_or(1);

    if id == "minecraft:enchanted_book"
        && let Some(ench_desc) = extract_enchantment_summary(item)
    {
        return ench_desc;
    }
    let clean = format_id_title(&id);
    if count > 1 {
        format!("{count}x {clean}")
    } else {
        clean
    }
}

fn extract_enchantment_summary(item: &Compound) -> Option<String> {
    let comps = get_compound(item, "components")?;
    let stored = get_compound(comps, "minecraft:stored_enchantments")?;
    let levels = get_compound(stored, "levels").unwrap_or(stored);
    let mut parts = Vec::new();
    for (k, v) in levels {
        let key = k.to_string_lossy();
        if let Tag::Int(lvl) = v {
            parts.push(format!("{} {}", format_id_title(&key), roman_level(*lvl)));
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(", "))
    }
}

fn extract_plain_name(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with('{')
        && let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed)
        && let Some(text) = val.get("text").and_then(|v| v.as_str())
    {
        return text.to_string();
    }
    trimmed.trim_matches('"').to_string()
}

pub fn format_id_title(id: &str) -> String {
    let short = id.split(':').next_back().unwrap_or(id);
    short
        .split('_')
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut chars = w.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn format_profession_name(id: &str) -> String {
    if !is_zh() {
        return format_id_title(id);
    }
    let key = id.strip_prefix("minecraft:").unwrap_or(id);
    match key {
        "none" => "无业",
        "nitwit" => "傻子",
        "armorer" => "盔甲匠",
        "butcher" => "屠夫",
        "cartographer" => "制图师",
        "cleric" => "牧师",
        "farmer" => "农民",
        "fisherman" => "渔夫",
        "fletcher" => "制箭师",
        "leatherworker" => "皮匠",
        "librarian" => "图书管理员",
        "mason" => "石匠",
        "shepherd" => "牧羊人",
        "toolsmith" => "工具匠",
        "weaponsmith" => "武器匠",
        _ => return format_id_title(id),
    }
    .to_string()
}

fn format_biome_name(id: &str) -> String {
    if !is_zh() {
        return format_id_title(id);
    }
    let key = id.strip_prefix("minecraft:").unwrap_or(id);
    match key {
        "plains" => "平原",
        "desert" => "沙漠",
        "jungle" => "丛林",
        "savanna" => "热带草原",
        "snow" => "雪原",
        "swamp" => "沼泽",
        "taiga" => "针叶林",
        _ => return format_id_title(id),
    }
    .to_string()
}

fn level_title(lvl: i32) -> &'static str {
    if is_zh() {
        match lvl {
            1 => "新手",
            2 => "学徒",
            3 => "老手",
            4 => "专家",
            5.. => "大师",
            _ => "未知",
        }
    } else {
        match lvl {
            1 => "Novice",
            2 => "Apprentice",
            3 => "Journeyman",
            4 => "Expert",
            5.. => "Master",
            _ => "Unknown",
        }
    }
}

fn roman_level(lvl: i32) -> String {
    match lvl {
        1 => "I".to_string(),
        2 => "II".to_string(),
        3 => "III".to_string(),
        4 => "IV".to_string(),
        5 => "V".to_string(),
        n => n.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn librarian_lore_decodes_enchanted_books() {
        let mut levels = Compound::new();
        levels.insert("minecraft:mending".into(), Tag::Int(1));
        let mut stored = Compound::new();
        stored.insert("levels".into(), Tag::Compound(levels));
        let mut comps = Compound::new();
        comps.insert("minecraft:stored_enchantments".into(), Tag::Compound(stored));

        let mut sell = Compound::new();
        sell.insert("id".into(), Tag::String("minecraft:enchanted_book".into()));
        sell.insert("count".into(), Tag::Int(1));
        sell.insert("components".into(), Tag::Compound(comps));

        let mut buy = Compound::new();
        buy.insert("id".into(), Tag::String("minecraft:emerald".into()));
        buy.insert("count".into(), Tag::Int(18));

        let mut recipe = Compound::new();
        recipe.insert("buy".into(), Tag::Compound(buy));
        recipe.insert("sell".into(), Tag::Compound(sell));

        let mut offers = Compound::new();
        offers.insert("Recipes".into(), Tag::List(vec![Tag::Compound(recipe)]));

        let mut vdata = Compound::new();
        vdata.insert("profession".into(), Tag::String("minecraft:librarian".into()));
        vdata.insert("level".into(), Tag::Int(1));
        vdata.insert("type".into(), Tag::String("minecraft:plains".into()));

        let mut villager = Compound::new();
        villager.insert("VillagerData".into(), Tag::Compound(vdata));
        villager.insert("Offers".into(), Tag::Compound(offers));

        let cfg = QuickVillagerConfig::default();
        let trades = collect_trade_previews(
            "minecraft:villager",
            Some("minecraft:librarian"),
            &villager,
            true,
            10,
        );
        assert_eq!(trades, vec!["18x Emerald -> Mending I".to_string()]);
        let lore = build_lore("minecraft:villager", &villager, &cfg);
        assert!(!lore.is_empty());
    }
}
