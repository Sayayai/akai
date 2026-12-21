use super::crypto::{constant_time_eq, hmac_sha256, xor_stream};

pub const PUNCH_MAGIC: &[u8; 8] = b"AKRLMP01";
pub const PUNCH_CLIENT: u8 = 0x01;
pub const PUNCH_SERVER: u8 = 0x02;
pub const PUNCH_ACK: u8 = 0x03;
pub const PUNCH_PACKET_LEN: usize = 25;

pub const FRAME_MAGIC: &[u8; 4] = b"ARLT";
pub const FRAME_HEADER_LEN: usize = 20;
pub const FRAME_TAG_LEN: usize = 16;
pub const MAX_PAYLOAD_LEN: usize = 1100;

pub const FRAME_CLIENT_HELLO: u8 = 0x01;
pub const FRAME_SERVER_HELLO: u8 = 0x02;
pub const FRAME_OPEN: u8 = 0x03;
pub const FRAME_DATA: u8 = 0x04;
pub const FRAME_ACK: u8 = 0x05;
pub const FRAME_CLOSE: u8 = 0x06;
pub const FRAME_PING: u8 = 0x07;
pub const FRAME_PONG: u8 = 0x08;
pub const FRAME_REJECT: u8 = 0x09;

pub const FLAG_ENCRYPTED: u8 = 0x01;

pub fn encode_punch(kind: u8, nonce: &[u8; 16], obfs: &[u8; 32]) -> [u8; PUNCH_PACKET_LEN] {
    let mut pkt = [0u8; PUNCH_PACKET_LEN];
    pkt[0..8].copy_from_slice(PUNCH_MAGIC);
    pkt[8] = kind;
    pkt[9..25].copy_from_slice(nonce);
    for (i, b) in pkt.iter_mut().enumerate() {
        *b ^= obfs[i % 32];
    }
    pkt
}

pub fn decode_punch(raw: &[u8], obfs: &[u8; 32]) -> Option<(u8, [u8; 16])> {
    if raw.len() != PUNCH_PACKET_LEN {
        return None;
    }
    let mut buf = [0u8; PUNCH_PACKET_LEN];
    for i in 0..PUNCH_PACKET_LEN {
        buf[i] = raw[i] ^ obfs[i % 32];
    }
    if &buf[0..8] != PUNCH_MAGIC {
        return None;
    }
    let mut nonce = [0u8; 16];
    nonce.copy_from_slice(&buf[9..25]);
    Some((buf[8], nonce))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub kind: u8,
    pub flags: u8,
    pub stream_id: u32,
    pub seq: u32,
    pub ack: u32,
    pub payload: Vec<u8>,
}

impl Frame {
    pub fn encode_handshake(kind: u8, payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(FRAME_HEADER_LEN + payload.len());
        out.extend_from_slice(FRAME_MAGIC);
        out.push(kind);
        out.push(0);
        out.extend_from_slice(&0u32.to_be_bytes());
        out.extend_from_slice(&0u32.to_be_bytes());
        out.extend_from_slice(&0u32.to_be_bytes());
        out.extend_from_slice(&(payload.len() as u16).to_be_bytes());
        out.extend_from_slice(payload);
        out
    }

    pub fn decode_handshake(raw: &[u8]) -> Option<Frame> {
        if raw.len() < FRAME_HEADER_LEN || &raw[0..4] != FRAME_MAGIC {
            return None;
        }
        let kind = raw[4];
        let flags = raw[5];
        if (flags & FLAG_ENCRYPTED) != 0 {
            return None;
        }
        let stream_id = u32::from_be_bytes([raw[6], raw[7], raw[8], raw[9]]);
        let seq = u32::from_be_bytes([raw[10], raw[11], raw[12], raw[13]]);
        let ack = u32::from_be_bytes([raw[14], raw[15], raw[16], raw[17]]);
        let len = u16::from_be_bytes([raw[18], raw[19]]) as usize;
        if raw.len() != FRAME_HEADER_LEN + len {
            return None;
        }
        Some(Frame {
            kind,
            flags,
            stream_id,
            seq,
            ack,
            payload: raw[FRAME_HEADER_LEN..].to_vec(),
        })
    }

