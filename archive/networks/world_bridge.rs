//! Horizon Mod SDK bridge for NetworksExpansion.
//!
//! Translates between pure-Rust Networks types (`BlockCoord`, `ItemKey`,
//! `NetworkItemDef`, `GuiSlotItem`) and verified Horizon SDK `sdk-95beb8fa`
//! handles (`ServerHost`, `Host`, `PlayerRef`, `LevelRef`, `ItemStack`,
//! `BlockState`, `BlockKey`, `DimensionKey`, `Compound`, `Tag`).

use mod_api::{
    BlockUpdateFlags, Compound, DimensionKey, Host, Identifier, ItemStack, LevelRef, PlayerRef,
    ServerHost, Tag, Text,
};

use super::gui::GuiSlotItem;
use super::items::{NetworkItemDef, find_item};
use super::types::{BlockCoord, ItemKey, MatchOption, StoredItemStack};

/// Key inside `minecraft:custom_data` identifying a Networks / NetworksExpansion custom item.
pub const CUSTOM_DATA_ITEM_ID_KEY: &str = "akai_network_item";

/// Key inside `minecraft:custom_data` storing serialized per-tool state (e.g. bound coordinates).
pub const CUSTOM_DATA_TOOL_STATE_KEY: &str = "akai_network_tool_state";

/// Exclusive upper bound of the player's main inventory slots (`0..36`: 0..9 hotbar, 9..36 storage).
const MAIN_INVENTORY_SLOT_LIMIT: u32 = 36;

/// Off-hand slot index in Horizon's `player_inventory_slots` / `set_inventory_slot` mapping.
const OFFHAND_INVENTORY_SLOT: u32 = 40;

/// Returns the player's current dimension identifier (e.g. `"minecraft:overworld"`),
/// defaulting to `"minecraft:overworld"` if the player handle is stale or unavailable.
pub fn player_dim_id(host: &dyn ServerHost, player: PlayerRef) -> String {
    player
        .dimension(host)
        .map(|k| k.to_string())
        .unwrap_or_else(|| "minecraft:overworld".to_string())
}

/// Parses a dimension identifier string into a Horizon `DimensionKey`.
///
/// Supports canonical (`"minecraft:overworld"`, `"minecraft:the_nether"`, `"minecraft:the_end"`),
/// short aliases (`"overworld"`, `"the_nether"`, `"nether"`, `"the_end"`, `"end"`), and
/// `Identifier::parse` normalization, falling back to `DimensionKey::OVERWORLD` for unknown dims.
pub fn parse_dim_key(dim: &str) -> DimensionKey {
    let trimmed = dim.trim();
    if let Ok(id) = Identifier::parse(trimmed) {
        if id.namespace() == "minecraft" {
            return match id.path() {
                "the_nether" | "nether" => DimensionKey::NETHER,
                "the_end" | "end" => DimensionKey::END,
                _ => DimensionKey::OVERWORLD,
            };
        }
    }
    match trimmed.to_ascii_lowercase().as_str() {
        "minecraft:the_nether" | "the_nether" | "nether" => DimensionKey::NETHER,
        "minecraft:the_end" | "the_end" | "end" => DimensionKey::END,
        _ => DimensionKey::OVERWORLD,
    }
}

/// Extracts the `akai_network_item` custom item ID from an `ItemStack`'s `minecraft:custom_data`.
pub fn extract_custom_item_id(stack: &ItemStack) -> Option<String> {
    extract_custom_data_string(stack, CUSTOM_DATA_ITEM_ID_KEY)
}

/// Extracts the `akai_network_tool_state` payload from an `ItemStack`'s `minecraft:custom_data`.
pub fn extract_tool_state(stack: &ItemStack) -> Option<String> {
    extract_custom_data_string(stack, CUSTOM_DATA_TOOL_STATE_KEY)
}

fn extract_custom_data_string(stack: &ItemStack, key: &str) -> Option<String> {
    let comps = stack.components()?;
    let nbt = comps.as_nbt();
    let custom_data = nbt.get(&"minecraft:custom_data".into())?;
    let Tag::Compound(map) = custom_data else {
        return None;
    };
    match map.get(&key.into()) {
        Some(Tag::String(s)) => s.to_string().ok(),
        _ => None,
    }
}

/// Converts a Horizon `ItemStack` into a pure-Rust `ItemKey`, preserving both the canonical
/// `minecraft:*` item ID and any Networks `custom_item_id`, display name, and lore.
pub fn item_stack_to_item_key(host: &dyn Host, stack: &ItemStack) -> Option<ItemKey> {
    let raw_id = stack.item().id(host);
    if raw_id.is_empty() || raw_id == "minecraft:air" {
        return None;
    }

    let custom_item_id = extract_custom_item_id(stack);
    let display_name = stack.display_name_plain(host);
    let lore: Vec<String> = stack
        .lore(host)
        .into_iter()
        .map(|line| line.plain())
        .collect();

    if let Some(cid) = custom_item_id {
        let mut key = ItemKey::custom(raw_id, cid, display_name);
        if !lore.is_empty() {
            key = key.with_lore(lore);
        }
        Some(key)
    } else {
        let mut key = ItemKey::vanilla(raw_id);
        if display_name.is_some() || !lore.is_empty() {
            key.display_name = display_name.map(std::sync::Arc::from);
            key.lore = lore;
            key.recompute_fingerprint();
        }
        Some(key)
    }
}

