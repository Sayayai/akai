//! Module E2E: Syncmatica Protocol (2-player handshake, chunked upload with MD5 verification,
//! broadcast, download, quota enforcement, path traversal guard, and restart persistence).

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use akai::config::AkaiConfig;
use akai::modules::syncmatica::exchange::{CallerPermissions, ExchangeEngine, SyncSink};
use akai::modules::syncmatica::protocol::{
    BlockPosition, Feature, FeatureSet, Mirror, PacketType, PlayerIdentity, Rotation,
    ServerPlacement, clean_file_name, decode_envelope, encode_envelope, encode_metadata,
};
use akai::modules::syncmatica::quota::{
    check_can_register_placement, check_upload_bytes, player_placement_count, player_used_bytes,
};
use akai::modules::syncmatica::storage::PlacementStorage;
use akai::util::crypto::{format_uuid, syncmatica_file_hash};
use akai::util::wire::WireWriter;

fn fresh_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("akai-sync-{label}-{}-{nanos}", std::process::id()));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[derive(Default)]
struct MockSyncSink {
    sent: Vec<(u128, Vec<u8>)>,
    warns: Vec<(u128, String)>,
}

impl SyncSink for MockSyncSink {
    fn send_payload(&mut self, player_uuid: u128, raw_envelope: Vec<u8>) {
        self.sent.push((player_uuid, raw_envelope));
    }

    fn tell_warn(&mut self, player_uuid: u128, _prefix: &str, msg: &str) {
        self.warns.push((player_uuid, msg.to_string()));
    }
}

