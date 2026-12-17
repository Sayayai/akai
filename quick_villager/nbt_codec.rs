use mod_api::{Compound, Host, Identifier, ItemStack, Tag};

use crate::config::QuickVillagerConfig;
use crate::util::nbt::{encode_vanilla_net_nbt, get_compound, get_i32, get_str, set_i32, set_str};

use super::textures::resolve_profile_component;
use super::trade_lore::{
    build_display_name_for_lang, build_lore_for_lang, is_baby, villager_profession_owned,
};

pub const PAYLOAD_ROOT_KEY: &str = "akai_quick_villager";
pub const SCHEMA_VERSION: i32 = 1;

const STRIP_ENTITY_KEYS: &[&str] = &[
    "UUID",
    "Pos",
    "Rotation",
    "Motion",
    "FallDistance",
    "Passengers",
    "leash",
    "Leash",
    "sleeping_pos",
    "SleepingX",
    "SleepingY",
    "SleepingZ",
    "PortalCooldown",
    "HurtTime",
    "DeathTime",
    "Fire",
    "Air",
    "OnGround",
    "WanderTarget",
    "wander_target",
    "Dimension",
    "HomePos",
    "home_pos",
    "HomeRadius",
    "home_radius",
    "id",
];

const STRIP_BRAIN_MEMORIES: &[&str] = &[
    "minecraft:home",
    "minecraft:job_site",
    "minecraft:potential_job_site",
    "minecraft:meeting_point",
    "home",
    "job_site",
    "potential_job_site",
    "meeting_point",
    "minecraft:secondary_job_site",
    "secondary_job_site",
    "minecraft:hiding_place",
    "hiding_place",
];

#[derive(Clone, Debug)]
pub struct DecodedVillagerPayload {
    pub schema_version: i32,
    pub data_version: i32,
    pub entity_type: String,
    pub pickup_uid: String,
    pub entity_nbt: Compound,
}

/// Inspects live entity NBT recursively to ensure it does not contain another captured QuickVillager item.
pub fn contains_nested_in_compound(map: &Compound, depth: usize) -> bool {
    if depth >= 32 {
        return true;
    }
    if map.contains_key(&PAYLOAD_ROOT_KEY.into()) {
        return true;
    }
    map.values()
        .any(|v| contains_nested_quick_villager(v, depth + 1))
}

pub fn contains_nested_quick_villager(tag: &Tag, depth: usize) -> bool {
    if depth >= 32 {
        return true;
    }
    match tag {
        Tag::Compound(map) => contains_nested_in_compound(map, depth),
        Tag::List(items) => items
            .iter()
            .any(|v| contains_nested_quick_villager(v, depth + 1)),
        _ => false,
    }
}

/// Sanitizes captured entity NBT in place: strips world-bound transient fields and brain home/work memories,
/// resets transient trade `specialPrice` modifiers, and preserves VillagerData, Offers, Xp, Gossips,
/// Inventory, ConversionTime, equipment, drop_chances, and DespawnDelay.
pub fn sanitize_entity_nbt(raw: &Compound) -> Compound {
    let mut nbt = raw.clone();
    for key in STRIP_ENTITY_KEYS {
        nbt.remove(&(*key).into());
    }

    if let Some(Tag::Compound(brain)) = nbt.get_mut(&"Brain".into())
        && let Some(Tag::Compound(memories)) = brain.get_mut(&"memories".into())
    {
        for mem_key in STRIP_BRAIN_MEMORIES {
            memories.remove(&(*mem_key).into());
        }
    }

    if let Some(Tag::Compound(offers)) = nbt.get_mut(&"Offers".into())
        && let Some(Tag::List(recipes)) = offers.get_mut(&"Recipes".into())
    {
        for entry in recipes.iter_mut() {
            if let Tag::Compound(recipe) = entry {
                recipe.insert("specialPrice".into(), Tag::Int(0));
            }
        }
    }

    nbt
}

/// Validates and serializes a captured villager/zombie_villager/wandering_trader into a `minecraft:player_head` ItemStack
/// plus display name and lore lines (host-free core for testability and pre-display validation).
pub fn encode_villager_item_core(
    head_key: mod_api::ItemKey,
    entity_type: &str,
    raw_nbt: &Compound,
    pickup_uid: &str,
    cfg: &QuickVillagerConfig,
) -> Result<(ItemStack, mod_api::Text, Vec<mod_api::Text>), String> {
    encode_villager_item_core_with_lang(None, head_key, entity_type, raw_nbt, pickup_uid, cfg, "zh_cn")
}