/// Builds a Horizon `ItemStack` for a registered `NetworkItemDef` with `minecraft:custom_data`,
/// localized `minecraft:custom_name`, `minecraft:lore`, and `minecraft:enchantment_glint_override`
/// when applicable (tools and high-tier items).
pub fn build_horizon_item(
    host: &dyn Host,
    def: &NetworkItemDef,
    count: u32,
    zh: bool,
) -> Option<ItemStack> {
    let clamped_count = count.max(1);

    let mut custom_data = Compound::new();
    custom_data.insert(CUSTOM_DATA_ITEM_ID_KEY.into(), Tag::String(def.id.into()));

    let mut components = Compound::new();
    components.insert("minecraft:custom_data".into(), Tag::Compound(custom_data));

    let name = if zh { def.name_zh } else { def.name_en };
    if !name.is_empty() {
        components.insert(
            "minecraft:custom_name".into(),
            Tag::String(json_text_string(name).as_str().into()),
        );
    }

    let lore_lines = if zh { def.lore_zh } else { def.lore_en };
    if !lore_lines.is_empty() {
        let tags: Vec<Tag> = lore_lines
            .iter()
            .map(|line| Tag::String(json_text_string(line).as_str().into()))
            .collect();
        components.insert("minecraft:lore".into(), Tag::List(tags));
    }

    if def.is_tool || def.tier >= 5 || def.id == "NTW_CRAFTING_TABLE" {
        components.insert("minecraft:enchantment_glint_override".into(), Tag::Byte(1));
    }

    let mut root = Compound::new();
    root.insert("id".into(), Tag::String(def.vanilla_item.into()));
    root.insert("count".into(), Tag::Int(clamped_count.min(i32::MAX as u32) as i32));
    root.insert("components".into(), Tag::Compound(components));

    let stack = ItemStack::from_nbt(host, &root);
    if stack.is_none() {
        log::warn!(
            "[akai/networks] build_horizon_item: ItemStack::from_nbt failed for custom item '{}' (vanilla_item='{}'); refusing plain vanilla fallback",
            def.id,
            def.vanilla_item
        );
    }
    stack
}

/// Builds a Horizon `ItemStack` from an `ItemKey`.
///
/// If `key.custom_item_id` is set, resolves the registered `NetworkItemDef` via `find_item`
/// (falling back to a synthetic custom-data stack if the ID is not in the static catalog);
/// otherwise constructs a vanilla stack for `key.item_id`.
pub fn build_item_key_stack(
    host: &dyn Host,
    key: &ItemKey,
    count: u32,
    zh: bool,
) -> Option<ItemStack> {
    let clamped_count = count.max(1);

    if let Some(cid) = &key.custom_item_id {
        if let Some(def) = find_item(cid) {
            return build_horizon_item(host, def, clamped_count, zh);
        }

        let mut custom_data = Compound::new();
        custom_data.insert(
            CUSTOM_DATA_ITEM_ID_KEY.into(),
            Tag::String(cid.as_ref().into()),
        );

        let mut components = Compound::new();
        components.insert("minecraft:custom_data".into(), Tag::Compound(custom_data));
        if let Some(name) = &key.display_name {
            if !name.is_empty() {
                components.insert(
                    "minecraft:custom_name".into(),
                    Tag::String(json_text_string(name).as_str().into()),
                );
            }
        }
        if !key.lore.is_empty() {
            let tags: Vec<Tag> = key
                .lore
                .iter()
                .map(|line| Tag::String(json_text_string(line).as_str().into()))
                .collect();
            components.insert("minecraft:lore".into(), Tag::List(tags));
        }

        let mut root = Compound::new();
        root.insert("id".into(), Tag::String(key.item_id.as_ref().into()));
        root.insert(
            "count".into(),
            Tag::Int(clamped_count.min(i32::MAX as u32) as i32),
        );
        root.insert("components".into(), Tag::Compound(components));

        let stack = ItemStack::from_nbt(host, &root);
        if stack.is_none() {
            log::warn!(
                "[akai/networks] build_item_key_stack: ItemStack::from_nbt failed for custom item '{}' (item_id='{}'); refusing plain vanilla fallback",
                cid,
                key.item_id
            );
        }
        return stack;
    }

    if key.display_name.is_none() && key.lore.is_empty() {
        return build_plain_vanilla_stack(host, &key.item_id, clamped_count);
    }

    let mut components = Compound::new();
    if let Some(name) = &key.display_name {
        if !name.is_empty() {
            components.insert(
                "minecraft:custom_name".into(),
                Tag::String(json_text_string(name).as_str().into()),
            );
        }
    }
    if !key.lore.is_empty() {
        let tags: Vec<Tag> = key
            .lore
            .iter()
            .map(|line| Tag::String(json_text_string(line).as_str().into()))
            .collect();
        components.insert("minecraft:lore".into(), Tag::List(tags));
    }

    let mut root = Compound::new();
    root.insert("id".into(), Tag::String(key.item_id.as_ref().into()));
    root.insert(
        "count".into(),
        Tag::Int(clamped_count.min(i32::MAX as u32) as i32),
    );
    root.insert("components".into(), Tag::Compound(components));

    ItemStack::from_nbt(host, &root)
        .or_else(|| build_plain_vanilla_stack(host, &key.item_id, clamped_count))
}

