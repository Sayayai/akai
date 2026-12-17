use mod_api::{Compound, Host, Tag, Text};

use crate::config::QuickVillagerConfig;
use crate::util::i18n;
use crate::util::nbt::{get_compound, get_i32, get_list, get_str};
use crate::util::text::{non_italic, translatable_non_italic};

/// Vanilla items that also have a same-named block id in the registry but use `item.minecraft.*`
/// as their item translation key (preferring item name over crop/block name).
const PREFER_ITEM_TRANSLATION_KEY: &[&str] = &[
    "minecraft:wheat",
    "minecraft:nether_wart",
    "minecraft:resin_clump",
];

/// Fallback set of common villager-trade block IDs when building lore without a live `Host`.
const COMMON_BLOCK_ITEM_IDS: &[&str] = &[
    "minecraft:bookshelf",
    "minecraft:lantern",
    "minecraft:glass",
    "minecraft:bell",
    "minecraft:campfire",
    "minecraft:glowstone",
    "minecraft:pumpkin",
    "minecraft:melon",
    "minecraft:stone",
    "minecraft:clay",
    "minecraft:quartz_block",
    "minecraft:quartz_pillar",
    "minecraft:smooth_quartz",
    "minecraft:terracotta",
    "minecraft:white_wool",
    "minecraft:orange_wool",
    "minecraft:magenta_wool",
    "minecraft:light_blue_wool",
    "minecraft:yellow_wool",
    "minecraft:lime_wool",
    "minecraft:pink_wool",
    "minecraft:gray_wool",
    "minecraft:light_gray_wool",
    "minecraft:cyan_wool",
    "minecraft:purple_wool",
    "minecraft:blue_wool",
    "minecraft:brown_wool",
    "minecraft:green_wool",
    "minecraft:red_wool",
    "minecraft:black_wool",
    "minecraft:emerald_block",
    "minecraft:red_sand",
    "minecraft:sand",
    "minecraft:podzol",
    "minecraft:packed_ice",
    "minecraft:blue_ice",
    "minecraft:slime_block",
    "minecraft:cactus",
    "minecraft:sea_pickle",
    "minecraft:lily_pad",
    "minecraft:moss_block",
    "minecraft:pointed_dripstone",
    "minecraft:small_dripleaf",
    "minecraft:rooted_dirt",
    "minecraft:cake",
];

pub fn build_display_name(entity_type: &str, entity_nbt: &Compound) -> Text {
    build_display_name_for_lang(entity_type, entity_nbt, "zh_cn")
}

pub fn build_display_name_for_lang(entity_type: &str, entity_nbt: &Compound, lang: &str) -> Text {
    if let Some(custom_name) = get_str(entity_nbt, "CustomName") {
        let cleaned = extract_plain_name(&custom_name);
        if !cleaned.is_empty() {
            return non_italic(cleaned, "yellow");
        }
    }
    match entity_type {
        "minecraft:zombie_villager" => {
            if is_baby(entity_nbt) {
                non_italic(
                    i18n::get_for(lang, "quick_villager.lore.baby_zombie_villager"),
                    "yellow",
                )
            } else {
                translatable_non_italic(
                    "entity.minecraft.zombie_villager",
                    i18n::get_for(lang, "quick_villager.lore.zombie_villager"),
                    Vec::new(),
                    "yellow",
                )
            }
        }
        "minecraft:wandering_trader" => translatable_non_italic(
            "entity.minecraft.wandering_trader",
            i18n::get_for(lang, "quick_villager.lore.wandering_trader"),
            Vec::new(),
            "yellow",
        ),
        _ => {
            if is_baby(entity_nbt) {
                return non_italic(
                    i18n::get_for(lang, "quick_villager.lore.baby_villager"),
                    "yellow",
                );
            }
            let prof = villager_profession_owned(entity_nbt)
                .filter(|p| !p.ends_with(":none") && p != "none");
            match prof {
                Some(p) => {
                    let base = translatable_non_italic(
                        "entity.minecraft.villager",
                        i18n::get_for(lang, "quick_villager.lore.villager"),
                        Vec::new(),
                        "yellow",
                    );
                    let prof_text = profession_component(&p, lang, "yellow");
                    let (open_paren, close_paren) = if i18n::is_zh_code(lang) {
                        ("（", "）")
                    } else {
                        (" (", ")")
                    };
                    base.append(non_italic(open_paren, "yellow"))
                        .append(prof_text)
                        .append(non_italic(close_paren, "yellow"))
                }
                None => translatable_non_italic(
                    "entity.minecraft.villager",
                    i18n::get_for(lang, "quick_villager.lore.villager"),
                    Vec::new(),
                    "yellow",
                ),
            }
        }
    }
}

