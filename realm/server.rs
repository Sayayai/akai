use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::config::RealmConfig;

use super::crypto::{
    constant_time_eq, derive_session_keys, fill_random_bytes, hex_decode, parse_fingerprint,
};
use super::protocol::{
    FLAG_ENCRYPTED, FRAME_ACK, FRAME_CLIENT_HELLO, FRAME_CLOSE, FRAME_DATA, FRAME_OPEN,
    FRAME_PING, FRAME_PONG, FRAME_REJECT, FRAME_SERVER_HELLO, Frame, MAX_PAYLOAD_LEN, PUNCH_ACK,
    PUNCH_CLIENT, PUNCH_SERVER, client_hello_mac, decode_punch, encode_punch, server_hello_mac,
};
use super::rendezvous::{
    PunchEvent, RealmUri, SseEvent, deregister, heartbeat, listen_events, post_connect_addresses,
    register,
};
use super::stun;

const RETRY_BASE_MS: u64 = 200;
const RETRY_MAX_MS: u64 = 2000;
const MAX_WINDOW: usize = 64;
const SESSION_IDLE_TIMEOUT: Duration = Duration::from_secs(60);

struct PendingPacket {
    encoded: Vec<u8>,
    last_sent: Instant,
    retries: u32,
}

struct StreamState {
    next_send_seq: u32,
    next_recv_seq: u32,
    unacked: BTreeMap<u32, PendingPacket>,
    ooo_buffer: BTreeMap<u32, Frame>,
    tcp_writer: TcpStream,
    closed_local: bool,
    closed_remote: bool,
}

struct PendingPunch {
    targets: Vec<SocketAddr>,
    nonce: [u8; 16],
    obfs: [u8; 32],
    last_sent: Instant,
    started: Instant,
    done: bool,
}

struct ActiveSession {
    c2s_key: [u8; 32],
    s2c_key: [u8; 32],
    streams: HashMap<u32, StreamState>,
    last_active: Instant,
}

struct OutboundFrame {
    peer: SocketAddr,
    bytes: Vec<u8>,
}

struct SharedState {
    punches: Vec<PendingPunch>,
    sessions: HashMap<SocketAddr, ActiveSession>,
    outbox: Vec<OutboundFrame>,
}

pub struct RealmServer {
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
    share_url: String,
}

impl RealmServer {
    pub fn start(cfg: RealmConfig) -> Result<Self, String> {
        let uri = RealmUri::parse(&cfg.rendezvous_url)?;
        let room = cfg.room.trim().to_string();
        if room.len() < 6 {
            return Err(format!("realm room name too short: '{room}'"));
        }
        let fingerprint = parse_fingerprint(&cfg.fingerprint)
            .ok_or_else(|| "realm fingerprint must be 64 hex characters".to_string())?;
        let share_url = uri.share_url(&room, &cfg.fingerprint);

        let bind_addr = format!("0.0.0.0:{}", cfg.local_udp_port);
        let socket = UdpSocket::bind(&bind_addr)
            .map_err(|e| format!("failed to bind realm UDP socket {bind_addr}: {e}"))?;
        socket
            .set_read_timeout(Some(Duration::from_millis(50)))
            .map_err(|e| format!("failed to configure realm UDP socket timeout: {e}"))?;
        let local_port = socket.local_addr().map(|a| a.port()).unwrap_or(0);

        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = Arc::clone(&stop);
        let target_addr = cfg.target_addr.clone();
        let stun_servers = cfg.stun_servers.clone();
        let hb_secs = cfg.heartbeat_seconds.max(5);
        let share_for_log = share_url.clone();

        let handle = thread::Builder::new()
            .name("akai-realm-server".to_string())
            .spawn(move || {
                log::info!(
                    "[akai/realm] starting server on UDP :{local_port}, target={target_addr}, share={share_for_log}"
                );
                run_server_loop(
                    socket,
                    uri,
                    room,
                    fingerprint,
                    target_addr,
                    stun_servers,
                    hb_secs,
                    stop_thread,
                );
                log::info!("[akai/realm] stopped");
            })
            .map_err(|e| format!("failed to spawn realm thread: {e}"))?;

        Ok(Self {
            stop,
            handle: Some(handle),
            share_url,
        })
    }

