package dev.akai.realms.net;

import dev.akai.realms.protocol.RealmCrypto;
import dev.akai.realms.protocol.RealmFrame;
import dev.akai.realms.protocol.RealmRendezvousClient;
import dev.akai.realms.protocol.RealmUri;
import dev.akai.realms.protocol.StunClient;

import java.io.Closeable;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.DatagramPacket;
import java.net.DatagramSocket;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.net.SocketTimeoutException;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Iterator;
import java.util.List;
import java.util.Map;
import java.util.TreeMap;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.function.Consumer;

public final class RealmTunnelClient implements Closeable {
    private static final int MAX_WINDOW = 64;
    private static final long RETRY_BASE_MS = 200;
    private static final long RETRY_MAX_MS = 2000;

    private final DatagramSocket udp;
    private final ServerSocket localServer;
    private final InetSocketAddress peerAddr;
    private final byte[] c2sKey;
    private final byte[] s2cKey;
    private final AtomicBoolean closed = new AtomicBoolean(false);
    private final AtomicInteger nextStreamId = new AtomicInteger(1);
    private final ConcurrentHashMap<Integer, StreamState> streams = new ConcurrentHashMap<>();

    private RealmTunnelClient(
            DatagramSocket udp,
            ServerSocket localServer,
            InetSocketAddress peerAddr,
            byte[] c2sKey,
            byte[] s2cKey
    ) {
        this.udp = udp;
        this.localServer = localServer;
        this.peerAddr = peerAddr;
        this.c2sKey = c2sKey;
        this.s2cKey = s2cKey;
    }

    public int localPort() {
        return localServer.getLocalPort();
    }

    public static RealmTunnelClient connect(String rawUri) throws Exception {
        return connect(RealmUri.parse(rawUri), StunClient.DEFAULT_STUN_SERVERS, s -> {});
    }

    public static RealmTunnelClient connect(String rawUri, Consumer<String> progress) throws Exception {
        return connect(RealmUri.parse(rawUri), StunClient.DEFAULT_STUN_SERVERS, progress);
    }

    public static RealmTunnelClient connect(RealmUri uri, List<String> stunServers) throws Exception {
        return connect(uri, stunServers, s -> {});
    }

    public static RealmTunnelClient connect(RealmUri uri, List<String> stunServers, Consumer<String> progress) throws Exception {
        String room = uri.room();
        if (room == null || room.length() < 6) {
            throw new IllegalArgumentException("Invalid room name: " + room);
        }
        byte[] fp = RealmCrypto.parseFingerprint(uri.fingerprint());
        if (fp == null) {
            throw new IllegalArgumentException("Fingerprint must be 64 hex characters");
        }
        Consumer<String> cb = progress != null ? progress : s -> {};

        DatagramSocket udp = new DatagramSocket(0);
        try {
            udp.setSoTimeout(60);
            cb.accept("akai_realms.status.stun");
            List<String> localAddrs = StunClient.discoverAddresses(udp, stunServers);
            byte[] nonce = RealmCrypto.randomBytes(16);
            byte[] obfs = RealmCrypto.randomBytes(32);
            String nonceHex = RealmCrypto.hexEncode(nonce);
            String obfsHex = RealmCrypto.hexEncode(obfs);

            cb.accept("akai_realms.status.rendezvous");
            List<String> serverAddrStrings = RealmRendezvousClient.connect(uri, room, localAddrs, nonceHex, obfsHex);
            List<InetSocketAddress> targets = parseSocketAddrs(serverAddrStrings);
            if (targets.isEmpty()) {
                throw new IllegalStateException("No valid server UDP addresses returned");
            }

            cb.accept("akai_realms.status.punching");
            InetSocketAddress peer = holePunch(udp, targets, nonce, obfs, 8000);
            cb.accept("akai_realms.status.handshake");
            byte[][] keys = performHandshake(udp, peer, fp, 6000);

            ServerSocket localServer = new ServerSocket(0, 16, InetAddress.getByName("127.0.0.1"));
            RealmTunnelClient client = new RealmTunnelClient(udp, localServer, peer, keys[0], keys[1]);
            client.startThreads();
            cb.accept("akai_realms.status.joining");
            return client;
        } catch (Exception e) {
            udp.close();
            throw e;
        }
    }

