use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const MAX_CONCURRENT_UPLOADS_PER_PLAYER: usize = 2;
const MAX_CONCURRENT_UPLOADS_GLOBAL: usize = 16;
const MAX_CONCURRENT_DOWNLOADS_PER_PLAYER: usize = 4;
const MAX_CONCURRENT_DOWNLOADS_GLOBAL: usize = 64;
const TRANSFER_IDLE_TIMEOUT: Duration = Duration::from_secs(60);
const MODIFY_LOCK_TTL: Duration = Duration::from_secs(300);
const MAX_CONFIRM_USER_BYTES: usize = 512 * 1024;

use mod_api::{PayloadBytes, PayloadId, PlayerRef, ServerHost};

use crate::config::AkaiConfig;
use crate::permissions::{
    self, SYNCMATICA_BYPASS_QUOTA, SYNCMATICA_DELETE_ANY, SYNCMATICA_MODIFY_ANY, SYNCMATICA_UPLOAD,
};
use crate::util::crypto::{Md5Hasher, format_uuid, java_uuid_from_bytes, parse_uuid};
use crate::util::text;
use crate::util::wire::{WireReader, WireWriter};

use super::protocol::{
    CHANNEL_SYNCMATICA, Feature, FeatureSet, MAX_CHUNK_SIZE, MAX_WIRE_CHUNK_LEN, MessageType,
    PacketType, SYNCMATICA_VERSION, ServerPlacement, decode_envelope, decode_metadata,
    decode_position_data, encode_envelope, encode_metadata, encode_position_data,
};
use super::quota;
use super::storage::PlacementStorage;

pub trait SyncSink {
    fn send_payload(&mut self, player_uuid: u128, raw_envelope: Vec<u8>);
    fn tell_warn(&mut self, player_uuid: u128, prefix: &str, msg: &str);
}

struct HostSink<'a>(&'a mut dyn ServerHost);

