use base64::engine::general_purpose::STANDARD as B64_STANDARD;
use base64::Engine;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::error::{CollabError, CollabResult};

const WS_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

/// Pure-Rust FIPS 180-4 SHA-1 digest used exclusively for RFC 6455 Sec-WebSocket-Accept handshake.
pub fn sha1_digest(data: &[u8]) -> [u8; 20] {
    let mut h0: u32 = 0x67452301;
    let mut h1: u32 = 0xEFCDAB89;
    let mut h2: u32 = 0x98BADCFE;
    let mut h3: u32 = 0x10325476;
    let mut h4: u32 = 0xC3D2E1F0;

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 80];
        for (i, word) in w.iter_mut().take(16).enumerate() {
            let off = i * 4;
            *word = u32::from_be_bytes([
                chunk[off],
                chunk[off + 1],
                chunk[off + 2],
                chunk[off + 3],
            ]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }

        let (mut a, mut b, mut c, mut d, mut e) = (h0, h1, h2, h3, h4);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A827999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDCu32),
                _ => (b ^ c ^ d, 0xCA62C1D6u32),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }

        h0 = h0.wrapping_add(a);
        h1 = h1.wrapping_add(b);
        h2 = h2.wrapping_add(c);
        h3 = h3.wrapping_add(d);
        h4 = h4.wrapping_add(e);
    }

    let mut out = [0u8; 20];
    out[0..4].copy_from_slice(&h0.to_be_bytes());
    out[4..8].copy_from_slice(&h1.to_be_bytes());
    out[8..12].copy_from_slice(&h2.to_be_bytes());
    out[12..16].copy_from_slice(&h3.to_be_bytes());
    out[16..20].copy_from_slice(&h4.to_be_bytes());
    out
}

pub fn compute_websocket_accept(sec_websocket_key: &str) -> String {
    let mut combined = Vec::with_capacity(sec_websocket_key.len() + WS_GUID.len());
    combined.extend_from_slice(sec_websocket_key.trim().as_bytes());
    combined.extend_from_slice(WS_GUID.as_bytes());
    let digest = sha1_digest(&combined);
    B64_STANDARD.encode(digest)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WsFrame {
    Text(String),
    Ping(Vec<u8>),
    Pong(Vec<u8>),
    Close,
}

/// Reads a single RFC 6455 WebSocket frame from `stream`.
pub async fn read_ws_frame<S: AsyncRead + Unpin>(stream: &mut S) -> CollabResult<Option<WsFrame>> {
    loop {
        let mut hdr = [0u8; 2];
        match stream.read_exact(&mut hdr).await {
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
            Err(err) => return Err(CollabError::Transport(err)),
        }

        let _fin = (hdr[0] & 0x80) != 0;
        let opcode = hdr[0] & 0x0F;
        let masked = (hdr[1] & 0x80) != 0;
        let len7 = (hdr[1] & 0x7F) as u64;

        let payload_len: usize = match len7 {
            126 => {
                let mut ext = [0u8; 2];
                stream.read_exact(&mut ext).await?;
                u16::from_be_bytes(ext) as usize
            }
            127 => {
                let mut ext = [0u8; 8];
                stream.read_exact(&mut ext).await?;
                let raw = u64::from_be_bytes(ext);
                if raw > 16 * 1024 * 1024 {
                    return Err(CollabError::WebSocket(
                        "websocket frame exceeded 16 MiB cap".to_string(),
                    ));
                }
                raw as usize
            }
            n => n as usize,
        };

        let mask_key = if masked {
            let mut key = [0u8; 4];
            stream.read_exact(&mut key).await?;
            Some(key)
        } else {
            None
        };

        let mut payload = vec![0u8; payload_len];
        if payload_len > 0 {
            stream.read_exact(&mut payload).await?;
            if let Some(key) = mask_key {
                for (i, byte) in payload.iter_mut().enumerate() {
                    *byte ^= key[i % 4];
                }
            }
        }

        match opcode {
            0x1 | 0x0 => {
                let text = String::from_utf8(payload)
                    .map_err(|e| CollabError::WebSocket(format!("invalid UTF-8 text frame: {e}")))?;
                return Ok(Some(WsFrame::Text(text)));
            }
            0x8 => return Ok(Some(WsFrame::Close)),
            0x9 => return Ok(Some(WsFrame::Ping(payload))),
            0xA => return Ok(Some(WsFrame::Pong(payload))),
            0x2 => {
                // Binary frame not expected; ignore and continue reading next frame.
                continue;
            }
            other => {
                return Err(CollabError::WebSocket(format!(
                    "unsupported websocket opcode 0x{other:x}"
                )));
            }
        }
    }
}

/// Writes an RFC 6455 WebSocket frame to `stream` (`mask_client = true` for Peer->Host, `false` for Host->Peer).
pub async fn write_ws_frame<S: AsyncWrite + Unpin>(
    stream: &mut S,
    frame: &WsFrame,
    mask_client: bool,
) -> CollabResult<()> {
    let (opcode, payload): (u8, &[u8]) = match frame {
        WsFrame::Text(s) => (0x1, s.as_bytes()),
        WsFrame::Ping(b) => (0x9, b.as_slice()),
        WsFrame::Pong(b) => (0xA, b.as_slice()),
        WsFrame::Close => (0x8, &[]),
    };

    let mut buf = Vec::with_capacity(14 + payload.len());
    buf.push(0x80 | opcode);

    let mask_bit = if mask_client { 0x80u8 } else { 0x00u8 };
    let len = payload.len();
    if len < 126 {
        buf.push(mask_bit | (len as u8));
    } else if len <= u16::MAX as usize {
        buf.push(mask_bit | 126);
        buf.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        buf.push(mask_bit | 127);
        buf.extend_from_slice(&(len as u64).to_be_bytes());
    }

    if mask_client {
        let key = *uuid::Uuid::new_v4().as_bytes();
        let mask = [key[0], key[1], key[2], key[3]];
        buf.extend_from_slice(&mask);
        for (i, &b) in payload.iter().enumerate() {
            buf.push(b ^ mask[i % 4]);
        }
    } else {
        buf.extend_from_slice(payload);
    }

    stream.write_all(&buf).await?;
    stream.flush().await?;
    Ok(())
}
