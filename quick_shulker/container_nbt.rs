use mod_api::{Compound, Host, ItemStack, Tag};

use super::registry::is_shulker_box_id;

pub const CONTAINER_COMPONENT_ID: &str = "minecraft:container";
const CONTAINER_REMOVAL_KEY: &str = "!minecraft:container";
pub const BUNDLE_COMPONENT_ID: &str = "minecraft:bundle_contents";
const BLOCK_ENTITY_DATA_COMPONENT_ID: &str = "minecraft:block_entity_data";
const CONTAINER_LOOT_COMPONENT_ID: &str = "minecraft:container_loot";
pub const MAX_NESTING_INSPECT_DEPTH: usize = 16;

/// Reads `minecraft:container` slot entries from an `ItemStack` into a fixed-length vector.
pub fn read_container_slots(
    stack: &ItemStack,
    host: &dyn Host,
    slot_count: usize,
) -> Vec<Option<ItemStack>> {
    let mut slots = vec![None; slot_count];
    if let Some(comps) = stack.components()
        && let Some(Tag::List(entries)) = comps.as_nbt().get(&CONTAINER_COMPONENT_ID.into())
    {
        for entry in entries {
            let Tag::Compound(map) = entry else {
                continue;
            };
            let Some(slot_num) = map.get(&"slot".into()).and_then(tag_as_int) else {
                continue;
            };
            if slot_num < 0 || (slot_num as usize) >= slot_count {
                continue;
            }
            let Some(Tag::Compound(item_nbt)) = map.get(&"item".into()) else {
                continue;
            };
            if let Some(parsed) = ItemStack::from_nbt(host, item_nbt) {
                slots[slot_num as usize] = Some(parsed);
            }
        }
    }
    slots
}

/// Writes slots back into `minecraft:container` on `stack`.
pub fn write_container_slots(
    stack: &mut ItemStack,
    host: &dyn Host,
    slots: &[Option<ItemStack>],
    slot_count: usize,
) -> Result<(), String> {
    let mut entries = Vec::new();
    for (idx, maybe_item) in slots.iter().take(slot_count).enumerate() {
        let Some(item) = maybe_item else {
            continue;
        };
        if item.count() == 0 {
            continue;
        }
        let item_nbt = item
            .to_nbt(host)
            .ok_or_else(|| "failed to convert child stack to NBT".to_string())?;
        let mut entry = Compound::new();
        entry.insert("slot".into(), Tag::Int(idx as i32));
        entry.insert("item".into(), Tag::Compound(item_nbt));
        entries.push(Tag::Compound(entry));
    }

    let mut comps = stack
        .components()
        .map(|c| c.as_nbt().clone())
        .unwrap_or_default();

    if entries.is_empty() {
        comps.remove(&CONTAINER_COMPONENT_ID.into());
        comps.remove(&CONTAINER_REMOVAL_KEY.into());
    } else {
        comps.remove(&CONTAINER_REMOVAL_KEY.into());
        comps.insert(CONTAINER_COMPONENT_ID.into(), Tag::List(entries));
    }

    stack
        .set_components(comps)
        .map_err(|e| format!("failed to update container components: {e:?}"))
}

/// Checks whether `stack` is prohibited inside a container (shulker or container item holding nested containers).
pub fn is_nested_forbidden(stack: &ItemStack, host: &dyn Host, prevent_nesting: bool) -> bool {
    if !prevent_nesting {
        return false;
    }
    let item_id = stack.item().id(host);
    if is_shulker_box_id(&item_id) {
        return true;
    }
    // Any container block item that carries nested items, block_entity_data.Items, loot, or nested bundles
    if let Some(comps) = stack.components() {
        let nbt = comps.as_nbt();
        if nbt.contains_key(&CONTAINER_LOOT_COMPONENT_ID.into()) {
            return true;
        }
        if let Some(tag) = nbt.get(&CONTAINER_COMPONENT_ID.into()) {
            if matches!(tag, Tag::List(items) if !items.is_empty())
                || contains_shulker_or_deep(tag, 0)
            {
                return true;
            }
        }
        if let Some(Tag::Compound(be)) = nbt.get(&BLOCK_ENTITY_DATA_COMPONENT_ID.into()) {
            if be.contains_key(&"LootTable".into()) {
                return true;
            }
            if let Some(items) = be.get(&"Items".into())
                && (matches!(items, Tag::List(v) if !v.is_empty())
                    || contains_shulker_or_deep(items, 0))
            {
                return true;
            }
        }
        if let Some(tag) = nbt.get(&BUNDLE_COMPONENT_ID.into())
            && contains_shulker_or_deep(tag, 0)
        {
            return true;
        }
    }
    false
}