impl SyncSink for HostSink<'_> {
    fn send_payload(&mut self, player_uuid: u128, raw_envelope: Vec<u8>) {
        if let Some(p) = self.0.player(player_uuid) {
            let _ = p.send_payload(
                self.0,
                &PayloadId(CHANNEL_SYNCMATICA.to_string()),
                PayloadBytes(raw_envelope),
            );
        }
    }

    fn tell_warn(&mut self, player_uuid: u128, prefix: &str, msg: &str) {
        if let Some(p) = self.0.player(player_uuid) {
            let _ = p.tell(self.0, text::warn(prefix, msg));
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CallerPermissions {
    pub can_upload: bool,
    pub bypass_quota: bool,
    pub can_delete_any: bool,
    pub can_modify_any: bool,
    pub is_op: bool,
}

impl CallerPermissions {
    fn for_packet(host: &mut dyn ServerHost, player: PlayerRef, pkt_type: PacketType) -> Self {
        match pkt_type {
            PacketType::RegisterMetadata => Self {
                can_upload: permissions::has_perm(host, player, &SYNCMATICA_UPLOAD),
                bypass_quota: permissions::has_perm(host, player, &SYNCMATICA_BYPASS_QUOTA),
                ..Self::default()
            },
            PacketType::RemoveSyncmatic => Self {
                can_delete_any: permissions::has_perm(host, player, &SYNCMATICA_DELETE_ANY),
                is_op: permissions::is_op(host, player, 2),
                ..Self::default()
            },
            PacketType::ModifyRequest | PacketType::ModifyFinish | PacketType::Modify => Self {
                can_modify_any: permissions::has_perm(host, player, &SYNCMATICA_MODIFY_ANY),
                is_op: permissions::is_op(host, player, 2),
                ..Self::default()
            },
            _ => Self::default(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct PlayerSyncSession {
    pub uuid: u128,
    pub name: String,
    pub version: Option<String>,
    pub features: Option<FeatureSet>,
    pub confirmed: bool,
    pub sent_server_features: bool,
}

impl PlayerSyncSession {
    fn new(uuid: u128, name: String) -> Self {
        Self {
            uuid,
            name,
            version: None,
            features: None,
            confirmed: false,
            sent_server_features: false,
        }
    }
}

pub struct IncomingUpload {
    pub placement: ServerPlacement,
    pub uploader_uuid: u128,
    pub expected_hash: u128,
    pub bypass_quota: bool,
    pub temp_path: PathBuf,
    pub file: File,
    pub bytes_written: u64,
    pub hasher: Md5Hasher,
    pub last_activity: Instant,
}

pub struct OutgoingDownload {
    pub placement_id: u128,
    pub player_uuid: u128,
    pub file: File,
    pub bytes_sent: u64,
    pub last_activity: Instant,
}

#[derive(Default)]
pub struct SyncmaticaPaths {
    pub syncmatics_dir: PathBuf,
    pub placements_path: PathBuf,
}

#[derive(Default)]
pub struct ExchangeEngine {
    pub paths: SyncmaticaPaths,
    pub storage: PlacementStorage,
    pub sessions: HashMap<u128, PlayerSyncSession>,
    pub incoming_uploads: HashMap<u128, IncomingUpload>,
    pub uploading_hashes: HashSet<String>,
    pub queued_by_hash: HashMap<String, Vec<(u128, ServerPlacement, bool)>>,
    pub outgoing_downloads: HashMap<(u128, u128), OutgoingDownload>,
    pub modify_locks: HashMap<u128, (u128, Instant)>,
}

impl ExchangeEngine {
    pub fn on_server_started(
        &mut self,
        syncmatics_dir: PathBuf,
        placements_path: PathBuf,
    ) -> Result<usize, String> {
        fs::create_dir_all(&syncmatics_dir).map_err(|e| {
            format!(
                "failed to create syncmatics dir {}: {e}",
                syncmatics_dir.display()
            )
        })?;
        if let Ok(entries) = fs::read_dir(&syncmatics_dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.extension().and_then(|e| e.to_str()) == Some("part") {
                    let _ = fs::remove_file(&p);
                }
            }
        }
        let storage = PlacementStorage::load(&placements_path)?;
        let count = storage.len();
        self.paths = SyncmaticaPaths {
            syncmatics_dir,
            placements_path,
        };
        self.storage = storage;
        self.sessions.clear();
        self.incoming_uploads.clear();
        self.uploading_hashes.clear();
        self.queued_by_hash.clear();
        self.outgoing_downloads.clear();
        self.modify_locks.clear();
        Ok(count)
    }

    pub fn on_server_stopping(&mut self) {
        for (_, upload) in self.incoming_uploads.drain() {
            drop(upload.file);
            let _ = fs::remove_file(&upload.temp_path);
        }
        self.uploading_hashes.clear();
        self.queued_by_hash.clear();
        self.outgoing_downloads.clear();
        self.modify_locks.clear();
        self.sessions.clear();
        if !self.paths.placements_path.as_os_str().is_empty()
            && let Err(e) = self.storage.save(&self.paths.placements_path)
        {
            log::error!("failed to save syncmatica placements on shutdown: {e}");
        }
    }

    pub fn on_player_logged_in(
        &mut self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        cfg: &AkaiConfig,
    ) {
        let uuid = player.uuid();
        let name = player.name(host).unwrap_or_else(|| "Unknown".to_string());
        let mut sink = HostSink(host);
        self.player_joined_with_sink(uuid, name, cfg, &mut sink);
    }

    pub fn player_joined_with_sink(
        &mut self,
        uuid: u128,
        name: String,
        cfg: &AkaiConfig,
        sink: &mut dyn SyncSink,
    ) {
        let _ = self.on_player_logged_out(uuid);
        self.sessions.insert(uuid, PlayerSyncSession::new(uuid, name));
        if cfg.syncmatica.enabled {
            let mut w = WireWriter::with_capacity(64);
            let _ = w.write_utf(SYNCMATICA_VERSION, 32_767);
            send_sync(sink, uuid, PacketType::RegisterVersion, &w.into_bytes());
        }
    }

    pub fn on_player_logged_out(&mut self, uuid: u128) -> Vec<PathBuf> {
        self.sessions.remove(&uuid);
        self.modify_locks.retain(|_, (holder, _)| *holder != uuid);
        self.outgoing_downloads.retain(|(puuid, _), _| *puuid != uuid);
        for entries in self.queued_by_hash.values_mut() {
            entries.retain(|(q_uuid, _, _)| *q_uuid != uuid);
        }
        self.queued_by_hash.retain(|_, entries| !entries.is_empty());

        let mut abandoned_files = Vec::new();
        let ids: Vec<u128> = self
            .incoming_uploads
            .iter()
            .filter(|(_, u)| u.uploader_uuid == uuid)
            .map(|(id, _)| *id)
            .collect();
        for id in ids {
            if let Some(u) = self.incoming_uploads.remove(&id) {
                self.uploading_hashes.remove(&u.placement.hash);
                self.queued_by_hash.remove(&u.placement.hash);
                drop(u.file);
                abandoned_files.push(u.temp_path.clone());
                let _ = fs::remove_file(&u.temp_path);
            }
        }
        abandoned_files
    }

    pub fn handle_packet(
        &mut self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        payload: &[u8],
        cfg: &AkaiConfig,
    ) -> Result<(), String> {
        if !cfg.syncmatica.enabled {
            return Ok(());
        }
        let (pkt_type, body) = decode_envelope(payload)?;
        let uuid = player.uuid();
        let name = player.name(host).unwrap_or_else(|| "Unknown".to_string());
        let perms = CallerPermissions::for_packet(host, player, pkt_type);
        let mut sink = HostSink(host);
        self.handle_packet_with_sink(uuid, &name, pkt_type, body, cfg, perms, &mut sink)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn handle_packet_with_sink(
        &mut self,
        uuid: u128,
        name: &str,
        pkt_type: PacketType,
        body: &[u8],
        cfg: &AkaiConfig,
        perms: CallerPermissions,
        sink: &mut dyn SyncSink,
    ) -> Result<(), String> {
        if !cfg.syncmatica.enabled {
            return Ok(());
        }
        self.evict_stale_transfers(sink);
        self.sessions
            .entry(uuid)
            .or_insert_with(|| PlayerSyncSession::new(uuid, name.to_string()));

        if cfg.syncmatica.debug_packet_logging {
            log::debug!("[syncmatica] <- {name}: {}", pkt_type.identifier());
        }

        if !matches!(
            pkt_type,
            PacketType::RegisterVersion | PacketType::FeatureRequest | PacketType::Feature
        ) && !self.sessions.get(&uuid).is_some_and(|s| s.confirmed)
        {
            return Ok(());
        }

        let mut r = WireReader::new(body);
        match pkt_type {
            PacketType::RegisterVersion => {
                if self.sessions.get(&uuid).is_some_and(|s| s.confirmed) {
                    return Ok(());
                }
                let partner_ver = r.read_utf(64)?;
                if partner_ver.trim().is_empty() || partner_ver.trim() == "0.0" {
                    log::warn!("[syncmatica] rejecting outdated client {name} ({partner_ver})");
                    return Ok(());
                }
                if let Some(sess) = self.sessions.get_mut(&uuid) {
                    sess.version = Some(partner_ver.clone());
                }
                if let Some(legacy_fs) = FeatureSet::from_version_string(&partner_ver) {
                    if let Some(sess) = self.sessions.get_mut(&uuid) {
                        sess.features = Some(legacy_fs);
                    }
                    self.complete_handshake(sink, uuid);
                } else {
                    send_sync(sink, uuid, PacketType::FeatureRequest, &[]);
                }
            }
            PacketType::FeatureRequest => {
                let mut w = WireWriter::new();
                let _ = w.write_utf(&FeatureSet::server_supported().to_wire_string(), 32_767);
                send_sync(sink, uuid, PacketType::Feature, &w.into_bytes());
                if let Some(sess) = self.sessions.get_mut(&uuid) {
                    sess.sent_server_features = true;
                }
            }
            PacketType::Feature => {
                if self.sessions.get(&uuid).is_some_and(|s| s.confirmed) {
                    return Ok(());
                }
                let raw_features = r.read_utf(4096)?;
                let client_fs = FeatureSet::from_wire_string(&raw_features);
                let negotiated = FeatureSet::server_supported().intersect(&client_fs);
                let need_send_server = self
                    .sessions
                    .get(&uuid)
                    .is_some_and(|s| !s.sent_server_features);
                if let Some(sess) = self.sessions.get_mut(&uuid) {
                    sess.features = Some(negotiated);
                    sess.sent_server_features = true;
                }
                if need_send_server {
                    let mut w = WireWriter::new();
                    let _ = w.write_utf(&FeatureSet::server_supported().to_wire_string(), 32_767);
                    send_sync(sink, uuid, PacketType::Feature, &w.into_bytes());
                }
                self.complete_handshake(sink, uuid);
            }
            PacketType::RegisterMetadata => {
                if !perms.can_upload {
                    self.send_message(
                        sink,
                        cfg,
                        uuid,
                        MessageType::Error,
                        "syncmatica.error.player_not_authorized",
                    );
                    return Ok(());
                }
                let fs = self
                    .sessions
                    .get(&uuid)
                    .and_then(|s| s.features.clone())
                    .unwrap_or_else(FeatureSet::server_supported);
                let mut placement = decode_metadata(&mut r, &fs, uuid, name)?;
                let authed_identity = super::protocol::PlayerIdentity {
                    uuid: format_uuid(uuid),
                    name: name.to_string(),
                };
                placement.owner = authed_identity.clone();
                placement.last_modified_by = authed_identity;
                placement.created_at_ms = now_ms();
                let placement_id = parse_uuid(&placement.id)
                    .ok_or_else(|| "invalid placement UUID".to_string())?;
                let hash_uuid = parse_uuid(&placement.hash)
                    .ok_or_else(|| "invalid file hash UUID".to_string())?;

                let already_queued = self
                    .queued_by_hash
                    .values()
                    .flatten()
                    .any(|(_, p, _)| p.id == placement.id);
                if self.storage.get(&placement.id).is_some()
                    || self.incoming_uploads.contains_key(&placement_id)
                    || already_queued
                {
                    let mut w = WireWriter::with_capacity(16);
                    w.write_uuid(placement_id);
                    send_sync(sink, uuid, PacketType::CancelShare, &w.into_bytes());
                    return Ok(());
                }

                let (pending_global, pending_player) = self.pending_placement_counts(uuid);
                if let Err(reason) = quota::check_can_register_placement_with_pending(
                    cfg,
                    &self.storage,
                    &placement,
                    uuid,
                    perms.bypass_quota,
                    pending_global,
                    pending_player,
                ) {
                    let mut w = WireWriter::with_capacity(16);
                    w.write_uuid(placement_id);
                    send_sync(sink, uuid, PacketType::CancelShare, &w.into_bytes());
                    self.send_message(
                        sink,
                        cfg,
                        uuid,
                        MessageType::Warning,
                        reason.syncmatica_message_key(),
                    );
                    return Ok(());
                }

                if let Some(existing_path) =
                    PlacementStorage::litematic_path(&self.paths.syncmatics_dir, &placement.hash)
                    && existing_path.is_file()
                {
                    let Ok(meta) = fs::metadata(&existing_path) else {
                        let mut w = WireWriter::with_capacity(16);
                        w.write_uuid(placement_id);
                        send_sync(sink, uuid, PacketType::CancelShare, &w.into_bytes());
                        return Ok(());
                    };
                    placement.file_size_bytes = meta.len();
                    let pending_bytes = self.pending_upload_bytes(uuid, None);
                    if let Err(reason) = quota::check_upload_bytes_with_pending(
                        cfg,
                        &self.storage,
                        uuid,
                        placement.file_size_bytes,
                        pending_bytes,
                        perms.bypass_quota,
                    ) {
                        let mut w = WireWriter::with_capacity(16);
                        w.write_uuid(placement_id);
                        send_sync(sink, uuid, PacketType::CancelShare, &w.into_bytes());
                        self.send_message(
                            sink,
                            cfg,
                            uuid,
                            MessageType::Warning,
                            reason.syncmatica_message_key(),
                        );
                        return Ok(());
                    }
                    self.storage.insert(placement.clone());
                    self.save_storage_logged();
                    self.broadcast_register_metadata(sink, &placement);
                    return Ok(());
                }

                if self.uploading_hashes.contains(&placement.hash) {
                    self.queued_by_hash
                        .entry(placement.hash.clone())
                        .or_default()
                        .push((uuid, placement, perms.bypass_quota));
                    return Ok(());
                }

                let player_active_uploads = self
                    .incoming_uploads
                    .values()
                    .filter(|u| u.uploader_uuid == uuid)
                    .count();
                if player_active_uploads >= MAX_CONCURRENT_UPLOADS_PER_PLAYER
                    || self.incoming_uploads.len() >= MAX_CONCURRENT_UPLOADS_GLOBAL
                {
                    let mut w = WireWriter::with_capacity(16);
                    w.write_uuid(placement_id);
                    send_sync(sink, uuid, PacketType::CancelShare, &w.into_bytes());
                    self.send_message(
                        sink,
                        cfg,
                        uuid,
                        MessageType::Warning,
                        "syncmatica.error.failed_transmit",
                    );
                    return Ok(());
                }

                let temp_path = self
                    .paths
                    .syncmatics_dir
                    .join(format!("{}.part", format_uuid(placement_id)));
                let file = File::create(&temp_path).map_err(|e| {
                    format!(
                        "failed to create temp litematic upload {}: {e}",
                        temp_path.display()
                    )
                })?;

                self.uploading_hashes.insert(placement.hash.clone());
                self.incoming_uploads.insert(
                    placement_id,
                    IncomingUpload {
                        placement,
                        uploader_uuid: uuid,
                        expected_hash: hash_uuid,
                        bypass_quota: perms.bypass_quota,
                        temp_path,
                        file,
                        bytes_written: 0,
                        hasher: Md5Hasher::new(),
                        last_activity: Instant::now(),
                    },
                );

                let mut req = WireWriter::with_capacity(16);
                req.write_uuid(placement_id);
                send_sync(sink, uuid, PacketType::RequestDownload, &req.into_bytes());
            }
            PacketType::SendLitematic => {
                let placement_id = r.read_uuid()?;
                let Some(upload_owner) = self
                    .incoming_uploads
                    .get(&placement_id)
                    .map(|u| u.uploader_uuid)
                else {
                    return Ok(());
                };
                if upload_owner != uuid {
                    return Ok(());
                }
                let chunk_len = r.read_i32_be()?;
                if chunk_len <= 0 || (chunk_len as usize) > MAX_WIRE_CHUNK_LEN {
                    self.abort_incoming_upload(
                        sink,
                        cfg,
                        uuid,
                        placement_id,
                        "syncmatica.error.cancelled_transmit_exceed_quota",
                    );
                    return Ok(());
                }
                let Ok(chunk) = r.read_bytes(chunk_len as usize) else {
                    self.abort_incoming_upload(
                        sink,
                        cfg,
                        uuid,
                        placement_id,
                        "syncmatica.error.failed_transmit",
                    );
                    return Ok(());
                };
                let Some(upload) = self.incoming_uploads.get(&placement_id) else {
                    return Ok(());
                };
                let new_total = upload.bytes_written.saturating_add(chunk.len() as u64);
                let bypass_quota = upload.bypass_quota;
                let other_pending = self.pending_upload_bytes(uuid, Some(placement_id));
                if let Err(reason) = quota::check_upload_bytes_with_pending(
                    cfg,
                    &self.storage,
                    uuid,
                    new_total,
                    other_pending,
                    bypass_quota,
                ) {
                    self.abort_incoming_upload(
                        sink,
                        cfg,
                        uuid,
                        placement_id,
                        reason.syncmatica_message_key(),
                    );
                    return Ok(());
                }

                if let Some(upload) = self.incoming_uploads.get_mut(&placement_id) {
                    if let Err(e) = upload.file.write_all(chunk) {
                        log::error!("failed writing syncmatica chunk: {e}");
                        self.abort_incoming_upload(
                            sink,
                            cfg,
                            uuid,
                            placement_id,
                            "syncmatica.error.failed_transmit",
                        );
                        return Ok(());
                    }
                    upload.hasher.update(chunk);
                    upload.bytes_written = new_total;
                    upload.last_activity = Instant::now();
                }

                let mut ack = WireWriter::with_capacity(16);
                ack.write_uuid(placement_id);
                send_sync(sink, uuid, PacketType::ReceivedLitematic, &ack.into_bytes());
            }
            PacketType::FinishedLitematic => {
                let placement_id = r.read_uuid()?;
                let Some(mut upload) = self.incoming_uploads.remove(&placement_id) else {
                    return Ok(());
                };
                if upload.uploader_uuid != uuid {
                    self.incoming_uploads.insert(placement_id, upload);
                    return Ok(());
                }
                self.uploading_hashes.remove(&upload.placement.hash);
                let flush_res = upload.file.flush();
                drop(upload.file);
                if let Err(e) = flush_res {
                    log::error!("failed flushing syncmatica upload: {e}");
                    let _ = fs::remove_file(&upload.temp_path);
                    self.cancel_queued_for_hash(sink, &upload.placement.hash);
                    let mut cancel = WireWriter::with_capacity(16);
                    cancel.write_uuid(placement_id);
                    send_sync(sink, uuid, PacketType::CancelLitematic, &cancel.into_bytes());
                    return Ok(());
                }

                if upload.bytes_written == 0 {
                    let _ = fs::remove_file(&upload.temp_path);
                    self.cancel_queued_for_hash(sink, &upload.placement.hash);
                    let mut cancel = WireWriter::with_capacity(16);
                    cancel.write_uuid(placement_id);
                    send_sync(sink, uuid, PacketType::CancelLitematic, &cancel.into_bytes());
                    return Ok(());
                }

                let digest = upload.hasher.finalize();
                let actual_hash = java_uuid_from_bytes(&digest);
                if actual_hash != upload.expected_hash {
                    let _ = fs::remove_file(&upload.temp_path);
                    self.cancel_queued_for_hash(sink, &upload.placement.hash);
                    let mut cancel = WireWriter::with_capacity(16);
                    cancel.write_uuid(placement_id);
                    send_sync(sink, uuid, PacketType::CancelLitematic, &cancel.into_bytes());
                    self.send_message(
                        sink,
                        cfg,
                        uuid,
                        MessageType::Error,
                        "syncmatica.error.invalid_hash",
                    );
                    return Ok(());
                }

                let bypass_quota = upload.bypass_quota;
                let quota_res = quota::check_can_register_placement(
                    cfg,
                    &self.storage,
                    &upload.placement,
                    uuid,
                    bypass_quota,
                )
                .and_then(|()| {
                    quota::check_upload_bytes(
                        cfg,
                        &self.storage,
                        uuid,
                        upload.bytes_written,
                        bypass_quota,
                    )
                });
                if let Err(reason) = quota_res {
                    let _ = fs::remove_file(&upload.temp_path);
                    self.cancel_queued_for_hash(sink, &upload.placement.hash);
                    let mut cancel = WireWriter::with_capacity(16);
                    cancel.write_uuid(placement_id);
                    send_sync(sink, uuid, PacketType::CancelShare, &cancel.into_bytes());
                    self.send_message(
                        sink,
                        cfg,
                        uuid,
                        MessageType::Warning,
                        reason.syncmatica_message_key(),
                    );
                    return Ok(());
                }

                if let Some(dest) = PlacementStorage::litematic_path(
                    &self.paths.syncmatics_dir,
                    &upload.placement.hash,
                ) {
                    if let Err(e) = fs::rename(&upload.temp_path, &dest) {
                        let _ = fs::remove_file(&upload.temp_path);
                        self.cancel_queued_for_hash(sink, &upload.placement.hash);
                        return Err(format!(
                            "failed to commit litematic {}: {e}",
                            dest.display()
                        ));
                    }
                } else {
                    let _ = fs::remove_file(&upload.temp_path);
                    self.cancel_queued_for_hash(sink, &upload.placement.hash);
                    return Ok(());
                }

                upload.placement.file_size_bytes = upload.bytes_written;
                let committed_hash = upload.placement.hash.clone();
                let size_bytes = upload.bytes_written;
                let primary_placement = upload.placement;
                self.storage.insert(primary_placement.clone());

                let mut to_broadcast = vec![primary_placement];
                if let Some(queued) = self.queued_by_hash.remove(&committed_hash) {
                    for (q_uuid, mut qp, q_bypass) in queued {
                        qp.file_size_bytes = size_bytes;
                        let q_res = quota::check_can_register_placement(
                            cfg,
                            &self.storage,
                            &qp,
                            q_uuid,
                            q_bypass,
                        )
                        .and_then(|()| {
                            quota::check_upload_bytes(cfg, &self.storage, q_uuid, size_bytes, q_bypass)
                        });
                        if let Err(reason) = q_res {
                            if let Some(qpid) = parse_uuid(&qp.id) {
                                let mut cancel = WireWriter::with_capacity(16);
                                cancel.write_uuid(qpid);
                                send_sync(sink, q_uuid, PacketType::CancelShare, &cancel.into_bytes());
                            }
                            self.send_message(
                                sink,
                                cfg,
                                q_uuid,
                                MessageType::Warning,
                                reason.syncmatica_message_key(),
                            );
                            continue;
                        }
                        self.storage.insert(qp.clone());
                        to_broadcast.push(qp);
                    }
                }
                self.save_storage_logged();

                for p in &to_broadcast {
                    self.broadcast_register_metadata(sink, p);
                }
            }
            PacketType::CancelLitematic | PacketType::CancelShare => {
                let placement_id = r.read_uuid()?;
                self.outgoing_downloads.remove(&(uuid, placement_id));
                if self
                    .incoming_uploads
                    .get(&placement_id)
                    .is_some_and(|u| u.uploader_uuid == uuid)
                    && let Some(upload) = self.incoming_uploads.remove(&placement_id)
                {
                    self.uploading_hashes.remove(&upload.placement.hash);
                    self.cancel_queued_for_hash(sink, &upload.placement.hash);
                    drop(upload.file);
                    let _ = fs::remove_file(&upload.temp_path);
                }
            }
            PacketType::RequestDownload => {
                let placement_id = r.read_uuid()?;
                let id_str = format_uuid(placement_id);
                let Some(placement) = self.storage.get(&id_str).cloned() else {
                    let mut cancel = WireWriter::with_capacity(16);
                    cancel.write_uuid(placement_id);
                    send_sync(sink, uuid, PacketType::CancelLitematic, &cancel.into_bytes());
                    return Ok(());
                };
                let Some(file_path) =
                    PlacementStorage::litematic_path(&self.paths.syncmatics_dir, &placement.hash)
                else {
                    return Ok(());
                };
                let player_active_downloads = self
                    .outgoing_downloads
                    .keys()
                    .filter(|(pu, _)| *pu == uuid)
                    .count();
                if !self.outgoing_downloads.contains_key(&(uuid, placement_id))
                    && (player_active_downloads >= MAX_CONCURRENT_DOWNLOADS_PER_PLAYER
                        || self.outgoing_downloads.len() >= MAX_CONCURRENT_DOWNLOADS_GLOBAL)
                {
                    let mut cancel = WireWriter::with_capacity(16);
                    cancel.write_uuid(placement_id);
                    send_sync(sink, uuid, PacketType::CancelLitematic, &cancel.into_bytes());
                    return Ok(());
                }
                let Ok(file) = File::open(&file_path) else {
                    let mut cancel = WireWriter::with_capacity(16);
                    cancel.write_uuid(placement_id);
                    send_sync(sink, uuid, PacketType::CancelLitematic, &cancel.into_bytes());
                    return Ok(());
                };
                self.outgoing_downloads.insert(
                    (uuid, placement_id),
                    OutgoingDownload {
                        placement_id,
                        player_uuid: uuid,
                        file,
                        bytes_sent: 0,
                        last_activity: Instant::now(),
                    },
                );
                self.send_next_download_chunk(sink, uuid, placement_id);
            }
            PacketType::ReceivedLitematic => {
                let placement_id = r.read_uuid()?;
                self.send_next_download_chunk(sink, uuid, placement_id);
            }
            PacketType::RemoveSyncmatic => {
                let placement_id = r.read_uuid()?;
                let id_str = format_uuid(placement_id);
                let Some(existing) = self.storage.get(&id_str).cloned() else {
                    return Ok(());
                };
                let allowed = !cfg.syncmatica.only_owner_or_op_delete
                    || existing.owner.uuid == format_uuid(uuid)
                    || perms.is_op
                    || perms.can_delete_any;
                if !allowed {
                    self.send_message(
                        sink,
                        cfg,
                        uuid,
                        MessageType::Error,
                        "syncmatica.error.player_not_authorized",
                    );
                    return Ok(());
                }

                self.delete_placement_with_sink(sink, &id_str);
            }
            PacketType::ModifyRequest => {
                let placement_id = r.read_uuid()?;
                let id_str = format_uuid(placement_id);
                let Some(existing) = self.storage.get(&id_str) else {
                    let mut w = WireWriter::with_capacity(16);
                    w.write_uuid(placement_id);
                    send_sync(sink, uuid, PacketType::ModifyRequestDeny, &w.into_bytes());
                    return Ok(());
                };
                let allowed = !cfg.syncmatica.only_owner_or_op_modify
                    || existing.owner.uuid == format_uuid(uuid)
                    || perms.is_op
                    || perms.can_modify_any;
                if !allowed {
                    let mut w = WireWriter::with_capacity(16);
                    w.write_uuid(placement_id);
                    send_sync(sink, uuid, PacketType::ModifyRequestDeny, &w.into_bytes());
                    return Ok(());
                }

                let now = Instant::now();
                match self.modify_locks.get(&placement_id).copied() {
                    Some((holder, acquired_at))
                        if holder != uuid && now.duration_since(acquired_at) < MODIFY_LOCK_TTL =>
                    {
                        let mut w = WireWriter::with_capacity(16);
                        w.write_uuid(placement_id);
                        send_sync(sink, uuid, PacketType::ModifyRequestDeny, &w.into_bytes());
                    }
                    _ => {
                        self.modify_locks.insert(placement_id, (uuid, now));
                        let mut w = WireWriter::with_capacity(16);
                        w.write_uuid(placement_id);
                        send_sync(sink, uuid, PacketType::ModifyRequestAccept, &w.into_bytes());
                    }
                }
            }
            PacketType::ModifyFinish => {
                let placement_id = r.read_uuid()?;
                let id_str = format_uuid(placement_id);
                if self.modify_locks.get(&placement_id).map(|(h, _)| *h) != Some(uuid) {
                    return Ok(());
                }
                let fs = self
                    .sessions
                    .get(&uuid)
                    .and_then(|s| s.features)
                    .unwrap_or_else(FeatureSet::server_supported);
                let modify = match decode_position_data(&mut r, &fs) {
                    Ok(m) => m,
                    Err(e) => {
                        self.modify_locks.remove(&placement_id);
                        return Err(e);
                    }
                };

                let allowed = !cfg.syncmatica.only_owner_or_op_modify
                    || self
                        .storage
                        .get(&id_str)
                        .is_some_and(|p| p.owner.uuid == format_uuid(uuid))
                    || perms.is_op
                    || perms.can_modify_any;
                if !allowed {
                    self.modify_locks.remove(&placement_id);
                    self.send_message(
                        sink,
                        cfg,
                        uuid,
                        MessageType::Error,
                        "syncmatica.error.player_not_authorized",
                    );
                    return Ok(());
                }

                if let Some(p) = self.storage.get_mut(&id_str) {
                    p.origin = modify.origin;
                    p.rotation = modify.rotation;
                    p.mirror = modify.mirror;
                    if fs.has(Feature::CoreEx) {
                        p.sub_region_data = modify.sub_region_data;
                    }
                    p.last_modified_by = super::protocol::PlayerIdentity {
                        uuid: format_uuid(uuid),
                        name: name.to_string(),
                    };
                    let updated = p.clone();
                    self.modify_locks.remove(&placement_id);
                    self.save_storage_logged();
                    self.broadcast_modify(sink, &updated);
                } else {
                    self.modify_locks.remove(&placement_id);
                }
            }
            _ => {}
        }
        Ok(())
    }

    pub fn delete_placement_and_broadcast(&mut self, host: &mut dyn ServerHost, id_str: &str) -> bool {
        let mut sink = HostSink(host);
        self.delete_placement_with_sink(&mut sink, id_str)
    }

    pub fn delete_placement_with_sink(&mut self, sink: &mut dyn SyncSink, id_str: &str) -> bool {
        let Some(removed) = self.storage.remove(id_str) else {
            return false;
        };
        if let Some(pid) = parse_uuid(id_str) {
            self.modify_locks.remove(&pid);
            let active_dl_players: Vec<u128> = self
                .outgoing_downloads
                .keys()
                .filter(|(_, dl_pid)| *dl_pid == pid)
                .map(|(pu, _)| *pu)
                .collect();
            if !active_dl_players.is_empty() {
                let mut cw = WireWriter::with_capacity(16);
                cw.write_uuid(pid);
                let cancel_env = encode_envelope(PacketType::CancelLitematic, &cw.into_bytes());
                for pu in active_dl_players {
                    self.outgoing_downloads.remove(&(pu, pid));
                    sink.send_payload(pu, cancel_env.clone());
                }
            }
            let body = {
                let mut w = WireWriter::with_capacity(16);
                w.write_uuid(pid);
                w.into_bytes()
            };
            let remove_env = encode_envelope(PacketType::RemoveSyncmatic, &body);
            let recipients: Vec<u128> = self
                .sessions
                .iter()
                .filter(|(_, s)| s.confirmed)
                .map(|(u, _)| *u)
                .collect();
            for puuid in recipients {
                sink.send_payload(puuid, remove_env.clone());
            }
        }
        if !self.storage.is_hash_referenced(&removed.hash)
            && let Some(path) =
                PlacementStorage::litematic_path(&self.paths.syncmatics_dir, &removed.hash)
        {
            let _ = fs::remove_file(path);
        }
        self.save_storage_logged();
        true
    }

    fn complete_handshake(&mut self, sink: &mut dyn SyncSink, uuid: u128) {
        let fs = self
            .sessions
            .get_mut(&uuid)
            .map(|s| {
                s.confirmed = true;
                s.features.unwrap_or_else(FeatureSet::server_supported)
            })
            .unwrap_or_else(FeatureSet::server_supported);

        let mut encoded_entries: Vec<Vec<u8>> = Vec::new();
        let mut total_bytes = 4usize;
        for p in self.storage.all() {
            let mut ew = WireWriter::with_capacity(160);
            match encode_metadata(p, &fs, &mut ew) {
                Ok(()) => {
                    let bytes = ew.into_bytes();
                    total_bytes = total_bytes.saturating_add(bytes.len());
                    encoded_entries.push(bytes);
                }
                Err(e) => {
                    log::warn!(
                        "skipping corrupt Syncmatica placement {} in confirm_user: {e}",
                        p.id
                    );
                }
            }
        }

        if total_bytes <= MAX_CONFIRM_USER_BYTES {
            let mut w = WireWriter::with_capacity(total_bytes);
            w.write_i32_be(encoded_entries.len() as i32);
            for entry in &encoded_entries {
                w.write_bytes(entry);
            }
            send_sync(sink, uuid, PacketType::ConfirmUser, &w.into_bytes());
        } else {
            let mut w = WireWriter::with_capacity(4);
            w.write_i32_be(0);
            send_sync(sink, uuid, PacketType::ConfirmUser, &w.into_bytes());
            for entry in &encoded_entries {
                send_sync(sink, uuid, PacketType::RegisterMetadata, entry);
            }
        }
    }

    fn broadcast_register_metadata(&self, sink: &mut dyn SyncSink, placement: &ServerPlacement) {
        let recipients: Vec<(u128, FeatureSet)> = self
            .sessions
            .iter()
            .filter(|(_, s)| s.confirmed)
            .map(|(u, s)| {
                (
                    *u,
                    s.features.clone().unwrap_or_else(FeatureSet::server_supported),
                )
            })
            .collect();
        for (puuid, fs) in recipients {
            let mut w = WireWriter::with_capacity(160);
            if encode_metadata(placement, &fs, &mut w).is_ok() {
                send_sync(sink, puuid, PacketType::RegisterMetadata, &w.into_bytes());
            }
        }
    }

    fn broadcast_modify(&self, sink: &mut dyn SyncSink, placement: &ServerPlacement) {
        let Some(pid) = parse_uuid(&placement.id) else {
            return;
        };
        let recipients: Vec<(u128, FeatureSet)> = self
            .sessions
            .iter()
            .filter(|(_, s)| s.confirmed)
            .map(|(u, s)| {
                (
                    *u,
                    s.features.clone().unwrap_or_else(FeatureSet::server_supported),
                )
            })
            .collect();
        for (puuid, fs) in recipients {
            let mut w = WireWriter::with_capacity(160);
            w.write_uuid(pid);
            if encode_position_data(
                &placement.origin,
                placement.rotation,
                placement.mirror,
                &placement.sub_region_data,
                &fs,
                &mut w,
            )
            .is_err()
            {
                continue;
            }
            if fs.has(Feature::CoreEx)
                && let Some(mod_uuid) = parse_uuid(&placement.last_modified_by.uuid)
            {
                w.write_uuid(mod_uuid);
                let _ = w.write_utf(&placement.last_modified_by.name, 32_767);
            }
            send_sync(sink, puuid, PacketType::Modify, &w.into_bytes());
        }
    }

    fn pending_placement_counts(&self, player_uuid: u128) -> (usize, usize) {
        let queued_global: usize = self.queued_by_hash.values().map(Vec::len).sum();
        let pending_global = self.incoming_uploads.len().saturating_add(queued_global);
        let uploads_player = self
            .incoming_uploads
            .values()
            .filter(|u| u.uploader_uuid == player_uuid)
            .count();
        let queued_player = self
            .queued_by_hash
            .values()
            .flatten()
            .filter(|(q_uuid, _, _)| *q_uuid == player_uuid)
            .count();
        (pending_global, uploads_player.saturating_add(queued_player))
    }

    fn pending_upload_bytes(&self, player_uuid: u128, exclude_placement: Option<u128>) -> u64 {
        self.incoming_uploads
            .iter()
            .filter(|(pid, u)| u.uploader_uuid == player_uuid && Some(**pid) != exclude_placement)
            .map(|(_, u)| u.bytes_written)
            .fold(0u64, u64::saturating_add)
    }

    fn cancel_queued_for_hash(&mut self, sink: &mut dyn SyncSink, hash: &str) {
        if let Some(queued) = self.queued_by_hash.remove(hash) {
            for (q_uuid, qp, _) in queued {
                if let Some(qpid) = parse_uuid(&qp.id) {
                    let mut w = WireWriter::with_capacity(16);
                    w.write_uuid(qpid);
                    send_sync(sink, q_uuid, PacketType::CancelShare, &w.into_bytes());
                }
            }
        }
    }

    fn evict_stale_transfers(&mut self, sink: &mut dyn SyncSink) {
        let now = Instant::now();
        self.modify_locks
            .retain(|_, (_, ts)| now.duration_since(*ts) < MODIFY_LOCK_TTL);
        self.outgoing_downloads
            .retain(|_, dl| now.duration_since(dl.last_activity) <= TRANSFER_IDLE_TIMEOUT);
        let stale_uploads: Vec<u128> = self
            .incoming_uploads
            .iter()
            .filter(|(_, u)| now.duration_since(u.last_activity) > TRANSFER_IDLE_TIMEOUT)
            .map(|(pid, _)| *pid)
            .collect();
        for pid in stale_uploads {
            if let Some(u) = self.incoming_uploads.remove(&pid) {
                self.uploading_hashes.remove(&u.placement.hash);
                self.cancel_queued_for_hash(sink, &u.placement.hash);
                drop(u.file);
                let _ = fs::remove_file(&u.temp_path);
                let mut w = WireWriter::with_capacity(16);
                w.write_uuid(pid);
                send_sync(sink, u.uploader_uuid, PacketType::CancelLitematic, &w.into_bytes());
            }
        }
    }

    fn abort_incoming_upload(
        &mut self,
        sink: &mut dyn SyncSink,
        cfg: &AkaiConfig,
        uuid: u128,
        placement_id: u128,
        msg_key: &str,
    ) {
        if let Some(upload) = self.incoming_uploads.remove(&placement_id) {
            self.uploading_hashes.remove(&upload.placement.hash);
            self.cancel_queued_for_hash(sink, &upload.placement.hash);
            drop(upload.file);
            let _ = fs::remove_file(&upload.temp_path);
        }
        let mut w = WireWriter::with_capacity(16);
        w.write_uuid(placement_id);
        send_sync(sink, uuid, PacketType::CancelLitematic, &w.into_bytes());
        self.send_message(sink, cfg, uuid, MessageType::Warning, msg_key);
    }

    fn send_next_download_chunk(
        &mut self,
        sink: &mut dyn SyncSink,
        uuid: u128,
        placement_id: u128,
    ) {
        let Some(dl) = self.outgoing_downloads.get_mut(&(uuid, placement_id)) else {
            return;
        };
        let mut buf = [0u8; MAX_CHUNK_SIZE];
        match dl.file.read(&mut buf) {
            Ok(0) => {
                self.outgoing_downloads.remove(&(uuid, placement_id));
                let mut fin = WireWriter::with_capacity(16);
                fin.write_uuid(placement_id);
                send_sync(sink, uuid, PacketType::FinishedLitematic, &fin.into_bytes());
            }
            Ok(n) => {
                dl.bytes_sent = dl.bytes_sent.saturating_add(n as u64);
                dl.last_activity = Instant::now();
                let mut w = WireWriter::with_capacity(20 + n);
                w.write_uuid(placement_id);
                w.write_i32_be(n as i32);
                w.write_bytes(&buf[..n]);
                send_sync(sink, uuid, PacketType::SendLitematic, &w.into_bytes());
            }
            Err(e) => {
                log::warn!("failed reading .litematic download chunk: {e}");
                self.outgoing_downloads.remove(&(uuid, placement_id));
                let mut cancel = WireWriter::with_capacity(16);
                cancel.write_uuid(placement_id);
                send_sync(sink, uuid, PacketType::CancelLitematic, &cancel.into_bytes());
            }
        }
    }

    fn send_message(
        &self,
        sink: &mut dyn SyncSink,
        cfg: &AkaiConfig,
        uuid: u128,
        msg_type: MessageType,
        key: &str,
    ) {
        let supports_msg = self
            .sessions
            .get(&uuid)
            .and_then(|s| s.features.as_ref())
            .is_some_and(|fs| fs.has(Feature::Message));
        if supports_msg {
            let mut w = WireWriter::with_capacity(64);
            let _ = w.write_utf(msg_type.as_str(), 32_767);
            let _ = w.write_utf(key, 32_767);
            send_sync(sink, uuid, PacketType::Message, &w.into_bytes());
        } else {
            let msg = crate::util::i18n::fmt_for_player(
                uuid,
                "syncmatica.notice",
                &[("msg_type", msg_type.as_str()), ("key", key)],
            );
            sink.tell_warn(uuid, &cfg.general.message_prefix, &msg);
        }
    }

    fn save_storage_logged(&self) {
        if !self.paths.placements_path.as_os_str().is_empty()
            && let Err(e) = self.storage.save(&self.paths.placements_path)
        {
            log::error!("failed to save syncmatica placements: {e}");
        }
    }
}

fn send_sync(sink: &mut dyn SyncSink, uuid: u128, pkt_type: PacketType, body: &[u8]) {
    sink.send_payload(uuid, encode_envelope(pkt_type, body));
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct CaptureSink {
        packets: Vec<(u128, PacketType, Vec<u8>)>,
        warnings: Vec<(u128, String)>,
    }

    impl SyncSink for CaptureSink {
        fn send_payload(&mut self, player_uuid: u128, raw_envelope: Vec<u8>) {
            let (pkt, body) = decode_envelope(&raw_envelope).unwrap();
            self.packets.push((player_uuid, pkt, body.to_vec()));
        }

        fn tell_warn(&mut self, player_uuid: u128, _prefix: &str, msg: &str) {
            self.warnings.push((player_uuid, msg.to_string()));
        }
    }

    #[test]
    fn syncmatica_handshake_upload_hash_verification_and_download() {
        let tmp = std::env::temp_dir().join(format!("akai_sync_exch_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let sync_dir = tmp.join("syncmatics");
        let placements_path = tmp.join("placements.json");

        let file_bytes = b"mock-litematic-binary-content-for-hash-verification";
        let expected_hash_uuid = crate::util::crypto::syncmatica_file_hash(file_bytes);
        let placement_id = 0x1234_5678_9abc_def0_1111_2222_3333_4444u128;
        let builder = 0xABCDu128;
        let downloader = 0xEF01u128;

        let mut engine = ExchangeEngine::default();
        engine
            .on_server_started(sync_dir.clone(), placements_path.clone())
            .unwrap();

        let cfg = AkaiConfig::default();
        let mut sink = CaptureSink::default();

        // Handshake with modern Syncmatica client
        engine.player_joined_with_sink(builder, "Builder".to_string(), &cfg, &mut sink);
        assert_eq!(sink.packets.pop().unwrap().1, PacketType::RegisterVersion);

        let mut rv = WireWriter::new();
        rv.write_utf("0.3.14", 32_767).unwrap();
        engine
            .handle_packet_with_sink(
                builder,
                "Builder",
                PacketType::RegisterVersion,
                &rv.into_bytes(),
                &cfg,
                CallerPermissions::default(),
                &mut sink,
            )
            .unwrap();
        assert_eq!(sink.packets.pop().unwrap().1, PacketType::FeatureRequest);

        let mut feat = WireWriter::new();
        feat.write_utf(&FeatureSet::server_supported().to_wire_string(), 32_767)
            .unwrap();
        engine
            .handle_packet_with_sink(
                builder,
                "Builder",
                PacketType::Feature,
                &feat.into_bytes(),
                &cfg,
                CallerPermissions::default(),
                &mut sink,
            )
            .unwrap();
        assert_eq!(sink.packets.pop().unwrap().1, PacketType::ConfirmUser);
        assert_eq!(sink.packets.pop().unwrap().1, PacketType::Feature);

        let placement = ServerPlacement {
            id: format_uuid(placement_id),
            file_name: "gold_farm".to_string(),
            display_name: "Gold Farm".to_string(),
            hash: format_uuid(expected_hash_uuid),
            owner: crate::modules::syncmatica::protocol::PlayerIdentity {
                uuid: format_uuid(builder),
                name: "Builder".to_string(),
            },
            last_modified_by: crate::modules::syncmatica::protocol::PlayerIdentity {
                uuid: format_uuid(builder),
                name: "Builder".to_string(),
            },
            litematic_version: Some(7),
            data_version: Some(4189),
            origin: crate::modules::syncmatica::protocol::BlockPosition {
                dimension: "minecraft:the_nether".to_string(),
                position: [0, 128, 0],
            },
            rotation: crate::modules::syncmatica::protocol::Rotation::None,
            mirror: crate::modules::syncmatica::protocol::Mirror::None,
            sub_region_data: Vec::new(),
            file_size_bytes: 0,
            created_at_ms: 0,
        };
        let mut mw = WireWriter::new();
        encode_metadata(&placement, &FeatureSet::server_supported(), &mut mw).unwrap();
        let meta_body = mw.into_bytes();

        // Unauthorized upload denied cleanly
        engine
            .handle_packet_with_sink(
                builder,
                "Builder",
                PacketType::RegisterMetadata,
                &meta_body,
                &cfg,
                CallerPermissions::default(),
                &mut sink,
            )
            .unwrap();
        assert!(!engine.incoming_uploads.contains_key(&placement_id));
        assert_eq!(sink.packets.pop().unwrap().1, PacketType::Message);

        let upload_perms = CallerPermissions {
            can_upload: true,
            ..CallerPermissions::default()
        };

        // Bad hash upload aborts and cleans temp state
        engine
            .handle_packet_with_sink(
                builder,
                "Builder",
                PacketType::RegisterMetadata,
                &meta_body,
                &cfg,
                upload_perms,
                &mut sink,
            )
            .unwrap();
        assert_eq!(sink.packets.pop().unwrap().1, PacketType::RequestDownload);

        let mut bad_sw = WireWriter::new();
        bad_sw.write_uuid(placement_id);
        bad_sw.write_i32_be(4);
        bad_sw.write_bytes(b"oops");
        engine
            .handle_packet_with_sink(
                builder,
                "Builder",
                PacketType::SendLitematic,
                &bad_sw.into_bytes(),
                &cfg,
                upload_perms,
                &mut sink,
            )
            .unwrap();
        assert_eq!(sink.packets.pop().unwrap().1, PacketType::ReceivedLitematic);

        let mut fw = WireWriter::new();
        fw.write_uuid(placement_id);
        let fin_body = fw.into_bytes();
        engine
            .handle_packet_with_sink(
                builder,
                "Builder",
                PacketType::FinishedLitematic,
                &fin_body,
                &cfg,
                upload_perms,
                &mut sink,
            )
            .unwrap();
        assert_eq!(engine.storage.len(), 0);
        assert!(!engine.uploading_hashes.contains(&placement.hash));
        assert_eq!(sink.packets.pop().unwrap().1, PacketType::Message);
        assert_eq!(sink.packets.pop().unwrap().1, PacketType::CancelLitematic);

        // Valid upload commits `.litematic` + `placements.json` and broadcasts RegisterMetadata
        engine
            .handle_packet_with_sink(
                builder,
                "Builder",
                PacketType::RegisterMetadata,
                &meta_body,
                &cfg,
                upload_perms,
                &mut sink,
            )
            .unwrap();
        sink.packets.clear();

        let mut sw = WireWriter::new();
        sw.write_uuid(placement_id);
        sw.write_i32_be(file_bytes.len() as i32);
        sw.write_bytes(file_bytes);
        engine
            .handle_packet_with_sink(
                builder,
                "Builder",
                PacketType::SendLitematic,
                &sw.into_bytes(),
                &cfg,
                upload_perms,
                &mut sink,
            )
            .unwrap();
        assert_eq!(sink.packets.pop().unwrap().1, PacketType::ReceivedLitematic);

        engine
            .handle_packet_with_sink(
                builder,
                "Builder",
                PacketType::FinishedLitematic,
                &fin_body,
                &cfg,
                upload_perms,
                &mut sink,
            )
            .unwrap();
        assert_eq!(sink.packets.pop().unwrap().1, PacketType::RegisterMetadata);
        assert_eq!(engine.storage.len(), 1);
        let stored_file =
            PlacementStorage::litematic_path(&sync_dir, &format_uuid(expected_hash_uuid)).unwrap();
        assert_eq!(fs::read(&stored_file).unwrap(), file_bytes);

        // Second player completes handshake then downloads the `.litematic` via RequestDownload + ReceivedLitematic
        engine.player_joined_with_sink(downloader, "Downloader".to_string(), &cfg, &mut sink);
        let mut dl_ver = WireWriter::new();
        dl_ver.write_utf("0.3.13", 32_767).unwrap();
        engine
            .handle_packet_with_sink(
                downloader,
                "Downloader",
                PacketType::RegisterVersion,
                &dl_ver.into_bytes(),
                &cfg,
                CallerPermissions::default(),
                &mut sink,
            )
            .unwrap();
        let mut dl_feat = WireWriter::new();
        dl_feat.write_utf("CORE\nFEATURE\nCORE_EX", 32_767).unwrap();
        engine
            .handle_packet_with_sink(
                downloader,
                "Downloader",
                PacketType::Feature,
                &dl_feat.into_bytes(),
                &cfg,
                CallerPermissions::default(),
                &mut sink,
            )
            .unwrap();
        sink.packets.clear();

        let mut dl_req = WireWriter::new();
        dl_req.write_uuid(placement_id);
        engine
            .handle_packet_with_sink(
                downloader,
                "Downloader",
                PacketType::RequestDownload,
                &dl_req.into_bytes(),
                &cfg,
                CallerPermissions::default(),
                &mut sink,
            )
            .unwrap();
        let (_, pkt_send, send_body) = sink.packets.pop().unwrap();
        assert_eq!(pkt_send, PacketType::SendLitematic);
        let mut dr = WireReader::new(&send_body);
        assert_eq!(dr.read_uuid().unwrap(), placement_id);
        let chunk_len = dr.read_i32_be().unwrap() as usize;
        assert_eq!(dr.read_bytes(chunk_len).unwrap(), file_bytes);

        engine
            .handle_packet_with_sink(
                downloader,
                "Downloader",
                PacketType::ReceivedLitematic,
                &fin_body,
                &cfg,
                CallerPermissions::default(),
                &mut sink,
            )
            .unwrap();
        assert_eq!(sink.packets.pop().unwrap().1, PacketType::FinishedLitematic);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn syncmatica_blocks_owner_spoofing_duplicate_id_and_cross_player_cancel() {
        let tmp = std::env::temp_dir().join(format!(
            "akai_syncmatica_sec_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp);
        let sync_dir = tmp.join("syncmatics");
        let placements_path = tmp.join("placements.json");

        let mut engine = ExchangeEngine::default();
        engine.on_server_started(sync_dir, placements_path).unwrap();
        let cfg = AkaiConfig::default();
        let mut sink = CaptureSink::default();

        let alice = 0xaaaa_0001u128;
        let mallory = 0xbbbb_0002u128;
        for (uid, name) in [(alice, "Alice"), (mallory, "Mallory")] {
            engine.player_joined_with_sink(uid, name.to_string(), &cfg, &mut sink);
            let mut vw = WireWriter::new();
            vw.write_utf("0.3.13", 32_767).unwrap();
            engine
                .handle_packet_with_sink(
                    uid,
                    name,
                    PacketType::RegisterVersion,
                    &vw.into_bytes(),
                    &cfg,
                    CallerPermissions::default(),
                    &mut sink,
                )
                .unwrap();
            let mut fw = WireWriter::new();
            fw.write_utf(&FeatureSet::server_supported().to_wire_string(), 32_767).unwrap();
            engine
                .handle_packet_with_sink(
                    uid,
                    name,
                    PacketType::Feature,
                    &fw.into_bytes(),
                    &cfg,
                    CallerPermissions::default(),
                    &mut sink,
                )
                .unwrap();
        }
        sink.packets.clear();

        let upload_perms = CallerPermissions {
            can_upload: true,
            ..CallerPermissions::default()
        };
        let pid = 0x9999_8888_7777_6666_5555_4444_3333_2222u128;
        let hash = 0x1234_5678_9abc_def0_1234_5678_9abc_def0u128;
        let spoofed = ServerPlacement {
            id: format_uuid(pid),
            file_name: "spoof".to_string(),
            display_name: "Spoof".to_string(),
            hash: format_uuid(hash),
            owner: super::super::protocol::PlayerIdentity {
                uuid: format_uuid(mallory),
                name: "Mallory".to_string(),
            },
            last_modified_by: super::super::protocol::PlayerIdentity {
                uuid: format_uuid(mallory),
                name: "Mallory".to_string(),
            },
            litematic_version: Some(7),
            data_version: Some(4189),
            origin: super::super::protocol::BlockPosition::default(),
            rotation: super::super::protocol::Rotation::None,
            mirror: super::super::protocol::Mirror::None,
            sub_region_data: Vec::new(),
            file_size_bytes: 0,
            created_at_ms: 0,
        };
        let mut mw = WireWriter::new();
        encode_metadata(&spoofed, &FeatureSet::server_supported(), &mut mw).unwrap();
        let meta_body = mw.into_bytes();

        // Alice registers with spoofed owner=Mallory -> server must overwrite owner to Alice.
        engine
            .handle_packet_with_sink(
                alice,
                "Alice",
                PacketType::RegisterMetadata,
                &meta_body,
                &cfg,
                upload_perms,
                &mut sink,
            )
            .unwrap();
        let upload = engine.incoming_uploads.get(&pid).expect("upload active");
        assert_eq!(upload.placement.owner.uuid, format_uuid(alice));
        assert_eq!(upload.placement.owner.name, "Alice");

        // Mallory trying to cancel Alice's in-flight upload must be ignored.
        let mut cw = WireWriter::new();
        cw.write_uuid(pid);
        engine
            .handle_packet_with_sink(
                mallory,
                "Mallory",
                PacketType::CancelLitematic,
                &cw.into_bytes(),
                &cfg,
                CallerPermissions::default(),
                &mut sink,
            )
            .unwrap();
        assert!(engine.incoming_uploads.contains_key(&pid));

        // Duplicate placement_id from Mallory must be rejected with CancelShare.
        sink.packets.clear();
        engine
            .handle_packet_with_sink(
                mallory,
                "Mallory",
                PacketType::RegisterMetadata,
                &meta_body,
                &cfg,
                upload_perms,
                &mut sink,
            )
            .unwrap();
        assert_eq!(sink.packets.pop().unwrap().1, PacketType::CancelShare);

        let _ = fs::remove_dir_all(&tmp);
    }
}
