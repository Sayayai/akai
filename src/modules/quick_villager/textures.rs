use std::collections::BTreeMap;

use mod_api::{Compound, Tag};

use crate::util::crypto::{base64_encode, java_uuid_from_bytes, uuid_to_int_array};

/// Clean-room Mojang ResolvableProfile (`minecraft:profile`) builder backed strictly by
/// server-configured texture hashes/URLs or deterministic synthetic UUIDs.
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
        .find_map(|k| textures.get(&k).filter(|v| !v.trim().is_empty()).cloned())?;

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
}