pub fn build_lore(
    entity_type: &str,
    entity_nbt: &Compound,
    cfg: &QuickVillagerConfig,
) -> Vec<Text> {
    build_lore_for_lang(None, entity_type, entity_nbt, cfg, "zh_cn")
}

pub fn build_lore_for_lang(
    host: Option<&dyn Host>,
    entity_type: &str,
    entity_nbt: &Compound,
    cfg: &QuickVillagerConfig,
    lang: &str,
) -> Vec<Text> {
    let mut lines = Vec::new();
    let profession = villager_profession_owned(entity_nbt);
    if let Some(ref prof) = profession {
        let prefix = non_italic(
            i18n::get_for(lang, "quick_villager.lore.profession_prefix"),
            "gray",
        );
        lines.push(prefix.append(profession_component(prof, lang, "gray")));
    }
    if let Some(vdata) = get_compound(entity_nbt, "VillagerData") {
        if let Some(level) = get_i32(vdata, "level") {
            let prefix = non_italic(
                i18n::get_for(lang, "quick_villager.lore.level_prefix"),
                "gray",
            );
            lines.push(prefix.append(level_component(level, lang, "gray")));
        }
        if let Some(biome) = get_str(vdata, "type") {
            let prefix = non_italic(
                i18n::get_for(lang, "quick_villager.lore.biome_prefix"),
                "dark_gray",
            );
            lines.push(prefix.append(biome_component(&biome, lang, "dark_gray")));
        }
    }

    if let Some(conv) = get_i32(entity_nbt, "ConversionTime")
        && conv > 0
    {
        let secs = (conv.saturating_add(19) / 20).to_string();
        lines.push(non_italic(
            i18n::fmt_for(lang, "quick_villager.lore.curing_line", &[("secs", &secs)]),
            "green",
        ));
    }

    if cfg.show_trade_lore && cfg.max_trade_lore_lines > 0 {
        let trades = collect_trade_preview_texts(
            host,
            entity_type,
            profession.as_deref(),
            entity_nbt,
            cfg.filter_relevant_trades,
            cfg.max_trade_lore_lines,
        );
        if !trades.is_empty() {
            lines.push(non_italic(
                i18n::get_for(lang, "quick_villager.lore.trades_header"),
                "gold",
            ));
            for trade in trades {
                lines.push(non_italic("  ", "aqua").append(trade));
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

/// Collects client-translatable `Text` lines for villager trade previews.
/// Each item, block, and enchantment uses Minecraft's native translation keys so Chinese clients
/// render Chinese names, English clients render English names, and all other locales match natively.
pub fn collect_trade_preview_texts(
    host: Option<&dyn Host>,
    entity_type: &str,
    _profession_opt: Option<&str>,
    entity_nbt: &Compound,
    filter_relevant: bool,
    max_lines: usize,
) -> Vec<Text> {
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
        let buy_a = get_compound(recipe, "buy").map(|item| format_item_summary_text(host, item));
        let buy_b = get_compound(recipe, "buyB").map(|item| format_item_summary_text(host, item));
        let sell_text = format_item_summary_text(host, sell);

        let line = match (buy_a, buy_b) {
            (Some(a), Some(b)) => a
                .append(non_italic(" + ", "gray"))
                .append(b)
                .append(non_italic(" -> ", "gray"))
                .append(sell_text),
            (Some(a), None) => a.append(non_italic(" -> ", "gray")).append(sell_text),
            _ => non_italic("? -> ", "gray").append(sell_text),
        };
        out.push(line);
    }
    out
}

fn format_item_summary_text(host: Option<&dyn Host>, item: &Compound) -> Text {
    let id = get_str(item, "id").unwrap_or_else(|| "minecraft:air".to_string());
    let count = get_i32(item, "count")
        .or_else(|| get_i32(item, "Count"))
        .unwrap_or(1);

    if id == "minecraft:enchanted_book"
        && let Some(ench_text) = extract_enchantment_summary_text(item, "minecraft:stored_enchantments")
    {
        return if count > 1 {
            non_italic(format!("{count}x "), "aqua").append(ench_text)
        } else {
            ench_text
        };
    }

    let base_item = item_translation_component(host, &id, "aqua");
    let with_ench = if let Some(ench_text) =
        extract_enchantment_summary_text(item, "minecraft:enchantments")
    {
        base_item
            .append(non_italic(" (", "gray"))
            .append(ench_text)
            .append(non_italic(")", "gray"))
    } else {
        base_item
    };

    if count > 1 {
        non_italic(format!("{count}x "), "aqua").append(with_ench)
    } else {
        with_ench
    }
}

pub fn item_translation_key(host: Option<&dyn Host>, item_id: &str) -> String {
    let (ns, path) = split_namespaced_id(item_id);
    let canonical = format!("{ns}:{path}");
    if PREFER_ITEM_TRANSLATION_KEY.contains(&canonical.as_str()) {
        return format!("item.{ns}.{path}");
    }
    let is_block = match host {
        Some(h) => h.block_key(&canonical).is_some(),
        None => COMMON_BLOCK_ITEM_IDS.contains(&canonical.as_str()),
    };
    if is_block {
        format!("block.{ns}.{path}")
    } else {
        format!("item.{ns}.{path}")
    }
}

fn item_translation_component(host: Option<&dyn Host>, item_id: &str, color: &str) -> Text {
    let key = item_translation_key(host, item_id);
    let fallback = format_id_title(item_id);
    translatable_non_italic(key, fallback, Vec::new(), color)
}

fn extract_enchantment_summary_text(item: &Compound, component_key: &str) -> Option<Text> {
    let comps = get_compound(item, "components")?;
    let stored = get_compound(comps, component_key)?;
    let levels = get_compound(stored, "levels").unwrap_or(stored);

    let mut entries: Vec<(String, i32)> = Vec::new();
    for (k, v) in levels {
        let key = k.to_string_lossy().to_string();
        if let Tag::Int(lvl) = v {
            entries.push((key, *lvl));
        }
    }
    if entries.is_empty() {
        return None;
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));

    let mut iter = entries.into_iter();
    let (first_id, first_lvl) = iter.next()?;
    let mut root = enchantment_component(&first_id, first_lvl, "aqua");
    for (ench_id, lvl) in iter {
        root = root
            .append(non_italic(", ", "gray"))
            .append(enchantment_component(&ench_id, lvl, "aqua"));
    }
    Some(root)
}

fn enchantment_component(ench_id: &str, lvl: i32, color: &str) -> Text {
    let (ns, path) = split_namespaced_id(ench_id);
    let ench_key = format!("enchantment.{ns}.{path}");
    let ench_text = translatable_non_italic(ench_key, format_id_title(ench_id), Vec::new(), color);
    let lvl_key = format!("enchantment.level.{lvl}");
    let lvl_text = translatable_non_italic(lvl_key, roman_level(lvl), Vec::new(), color);
    ench_text
        .append(non_italic(" ", color))
        .append(lvl_text)
}

fn profession_component(prof_id: &str, lang: &str, color: &str) -> Text {
    let (ns, path) = split_namespaced_id(prof_id);
    let fallback = format_profession_name_for_lang(prof_id, lang);
    if path == "none" {
        return non_italic(fallback, color);
    }
    translatable_non_italic(format!("entity.{ns}.villager.{path}"), fallback, Vec::new(), color)
}

fn level_component(lvl: i32, lang: &str, color: &str) -> Text {
    let fallback = level_title_for_lang(lvl, lang);
    if (1..=5).contains(&lvl) {
        translatable_non_italic(format!("merchant.level.{lvl}"), fallback, Vec::new(), color)
    } else {
        non_italic(fallback, color)
    }
}

fn biome_component(biome_id: &str, lang: &str, color: &str) -> Text {
    let (ns, path) = split_namespaced_id(biome_id);
    let fallback = format_biome_name_for_lang(biome_id, lang);
    let mc_biome = match path {
        "snow" => "snowy_plains",
        other => other,
    };
    translatable_non_italic(format!("biome.{ns}.{mc_biome}"), fallback, Vec::new(), color)
}

fn split_namespaced_id(id: &str) -> (&str, &str) {
    match id.split_once(':') {
        Some((ns, path)) if !ns.is_empty() && !path.is_empty() => (ns, path),
        _ => ("minecraft", id),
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

fn format_profession_name_for_lang(id: &str, lang: &str) -> String {
    if !i18n::is_zh_code(lang) {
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

fn format_biome_name_for_lang(id: &str, lang: &str) -> String {
    if !i18n::is_zh_code(lang) {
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

fn level_title_for_lang(lvl: i32, lang: &str) -> &'static str {
    if i18n::is_zh_code(lang) {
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
    use mod_api::text::TextContent;

    #[test]
    fn librarian_lore_uses_translatable_components_for_items_and_enchantments() {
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

        let mut buy_b = Compound::new();
        buy_b.insert("id".into(), Tag::String("minecraft:book".into()));
        buy_b.insert("count".into(), Tag::Int(1));

        let mut recipe = Compound::new();
        recipe.insert("buy".into(), Tag::Compound(buy));
        recipe.insert("buyB".into(), Tag::Compound(buy_b));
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
        let trades = collect_trade_preview_texts(
            None,
            "minecraft:villager",
            Some("minecraft:librarian"),
            &villager,
            true,
            10,
        );
        assert_eq!(trades.len(), 1);
        assert_eq!(trades[0].plain(), "18x Emerald + Book -> Mending I");

        // Verify native Minecraft translation keys are present so clients localize automatically
        let serialized = format!("{:?}", trades[0]);
        assert!(serialized.contains("item.minecraft.emerald"));
        assert!(serialized.contains("item.minecraft.book"));
        assert!(serialized.contains("enchantment.minecraft.mending"));
        assert!(serialized.contains("enchantment.level.1"));

        let zh_lore = build_lore_for_lang(None, "minecraft:villager", &villager, &cfg, "zh_cn");
        let zh_plain: Vec<String> = zh_lore.iter().map(Text::plain).collect();
        assert!(zh_plain.iter().any(|l| l.contains("职业：图书管理员")));
        assert!(zh_plain.iter().any(|l| l.contains("等级：新手")));
        assert!(zh_plain.iter().any(|l| l.contains("交易预览：")));

        let en_lore = build_lore_for_lang(None, "minecraft:villager", &villager, &cfg, "en_us");
        let en_plain: Vec<String> = en_lore.iter().map(Text::plain).collect();
        assert!(en_plain.iter().any(|l| l.contains("Profession: Librarian")));
        assert!(en_plain.iter().any(|l| l.contains("Level: Novice")));
        assert!(en_plain.iter().any(|l| l.contains("Trades:")));

        let zh_name = build_display_name_for_lang("minecraft:villager", &villager, "zh_cn");
        assert_eq!(zh_name.plain(), "村民（图书管理员）");
        assert!(matches!(
            zh_name.content,
            TextContent::Translatable { ref key, .. } if key == "entity.minecraft.villager"
        ));
    }
}