/// Validates and serializes a captured villager/zombie_villager/wandering_trader into a `minecraft:player_head` ItemStack
/// localized to the picking-up player's client language (`lang`), using native Minecraft translation
/// components for item/block/enchantment/profession names.
pub fn encode_villager_item_core_with_lang(
    host: Option<&dyn Host>,
    head_key: mod_api::ItemKey,
    entity_type: &str,
    raw_nbt: &Compound,
    pickup_uid: &str,
    cfg: &QuickVillagerConfig,
    lang: &str,
) -> Result<(ItemStack, mod_api::Text, Vec<mod_api::Text>), String> {
    if contains_nested_in_compound(raw_nbt, 0) {
        return Err(crate::util::i18n::get_for(lang, "quick_villager.nested_item_error"));
    }

    let sanitized = sanitize_entity_nbt(raw_nbt);
    let encoded_size = encode_vanilla_net_nbt(&sanitized)
        .map(|b| b.len())
        .map_err(|e| format!("failed to measure entity NBT size: {e}"))?;
    if encoded_size > cfg.max_nbt_bytes {
        return Err(crate::util::i18n::fmt_for(
            lang,
            "quick_villager.nbt_too_large",
            &[
                ("size", &encoded_size.to_string()),
                ("max", &cfg.max_nbt_bytes.to_string()),
            ],
        ));
    }

    let data_version = get_i32(raw_nbt, "DataVersion").unwrap_or(0);
    let mut stack = ItemStack::new(head_key, 1)
        .ok_or_else(|| "failed to build player_head stack".to_string())?;

    let mut payload = Compound::new();
    set_i32(&mut payload, "schema_version", SCHEMA_VERSION);
    set_i32(&mut payload, "data_version", data_version);
    set_str(&mut payload, "entity_type", entity_type);
    set_str(&mut payload, "pickup_uid", pickup_uid);
    payload.insert("entity_nbt".into(), Tag::Compound(sanitized.clone()));

    let mut custom_data = Compound::new();
    custom_data.insert(PAYLOAD_ROOT_KEY.into(), Tag::Compound(payload));

    let mut patch = Compound::new();
    patch.insert("minecraft:max_stack_size".into(), Tag::Int(1));
    patch.insert("minecraft:custom_data".into(), Tag::Compound(custom_data));

    if cfg.use_head_textures {
        let prof = villager_profession_owned(&sanitized);
        if let Some(profile) = resolve_profile_component(
            entity_type,
            prof.as_deref(),
            is_baby(&sanitized),
            &cfg.textures,
        ) {
            patch.insert("minecraft:profile".into(), Tag::Compound(profile));
        }
    }

    stack
        .apply_components(&patch)
        .map_err(|e| format!("failed to apply head components: {e:?}"))?;

    let display_name = build_display_name_for_lang(entity_type, &sanitized, lang);
    let lore = build_lore_for_lang(host, entity_type, &sanitized, cfg, lang);
    Ok((stack, display_name, lore))
}

/// Validates and serializes a captured villager/zombie_villager/wandering_trader into a `minecraft:player_head` ItemStack.
pub fn encode_villager_item(
    host: &dyn Host,
    entity_type: &str,
    raw_nbt: &Compound,
    pickup_uid: &str,
    cfg: &QuickVillagerConfig,
    lang: &str,
) -> Result<ItemStack, String> {
    let head_id = Identifier::parse("minecraft:player_head").map_err(|e| format!("{e}"))?;
    let head_key = host
        .item_key(&head_id)
        .ok_or_else(|| "minecraft:player_head unavailable".to_string())?;
    let (mut stack, display_name, lore) =
        encode_villager_item_core_with_lang(Some(host), head_key, entity_type, raw_nbt, pickup_uid, cfg, lang)?;
    stack
        .set_display(host, Some(&display_name), &lore)
        .map_err(|e| format!("failed to set head display text: {e:?}"))?;

    Ok(stack)
}