fn contains_shulker_or_deep(tag: &Tag, depth: usize) -> bool {
    if depth >= MAX_NESTING_INSPECT_DEPTH {
        return true;
    }
    let Tag::List(items) = tag else {
        return false;
    };
    for entry in items {
        let item_compound = match entry {
            Tag::Compound(map) => match map.get(&"item".into()) {
                Some(Tag::Compound(inner)) => inner,
                _ => map,
            },
            _ => continue,
        };
        if let Some(Tag::String(id)) = item_compound.get(&"id".into())
            && is_shulker_box_id(&id.to_string_lossy())
        {
            return true;
        }
        if let Some(Tag::Compound(comps)) = item_compound.get(&"components".into()) {
            if comps.contains_key(&CONTAINER_LOOT_COMPONENT_ID.into()) {
                return true;
            }
            if let Some(sub) = comps.get(&CONTAINER_COMPONENT_ID.into())
                && (matches!(sub, Tag::List(v) if !v.is_empty())
                    || contains_shulker_or_deep(sub, depth + 1))
            {
                return true;
            }
            if let Some(Tag::Compound(be)) = comps.get(&BLOCK_ENTITY_DATA_COMPONENT_ID.into()) {
                if be.contains_key(&"LootTable".into()) {
                    return true;
                }
                if let Some(sub) = be.get(&"Items".into())
                    && (matches!(sub, Tag::List(v) if !v.is_empty())
                        || contains_shulker_or_deep(sub, depth + 1))
                {
                    return true;
                }
            }
            if let Some(sub) = comps.get(&BUNDLE_COMPONENT_ID.into())
                && contains_shulker_or_deep(sub, depth + 1)
            {
                return true;
            }
        }
    }
    false
}

fn tag_as_int(tag: &Tag) -> Option<i32> {
    match tag {
        Tag::Byte(v) => Some(*v as i32),
        Tag::Short(v) => Some(*v as i32),
        Tag::Int(v) => Some(*v),
        Tag::Long(v) => i32::try_from(*v).ok(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::prelude::ItemsHost;
    use mod_api::{Identifier, testing::FakeHost};

    fn setup_host() -> FakeHost {
        let mut host = FakeHost::new();
        let _ = host.registries.resolve_items([
            Identifier::parse("minecraft:blue_shulker_box").unwrap(),
            Identifier::parse("minecraft:shulker_box").unwrap(),
            Identifier::parse("minecraft:stone").unwrap(),
            Identifier::parse("minecraft:diamond").unwrap(),
            Identifier::parse("minecraft:bundle").unwrap(),
            Identifier::parse("minecraft:apple").unwrap(),
        ]);
        host
    }

    #[test]
    fn container_nbt_round_trip_and_empty_cleanup() {
        let host = setup_host();
        let shulker_key = host
            .item_key(&Identifier::parse("minecraft:blue_shulker_box").unwrap())
            .unwrap();
        let stone_key = host
            .item_key(&Identifier::parse("minecraft:stone").unwrap())
            .unwrap();
        let diamond_key = host
            .item_key(&Identifier::parse("minecraft:diamond").unwrap())
            .unwrap();

        let mut shulker = ItemStack::new(shulker_key, 1).unwrap();
        let mut slots = vec![None; 27];
        slots[0] = Some(ItemStack::new(stone_key, 12).unwrap());
        slots[26] = Some(ItemStack::new(diamond_key, 3).unwrap());

        write_container_slots(&mut shulker, &host, &slots, 27).unwrap();
        let decoded = read_container_slots(&shulker, &host, 27);
        assert_eq!(decoded[0].as_ref().map(|s| s.count()), Some(12));
        assert_eq!(decoded[26].as_ref().map(|s| s.count()), Some(3));
        assert!(decoded[1].is_none());

        let empty = vec![None; 27];
        write_container_slots(&mut shulker, &host, &empty, 27).unwrap();
        assert!(
            shulker
                .components()
                .and_then(|c| c.as_nbt().get(&CONTAINER_COMPONENT_ID.into()))
                .is_none()
        );
    }

    #[test]
    fn anti_nesting_blocks_shulkers_and_bundles_with_shulkers() {
        let host = setup_host();
        let shulker_key = host
            .item_key(&Identifier::parse("minecraft:shulker_box").unwrap())
            .unwrap();
        let bundle_key = host
            .item_key(&Identifier::parse("minecraft:bundle").unwrap())
            .unwrap();
        let apple_key = host
            .item_key(&Identifier::parse("minecraft:apple").unwrap())
            .unwrap();

        let shulker = ItemStack::new(shulker_key, 1).unwrap();
        let apple = ItemStack::new(apple_key, 4).unwrap();
        assert!(is_nested_forbidden(&shulker, &host, true));
        assert!(!is_nested_forbidden(&shulker, &host, false));
        assert!(!is_nested_forbidden(&apple, &host, true));

        let mut bundle = ItemStack::new(bundle_key, 1).unwrap();
        let mut patch = Compound::new();
        patch.insert(
            BUNDLE_COMPONENT_ID.into(),
            Tag::List(vec![Tag::Compound(shulker.to_nbt(&host).unwrap())]),
        );
        bundle.apply_components(&patch).unwrap();
        assert!(is_nested_forbidden(&bundle, &host, true));
    }
}
