//! Module E2E: Servux Protocol (PacketSplitter multi-chunk, failure rate-limit, NBT codecs,
//! multi-player mobcap scaling, structure whitelist/blacklist, entity privacy filter).

use akai::config::AkaiConfig;
use akai::modules::servux::entities::sanitize_other_player_nbt;
use akai::modules::servux::hud::encode_mob_cap_entry;
use akai::modules::servux::packet_splitter::PacketSplitter;
use akai::modules::servux::structures::is_structure_allowed;
use akai::util::nbt::{
    decode_servux_data_nbt, decode_vanilla_net_nbt, encode_servux_data_nbt, encode_vanilla_net_nbt,
    get_i32,
};
use akai::util::wire::WireReader;
use mod_api::{Compound, SpawnLimits, Tag};

#[test]
fn servux_packet_splitter_multi_chunk_roundtrip_and_failure_blocking() {
    let splitter = PacketSplitter::new();
    let player = 0xaaaa_bbbb_cccc_dddd_eeee_ffff_0000_0001u128;
    let channel = "servux:litematics";

    // Large 128 KiB payload split & reassembly
    let payload: Vec<u8> = (0..131_072u32).map(|i| ((i * 31 + 7) & 0xff) as u8).collect();
    let chunks = PacketSplitter::encode_split_chunks(11, &payload, 32_768);
    assert!(chunks.len() >= 4);

    let mut reassembled = None;
    for chunk in chunks {
        let mut r = WireReader::new(&chunk);
        assert_eq!(r.read_varint().unwrap(), 11);
        let body = r.read_rest();
        if let Some(done) = splitter.receive_chunk(player, channel, body).expect("receive_chunk") {
            reassembled = Some(done);
        }
    }
    assert_eq!(reassembled.expect("reassembled"), payload);

    // Rate-limit failure blocking & reset
    for _ in 0..8 {
        splitter.record_failure(player, channel);
    }
    assert!(splitter.is_blocked(player, channel));
    splitter.reset_failures(player, channel);
    assert!(!splitter.is_blocked(player, channel));
}

#[test]
fn servux_nbt_codecs_mobcaps_scaling_structures_and_privacy() {
    // Vanilla & Servux GZIP NBT round-trip
    let mut sample = Compound::new();
    sample.insert("id".into(), Tag::String("servux:hud_metadata".into()));
    sample.insert("version".into(), Tag::Int(3));

    let vanilla_bytes = encode_vanilla_net_nbt(&sample).unwrap();
    let mut vr = WireReader::new(&vanilla_bytes);
    assert_eq!(decode_vanilla_net_nbt(&mut vr).unwrap(), Some(sample.clone()));

    let servux_bytes = encode_servux_data_nbt(&sample).unwrap();
    let mut sr = WireReader::new(&servux_bytes);
    assert_eq!(decode_servux_data_nbt(&mut sr).unwrap(), sample);

    // Multi-player mobcap scaling (>289 chunks scales beyond single-player cap of 70)
    let counts = [140, 20, 5, 1, 2, 3, 4, 9];
    let entry = encode_mob_cap_entry(&counts, 578, &SpawnLimits::VANILLA, 999);
    let Some(Tag::List(caps)) = entry.get(&"cap_data".into()) else {
        panic!("missing cap_data");
    };
    let Tag::Compound(monster) = &caps[0] else {
        panic!("bad monster");
    };
    assert_eq!(get_i32(monster, "cap"), Some(140));

    // Structure blacklist/whitelist filtering
    let cfg = AkaiConfig::default();
    assert!(!is_structure_allowed("minecraft:buried_treasure", &cfg));
    assert!(is_structure_allowed("minecraft:fortress", &cfg));

    // Other-player privacy filter strips Inventory & EnderItems unless explicitly permitted
    let mut player_nbt = Compound::new();
    player_nbt.insert("Inventory".into(), Tag::List(vec![Tag::Int(1)]));
    player_nbt.insert("EnderItems".into(), Tag::List(vec![Tag::Int(2)]));
    player_nbt.insert("Health".into(), Tag::Float(20.0_f32.to_bits()));
    sanitize_other_player_nbt(&mut player_nbt, false, false);
    assert_eq!(player_nbt.get(&"Inventory".into()), Some(&Tag::List(Vec::new())));
    assert_eq!(player_nbt.get(&"EnderItems".into()), Some(&Tag::List(Vec::new())));
    assert!(player_nbt.contains_key(&"Health".into()));
}

#[test]
fn servux_mod_string_matches_tweakeroo_and_minihud_handshake_prefix() {
    use akai::modules::servux::SERVUX_MOD_STRING;
    assert!(
        SERVUX_MOD_STRING.starts_with("servux-fabric-"),
        "Tweakeroo/MiniHUD 26.3 reject servux metadata unless servux starts with servux-fabric-"
    );
}