/// Extracts a `DecodedVillagerPayload` from an item stack if it is a QuickVillager token.
pub fn decode_villager_item(stack: &ItemStack) -> Option<DecodedVillagerPayload> {
    let comps = stack.components()?.as_nbt();
    let custom = match comps.get(&"minecraft:custom_data".into()) {
        Some(Tag::Compound(c)) => c,
        _ => return None,
    };
    let payload = get_compound(custom, PAYLOAD_ROOT_KEY)?;
    let schema_version = get_i32(payload, "schema_version")?;
    if schema_version != SCHEMA_VERSION {
        return None;
    }
    let data_version = get_i32(payload, "data_version").unwrap_or(0);
    let entity_type = get_str(payload, "entity_type")?;
    let pickup_uid = get_str(payload, "pickup_uid")?;
    if pickup_uid.is_empty() {
        return None;
    }
    let raw_entity_nbt = get_compound(payload, "entity_nbt")?;
    if contains_nested_in_compound(raw_entity_nbt, 0) {
        return None;
    }
    Some(DecodedVillagerPayload {
        schema_version,
        data_version,
        entity_type,
        pickup_uid,
        entity_nbt: sanitize_entity_nbt(raw_entity_nbt),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::testing::FakeHost;

    #[test]
    fn sanitize_strips_world_bindings_and_preserves_xp_trades_and_curing() {
        let mut memories = Compound::new();
        memories.insert("minecraft:home".into(), Tag::Compound(Compound::new()));
        memories.insert("minecraft:job_site".into(), Tag::Compound(Compound::new()));
        memories.insert("minecraft:admiring_item".into(), Tag::Byte(1));
        let mut brain = Compound::new();
        brain.insert("memories".into(), Tag::Compound(memories));

        let mut recipe = Compound::new();
        recipe.insert("specialPrice".into(), Tag::Int(-12));
        recipe.insert("maxUses".into(), Tag::Int(16));
        let mut offers = Compound::new();
        offers.insert("Recipes".into(), Tag::List(vec![Tag::Compound(recipe)]));

        let mut raw = Compound::new();
        raw.insert("UUID".into(), Tag::IntArray(vec![1, 2, 3, 4]));
        raw.insert("Pos".into(), Tag::List(vec![Tag::Double(10.0_f64.to_bits())]));
        raw.insert("Xp".into(), Tag::Int(240));
        raw.insert("ConversionTime".into(), Tag::Int(1200));
        raw.insert("Brain".into(), Tag::Compound(brain));
        raw.insert("Offers".into(), Tag::Compound(offers));

        let clean = sanitize_entity_nbt(&raw);
        assert!(!clean.contains_key(&"UUID".into()));
        assert!(!clean.contains_key(&"Pos".into()));
        assert_eq!(get_i32(&clean, "Xp"), Some(240));
        assert_eq!(get_i32(&clean, "ConversionTime"), Some(1200));

        let memories = get_compound(get_compound(&clean, "Brain").unwrap(), "memories").unwrap();
        assert!(!memories.contains_key(&"minecraft:home".into()));
        assert!(!memories.contains_key(&"minecraft:job_site".into()));
        assert!(memories.contains_key(&"minecraft:admiring_item".into()));

        let offers_clean = get_compound(&clean, "Offers").unwrap();
        let Some(Tag::List(recipes)) = offers_clean.get(&"Recipes".into()) else {
            panic!("missing Recipes");
        };
        let Tag::Compound(r0) = &recipes[0] else {
            panic!("recipe not compound");
        };
        assert_eq!(get_i32(r0, "specialPrice"), Some(0));
        assert_eq!(get_i32(r0, "maxUses"), Some(16));
    }

    #[test]
    fn encode_decode_round_trip_and_size_and_nesting_guards() {
        use mod_api::prelude::ItemsHost;

        let mut host = FakeHost::new();
        let _ = host
            .registries
            .resolve_items([Identifier::parse("minecraft:player_head").unwrap()]);
        let head_key = host
            .item_key(&Identifier::parse("minecraft:player_head").unwrap())
            .unwrap();

        let mut raw = Compound::new();
        raw.insert("Xp".into(), Tag::Int(55));
        let mut vdata = Compound::new();
        vdata.insert("profession".into(), Tag::String("minecraft:farmer".into()));
        raw.insert("VillagerData".into(), Tag::Compound(vdata));

        let cfg = QuickVillagerConfig::default();
        let (item, name, lore) =
            encode_villager_item_core(head_key, "minecraft:villager", &raw, "uid-1", &cfg)
                .expect("encodes cleanly");
        assert_eq!(item.count(), 1);
        assert_eq!(name.plain(), "村民（农民）");
        assert!(!lore.is_empty());

        let decoded = decode_villager_item(&item).expect("decodes cleanly");
        assert_eq!(decoded.entity_type, "minecraft:villager");
        assert_eq!(decoded.pickup_uid, "uid-1");
        assert_eq!(get_i32(&decoded.entity_nbt, "Xp"), Some(55));

        // Oversized NBT rejected
        let mut tiny_cfg = cfg.clone();
        tiny_cfg.max_nbt_bytes = 8;
        assert!(
            encode_villager_item_core(head_key, "minecraft:villager", &raw, "uid-2", &tiny_cfg)
                .is_err()
        );

        // Nested payload rejected
        let mut nested_raw = raw.clone();
        nested_raw.insert(PAYLOAD_ROOT_KEY.into(), Tag::Compound(Compound::new()));
        assert!(
            encode_villager_item_core(head_key, "minecraft:villager", &nested_raw, "uid-3", &cfg)
                .is_err()
        );
    }
}
