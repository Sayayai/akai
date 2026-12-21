package dev.akai.realms.protocol;

import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;

public final class RealmFrame {
    public static final byte[] PUNCH_MAGIC = "AKRLMP01".getBytes(StandardCharsets.US_ASCII);
    public static final byte PUNCH_CLIENT = 0x01;
    public static final byte PUNCH_SERVER = 0x02;
    public static final byte PUNCH_ACK = 0x03;
    public static final int PUNCH_LEN = 25;

    public static final byte[] FRAME_MAGIC = "ARLT".getBytes(StandardCharsets.US_ASCII);
    public static final int HEADER_LEN = 20;
    public static final int TAG_LEN = 16;
    public static final int MAX_PAYLOAD_LEN = 1100;

    public static final byte CLIENT_HELLO = 0x01;
    public static final byte SERVER_HELLO = 0x02;
    public static final byte OPEN = 0x03;
    public static final byte DATA = 0x04;
    public static final byte ACK = 0x05;
    public static final byte CLOSE = 0x06;
    public static final byte PING = 0x07;
    public static final byte PONG = 0x08;
    public static final byte REJECT = 0x09;

    public static final byte FLAG_ENCRYPTED = 0x01;

    public final byte kind;
    public final byte flags;
    public final int streamId;
    public final int seq;
    public final int ack;
    public final byte[] payload;

    public RealmFrame(byte kind, byte flags, int streamId, int seq, int ack, byte[] payload) {
        this.kind = kind;
        this.flags = flags;
        this.streamId = streamId;
        this.seq = seq;
        this.ack = ack;
        this.payload = payload == null ? new byte[0] : payload;
    }

    public static byte[] encodePunch(byte kind, byte[] nonce, byte[] obfs) {
        byte[] pkt = new byte[PUNCH_LEN];
        System.arraycopy(PUNCH_MAGIC, 0, pkt, 0, 8);
        pkt[8] = kind;
        System.arraycopy(nonce, 0, pkt, 9, 16);
        for (int i = 0; i < PUNCH_LEN; i++) {
            pkt[i] ^= obfs[i % 32];
        }
        return pkt;
    }

    public static byte[] decodePunch(byte[] raw, int len, byte[] obfs) {
        if (len != PUNCH_LEN) {
            return null;
        }
        byte[] buf = new byte[PUNCH_LEN];
        for (int i = 0; i < PUNCH_LEN; i++) {
            buf[i] = (byte) (raw[i] ^ obfs[i % 32]);
        }
        for (int i = 0; i < 8; i++) {
            if (buf[i] != PUNCH_MAGIC[i]) {
                return null;
            }
        }
        return buf;
    }

    public static byte[] encodeHandshake(byte kind, byte[] payload) {
        byte[] body = payload == null ? new byte[0] : payload;
        ByteBuffer bb = ByteBuffer.allocate(HEADER_LEN + body.length);
        bb.put(FRAME_MAGIC);
        bb.put(kind);
        bb.put((byte) 0);
        bb.putInt(0);
        bb.putInt(0);
        bb.putInt(0);
        bb.putShort((short) body.length);
        bb.put(body);
        return bb.array();
    }

    public static RealmFrame decodeHandshake(byte[] raw, int len) {
        if (len < HEADER_LEN) {
            return null;
        }
        for (int i = 0; i < 4; i++) {
            if (raw[i] != FRAME_MAGIC[i]) {
                return null;
            }
        }
        byte kind = raw[4];
        byte flags = raw[5];
        if ((flags & FLAG_ENCRYPTED) != 0) {
            return null;
        }
        ByteBuffer bb = ByteBuffer.wrap(raw, 6, 14);
        int streamId = bb.getInt();
        int seq = bb.getInt();
        int ack = bb.getInt();
        int payloadLen = Short.toUnsignedInt(bb.getShort());
        if (len != HEADER_LEN + payloadLen) {
            return null;
        }
        byte[] payload = Arrays.copyOfRange(raw, HEADER_LEN, len);
        return new RealmFrame(kind, flags, streamId, seq, ack, payload);
    }

    public byte[] encodeEncrypted(byte[] key) {
        byte[] body = Arrays.copyOf(payload, payload.length);
        RealmCrypto.xorStream(key, streamId, seq, body);
        int dataEnd = HEADER_LEN + body.length;
        byte[] out = new byte[dataEnd + TAG_LEN];
        ByteBuffer bb = ByteBuffer.wrap(out);
        bb.put(FRAME_MAGIC);
        bb.put(kind);
        bb.put(FLAG_ENCRYPTED);
        bb.putInt(streamId);
        bb.putInt(seq);
        bb.putInt(ack);
        bb.putShort((short) body.length);
        bb.put(body);
        byte[] mac = RealmCrypto.hmacSha256(key, Arrays.copyOf(out, dataEnd));
        System.arraycopy(mac, 0, out, dataEnd, TAG_LEN);
        return out;
    }

    public static RealmFrame decodeEncrypted(byte[] raw, int len, byte[] key) {
        if (len < HEADER_LEN + TAG_LEN) {
            return null;
        }
        for (int i = 0; i < 4; i++) {
            if (raw[i] != FRAME_MAGIC[i]) {
                return null;
            }
        }
        byte kind = raw[4];
        byte flags = raw[5];
        if ((flags & FLAG_ENCRYPTED) == 0) {
            return null;
        }
        ByteBuffer bb = ByteBuffer.wrap(raw, 6, 14);
        int streamId = bb.getInt();
        int seq = bb.getInt();
        int ack = bb.getInt();
        int payloadLen = Short.toUnsignedInt(bb.getShort());
        int dataEnd = HEADER_LEN + payloadLen;
        if (len != dataEnd + TAG_LEN) {
            return null;
        }
        byte[] expected = RealmCrypto.hmacSha256(key, Arrays.copyOf(raw, dataEnd));
        byte[] expectedTag = Arrays.copyOf(expected, TAG_LEN);
        byte[] actualTag = Arrays.copyOfRange(raw, dataEnd, len);
        if (!RealmCrypto.constantTimeEq(expectedTag, actualTag)) {
            return null;
        }
        byte[] payload = Arrays.copyOfRange(raw, HEADER_LEN, dataEnd);
        RealmCrypto.xorStream(key, streamId, seq, payload);
        return new RealmFrame(kind, flags, streamId, seq, ack, payload);
    }
}