/// Converts a `GuiSlotItem` into a display `ItemStack` for virtual chest menus.
pub fn gui_slot_to_horizon_stack(host: &dyn Host, slot: &GuiSlotItem) -> Option<ItemStack> {
    let count = slot.count.clamp(1, 64) as u32;
    let mut stack = build_plain_vanilla_stack(host, &slot.material, count)?;
    let name = (!slot.name.is_empty()).then(|| Text::literal(&slot.name));
    let lore: Vec<Text> = slot.lore.iter().map(|line| Text::literal(line)).collect();
    if name.is_some() || !lore.is_empty() {
        let _ = stack.set_display(host, name.as_ref(), &lore);
    }
    Some(stack)
}

/// Places a vanilla block at `coord` using Horizon's `Host::level`, `Host::block_key`,
/// `Host::block_state_default`, and `LevelRef::set_block`.
///
/// Returns `true` when the block state was resolved and `set_block` succeeded.
pub fn place_world_block(
    host: &mut dyn ServerHost,
    coord: &BlockCoord,
    vanilla_block_id: &str,
) -> bool {
    let trimmed = vanilla_block_id.trim();
    if trimmed.is_empty() {
        return false;
    }

    let Some(level) = resolve_level(host, &coord.dim) else {
        return false;
    };

    let normalized = normalize_namespaced_id(trimmed);
    let state = host
        .block_key(&normalized)
        .and_then(|key| host.block_state_default(key))
        .or_else(|| host.block_state_id(&normalized));

    let Some(state) = state else {
        return false;
    };

    level
        .set_block(
            host,
            coord.to_array(),
            state,
            BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS,
        )
        .is_ok()
}

/// Reads the canonical block ID (e.g. `"minecraft:crafting_table"`, `"minecraft:chest"`,
/// `"minecraft:barrel"`) at `coord` using Horizon's `LevelRef::block` / `LevelRef::block_state`.
pub fn get_world_block_id(host: &dyn ServerHost, coord: &BlockCoord) -> Option<String> {
    let level = resolve_level(host, &coord.dim)?;
    let pos = coord.to_array();

    if let Some(block_key) = level.block(host, pos) {
        let id = block_key.id(host);
        if !id.is_empty() {
            return Some(id);
        }
    }

    let state = level.block_state(host, pos)?;
    let serialized = host.block_state_string(state)?;
    let block_id = serialized.split('[').next().unwrap_or(&serialized).trim();
    if block_id.is_empty() {
        None
    } else {
        Some(block_id.to_string())
    }
}

/// Replaces the block at `coord` with `minecraft:air`.
pub fn clear_world_block(host: &mut dyn ServerHost, coord: &BlockCoord) -> bool {
    place_world_block(host, coord, "minecraft:air")
}

/// Decrements 1 item from the player's main hand or off-hand slot.
///
/// Skips consumption and returns `true` when the player is in creative mode.
pub fn decrement_held_item(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    is_main_hand: bool,
) -> bool {
    if player.is_creative(host).unwrap_or(false) {
        return true;
    }

    let slot = if is_main_hand {
        match player.selected_slot(host) {
            Some(idx) => idx as u32,
            None => return false,
        }
    } else {
        OFFHAND_INVENTORY_SLOT
    };

    let Some(slots) = player.inventory_slots(host) else {
        return false;
    };
    let Some((_, stack)) = slots.into_iter().find(|(s, _)| *s == slot) else {
        return false;
    };

    let next_stack = stack.shrink(1);
    player.set_inventory_slot(host, slot, next_stack).is_ok()
}

/// Counts the total quantity of items matching `key` across the player's main inventory (`0..36`).
pub fn count_player_item(host: &dyn ServerHost, player: PlayerRef, key: &ItemKey) -> i64 {
    let Some(slots) = player.inventory_slots(host) else {
        return 0;
    };
    let mut total: i64 = 0;
    for (slot, stack) in slots {
        if slot >= MAIN_INVENTORY_SLOT_LIMIT {
            continue;
        }
        if let Some(stack_key) = item_stack_to_item_key(host, &stack) {
            if stack_key.matches(key, MatchOption::CustomIdOrMaterial) {
                total = total.saturating_add(i64::from(stack.count()));
            }
        }
    }
    total
}

