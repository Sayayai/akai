package dev.akai.realms.protocol;

import java.net.DatagramPacket;
import java.net.DatagramSocket;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.net.SocketTimeoutException;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

public final class StunClient {
    private static final int MAGIC_COOKIE = 0x2112A442;
    private static final short BINDING_REQUEST = 0x0001;
    private static final short BINDING_RESPONSE = 0x0101;
    private static final short ATTR_MAPPED_ADDRESS = 0x0001;
    private static final short ATTR_XOR_MAPPED_ADDRESS = 0x0020;

    public static final List<String> DEFAULT_STUN_SERVERS = List.of(
            "stun.nextcloud.com:3478",
            "stun.sip.us:3478",
            "global.stun.twilio.com:3478"
    );

    private StunClient() {
    }

    public static List<String> discoverAddresses(DatagramSocket socket, List<String> stunServers) {
        List<String> found = new ArrayList<>();
        int prevTimeout;
        try {
            prevTimeout = socket.getSoTimeout();
            socket.setSoTimeout(700);
        } catch (Exception e) {
            prevTimeout = 0;
        }

        try {
            for (String server : stunServers) {
                int colon = server.lastIndexOf(':');
                if (colon <= 0) {
                    continue;
                }
                String host = server.substring(0, colon).trim();
                int port;
                try {
                    port = Integer.parseInt(server.substring(colon + 1).trim());
                } catch (NumberFormatException e) {
                    continue;
                }
                try {
                    InetSocketAddress target = new InetSocketAddress(host, port);
                    InetSocketAddress mapped = query(socket, target);
                    if (mapped != null) {
                        String addrStr = mapped.getAddress().getHostAddress() + ":" + mapped.getPort();
                        if (!found.contains(addrStr)) {
                            found.add(addrStr);
                        }
                    }
                } catch (Exception ignored) {
                }
            }
        } finally {
            try {
                socket.setSoTimeout(prevTimeout);
            } catch (Exception ignored) {
            }
        }

        InetAddress local = socket.getLocalAddress();
        String ip = (local == null || local.isAnyLocalAddress()) ? detectLocalIp() : local.getHostAddress();
        String localStr = ip + ":" + socket.getLocalPort();
        if (!found.contains(localStr)) {
            found.add(localStr);
        }
        return found;
    }

    private static String detectLocalIp() {
        try (DatagramSocket probe = new DatagramSocket()) {
            probe.connect(InetAddress.getByName("8.8.8.8"), 80);
            InetAddress addr = probe.getLocalAddress();
            if (addr != null && !addr.isAnyLocalAddress()) {
                return addr.getHostAddress();
            }
        } catch (Exception ignored) {
        }
        return "127.0.0.1";
    }

    private static InetSocketAddress query(DatagramSocket socket, InetSocketAddress target) throws Exception {
        byte[] txId = RealmCrypto.randomBytes(12);
        ByteBuffer req = ByteBuffer.allocate(20);
        req.putShort(BINDING_REQUEST);
        req.putShort((short) 0);
        req.putInt(MAGIC_COOKIE);
        req.put(txId);
        byte[] reqBytes = req.array();
        socket.send(new DatagramPacket(reqBytes, reqBytes.length, target));

        byte[] buf = new byte[512];
        for (int i = 0; i < 3; i++) {
            DatagramPacket pkt = new DatagramPacket(buf, buf.length);
            try {
                socket.receive(pkt);
            } catch (SocketTimeoutException e) {
                return null;
            }
            InetSocketAddress parsed = parseBindingResponse(buf, pkt.getLength(), txId);
            if (parsed != null) {
                return parsed;
            }
        }
        return null;
    }

    public static InetSocketAddress parseBindingResponse(byte[] data, int len, byte[] expectedTx) {
        if (len < 20) {
            return null;
        }
        ByteBuffer bb = ByteBuffer.wrap(data, 0, len);
        short msgType = bb.getShort();
        int msgLen = Short.toUnsignedInt(bb.getShort());
        int cookie = bb.getInt();
        if (msgType != BINDING_RESPONSE || cookie != MAGIC_COOKIE) {
            return null;
        }
        byte[] tx = new byte[12];
        bb.get(tx);
        if (!Arrays.equals(tx, expectedTx)) {
            return null;
        }

        int end = Math.min(len, 20 + msgLen);
        int off = 20;
        InetSocketAddress fallback = null;
        while (off + 4 <= end) {
            short attrType = bb.getShort(off);
            int attrLen = Short.toUnsignedInt(bb.getShort(off + 2));
            off += 4;
            if (off + attrLen > end) {
                break;
            }
            if (attrType == ATTR_XOR_MAPPED_ADDRESS) {
                InetSocketAddress addr = parseXorMapped(data, off, attrLen, expectedTx);
                if (addr != null) {
                    return addr;
                }
            } else if (attrType == ATTR_MAPPED_ADDRESS) {
                fallback = parseMapped(data, off, attrLen);
            }
            off += (attrLen + 3) & ~3;
        }
        return fallback;
    }

    private static InetSocketAddress parseXorMapped(byte[] data, int off, int len, byte[] txId) {
        if (len < 8) {
            return null;
        }
        int family = Byte.toUnsignedInt(data[off + 1]);
        int xport = Short.toUnsignedInt(ByteBuffer.wrap(data, off + 2, 2).getShort());
        int port = xport ^ (MAGIC_COOKIE >>> 16);
        byte[] cookie = ByteBuffer.allocate(4).putInt(MAGIC_COOKIE).array();
        try {
            if (family == 0x01 && len >= 8) {
                byte[] ip = new byte[4];
                for (int i = 0; i < 4; i++) {
                    ip[i] = (byte) (data[off + 4 + i] ^ cookie[i]);
                }
                return new InetSocketAddress(InetAddress.getByAddress(ip), port);
            }
            if (family == 0x02 && len >= 20) {
                byte[] ip = new byte[16];
                for (int i = 0; i < 4; i++) {
                    ip[i] = (byte) (data[off + 4 + i] ^ cookie[i]);
                }
                for (int i = 0; i < 12; i++) {
                    ip[4 + i] = (byte) (data[off + 8 + i] ^ txId[i]);
                }
                return new InetSocketAddress(InetAddress.getByAddress(ip), port);
            }
        } catch (Exception ignored) {
        }
        return null;
    }

    private static InetSocketAddress parseMapped(byte[] data, int off, int len) {
        if (len < 8) {
            return null;
        }
        int family = Byte.toUnsignedInt(data[off + 1]);
        int port = Short.toUnsignedInt(ByteBuffer.wrap(data, off + 2, 2).getShort());
        try {
            if (family == 0x01 && len >= 8) {
                return new InetSocketAddress(InetAddress.getByAddress(Arrays.copyOfRange(data, off + 4, off + 8)), port);
            }
            if (family == 0x02 && len >= 20) {
                return new InetSocketAddress(InetAddress.getByAddress(Arrays.copyOfRange(data, off + 4, off + 20)), port);
            }
        } catch (Exception ignored) {
        }
        return null;
    }
}
