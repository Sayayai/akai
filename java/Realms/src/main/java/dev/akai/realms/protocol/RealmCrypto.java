package dev.akai.realms.protocol;

import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.security.GeneralSecurityException;
import java.security.MessageDigest;
import java.security.SecureRandom;
import java.util.HexFormat;
import javax.crypto.Mac;
import javax.crypto.spec.SecretKeySpec;

public final class RealmCrypto {
    private static final SecureRandom RNG = new SecureRandom();
    private static final HexFormat HEX = HexFormat.of();

    private RealmCrypto() {
    }

    public static byte[] randomBytes(int len) {
        byte[] out = new byte[len];
        RNG.nextBytes(out);
        return out;
    }

    public static String hexEncode(byte[] bytes) {
        return HEX.formatHex(bytes);
    }

    public static byte[] hexDecode(String input) {
        if (input == null) {
            return null;
        }
        String clean = input.trim();
        if (clean.isEmpty() || (clean.length() % 2) != 0) {
            return null;
        }
        try {
            return HEX.parseHex(clean);
        } catch (IllegalArgumentException e) {
            return null;
        }
    }

    public static byte[] parseFingerprint(String hex) {
        byte[] raw = hexDecode(hex);
        if (raw == null || raw.length != 32) {
            return null;
        }
        return raw;
    }

    public static byte[] sha256(byte[] data) {
        try {
            MessageDigest md = MessageDigest.getInstance("SHA-256");
            return md.digest(data);
        } catch (GeneralSecurityException e) {
            throw new IllegalStateException("SHA-256 unavailable", e);
        }
    }

    public static byte[] hmacSha256(byte[] key, byte[] message) {
        try {
            Mac mac = Mac.getInstance("HmacSHA256");
            mac.init(new SecretKeySpec(key, "HmacSHA256"));
            return mac.doFinal(message);
        } catch (GeneralSecurityException e) {
            throw new IllegalStateException("HmacSHA256 unavailable", e);
        }
    }

    public static boolean constantTimeEq(byte[] a, byte[] b) {
        return MessageDigest.isEqual(a, b);
    }

    public static byte[] clientHelloMac(byte[] fingerprint, byte[] clientNonce) {
        byte[] prefix = "AKAI-REALM-C2S".getBytes(StandardCharsets.US_ASCII);
        byte[] msg = new byte[prefix.length + clientNonce.length];
        System.arraycopy(prefix, 0, msg, 0, prefix.length);
        System.arraycopy(clientNonce, 0, msg, prefix.length, clientNonce.length);
        return hmacSha256(fingerprint, msg);
    }

    public static byte[] serverHelloMac(byte[] fingerprint, byte[] clientNonce, byte[] serverNonce) {
        byte[] prefix = "AKAI-REALM-S2C".getBytes(StandardCharsets.US_ASCII);
        byte[] msg = new byte[prefix.length + clientNonce.length + serverNonce.length];
        System.arraycopy(prefix, 0, msg, 0, prefix.length);
        System.arraycopy(clientNonce, 0, msg, prefix.length, clientNonce.length);
        System.arraycopy(serverNonce, 0, msg, prefix.length + clientNonce.length, serverNonce.length);
        return hmacSha256(fingerprint, msg);
    }

    public static byte[][] deriveSessionKeys(byte[] fingerprint, byte[] clientNonce, byte[] serverNonce) {
        byte[] c2sPrefix = "AKAI-REALM-KEY-C2S".getBytes(StandardCharsets.US_ASCII);
        byte[] c2sMsg = new byte[c2sPrefix.length + clientNonce.length + serverNonce.length];
        System.arraycopy(c2sPrefix, 0, c2sMsg, 0, c2sPrefix.length);
        System.arraycopy(clientNonce, 0, c2sMsg, c2sPrefix.length, clientNonce.length);
        System.arraycopy(serverNonce, 0, c2sMsg, c2sPrefix.length + clientNonce.length, serverNonce.length);

        byte[] s2cPrefix = "AKAI-REALM-KEY-S2C".getBytes(StandardCharsets.US_ASCII);
        byte[] s2cMsg = new byte[s2cPrefix.length + clientNonce.length + serverNonce.length];
        System.arraycopy(s2cPrefix, 0, s2cMsg, 0, s2cPrefix.length);
        System.arraycopy(clientNonce, 0, s2cMsg, s2cPrefix.length, clientNonce.length);
        System.arraycopy(serverNonce, 0, s2cMsg, s2cPrefix.length + clientNonce.length, serverNonce.length);

        return new byte[][]{
                hmacSha256(fingerprint, c2sMsg),
                hmacSha256(fingerprint, s2cMsg)
        };
    }

    public static void xorStream(byte[] key, int streamId, int seq, byte[] data) {
        byte[] blockInput = new byte[44];
        System.arraycopy(key, 0, blockInput, 0, 32);
        ByteBuffer bb = ByteBuffer.wrap(blockInput);
        bb.putInt(32, streamId);
        bb.putInt(36, seq);
        int counter = 0;
        int offset = 0;
        while (offset < data.length) {
            bb.putInt(40, counter);
            byte[] mask = sha256(blockInput);
            int take = Math.min(32, data.length - offset);
            for (int i = 0; i < take; i++) {
                data[offset + i] ^= mask[i];
            }
            offset += take;
            counter++;
        }
    }
}