/// Atomically consumes all `(ItemKey, i64)` requirements from the player's main inventory (`0..36`).
///
/// Verifies every requirement can be satisfied before mutating any inventory slot; returns `false`
/// without modifying the inventory if any item is short.
pub fn consume_player_items(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    required: &[(ItemKey, i64)],
) -> bool {
    if required.iter().all(|(_, amt)| *amt <= 0) {
        return true;
    }

    let Some(slots) = player.inventory_slots(host) else {
        return false;
    };

    struct SlotEntry {
        slot: u32,
        key: ItemKey,
        stack: ItemStack,
        remaining: u32,
        modified: bool,
    }

    let mut entries: Vec<SlotEntry> = slots
        .into_iter()
        .filter(|(slot, _)| *slot < MAIN_INVENTORY_SLOT_LIMIT)
        .filter_map(|(slot, stack)| {
            let key = item_stack_to_item_key(host, &stack)?;
            let remaining = stack.count();
            Some(SlotEntry {
                slot,
                key,
                stack,
                remaining,
                modified: false,
            })
        })
        .collect();

    for (req_key, req_amount) in required {
        if *req_amount <= 0 {
            continue;
        }
        let mut needed = *req_amount;
        for entry in &mut entries {
            if needed <= 0 {
                break;
            }
            if entry.remaining == 0 {
                continue;
            }
            if !entry.key.matches(req_key, MatchOption::CustomIdOrMaterial) {
                continue;
            }
            let take = needed.min(i64::from(entry.remaining)) as u32;
            entry.remaining -= take;
            entry.modified = true;
            needed -= i64::from(take);
        }
        if needed > 0 {
            return false;
        }
    }

    for entry in entries {
        if !entry.modified {
            continue;
        }
        let next_stack = if entry.remaining == 0 {
            None
        } else {
            let mut updated = entry.stack;
            if updated.set_count(entry.remaining).is_err() {
                return false;
            }
            Some(updated)
        };
        if player
            .set_inventory_slot(host, entry.slot, next_stack)
            .is_err()
        {
            return false;
        }
    }

    true
}

/// Gives `amount` of `key` to `player`, splitting across stack-sized chunks via `PlayerRef::give_stack`.
///
/// Pre-checks that the player's main inventory (`0..36`) has enough free slot / stack space
/// before giving any items so bulk operations (e.g. Craft x64) fail atomically without
/// partial grants.
pub fn give_player_item_key(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    key: &ItemKey,
    amount: i64,
    zh: bool,
) -> bool {
    if amount <= 0 {
        return true;
    }

    let max_stack = i64::from(key.max_stack_size().clamp(1, 64));

    // Pre-build a probe stack to verify NBT construction succeeds and to match exact
    // stackable components against existing inventory slots.
    let probe_count = amount.min(max_stack) as u32;
    let Some(first_stack) = build_item_key_stack(host, key, probe_count, zh) else {
        return false;
    };
    let match_key = item_stack_to_item_key(host, &first_stack).unwrap_or_else(|| key.clone());

    let Some(slots) = player.inventory_slots(host) else {
        return false;
    };

    let mut occupied = [false; MAIN_INVENTORY_SLOT_LIMIT as usize];
    let mut partial_space: i64 = 0;
    for (slot, stack) in slots {
        if slot >= MAIN_INVENTORY_SLOT_LIMIT || stack.count() == 0 {
            continue;
        }
        let Some(existing_key) = item_stack_to_item_key(host, &stack) else {
            continue;
        };
        occupied[slot as usize] = true;
        if existing_key.matches(&match_key, MatchOption::Exact) {
            let space = (max_stack - i64::from(stack.count())).max(0);
            partial_space = partial_space.saturating_add(space);
        }
    }

    let empty_slots = occupied.iter().filter(|&&used| !used).count() as i64;
    let total_capacity = partial_space.saturating_add(empty_slots.saturating_mul(max_stack));
    if total_capacity < amount {
        return false;
    }

    if player.give_stack(host, first_stack).is_err() {
        return false;
    }

    let mut remaining = amount - i64::from(probe_count);
    while remaining > 0 {
        let chunk = remaining.min(max_stack) as u32;
        let Some(stack) = build_item_key_stack(host, key, chunk, zh) else {
            return false;
        };
        if player.give_stack(host, stack).is_err() {
            return false;
        }
        remaining -= i64::from(chunk);
    }
    true
}