    pub fn share_url(&self) -> &str {
        &self.share_url
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for RealmServer {
    fn drop(&mut self) {
        self.stop();
    }
}

#[allow(clippy::too_many_arguments)]
fn run_server_loop(
    socket: UdpSocket,
    uri: RealmUri,
    room: String,
    fingerprint: [u8; 32],
    target_addr: String,
    stun_servers: Vec<String>,
    hb_secs: u64,
    stop: Arc<AtomicBool>,
) {
    let shared = Arc::new(Mutex::new(SharedState {
        punches: Vec::new(),
        sessions: HashMap::new(),
        outbox: Vec::new(),
    }));

    let socket_sig = match socket.try_clone() {
        Ok(s) => s,
        Err(e) => {
            log::error!("[akai/realm] clone UDP socket failed: {e}");
            return;
        }
    };
    let shared_sig = Arc::clone(&shared);
    let stop_sig = Arc::clone(&stop);
    let uri_sig = uri.clone();
    let room_sig = room.clone();
    let stun_sig = stun_servers.clone();

    let sig_handle = thread::Builder::new()
        .name("akai-realm-signal".to_string())
        .spawn(move || {
            run_signaling_loop(
                socket_sig, uri_sig, room_sig, stun_sig, hb_secs, shared_sig, stop_sig,
            );
        })
        .ok();

    let mut recv_buf = [0u8; 2048];
    let mut last_tick = Instant::now();

    while !stop.load(Ordering::Relaxed) {
        match socket.recv_from(&mut recv_buf) {
            Ok((n, peer)) => {
                handle_udp_packet(
                    &socket,
                    &recv_buf[..n],
                    peer,
                    &fingerprint,
                    &target_addr,
                    &shared,
                    &stop,
                );
            }
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(e) => {
                if !stop.load(Ordering::Relaxed) {
                    log::warn!("[akai/realm] UDP recv error: {e}");
                }
            }
        }

        flush_outbox(&socket, &shared);

        if last_tick.elapsed() >= Duration::from_millis(50) {
            last_tick = Instant::now();
            tick_punches_and_retransmits(&socket, &shared);
        }
    }

    if let Some(h) = sig_handle {
        let _ = h.join();
    }
}

fn run_signaling_loop(
    socket: UdpSocket,
    uri: RealmUri,
    room: String,
    stun_servers: Vec<String>,
    hb_secs: u64,
    shared: Arc<Mutex<SharedState>>,
    stop: Arc<AtomicBool>,
) {
    while !stop.load(Ordering::Relaxed) {
        let addresses = stun::discover_addresses(&socket, &stun_servers);
        log::info!(
            "[akai/realm] registering room '{room}' at {} with {:?}",
            uri.http_base(),
            addresses
        );

        let reg = match register(&uri, &room, &addresses) {
            Ok(r) => r,
            Err(e) => {
                log::warn!("[akai/realm] register error: {e}; retrying in 5s");
                sleep_interruptible(Duration::from_secs(5), &stop);
                continue;
            }
        };

        let session_id = reg.session_id;
        let ttl_hb = (reg.ttl / 2).max(5).min(hb_secs);
        log::info!(
            "[akai/realm] registered room '{room}' (ttl={}s, hb={}s)",
            reg.ttl,
            ttl_hb
        );

        let hb_stop = Arc::new(AtomicBool::new(false));
        let hb_stop_thread = Arc::clone(&hb_stop);
        let global_stop_hb = Arc::clone(&stop);
        let uri_hb = uri.clone();
        let room_hb = room.clone();
        let sid_hb = session_id.clone();
        let socket_hb = socket.try_clone().ok();
        let stun_hb = stun_servers.clone();

        let hb_handle = thread::Builder::new()
            .name("akai-realm-heartbeat".to_string())
            .spawn(move || {
                let mut last = Instant::now();
                while !hb_stop_thread.load(Ordering::Relaxed)
                    && !global_stop_hb.load(Ordering::Relaxed)
                {
                    if last.elapsed() >= Duration::from_secs(ttl_hb) {
                        last = Instant::now();
                        let cur_addrs = socket_hb
                            .as_ref()
                            .map(|s| stun::discover_addresses(s, &stun_hb))
                            .unwrap_or_default();
                        if let Err(e) = heartbeat(&uri_hb, &room_hb, &sid_hb, &cur_addrs) {
                            log::warn!("[akai/realm] heartbeat failed: {e}");
                            break;
                        }
                    }
                    thread::sleep(Duration::from_millis(250));
                }
            })
            .ok();

        let sse_res = listen_events(&uri, &room, &session_id, &stop, |event| match event {
            SseEvent::Punch(punch) => {
                handle_punch_event(
                    &socket,
                    &uri,
                    &room,
                    &session_id,
                    &stun_servers,
                    punch,
                    &shared,
                );
            }
            SseEvent::HeartbeatAck => {}
        });

        hb_stop.store(true, Ordering::SeqCst);
        if let Some(h) = hb_handle {
            let _ = h.join();
        }
        deregister(&uri, &room, &session_id);

        if stop.load(Ordering::Relaxed) {
            break;
        }
        if let Err(e) = sse_res {
            log::warn!("[akai/realm] SSE disconnected: {e}; re-registering in 3s");
        }
        sleep_interruptible(Duration::from_secs(3), &stop);
    }
}

fn handle_punch_event(
    socket: &UdpSocket,
    uri: &RealmUri,
    room: &str,
    session_id: &str,
    stun_servers: &[String],
    punch: PunchEvent,
    shared: &Arc<Mutex<SharedState>>,
) {
    let Some(nonce_vec) = hex_decode(&punch.nonce) else {
        return;
    };
    let Some(obfs_vec) = hex_decode(&punch.obfs) else {
        return;
    };
    if nonce_vec.len() != 16 || obfs_vec.len() != 32 {
        return;
    }
    let mut nonce = [0u8; 16];
    let mut obfs = [0u8; 32];
    nonce.copy_from_slice(&nonce_vec);
    obfs.copy_from_slice(&obfs_vec);

    let targets: Vec<SocketAddr> = punch
        .addresses
        .iter()
        .filter_map(|a| a.to_socket_addrs().ok().and_then(|mut it| it.next()))
        .collect();

    let fresh_addrs = stun::discover_addresses(socket, stun_servers);
    if let Err(e) = post_connect_addresses(uri, room, session_id, &punch.nonce, &fresh_addrs) {
        log::warn!("[akai/realm] failed to post fresh addresses: {e}");
    }

    let pkt = encode_punch(PUNCH_SERVER, &nonce, &obfs);
    for target in &targets {
        let _ = socket.send_to(&pkt, target);
    }

    let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
    st.punches.push(PendingPunch {
        targets,
        nonce,
        obfs,
        last_sent: Instant::now(),
        started: Instant::now(),
        done: false,
    });
}

fn handle_udp_packet(
    socket: &UdpSocket,
    raw: &[u8],
    peer: SocketAddr,
    fingerprint: &[u8; 32],
    target_addr: &str,
    shared: &Arc<Mutex<SharedState>>,
    stop: &Arc<AtomicBool>,
) {
    {
        let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
        for p in &mut st.punches {
            if let Some((kind, nonce)) = decode_punch(raw, &p.obfs) {
                if nonce == p.nonce {
                    if kind == PUNCH_CLIENT {
                        let ack = encode_punch(PUNCH_ACK, &p.nonce, &p.obfs);
                        let _ = socket.send_to(&ack, peer);
                        p.done = true;
                        return;
                    } else if kind == PUNCH_ACK {
                        p.done = true;
                        return;
                    }
                }
            }
        }
    }

    if let Some(hs) = Frame::decode_handshake(raw) {
        if hs.kind == FRAME_CLIENT_HELLO && hs.payload.len() == 64 {
            let mut client_nonce = [0u8; 32];
            client_nonce.copy_from_slice(&hs.payload[0..32]);
            let expected = client_hello_mac(fingerprint, &client_nonce);
            if !constant_time_eq(&expected, &hs.payload[32..64]) {
                log::warn!("[akai/realm] rejected client {peer}: invalid fingerprint");
                let rej = Frame::encode_handshake(FRAME_REJECT, b"invalid_fingerprint");
                let _ = socket.send_to(&rej, peer);
                return;
            }
            let mut server_nonce = [0u8; 32];
            fill_random_bytes(&mut server_nonce);
            let s_mac = server_hello_mac(fingerprint, &client_nonce, &server_nonce);
            let mut reply_payload = Vec::with_capacity(64);
            reply_payload.extend_from_slice(&server_nonce);
            reply_payload.extend_from_slice(&s_mac);
            let reply = Frame::encode_handshake(FRAME_SERVER_HELLO, &reply_payload);
            let _ = socket.send_to(&reply, peer);

            let (c2s_key, s2c_key) = derive_session_keys(fingerprint, &client_nonce, &server_nonce);
            let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
            st.sessions.insert(
                peer,
                ActiveSession {
                    c2s_key,
                    s2c_key,
                    streams: HashMap::new(),
                    last_active: Instant::now(),
                },
            );
            log::info!("[akai/realm] established authenticated tunnel with {peer}");
        }
        return;
    }

    let frame_and_key = {
        let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
        let Some(sess) = st.sessions.get_mut(&peer) else {
            return;
        };
        let Some(frame) = Frame::decode_encrypted(raw, &sess.c2s_key) else {
            return;
        };
        sess.last_active = Instant::now();
        Some((frame, sess.s2c_key))
    };

    let Some((frame, s2c_key)) = frame_and_key else {
        return;
    };

    match frame.kind {
        FRAME_PING => {
            let pong = Frame {
                kind: FRAME_PONG,
                flags: FLAG_ENCRYPTED,
                stream_id: 0,
                seq: 0,
                ack: 0,
                payload: frame.payload,
            };
            let _ = socket.send_to(&pong.encode_encrypted(&s2c_key), peer);
        }
        FRAME_ACK => {
            let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(sess) = st.sessions.get_mut(&peer) {
                if let Some(stream) = sess.streams.get_mut(&frame.stream_id) {
                    let acked = frame.ack;
                    stream.unacked.retain(|&seq, _| seq > acked);
                }
            }
        }
        FRAME_OPEN => {
            handle_stream_open(socket, peer, frame.stream_id, frame.seq, s2c_key, target_addr, shared, stop);
        }
        FRAME_DATA => {
            handle_stream_data(socket, peer, frame, s2c_key, shared);
        }
        FRAME_CLOSE => {
            handle_stream_close(socket, peer, frame, s2c_key, shared);
        }
        _ => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_stream_open(
    socket: &UdpSocket,
    peer: SocketAddr,
    stream_id: u32,
    seq: u32,
    s2c_key: [u8; 32],
    target_addr: &str,
    shared: &Arc<Mutex<SharedState>>,
    stop: &Arc<AtomicBool>,
) {
    let already = {
        let st = shared.lock().unwrap_or_else(|e| e.into_inner());
        st.sessions
            .get(&peer)
            .is_some_and(|s| s.streams.contains_key(&stream_id))
    };
    if already {
        send_ack(socket, peer, stream_id, seq, &s2c_key);
        return;
    }

    let tcp = match TcpStream::connect(target_addr) {
        Ok(s) => s,
        Err(e) => {
            log::warn!("[akai/realm] failed to connect target TCP {target_addr}: {e}");
            let close = Frame {
                kind: FRAME_CLOSE,
                flags: FLAG_ENCRYPTED,
                stream_id,
                seq: 1,
                ack: 0,
                payload: Vec::new(),
            };
            let _ = socket.send_to(&close.encode_encrypted(&s2c_key), peer);
            return;
        }
    };
    let _ = tcp.set_nodelay(true);
    let _ = tcp.set_read_timeout(Some(Duration::from_millis(100)));
    let Ok(mut tcp_reader) = tcp.try_clone() else {
        return;
    };

    {
        let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
        let Some(sess) = st.sessions.get_mut(&peer) else {
            return;
        };
        sess.streams.insert(
            stream_id,
            StreamState {
                next_send_seq: 1,
                next_recv_seq: seq.wrapping_add(1),
                unacked: BTreeMap::new(),
                ooo_buffer: BTreeMap::new(),
                tcp_writer: tcp,
                closed_local: false,
                closed_remote: false,
            },
        );
    }

    send_ack(socket, peer, stream_id, seq, &s2c_key);

    let shared_reader = Arc::clone(shared);
    let stop_reader = Arc::clone(stop);
    let _ = thread::Builder::new()
        .name(format!("akai-realm-tcp-{stream_id}"))
        .spawn(move || {
            let mut buf = [0u8; MAX_PAYLOAD_LEN];
            while !stop_reader.load(Ordering::Relaxed) {
                let win_full = {
                    let st = shared_reader.lock().unwrap_or_else(|e| e.into_inner());
                    match st.sessions.get(&peer).and_then(|s| s.streams.get(&stream_id)) {
                        Some(stream) => stream.unacked.len() >= MAX_WINDOW || stream.closed_local,
                        None => return,
                    }
                };
                if win_full {
                    thread::sleep(Duration::from_millis(5));
                    continue;
                }

                match tcp_reader.read(&mut buf) {
                    Ok(0) => {
                        enqueue_stream_frame(
                            &shared_reader,
                            peer,
                            stream_id,
                            FRAME_CLOSE,
                            Vec::new(),
                        );
                        break;
                    }
                    Ok(n) => {
                        enqueue_stream_frame(
                            &shared_reader,
                            peer,
                            stream_id,
                            FRAME_DATA,
                            buf[..n].to_vec(),
                        );
                    }
                    Err(e)
                        if matches!(
                            e.kind(),
                            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                        ) => {}
                    Err(_) => {
                        enqueue_stream_frame(
                            &shared_reader,
                            peer,
                            stream_id,
                            FRAME_CLOSE,
                            Vec::new(),
                        );
                        break;
                    }
                }
            }
        });
}

fn enqueue_stream_frame(
    shared: &Arc<Mutex<SharedState>>,
    peer: SocketAddr,
    stream_id: u32,
    kind: u8,
    payload: Vec<u8>,
) {
    let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
    let Some(sess) = st.sessions.get_mut(&peer) else {
        return;
    };
    let s2c_key = sess.s2c_key;
    let Some(stream) = sess.streams.get_mut(&stream_id) else {
        return;
    };
    let seq = stream.next_send_seq;
    stream.next_send_seq = stream.next_send_seq.wrapping_add(1);
    let frame = Frame {
        kind,
        flags: FLAG_ENCRYPTED,
        stream_id,
        seq,
        ack: 0,
        payload,
    };
    let encoded = frame.encode_encrypted(&s2c_key);
    if kind == FRAME_CLOSE {
        stream.closed_local = true;
    }
    stream.unacked.insert(
        seq,
        PendingPacket {
            encoded: encoded.clone(),
            last_sent: Instant::now(),
            retries: 0,
        },
    );
    st.outbox.push(OutboundFrame {
        peer,
        bytes: encoded,
    });
}

fn handle_stream_data(
    socket: &UdpSocket,
    peer: SocketAddr,
    frame: Frame,
    s2c_key: [u8; 32],
    shared: &Arc<Mutex<SharedState>>,
) {
    let stream_id = frame.stream_id;
    let to_ack;
    let mut close_stream = false;
    {
        let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
        let Some(sess) = st.sessions.get_mut(&peer) else {
            return;
        };
        let Some(stream) = sess.streams.get_mut(&stream_id) else {
            return;
        };
        if frame.seq >= stream.next_recv_seq && frame.seq < stream.next_recv_seq.saturating_add(128)
        {
            stream.ooo_buffer.entry(frame.seq).or_insert(frame);
            while let Some(next_frame) = stream.ooo_buffer.remove(&stream.next_recv_seq) {
                stream.next_recv_seq = stream.next_recv_seq.wrapping_add(1);
                if next_frame.kind == FRAME_CLOSE {
                    stream.closed_remote = true;
                    let _ = stream.tcp_writer.shutdown(std::net::Shutdown::Write);
                    close_stream = true;
                } else if !next_frame.payload.is_empty() {
                    if stream.tcp_writer.write_all(&next_frame.payload).is_err() {
                        stream.closed_local = true;
                        close_stream = true;
                    }
                }
            }
        }
        to_ack = Some(stream.next_recv_seq.saturating_sub(1));
        if close_stream && stream.closed_remote && stream.unacked.is_empty() {
            sess.streams.remove(&stream_id);
        }
    }
    if let Some(ack_seq) = to_ack {
        send_ack(socket, peer, stream_id, ack_seq, &s2c_key);
    }
}

fn handle_stream_close(
    socket: &UdpSocket,
    peer: SocketAddr,
    frame: Frame,
    s2c_key: [u8; 32],
    shared: &Arc<Mutex<SharedState>>,
) {
    let stream_id = frame.stream_id;
    let mut ack_seq = frame.seq;
    {
        let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(sess) = st.sessions.get_mut(&peer) {
            if let Some(stream) = sess.streams.get_mut(&stream_id) {
                if frame.seq >= stream.next_recv_seq {
                    stream.ooo_buffer.entry(frame.seq).or_insert(frame);
                    while let Some(next_frame) = stream.ooo_buffer.remove(&stream.next_recv_seq) {
                        stream.next_recv_seq = stream.next_recv_seq.wrapping_add(1);
                        if next_frame.kind == FRAME_CLOSE {
                            stream.closed_remote = true;
                            let _ = stream.tcp_writer.shutdown(std::net::Shutdown::Both);
                        } else if !next_frame.payload.is_empty() {
                            let _ = stream.tcp_writer.write_all(&next_frame.payload);
                        }
                    }
                }
                ack_seq = stream.next_recv_seq.saturating_sub(1);
                if stream.closed_remote {
                    sess.streams.remove(&stream_id);
                }
            }
        }
    }
    send_ack(socket, peer, stream_id, ack_seq, &s2c_key);
}

fn send_ack(socket: &UdpSocket, peer: SocketAddr, stream_id: u32, ack: u32, s2c_key: &[u8; 32]) {
    let frame = Frame {
        kind: FRAME_ACK,
        flags: FLAG_ENCRYPTED,
        stream_id,
        seq: 0,
        ack,
        payload: Vec::new(),
    };
    let _ = socket.send_to(&frame.encode_encrypted(s2c_key), peer);
}

fn flush_outbox(socket: &UdpSocket, shared: &Arc<Mutex<SharedState>>) {
    let batch = {
        let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut st.outbox)
    };
    for msg in batch {
        let _ = socket.send_to(&msg.bytes, msg.peer);
    }
}

fn tick_punches_and_retransmits(socket: &UdpSocket, shared: &Arc<Mutex<SharedState>>) {
    let now = Instant::now();
    let mut to_send: Vec<(SocketAddr, Vec<u8>)> = Vec::new();
    {
        let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
        st.punches.retain_mut(|p| {
            if p.done || p.started.elapsed() > Duration::from_secs(12) {
                return false;
            }
            if now.duration_since(p.last_sent) >= Duration::from_millis(60) {
                p.last_sent = now;
                let pkt = encode_punch(PUNCH_SERVER, &p.nonce, &p.obfs);
                for target in &p.targets {
                    to_send.push((*target, pkt.to_vec()));
                }
            }
            true
        });

        st.sessions.retain(|peer, sess| {
            if sess.last_active.elapsed() > SESSION_IDLE_TIMEOUT {
                log::info!("[akai/realm] session timed out: {peer}");
                return false;
            }
            for stream in sess.streams.values_mut() {
                for pending in stream.unacked.values_mut() {
                    let rto_ms = (RETRY_BASE_MS << pending.retries.min(4)).min(RETRY_MAX_MS);
                    if now.duration_since(pending.last_sent) >= Duration::from_millis(rto_ms) {
                        pending.last_sent = now;
                        pending.retries = pending.retries.saturating_add(1);
                        to_send.push((*peer, pending.encoded.clone()));
                    }
                }
            }
            sess.streams.retain(|_, stream| {
                if stream.closed_local && stream.closed_remote && stream.unacked.is_empty() {
                    return false;
                }
                true
            });
            true
        });
    }

    for (addr, bytes) in to_send {
        let _ = socket.send_to(&bytes, addr);
    }
}

fn sleep_interruptible(duration: Duration, stop: &AtomicBool) {
    let start = Instant::now();
    while start.elapsed() < duration && !stop.load(Ordering::Relaxed) {
        thread::sleep(Duration::from_millis(100));
    }
}