    private static List<InetSocketAddress> parseSocketAddrs(List<String> rawList) {
        List<InetSocketAddress> out = new ArrayList<>();
        for (String raw : rawList) {
            int colon = raw.lastIndexOf(':');
            if (colon <= 0) {
                continue;
            }
            String host = raw.substring(0, colon).trim();
            if (host.startsWith("[") && host.endsWith("]")) {
                host = host.substring(1, host.length() - 1);
            }
            try {
                int port = Integer.parseInt(raw.substring(colon + 1).trim());
                out.add(new InetSocketAddress(host, port));
            } catch (Exception ignored) {
            }
        }
        return out;
    }

    private static InetSocketAddress holePunch(
            DatagramSocket udp,
            List<InetSocketAddress> targets,
            byte[] nonce,
            byte[] obfs,
            long timeoutMs
    ) throws Exception {
        byte[] punchPkt = RealmFrame.encodePunch(RealmFrame.PUNCH_CLIENT, nonce, obfs);
        byte[] recvBuf = new byte[2048];
        long deadline = System.currentTimeMillis() + timeoutMs;
        long lastSend = 0;

        while (System.currentTimeMillis() < deadline) {
            long now = System.currentTimeMillis();
            if (now - lastSend >= 60) {
                lastSend = now;
                for (InetSocketAddress target : targets) {
                    udp.send(new DatagramPacket(punchPkt, punchPkt.length, target));
                }
            }
            DatagramPacket pkt = new DatagramPacket(recvBuf, recvBuf.length);
            try {
                udp.receive(pkt);
            } catch (SocketTimeoutException e) {
                continue;
            }
            byte[] decoded = RealmFrame.decodePunch(recvBuf, pkt.getLength(), obfs);
            if (decoded != null) {
                byte kind = decoded[8];
                byte[] pktNonce = Arrays.copyOfRange(decoded, 9, 25);
                if (Arrays.equals(pktNonce, nonce)) {
                    InetSocketAddress from = new InetSocketAddress(pkt.getAddress(), pkt.getPort());
                    byte[] ackPkt = RealmFrame.encodePunch(RealmFrame.PUNCH_ACK, nonce, obfs);
                    udp.send(new DatagramPacket(ackPkt, ackPkt.length, from));
                    if (kind == RealmFrame.PUNCH_SERVER || kind == RealmFrame.PUNCH_ACK) {
                        return from;
                    }
                }
            }
        }
        throw new IllegalStateException("UDP hole punch timed out after " + timeoutMs + "ms");
    }

    private static byte[][] performHandshake(
            DatagramSocket udp,
            InetSocketAddress peer,
            byte[] fingerprint,
            long timeoutMs
    ) throws Exception {
        byte[] clientNonce = RealmCrypto.randomBytes(32);
        byte[] cMac = RealmCrypto.clientHelloMac(fingerprint, clientNonce);
        byte[] helloPayload = new byte[64];
        System.arraycopy(clientNonce, 0, helloPayload, 0, 32);
        System.arraycopy(cMac, 0, helloPayload, 32, 32);
        byte[] helloBytes = RealmFrame.encodeHandshake(RealmFrame.CLIENT_HELLO, helloPayload);

        byte[] recvBuf = new byte[2048];
        long deadline = System.currentTimeMillis() + timeoutMs;
        long lastSend = 0;

        while (System.currentTimeMillis() < deadline) {
            long now = System.currentTimeMillis();
            if (now - lastSend >= 250) {
                lastSend = now;
                udp.send(new DatagramPacket(helloBytes, helloBytes.length, peer));
            }
            DatagramPacket pkt = new DatagramPacket(recvBuf, recvBuf.length);
            try {
                udp.receive(pkt);
            } catch (SocketTimeoutException e) {
                continue;
            }
            RealmFrame frame = RealmFrame.decodeHandshake(recvBuf, pkt.getLength());
            if (frame == null) {
                continue;
            }
            if (frame.kind == RealmFrame.REJECT) {
                String reason = new String(frame.payload, StandardCharsets.UTF_8);
                throw new SecurityException("Realm server rejected connection: " + reason);
            }
            if (frame.kind == RealmFrame.SERVER_HELLO && frame.payload.length == 64) {
                byte[] serverNonce = Arrays.copyOfRange(frame.payload, 0, 32);
                byte[] receivedMac = Arrays.copyOfRange(frame.payload, 32, 64);
                byte[] expectedMac = RealmCrypto.serverHelloMac(fingerprint, clientNonce, serverNonce);
                if (!RealmCrypto.constantTimeEq(expectedMac, receivedMac)) {
                    throw new SecurityException("Realm server fingerprint mismatch");
                }
                return RealmCrypto.deriveSessionKeys(fingerprint, clientNonce, serverNonce);
            }
        }
        throw new IllegalStateException("Realm handshake timed out");
    }