/// Collects all non-empty items in the player's main inventory (`0..36`) as `(slot_index, ItemKey, count)`.
pub fn collect_player_inventory(
    host: &dyn ServerHost,
    player: PlayerRef,
) -> Vec<(usize, ItemKey, i64)> {
    let Some(slots) = player.inventory_slots(host) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (slot, stack) in slots {
        if slot >= MAIN_INVENTORY_SLOT_LIMIT {
            continue;
        }
        if let Some(key) = item_stack_to_item_key(host, &stack) {
            out.push((slot as usize, key, i64::from(stack.count())));
        }
    }
    out
}

/// Removes all main-inventory (`0..36`) stacks matching `predicate` from `player` and returns
/// the collected `(ItemKey, count)` entries for depositing into a network or storage container.
pub fn deposit_all_from_player<F>(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    mut predicate: F,
) -> Vec<(ItemKey, i64)>
where
    F: FnMut(&ItemKey) -> bool,
{
    let Some(slots) = player.inventory_slots(host) else {
        return Vec::new();
    };

    let mut deposited = Vec::new();
    for (slot, stack) in slots {
        if slot >= MAIN_INVENTORY_SLOT_LIMIT {
            continue;
        }
        let Some(key) = item_stack_to_item_key(host, &stack) else {
            continue;
        };
        if !predicate(&key) {
            continue;
        }
        let count = i64::from(stack.count());
        if player.set_inventory_slot(host, slot, None).is_ok() {
            deposited.push((key, count));
        }
    }
    deposited
}

/// Ergonomic wrapper around a mutable Horizon `ServerHost` and `PlayerRef` for player inventory operations.
pub struct HorizonPlayerInventory<'a> {
    host: &'a mut dyn ServerHost,
    player: PlayerRef,
}

impl<'a> HorizonPlayerInventory<'a> {
    pub fn new(host: &'a mut dyn ServerHost, player: PlayerRef) -> Self {
        Self { host, player }
    }

    pub fn player(&self) -> PlayerRef {
        self.player
    }

    pub fn host(&self) -> &dyn ServerHost {
        self.host
    }

    pub fn host_mut(&mut self) -> &mut dyn ServerHost {
        self.host
    }

    pub fn count_item(&self, key: &ItemKey) -> i64 {
        count_player_item(self.host, self.player, key)
    }

    pub fn consume_items(&mut self, required: &[(ItemKey, i64)]) -> bool {
        consume_player_items(self.host, self.player, required)
    }

    pub fn give_item(&mut self, key: &ItemKey, amount: i64, zh: bool) -> bool {
        give_player_item_key(self.host, self.player, key, amount, zh)
    }

    pub fn collect_inventory(&self) -> Vec<(usize, ItemKey, i64)> {
        collect_player_inventory(self.host, self.player)
    }

    pub fn deposit_all<F>(&mut self, predicate: F) -> Vec<(ItemKey, i64)>
    where
        F: FnMut(&ItemKey) -> bool,
    {
        deposit_all_from_player(self.host, self.player, predicate)
    }
}

fn resolve_level(host: &dyn Host, dim: &str) -> Option<LevelRef> {
    let trimmed = dim.trim();
    if trimmed.is_empty() {
        return host.level("minecraft:overworld");
    }
    host.level(trimmed).or_else(|| {
        if !trimmed.contains(':') {
            host.level(&format!("minecraft:{}", trimmed.to_ascii_lowercase()))
        } else {
            None
        }
    })
}

fn build_plain_vanilla_stack(host: &dyn Host, item_id: &str, count: u32) -> Option<ItemStack> {
    let normalized = normalize_namespaced_id(item_id);
    let key = host.item_key(&Identifier::parse(&normalized).ok()?)?;
    ItemStack::new(key, count.max(1))
}

fn normalize_namespaced_id(raw: &str) -> String {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.contains(':') {
        trimmed
    } else {
        format!("minecraft:{trimmed}")
    }
}

fn json_text_string(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 2);
    out.push('"');
    for ch in raw.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

impl super::workbench_gui::PlayerInventoryAccess for HorizonPlayerInventory<'_> {
    fn count_item(&self, key: &ItemKey) -> i64 {
        count_player_item(self.host, self.player, key)
    }

    fn consume_items(&mut self, required: &[(ItemKey, i64)]) -> bool {
        consume_player_items(self.host, self.player, required)
    }

    fn give_item(&mut self, key: &ItemKey, amount: i64) -> bool {
        let zh = crate::util::i18n::is_player_zh(self.player.uuid());
        give_player_item_key(self.host, self.player, key, amount, zh)
    }
}


// ============================================================================
// Real Vanilla Container & Furnace Block-Entity NBT Bridge
// ============================================================================

/// Returns `true` if `block_id` is a vanilla smelting furnace (Furnace, Blast Furnace, Smoker).
pub fn is_vanilla_furnace_block(block_id: &str) -> bool {
    matches!(
        block_id,
        "minecraft:furnace" | "minecraft:blast_furnace" | "minecraft:smoker"
    )
}