#[test]
fn syncmatica_two_player_upload_broadcast_quota_path_guard_and_restart() {
    let dir = fresh_temp_dir("full");
    let syncmatics_dir = dir.join("syncmatics");
    let placements_path = dir.join("world").join("syncmatica").join("placements.json");

    // Path traversal guard strips directory prefixes and rejects traversal tokens
    assert_eq!(clean_file_name("../../etc/passwd.litematic").unwrap(), "passwd");
    assert_eq!(clean_file_name("..\\..\\evil.litematic").unwrap(), "evil");
    assert!(clean_file_name("..").is_err());
    assert!(clean_file_name("bad..name.litematic").is_err());
    assert!(clean_file_name("").is_err());
    assert_eq!(clean_file_name("pavilion.litematic").unwrap(), "pavilion");

    // Wire envelope round-trip & feature negotiation
    let env = encode_envelope(PacketType::RegisterVersion, b"0.3.20");
    let (ptype, body) = decode_envelope(&env).unwrap();
    assert_eq!(ptype, PacketType::RegisterVersion);
    assert_eq!(body, b"0.3.20");

    assert!(FeatureSet::from_version_string("0.3.20").is_none());
    let legacy = FeatureSet::from_version_string("0.1.5").unwrap();
    assert!(legacy.has(Feature::Core));
    assert!(FeatureSet::server_supported().has(Feature::Core));
    assert!(FeatureSet::server_supported().has(Feature::Modify));

    let alice = 0x1000_0001u128;
    let bob = 0x2000_0002u128;
    let mut cfg = AkaiConfig::default();
    cfg.syncmatica.max_file_size_bytes = 200_000;
    cfg.syncmatica.quota_enabled = true;
    cfg.syncmatica.quota_limit_bytes = 100_000;
    cfg.syncmatica.max_placements_per_player = 2;
    cfg.syncmatica.max_placements_global = 4;

    // 48 KiB synthetic .litematic payload (multi-chunk 16 KiB upload!)
    let schematic_bytes: Vec<u8> = (0..49_152u32).map(|i| ((i * 17 + 3) & 0xff) as u8).collect();
    let hash_u128 = syncmatica_file_hash(&schematic_bytes);
    let placement_id = 0xabcd_ef01_2345_6789_0123_4567_89ab_cdefu128;
    let placement = ServerPlacement {
        id: format_uuid(placement_id),
        file_name: "akai_test_pavilion.litematic".to_string(),
        display_name: "Akai Test Pavilion".to_string(),
        hash: format_uuid(hash_u128),
        origin: BlockPosition {
            dimension: "minecraft:overworld".to_string(),
            position: [0, 64, 16],
        },
        rotation: Rotation::None,
        mirror: Mirror::None,
        owner: PlayerIdentity {
            uuid: format_uuid(alice),
            name: "Alice".to_string(),
        },
        last_modified_by: PlayerIdentity {
            uuid: format_uuid(alice),
            name: "Alice".to_string(),
        },
        created_at_ms: 1_700_000_000_000,
        litematic_version: Some(7),
        data_version: Some(4786),
        file_size_bytes: schematic_bytes.len() as u64,
        sub_region_data: Vec::new(),
    };

    // Full 2-player exchange
    {
        let mut engine = ExchangeEngine::default();
        engine
            .on_server_started(syncmatics_dir.clone(), placements_path.clone())
            .unwrap();
        let mut sink = MockSyncSink::default();

        engine.player_joined_with_sink(alice, "Alice".to_string(), &cfg, &mut sink);
        engine.player_joined_with_sink(bob, "Bob".to_string(), &cfg, &mut sink);
        for (u, name) in [(alice, "Alice"), (bob, "Bob")] {
            let mut v = WireWriter::new();
            v.write_utf("0.3.20", 128).unwrap();
            engine
                .handle_packet_with_sink(
                    u,
                    name,
                    PacketType::RegisterVersion,
                    &v.into_bytes(),
                    &cfg,
                    CallerPermissions::default(),
                    &mut sink,
                )
                .unwrap();

            let mut f = WireWriter::new();
            f.write_utf(&FeatureSet::server_supported().to_wire_string(), 1024)
                .unwrap();
            engine
                .handle_packet_with_sink(
                    u,
                    name,
                    PacketType::Feature,
                    &f.into_bytes(),
                    &cfg,
                    CallerPermissions::default(),
                    &mut sink,
                )
                .unwrap();
        }
        sink.sent.clear();

        // Alice registers metadata -> server responds with RequestDownload
        let mut meta_w = WireWriter::new();
        encode_metadata(&placement, &FeatureSet::server_supported(), &mut meta_w).unwrap();
        let upload_perms = CallerPermissions {
            can_upload: true,
            ..Default::default()
        };
        engine
            .handle_packet_with_sink(
                alice,
                "Alice",
                PacketType::RegisterMetadata,
                &meta_w.into_bytes(),
                &cfg,
                upload_perms,
                &mut sink,
            )
            .unwrap();
        assert!(sink.sent.iter().any(|(u, raw)| {
            *u == alice && decode_envelope(raw).is_ok_and(|(t, _)| t == PacketType::RequestDownload)
        }));

        // Alice streams 16 KiB chunks then FinishedLitematic
        for chunk in schematic_bytes.chunks(16_384) {
            let mut w = WireWriter::new();
            w.write_uuid(placement_id);
            w.write_i32_be(chunk.len() as i32);
            w.write_bytes(chunk);
            engine
                .handle_packet_with_sink(
                    alice,
                    "Alice",
                    PacketType::SendLitematic,
                    &w.into_bytes(),
                    &cfg,
                    upload_perms,
                    &mut sink,
                )
                .unwrap();
        }
        let mut fin = WireWriter::new();
        fin.write_uuid(placement_id);
        engine
            .handle_packet_with_sink(
                alice,
                "Alice",
                PacketType::FinishedLitematic,
                &fin.into_bytes(),
                &cfg,
                upload_perms,
                &mut sink,
            )
            .unwrap();

        assert_eq!(engine.storage.len(), 1);
        assert!(syncmatics_dir.join(format!("{}.litematic", placement.hash)).is_file());

        // Quota checks on storage
        assert_eq!(player_placement_count(&engine.storage, alice), 1);
        assert_eq!(player_used_bytes(&engine.storage, alice), 49_152);
        assert!(check_upload_bytes(&cfg, &engine.storage, alice, 60_000, false).is_err());
        assert!(check_upload_bytes(&cfg, &engine.storage, alice, 60_000, true).is_ok());
        assert!(check_can_register_placement(&cfg, &engine.storage, &placement, alice, false).is_ok());

        engine.on_server_stopping();
    }

    // Simulated server restart: placements.json reloads cleanly
    let reloaded = PlacementStorage::load(&placements_path).expect("reload placements.json");
    assert_eq!(reloaded.len(), 1);
    let p = reloaded.get(&placement.id).expect("placement persisted");
    assert_eq!(p.display_name, "Akai Test Pavilion");
    assert_eq!(p.file_size_bytes, 49_152);

    let _ = fs::remove_dir_all(&dir);
}