    private void startThreads() {
        Thread recvThread = new Thread(this::udpReceiveLoop, "akai-realms-udp-recv");
        recvThread.setDaemon(true);
        recvThread.start();

        Thread timerThread = new Thread(this::timerLoop, "akai-realms-timer");
        timerThread.setDaemon(true);
        timerThread.start();

        Thread acceptThread = new Thread(this::acceptLoop, "akai-realms-local-accept");
        acceptThread.setDaemon(true);
        acceptThread.start();
    }

    private void acceptLoop() {
        while (!closed.get()) {
            try {
                Socket tcp = localServer.accept();
                tcp.setTcpNoDelay(true);
                int streamId = nextStreamId.getAndIncrement();
                StreamState state = new StreamState(streamId, tcp);
                streams.put(streamId, state);

                sendReliable(state, RealmFrame.OPEN, new byte[0]);

                Thread reader = new Thread(() -> tcpReadLoop(state), "akai-realms-tcp-" + streamId);
                reader.setDaemon(true);
                reader.start();
            } catch (Exception e) {
                if (!closed.get()) {
                    break;
                }
            }
        }
    }

    private void tcpReadLoop(StreamState state) {
        byte[] buf = new byte[RealmFrame.MAX_PAYLOAD_LEN];
        try {
            InputStream in = state.tcp.getInputStream();
            while (!closed.get() && !state.closedLocal) {
                while (!closed.get() && !state.closedLocal && state.unackedCount() >= MAX_WINDOW) {
                    Thread.sleep(5);
                }
                int n = in.read(buf);
                if (n < 0) {
                    break;
                }
                if (n > 0) {
                    sendReliable(state, RealmFrame.DATA, Arrays.copyOf(buf, n));
                }
            }
        } catch (Exception ignored) {
        } finally {
            if (!state.closedLocal) {
                state.closedLocal = true;
                try {
                    sendReliable(state, RealmFrame.CLOSE, new byte[0]);
                } catch (Exception ignored) {
                }
            }
        }
    }

    private void sendReliable(StreamState state, byte kind, byte[] payload) throws Exception {
        byte[] encoded;
        synchronized (state) {
            int seq = state.nextSendSeq++;
            RealmFrame frame = new RealmFrame(kind, RealmFrame.FLAG_ENCRYPTED, state.streamId, seq, 0, payload);
            encoded = frame.encodeEncrypted(c2sKey);
            state.unacked.put(seq, new PendingPacket(encoded, System.currentTimeMillis()));
        }
        sendRaw(encoded);
    }

    private void sendAck(int streamId, int ackSeq) {
        try {
            RealmFrame ack = new RealmFrame(RealmFrame.ACK, RealmFrame.FLAG_ENCRYPTED, streamId, 0, ackSeq, new byte[0]);
            sendRaw(ack.encodeEncrypted(c2sKey));
        } catch (Exception ignored) {
        }
    }

    private void sendRaw(byte[] bytes) throws Exception {
        synchronized (udp) {
            udp.send(new DatagramPacket(bytes, bytes.length, peerAddr));
        }
    }

    private void udpReceiveLoop() {
        byte[] buf = new byte[2048];
        while (!closed.get()) {
            try {
                DatagramPacket pkt = new DatagramPacket(buf, buf.length);
                udp.receive(pkt);
                RealmFrame frame = RealmFrame.decodeEncrypted(buf, pkt.getLength(), s2cKey);
                if (frame == null) {
                    continue;
                }
                handleFrame(frame);
            } catch (SocketTimeoutException ignored) {
            } catch (Exception e) {
                if (closed.get()) {
                    break;
                }
            }
        }
    }