/// Returns `true` if `block_id` is a supported vanilla container block entity.
pub fn is_vanilla_container_block(block_id: &str) -> bool {
    is_vanilla_furnace_block(block_id)
        || matches!(
            block_id,
            "minecraft:chest"
                | "minecraft:trapped_chest"
                | "minecraft:barrel"
                | "minecraft:hopper"
                | "minecraft:dispenser"
                | "minecraft:dropper"
                | "minecraft:shulker_box"
        )
        || block_id.ends_with("_shulker_box")
}

/// Returns `true` if `item_id` is a common vanilla furnace fuel routed to Furnace Slot 1.
pub fn is_vanilla_furnace_fuel(item_id: &str) -> bool {
    matches!(
        item_id,
        "minecraft:coal"
            | "minecraft:charcoal"
            | "minecraft:coal_block"
            | "minecraft:blaze_rod"
            | "minecraft:lava_bucket"
            | "minecraft:dried_kelp_block"
            | "minecraft:stick"
            | "minecraft:bamboo"
            | "minecraft:scaffolding"
    ) || item_id.ends_with("_planks")
        || item_id.ends_with("_log")
        || item_id.ends_with("_wood")
        || matches!(
            item_id,
            "minecraft:oak_slab"
                | "minecraft:spruce_slab"
                | "minecraft:birch_slab"
                | "minecraft:jungle_slab"
                | "minecraft:acacia_slab"
                | "minecraft:dark_oak_slab"
                | "minecraft:mangrove_slab"
                | "minecraft:cherry_slab"
                | "minecraft:bamboo_slab"
                | "minecraft:bamboo_mosaic_slab"
                | "minecraft:pale_oak_slab"
        )
}

fn vanilla_container_slot_count(block_id: &str) -> u8 {
    match block_id {
        "minecraft:furnace" | "minecraft:blast_furnace" | "minecraft:smoker" => 3,
        "minecraft:hopper" => 5,
        "minecraft:dispenser" | "minecraft:dropper" => 9,
        _ => 27,
    }
}

/// Reads the `Items` NBT list from a real Minecraft block entity at `coord` into `(slot, StoredItemStack)`.
pub fn read_world_block_entity_slots(
    host: &dyn ServerHost,
    coord: &BlockCoord,
) -> Option<(String, Vec<(u8, StoredItemStack)>)> {
    let block_id = get_world_block_id(host, coord)?;
    if !is_vanilla_container_block(&block_id) {
        return None;
    }
    let level = resolve_level(host, &coord.dim)?;
    let be = host.block_entity(level, [coord.x, coord.y, coord.z])?;
    let data = be.data(host)?;
    let mut out = Vec::new();
    if let Some(Tag::List(list)) = data.get(&"Items".into()) {
        for tag in list {
            let Tag::Compound(entry) = tag else { continue };
            let slot = match entry.get(&"Slot".into()) {
                Some(Tag::Byte(b)) => (*b).max(0) as u8,
                Some(Tag::Int(i)) => (*i).clamp(0, 127) as u8,
                _ => continue,
            };
            let id = match entry.get(&"id".into()) {
                Some(Tag::String(s)) => s.to_string().ok()?,
                _ => continue,
            };
            let count = match entry.get(&"count".into()) {
                Some(Tag::Int(c)) => i64::from(*c),
                Some(Tag::Byte(c)) => i64::from(*c),
                _ => 1,
            };
            if count <= 0 {
                continue;
            }
            let custom_id = entry
                .get(&"components".into())
                .and_then(|t| match t {
                    Tag::Compound(c) => c.get(&"minecraft:custom_data".into()),
                    _ => None,
                })
                .and_then(|t| match t {
                    Tag::Compound(cd) => cd.get(&CUSTOM_DATA_ITEM_ID_KEY.into()),
                    _ => None,
                })
                .and_then(|t| match t {
                    Tag::String(s) => s.to_string().ok(),
                    _ => None,
                });
            let key = if let Some(cid) = custom_id {
                ItemKey::custom(id, cid, None)
            } else {
                ItemKey::vanilla(id)
            };
            out.push((slot, StoredItemStack::new(key, count)));
        }
    }
    Some((block_id, out))
}

fn write_world_block_entity_slots(
    host: &mut dyn ServerHost,
    coord: &BlockCoord,
    slots: &[(u8, StoredItemStack)],
) -> bool {
    let Some(level) = resolve_level(host, &coord.dim) else {
        return false;
    };
    let Some(be) = host.block_entity(level, [coord.x, coord.y, coord.z]) else {
        return false;
    };
    let mut list = Vec::with_capacity(slots.len());
    for (slot_idx, stack) in slots {
        if stack.amount <= 0 {
            continue;
        }
        let mut entry = Compound::new();
        entry.insert("Slot".into(), Tag::Byte(*slot_idx as i8));
        entry.insert("id".into(), Tag::String(stack.key.item_id.as_ref().into()));
        let slot_max = i64::from(stack.key.max_stack_size().clamp(1, 64));
        entry.insert("count".into(), Tag::Int(stack.amount.clamp(1, slot_max) as i32));
        if let Some(cid) = &stack.key.custom_item_id {
            let mut cd = Compound::new();
            cd.insert(CUSTOM_DATA_ITEM_ID_KEY.into(), Tag::String(cid.as_ref().into()));
            let mut comps = Compound::new();
            comps.insert("minecraft:custom_data".into(), Tag::Compound(cd));
            entry.insert("components".into(), Tag::Compound(comps));
        }
        list.push(Tag::Compound(entry));
    }
    let mut patch = Compound::new();
    patch.insert("Items".into(), Tag::List(list));
    be.merge_data(host, patch).unwrap_or(false)
}

