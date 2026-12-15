//! Module E2E: QuickVillager (NBT sanitization, Mojang head textures, nesting/size guards,
//! client-localized trade previews for items, blocks, enchantments, curing & wandering traders).

use akai::config::QuickVillagerConfig;
use akai::modules::quick_villager::nbt_codec::{
    contains_nested_quick_villager, decode_villager_item, encode_villager_item_core_with_lang,
    sanitize_entity_nbt,
};
use akai::modules::quick_villager::textures::resolve_profile_component;
use akai::modules::quick_villager::trade_lore::{
    build_display_name_for_lang, build_lore_for_lang, collect_trade_preview_texts, is_baby,
    item_translation_key,
};
use akai::util::nbt::get_i32;
use mod_api::prelude::ItemsHost;
use mod_api::{Compound, Identifier, Tag, Text, testing::FakeHost};

#[test]
fn villager_nbt_roundtrip_client_localized_trades_and_guards() {
    let mut host = FakeHost::new();
    let _ = host
        .registries
        .resolve_items([Identifier::parse("minecraft:player_head").unwrap()]);
    let head_key = host
        .item_key(&Identifier::parse("minecraft:player_head").unwrap())
        .unwrap();

    // Librarian with Mending enchanted book + Bookshelf trade
    let mut ench_levels = Compound::new();
    ench_levels.insert("minecraft:mending".into(), Tag::Int(1));
    let mut stored_ench = Compound::new();
    stored_ench.insert("levels".into(), Tag::Compound(ench_levels));
    let mut book_comps = Compound::new();
    book_comps.insert("minecraft:stored_enchantments".into(), Tag::Compound(stored_ench));

    let mut sell_book = Compound::new();
    sell_book.insert("id".into(), Tag::String("minecraft:enchanted_book".into()));
    sell_book.insert("count".into(), Tag::Int(1));
    sell_book.insert("components".into(), Tag::Compound(book_comps));

    let mut buy_emerald = Compound::new();
    buy_emerald.insert("id".into(), Tag::String("minecraft:emerald".into()));
    buy_emerald.insert("count".into(), Tag::Int(14));

    let mut buy_book = Compound::new();
    buy_book.insert("id".into(), Tag::String("minecraft:book".into()));
    buy_book.insert("count".into(), Tag::Int(1));

    let mut recipe1 = Compound::new();
    recipe1.insert("buy".into(), Tag::Compound(buy_emerald));
    recipe1.insert("buyB".into(), Tag::Compound(buy_book));
    recipe1.insert("sell".into(), Tag::Compound(sell_book));
    recipe1.insert("specialPrice".into(), Tag::Int(-5));

    let mut buy_em2 = Compound::new();
    buy_em2.insert("id".into(), Tag::String("minecraft:emerald".into()));
    buy_em2.insert("count".into(), Tag::Int(9));
    let mut sell_shelf = Compound::new();
    sell_shelf.insert("id".into(), Tag::String("minecraft:bookshelf".into()));
    sell_shelf.insert("count".into(), Tag::Int(1));
    let mut recipe2 = Compound::new();
    recipe2.insert("buy".into(), Tag::Compound(buy_em2));
    recipe2.insert("sell".into(), Tag::Compound(sell_shelf));

    let mut offers = Compound::new();
    offers.insert("Recipes".into(), Tag::List(vec![Tag::Compound(recipe1), Tag::Compound(recipe2)]));

    let mut vdata = Compound::new();
    vdata.insert("profession".into(), Tag::String("minecraft:librarian".into()));
    vdata.insert("level".into(), Tag::Int(3));
    vdata.insert("type".into(), Tag::String("minecraft:plains".into()));

    let mut memories = Compound::new();
    memories.insert("minecraft:job_site".into(), Tag::Compound(Compound::new()));
    memories.insert("minecraft:home".into(), Tag::Compound(Compound::new()));
    let mut brain = Compound::new();
    brain.insert("memories".into(), Tag::Compound(memories));

    let mut raw = Compound::new();
    raw.insert("UUID".into(), Tag::IntArray(vec![1, 2, 3, 4]));
    raw.insert("Pos".into(), Tag::List(vec![Tag::Double(1.0_f64.to_bits())]));
    raw.insert("Xp".into(), Tag::Int(125));
    raw.insert("VillagerData".into(), Tag::Compound(vdata));
    raw.insert("Offers".into(), Tag::Compound(offers));
    raw.insert("Brain".into(), Tag::Compound(brain));

    let clean = sanitize_entity_nbt(&raw);
    assert!(!clean.contains_key(&"UUID".into()));
    assert!(!clean.contains_key(&"Pos".into()));
    assert!(!is_baby(&clean));

    // Chinese client encoding
    let cfg = QuickVillagerConfig::default();
    let (head_zh, name_zh, lore_zh) = encode_villager_item_core_with_lang(
        None,
        head_key,
        "minecraft:villager",
        &raw,
        "pickup-zh-001",
        &cfg,
        "zh_cn",
    )
    .expect("encode zh_cn librarian");
    assert_eq!(name_zh.plain(), "村民（图书管理员）");
    let zh_lines: Vec<String> = lore_zh.iter().map(Text::plain).collect();
    assert!(zh_lines.iter().any(|l| l.contains("职业：图书管理员")));
    assert!(zh_lines.iter().any(|l| l.contains("等级：老手")));
    assert!(zh_lines.iter().any(|l| l.contains("群系：平原")));
    assert!(zh_lines.iter().any(|l| l.contains("交易预览：")));

    // Native Minecraft translation keys allow ANY client to localize items, enchantments & professions
    let lore_debug = format!("{lore_zh:?}");
    for key in [
        "entity.minecraft.villager.librarian",
        "merchant.level.3",
        "biome.minecraft.plains",
        "item.minecraft.emerald",
        "item.minecraft.book",
        "enchantment.minecraft.mending",
        "enchantment.level.1",
    ] {
        assert!(lore_debug.contains(key), "missing translation key: {key}");
    }

    // English client encoding
    let (_head_en, name_en, lore_en) = encode_villager_item_core_with_lang(
        None,
        head_key,
        "minecraft:villager",
        &raw,
        "pickup-en-001",
        &cfg,
        "en_us",
    )
    .expect("encode en_us librarian");
    assert_eq!(name_en.plain(), "Villager (Librarian)");
    let en_lines: Vec<String> = lore_en.iter().map(Text::plain).collect();
    assert!(en_lines.iter().any(|l| l.contains("Profession: Librarian")));
    assert!(en_lines.iter().any(|l| l.contains("Level: Journeyman")));
    assert!(en_lines.iter().any(|l| l.contains("Trades:")));

    // Unfiltered librarian trades include bookshelf with `block.minecraft.bookshelf`
    let unfiltered = collect_trade_preview_texts(None, "minecraft:villager", Some("minecraft:librarian"), &clean, false, 10);
    assert_eq!(unfiltered.len(), 2);
    assert!(format!("{:?}", unfiltered[1]).contains("block.minecraft.bookshelf"));

    assert_eq!(item_translation_key(None, "minecraft:emerald"), "item.minecraft.emerald");
    assert_eq!(item_translation_key(None, "minecraft:wheat"), "item.minecraft.wheat");
    assert_eq!(item_translation_key(None, "minecraft:bookshelf"), "block.minecraft.bookshelf");

    // Decode round-trip
    let decoded = decode_villager_item(&head_zh).expect("decode head");
    assert_eq!(decoded.entity_type, "minecraft:villager");
    assert_eq!(decoded.pickup_uid, "pickup-zh-001");
    assert_eq!(get_i32(&decoded.entity_nbt, "Xp"), Some(125));

    // Built-in Mojang textures
    assert!(resolve_profile_component("minecraft:villager", Some("minecraft:librarian"), false, &cfg.textures).is_some());
    assert!(resolve_profile_component("minecraft:villager", None, true, &cfg.textures).is_some());
    assert!(resolve_profile_component("minecraft:zombie_villager", Some("minecraft:farmer"), false, &cfg.textures).is_some());
    assert!(resolve_profile_component("minecraft:wandering_trader", None, false, &cfg.textures).is_some());

    // Curing zombie villager & wandering trader
    let mut zombie = Compound::new();
    zombie.insert("ConversionTime".into(), Tag::Int(2400));
    assert!(build_lore_for_lang(None, "minecraft:zombie_villager", &zombie, &cfg, "zh_cn").iter().any(|l| l.plain().contains("120 秒")));
    assert!(build_lore_for_lang(None, "minecraft:zombie_villager", &zombie, &cfg, "en_us").iter().any(|l| l.plain().contains("120s")));
    assert_eq!(build_display_name_for_lang("minecraft:wandering_trader", &Compound::new(), "zh_cn").plain(), "流浪商人");

    // Nesting & size guards with localized errors
    let mut nested = raw.clone();
    nested.insert("akai_quick_villager".into(), Tag::Compound(Compound::new()));
    assert!(contains_nested_quick_villager(&Tag::Compound(nested.clone()), 0));
    assert!(encode_villager_item_core_with_lang(None, head_key, "minecraft:villager", &nested, "n1", &cfg, "zh_cn").unwrap_err().contains("嵌套"));
    assert!(encode_villager_item_core_with_lang(None, head_key, "minecraft:villager", &nested, "n2", &cfg, "en_us").unwrap_err().contains("nested"));

    let mut tiny = cfg.clone();
    tiny.max_nbt_bytes = 8;
    assert!(encode_villager_item_core_with_lang(None, head_key, "minecraft:villager", &raw, "big", &tiny, "zh_cn").is_err());
}