    private void handleFrame(RealmFrame frame) {
        if (frame.kind == RealmFrame.PONG || frame.kind == RealmFrame.PING) {
            if (frame.kind == RealmFrame.PING) {
                try {
                    RealmFrame pong = new RealmFrame(RealmFrame.PONG, RealmFrame.FLAG_ENCRYPTED, 0, 0, 0, frame.payload);
                    sendRaw(pong.encodeEncrypted(c2sKey));
                } catch (Exception ignored) {
                }
            }
            return;
        }

        StreamState state = streams.get(frame.streamId);
        if (state == null) {
            return;
        }

        if (frame.kind == RealmFrame.ACK) {
            synchronized (state) {
                state.unacked.headMap(frame.ack, true).clear();
            }
            return;
        }

        int ackToSend;
        boolean remove = false;
        synchronized (state) {
            if (frame.seq >= state.nextRecvSeq && frame.seq < state.nextRecvSeq + 128) {
                state.oooBuffer.putIfAbsent(frame.seq, frame);
                while (state.oooBuffer.containsKey(state.nextRecvSeq)) {
                    RealmFrame next = state.oooBuffer.remove(state.nextRecvSeq);
                    state.nextRecvSeq++;
                    if (next.kind == RealmFrame.CLOSE) {
                        state.closedRemote = true;
                        try {
                            state.tcp.shutdownOutput();
                        } catch (Exception ignored) {
                        }
                        remove = true;
                    } else if (next.payload.length > 0) {
                        try {
                            OutputStream out = state.tcp.getOutputStream();
                            out.write(next.payload);
                            out.flush();
                        } catch (Exception e) {
                            state.closedLocal = true;
                            remove = true;
                        }
                    }
                }
            }
            ackToSend = state.nextRecvSeq - 1;
        }
        sendAck(frame.streamId, ackToSend);
        if (remove) {
            try {
                state.tcp.close();
            } catch (Exception ignored) {
            }
            streams.remove(frame.streamId);
        }
    }

    private void timerLoop() {
        long lastPing = System.currentTimeMillis();
        while (!closed.get()) {
            try {
                Thread.sleep(50);
                long now = System.currentTimeMillis();
                for (StreamState state : streams.values()) {
                    List<byte[]> resend = new ArrayList<>();
                    synchronized (state) {
                        for (PendingPacket pending : state.unacked.values()) {
                            long rto = Math.min(RETRY_MAX_MS, RETRY_BASE_MS << Math.min(4, pending.retries));
                            if (now - pending.lastSent >= rto) {
                                pending.lastSent = now;
                                pending.retries++;
                                resend.add(pending.bytes);
                            }
                        }
                    }
                    for (byte[] pkt : resend) {
                        sendRaw(pkt);
                    }
                }
                if (now - lastPing >= 10_000) {
                    lastPing = now;
                    RealmFrame ping = new RealmFrame(RealmFrame.PING, RealmFrame.FLAG_ENCRYPTED, 0, 0, 0, new byte[0]);
                    sendRaw(ping.encodeEncrypted(c2sKey));
                }
            } catch (Exception e) {
                if (closed.get()) {
                    break;
                }
            }
        }
    }

    @Override
    public void close() {
        if (!closed.compareAndSet(false, true)) {
            return;
        }
        for (Iterator<Map.Entry<Integer, StreamState>> it = streams.entrySet().iterator(); it.hasNext(); ) {
            StreamState s = it.next().getValue();
            try {
                s.tcp.close();
            } catch (Exception ignored) {
            }
            it.remove();
        }
        try {
            localServer.close();
        } catch (Exception ignored) {
        }
        udp.close();
    }

    private static final class PendingPacket {
        final byte[] bytes;
        long lastSent;
        int retries;

        PendingPacket(byte[] bytes, long lastSent) {
            this.bytes = bytes;
            this.lastSent = lastSent;
        }
    }

    private static final class StreamState {
        final int streamId;
        final Socket tcp;
        int nextSendSeq = 1;
        int nextRecvSeq = 1;
        final TreeMap<Integer, PendingPacket> unacked = new TreeMap<>();
        final TreeMap<Integer, RealmFrame> oooBuffer = new TreeMap<>();
        volatile boolean closedLocal = false;
        volatile boolean closedRemote = false;

        StreamState(int streamId, Socket tcp) {
            this.streamId = streamId;
            this.tcp = tcp;
        }

        int unackedCount() {
            synchronized (this) {
                return unacked.size();
            }
        }
    }
}