/// Inserts up to `amount` of `key` directly into a live vanilla container or Furnace at `coord`.
/// For Furnaces (`minecraft:furnace` / `blast_furnace` / `smoker`), automatically routes fuel to
/// Slot 1 and smeltable inputs to Slot 0!
pub fn insert_into_world_container(
    host: &mut dyn ServerHost,
    coord: &BlockCoord,
    key: &ItemKey,
    amount: i64,
) -> i64 {
    if amount <= 0 {
        return 0;
    }
    let Some((block_id, mut slots)) = read_world_block_entity_slots(host, coord) else {
        return 0;
    };
    let max_stack = i64::from(key.max_stack_size().clamp(1, 64));
    let mut remaining = amount;

    if is_vanilla_furnace_block(&block_id) {
        let target_slot: u8 = if is_vanilla_furnace_fuel(&key.item_id) {
            1
        } else {
            0
        };
        if let Some((_, existing)) = slots.iter_mut().find(|(s, _)| *s == target_slot) {
            if existing.key.matches(key, super::types::MatchOption::Exact) {
                let space = (max_stack - existing.amount).max(0);
                let add = remaining.min(space);
                existing.amount += add;
                remaining -= add;
            }
        } else {
            let add = remaining.min(max_stack);
            slots.push((target_slot, StoredItemStack::new(key.clone(), add)));
            remaining -= add;
        }
    } else {
        let max_slots = vanilla_container_slot_count(&block_id);
        for (_, existing) in &mut slots {
            if remaining <= 0 {
                break;
            }
            if existing.key.matches(key, super::types::MatchOption::Exact) {
                let space = (max_stack - existing.amount).max(0);
                let add = remaining.min(space);
                existing.amount += add;
                remaining -= add;
            }
        }
        for s in 0..max_slots {
            if remaining <= 0 {
                break;
            }
            if !slots.iter().any(|(idx, _)| *idx == s) {
                let add = remaining.min(max_stack);
                slots.push((s, StoredItemStack::new(key.clone(), add)));
                remaining -= add;
            }
        }
    }

    let inserted = amount - remaining;
    if inserted > 0 && !write_world_block_entity_slots(host, coord, &slots) {
        log::warn!(
            "[akai/networks] insert_into_world_container: failed to write block entity NBT at {}",
            coord.key_string()
        );
        return 0;
    }
    inserted
}

/// Extracts up to `max_amount` of a matching item from a live vanilla container or Furnace at `coord`.
/// For Furnaces (`minecraft:furnace` / `blast_furnace` / `smoker`), ONLY extracts from Slot 2 (output)!
pub fn extract_from_world_container(
    host: &mut dyn ServerHost,
    coord: &BlockCoord,
    filter: Option<&ItemKey>,
    match_opt: super::types::MatchOption,
    max_amount: i64,
    blacklist: &[ItemKey],
) -> Option<StoredItemStack> {
    if max_amount <= 0 {
        return None;
    }
    let (block_id, mut slots) = read_world_block_entity_slots(host, coord)?;
    let furnace = is_vanilla_furnace_block(&block_id);

    let mut extracted: Option<StoredItemStack> = None;
    for (slot_idx, stack) in &mut slots {
        if furnace && *slot_idx != 2 {
            continue;
        }
        if stack.amount <= 0 {
            continue;
        }
        if let Some(f) = filter
            && !stack.key.matches(f, match_opt)
        {
            continue;
        }
        if blacklist.iter().any(|b| stack.key.matches(b, match_opt)) {
            continue;
        }
        let take = stack.amount.min(max_amount);
        stack.amount -= take;
        extracted = Some(StoredItemStack::new(stack.key.clone(), take));
        break;
    }

    if extracted.is_some() {
        slots.retain(|(_, s)| s.amount > 0);
        let _ = write_world_block_entity_slots(host, coord, &slots);
    }
    extracted
}

