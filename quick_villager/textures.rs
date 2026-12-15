use std::collections::BTreeMap;

use mod_api::{Compound, Tag};

use crate::util::crypto::{base64_encode, java_uuid_from_bytes, uuid_to_int_array};

/// Verified Mojang `textures.minecraft.net` skin hashes for default QuickVillager heads.
/// Pure server-side `minecraft:profile` components render these directly on vanilla and Horizon clients.
pub const DEFAULT_VILLAGER_TEXTURE: &str =
    "126ec1ca185b47aad39f931db8b0a8500ded86a127a204886ed4b3783ad1775c";
pub const DEFAULT_ZOMBIE_VILLAGER_TEXTURE: &str =
    "75ab0527ecb313aab1413e65353aacd8672bc91e98b8a09c1a1ae78bb1db9681";
pub const DEFAULT_WANDERING_TRADER_TEXTURE: &str =
    "303fdd25763b3d475e09f8bf5a42e8683e48ab7323a3cc542bb8d99ae4b703b9";

pub fn default_textures_map() -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    map.insert(
        "minecraft:villager".to_string(),
        DEFAULT_VILLAGER_TEXTURE.to_string(),
    );
    map.insert(
        "minecraft:zombie_villager".to_string(),
        DEFAULT_ZOMBIE_VILLAGER_TEXTURE.to_string(),
    );
    map.insert(
        "minecraft:wandering_trader".to_string(),
        DEFAULT_WANDERING_TRADER_TEXTURE.to_string(),
    );
    map
}

fn builtin_texture_for(entity_type: &str) -> Option<&'static str> {
    match entity_type {
        "minecraft:villager" | "villager" => Some(DEFAULT_VILLAGER_TEXTURE),
        "minecraft:zombie_villager" | "zombie_villager" => Some(DEFAULT_ZOMBIE_VILLAGER_TEXTURE),
        "minecraft:wandering_trader" | "wandering_trader" => Some(DEFAULT_WANDERING_TRADER_TEXTURE),
        _ => None,
    }
}

/// Clean-room Mojang ResolvableProfile (`minecraft:profile`) builder backed by
/// server-configured texture hashes/URLs (with built-in Mojang defaults for villager,
/// zombie_villager, and wandering_trader).
pub fn resolve_profile_component(
    entity_type: &str,
    profession: Option<&str>,
    is_baby: bool,
    textures: &BTreeMap<String, String>,
) -> Option<Compound> {
    let key_candidates = [
        profession.map(|p| format!("{entity_type}:{p}")),
        if is_baby {
            Some(format!("{entity_type}:baby"))
        } else {
            None
        },
        profession.map(|p| p.strip_prefix("minecraft:").unwrap_or(p).to_string()),
        Some(entity_type.to_string()),
        Some(
            entity_type
                .strip_prefix("minecraft:")
                .unwrap_or(entity_type)
                .to_string(),
        ),
    ];

    let raw_spec = key_candidates
        .into_iter()
        .flatten()
        .find_map(|k| textures.get(&k).filter(|v| !v.trim().is_empty()).cloned())
        .or_else(|| builtin_texture_for(entity_type).map(str::to_string))?;

    let encoded_value = encode_skin_property(&raw_spec)?;
    let synthetic_uuid =
        java_uuid_from_bytes(format!("akai:quick_villager:{entity_type}:{raw_spec}").as_bytes());
    let id_ints = uuid_to_int_array(synthetic_uuid);

    let mut prop = Compound::new();
    prop.insert("name".into(), Tag::String("textures".into()));
    prop.insert("value".into(), Tag::String(encoded_value.as_str().into()));

    let mut profile = Compound::new();
    profile.insert("id".into(), Tag::IntArray(id_ints));
    profile.insert("properties".into(), Tag::List(vec![Tag::Compound(prop)]));
    Some(profile)
}

pub fn encode_skin_property(spec: &str) -> Option<String> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        let json = serde_json::json!({
            "textures": {
                "SKIN": {
                    "url": trimmed
                }
            }
        });
        return Some(base64_encode(json.to_string().as_bytes()));
    }
    if trimmed.len() >= 32
        && trimmed.len() <= 128
        && trimmed.bytes().all(|b| b.is_ascii_hexdigit())
    {
        let url = format!("http://textures.minecraft.net/texture/{trimmed}");
        let json = serde_json::json!({
            "textures": {
                "SKIN": {
                    "url": url
                }
            }
        });
        return Some(base64_encode(json.to_string().as_bytes()));
    }
    // Pre-encoded Base64 property value supplied directly in admin config.
    Some(trimmed.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_hex_hash_and_url_into_mojang_profile_property() {
        let mut map = BTreeMap::new();
        map.insert(
            "minecraft:villager:minecraft:librarian".to_string(),
            "0123456789abcdef0123456789abcdef".to_string(),
        );
        let profile = resolve_profile_component(
            "minecraft:villager",
            Some("minecraft:librarian"),
            false,
            &map,
        )
        .expect("profile resolved");
        assert!(profile.get(&"id".into()).is_some());
        let Some(Tag::List(props)) = profile.get(&"properties".into()) else {
            panic!("missing properties");
        };
        assert_eq!(props.len(), 1);
    }

    #[test]
    fn resolves_builtin_mojang_profiles_for_villager_and_zombie_villager() {
        let empty = BTreeMap::new();
        for (entity_type, expected_hash) in [
            ("minecraft:villager", DEFAULT_VILLAGER_TEXTURE),
            ("minecraft:zombie_villager", DEFAULT_ZOMBIE_VILLAGER_TEXTURE),
            ("minecraft:wandering_trader", DEFAULT_WANDERING_TRADER_TEXTURE),
        ] {
            let profile = resolve_profile_component(entity_type, None, false, &empty)
                .unwrap_or_else(|| panic!("missing builtin profile for {entity_type}"));
            let Some(Tag::List(props)) = profile.get(&"properties".into()) else {
                panic!("missing properties for {entity_type}");
            };
            let Some(Tag::Compound(prop)) = props.first() else {
                panic!("empty properties for {entity_type}");
            };
            let Some(Tag::String(val)) = prop.get(&"value".into()) else {
                panic!("missing value for {entity_type}");
            };
            let expected = encode_skin_property(expected_hash).unwrap();
            assert_eq!(val.to_string_lossy(), expected);
        }
    }
}