    pub fn encode_encrypted(&self, key: &[u8; 32]) -> Vec<u8> {
        let mut body = self.payload.clone();
        xor_stream(key, self.stream_id, self.seq, &mut body);
        let mut out = Vec::with_capacity(FRAME_HEADER_LEN + body.len() + FRAME_TAG_LEN);
        out.extend_from_slice(FRAME_MAGIC);
        out.push(self.kind);
        out.push(FLAG_ENCRYPTED);
        out.extend_from_slice(&self.stream_id.to_be_bytes());
        out.extend_from_slice(&self.seq.to_be_bytes());
        out.extend_from_slice(&self.ack.to_be_bytes());
        out.extend_from_slice(&(body.len() as u16).to_be_bytes());
        out.extend_from_slice(&body);
        let mac = hmac_sha256(key, &out);
        out.extend_from_slice(&mac[..FRAME_TAG_LEN]);
        out
    }

    pub fn decode_encrypted(raw: &[u8], key: &[u8; 32]) -> Option<Frame> {
        if raw.len() < FRAME_HEADER_LEN + FRAME_TAG_LEN || &raw[0..4] != FRAME_MAGIC {
            return None;
        }
        let kind = raw[4];
        let flags = raw[5];
        if (flags & FLAG_ENCRYPTED) == 0 {
            return None;
        }
        let stream_id = u32::from_be_bytes([raw[6], raw[7], raw[8], raw[9]]);
        let seq = u32::from_be_bytes([raw[10], raw[11], raw[12], raw[13]]);
        let ack = u32::from_be_bytes([raw[14], raw[15], raw[16], raw[17]]);
        let len = u16::from_be_bytes([raw[18], raw[19]]) as usize;
        if raw.len() != FRAME_HEADER_LEN + len + FRAME_TAG_LEN {
            return None;
        }
        let data_end = FRAME_HEADER_LEN + len;
        let expected = hmac_sha256(key, &raw[..data_end]);
        if !constant_time_eq(&expected[..FRAME_TAG_LEN], &raw[data_end..]) {
            return None;
        }
        let mut payload = raw[FRAME_HEADER_LEN..data_end].to_vec();
        xor_stream(key, stream_id, seq, &mut payload);
        Some(Frame {
            kind,
            flags,
            stream_id,
            seq,
            ack,
            payload,
        })
    }
}

pub fn client_hello_mac(fingerprint: &[u8; 32], client_nonce: &[u8; 32]) -> [u8; 32] {
    let mut msg = Vec::with_capacity(46);
    msg.extend_from_slice(b"AKAI-REALM-C2S");
    msg.extend_from_slice(client_nonce);
    hmac_sha256(fingerprint, &msg)
}

pub fn server_hello_mac(
    fingerprint: &[u8; 32],
    client_nonce: &[u8; 32],
    server_nonce: &[u8; 32],
) -> [u8; 32] {
    let mut msg = Vec::with_capacity(78);
    msg.extend_from_slice(b"AKAI-REALM-S2C");
    msg.extend_from_slice(client_nonce);
    msg.extend_from_slice(server_nonce);
    hmac_sha256(fingerprint, &msg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn punch_and_encrypted_frame_roundtrip() {
        let nonce = [0x11u8; 16];
        let obfs = [0x5au8; 32];
        let pkt = encode_punch(PUNCH_CLIENT, &nonce, &obfs);
        let (kind, decoded_nonce) = decode_punch(&pkt, &obfs).expect("decode punch");
        assert_eq!(kind, PUNCH_CLIENT);
        assert_eq!(decoded_nonce, nonce);

        let key = [0x33u8; 32];
        let frame = Frame {
            kind: FRAME_DATA,
            flags: FLAG_ENCRYPTED,
            stream_id: 9,
            seq: 12,
            ack: 4,
            payload: b"minecraft-packet-bytes".to_vec(),
        };
        let encoded = frame.encode_encrypted(&key);
        let decoded = Frame::decode_encrypted(&encoded, &key).expect("decode frame");
        assert_eq!(decoded, frame);

        let mut tampered = encoded.clone();
        tampered[20] ^= 0xff;
        assert!(Frame::decode_encrypted(&tampered, &key).is_none());
    }
}