/// Syncs live Minecraft world containers/furnaces adjacent to active cargo/line machines
/// into `VirtualWorldInventories` before ticking, and flushes deltas back after ticking.
pub fn sync_world_containers_with_virtual(
    host: &mut dyn ServerHost,
    coords: &[BlockCoord],
    virtual_invs: &mut super::tick_engine::VirtualWorldInventories,
) -> Vec<(BlockCoord, String, Vec<StoredItemStack>)> {
    let mut seen: super::types::FxHashSet<BlockCoord> = super::types::FxHashSet::default();
    let mut snapshots = Vec::with_capacity(coords.len());
    for coord in coords {
        if !seen.insert(*coord) {
            continue;
        }
        if let Some((block_id, slots)) = read_world_block_entity_slots(host, coord) {
            let furnace = is_vanilla_furnace_block(&block_id);
            let visible: Vec<StoredItemStack> = slots
                .iter()
                .filter(|(s, _)| !furnace || *s == 2)
                .map(|(_, st)| st.clone())
                .collect();
            virtual_invs.insert_container(*coord, visible.clone());
            snapshots.push((*coord, block_id, visible));
        } else {
            // Container was broken or replaced in world; purge stale virtual ghost.
            virtual_invs.containers.remove(coord);
        }
    }
    snapshots
}

/// Flushes container deltas produced by `tick_all_networks` back into real Minecraft world
/// containers and Furnaces (respecting Furnace slot 0=input, 1=fuel, 2=output).
pub fn flush_virtual_deltas_to_world(
    host: &mut dyn ServerHost,
    snapshots: &[(BlockCoord, String, Vec<StoredItemStack>)],
    virtual_invs: &super::tick_engine::VirtualWorldInventories,
) {
    for (coord, _block_id, before) in snapshots {
        let after = virtual_invs.containers.get(coord).cloned().unwrap_or_default();
        if after == *before {
            continue;
        }
        // Compute net additions & removals per ItemKey
        let mut counts_before: std::collections::HashMap<ItemKey, i64> = std::collections::HashMap::new();
        for st in before {
            *counts_before.entry(st.key.clone()).or_insert(0) += st.amount;
        }
        let mut counts_after: std::collections::HashMap<ItemKey, i64> = std::collections::HashMap::new();
        for st in &after {
            *counts_after.entry(st.key.clone()).or_insert(0) += st.amount;
        }
        for (k, &after_amt) in &counts_after {
            let before_amt = counts_before.get(k).copied().unwrap_or(0);
            if after_amt > before_amt {
                let delta = after_amt - before_amt;
                let inserted = insert_into_world_container(host, coord, k, delta);
                if inserted < delta {
                    log::warn!(
                        "[akai/networks] flush_virtual_deltas_to_world: partial insertion at {} for '{}' (inserted {}/{})",
                        coord.key_string(),
                        k.custom_item_id.as_deref().unwrap_or(&k.item_id),
                        inserted,
                        delta
                    );
                }
            }
        }
        for (k, &before_amt) in &counts_before {
            let after_amt = counts_after.get(k).copied().unwrap_or(0);
            if before_amt > after_amt {
                let delta = before_amt - after_amt;
                let extracted = extract_from_world_container(
                    host,
                    coord,
                    Some(k),
                    super::types::MatchOption::Exact,
                    delta,
                    &[],
                );
                let extracted_amt = extracted.as_ref().map(|s| s.amount).unwrap_or(0);
                if extracted_amt < delta {
                    log::warn!(
                        "[akai/networks] flush_virtual_deltas_to_world: partial extraction at {} for '{}' (extracted {}/{})",
                        coord.key_string(),
                        k.custom_item_id.as_deref().unwrap_or(&k.item_id),
                        extracted_amt,
                        delta
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod furnace_bridge_tests {
    use super::*;

    #[test]
    fn furnace_and_container_classification_and_fuel() {
        assert!(is_vanilla_furnace_block("minecraft:furnace"));
        assert!(is_vanilla_furnace_block("minecraft:blast_furnace"));
        assert!(is_vanilla_furnace_block("minecraft:smoker"));
        assert!(!is_vanilla_furnace_block("minecraft:chest"));

        assert!(is_vanilla_container_block("minecraft:chest"));
        assert!(is_vanilla_container_block("minecraft:barrel"));
        assert!(is_vanilla_container_block("minecraft:hopper"));
        assert!(is_vanilla_container_block("minecraft:furnace"));
        assert!(is_vanilla_container_block("minecraft:red_shulker_box"));
        assert!(!is_vanilla_container_block("minecraft:stone"));

        assert!(is_vanilla_furnace_fuel("minecraft:coal"));
        assert!(is_vanilla_furnace_fuel("minecraft:charcoal"));
        assert!(is_vanilla_furnace_fuel("minecraft:coal_block"));
        assert!(is_vanilla_furnace_fuel("minecraft:lava_bucket"));
        assert!(is_vanilla_furnace_fuel("minecraft:blaze_rod"));
        assert!(is_vanilla_furnace_fuel("minecraft:oak_planks"));
        assert!(!is_vanilla_furnace_fuel("minecraft:raw_iron"));
        assert!(!is_vanilla_furnace_fuel("minecraft:iron_ingot"));
    }
}
