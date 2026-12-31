use std::io::{self, ErrorKind};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::ops::RangeInclusive;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::time::timeout;

pub const RPC_PORTS: RangeInclusive<u16> = 6463..=6472;
const CONNECT_TIMEOUT: Duration = Duration::from_millis(750);
const IO_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_FRAME: usize = 1 << 20;
const MAX_HEADER_LINES: usize = 64;

const OP_CONT: u8 = 0x0;
const OP_TEXT: u8 = 0x1;
const OP_CLOSE: u8 = 0x8;
const OP_PING: u8 = 0x9;
const OP_PONG: u8 = 0xA;

static KEY_COUNTER: AtomicU64 = AtomicU64::new(1);

fn mask_seed() -> [u8; 4] {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(1);
    let seq = KEY_COUNTER.fetch_add(1, Ordering::Relaxed) as u32;
    nanos
        .wrapping_mul(2_654_435_761)
        .wrapping_add(seq)
        .to_le_bytes()
}

fn websocket_key() -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let n = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(1);
    let seq = KEY_COUNTER.fetch_add(1, Ordering::Relaxed) as u128;
    let raw = (n ^ (seq.wrapping_mul(0x9e37_79b9_7f4a_7c15))).to_le_bytes();
    let mut out = String::with_capacity(24);
    for chunk in raw.chunks(3) {
        let b0 = chunk[0] as usize;
        let b1 = *chunk.get(1).unwrap_or(&0) as usize;
        let b2 = *chunk.get(2).unwrap_or(&0) as usize;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[(triple >> 18) & 0x3f] as char);
        out.push(TABLE[(triple >> 12) & 0x3f] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(triple >> 6) & 0x3f] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[triple & 0x3f] as char
        } else {
            '='
        });
    }
    out
}

pub fn upgrade_request(port: u16, app_id: &str, key: &str) -> String {
    format!(
        "GET /?v=1&client_id={app_id}&encoding=json HTTP/1.1\r\n\
         Host: 127.0.0.1:{port}\r\n\
         Upgrade: websocket\r\n\
         Connection: Upgrade\r\n\
         Sec-WebSocket-Key: {key}\r\n\
         Sec-WebSocket-Version: 13\r\n\
         \r\n"
    )
}

pub fn is_upgrade_accepted(status_line: &str) -> bool {
    let mut parts = status_line.split_whitespace();
    let Some(http) = parts.next() else {
        return false;
    };
    let Some(code) = parts.next() else {
        return false;
    };
    http.starts_with("HTTP/1.") && code == "101"
}

pub fn is_error_reply(reply: &str) -> bool {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(reply) else {
        return false;
    };
    val.get("evt").and_then(|v| v.as_str()) == Some("ERROR")
}

pub fn encode_frame(fin: bool, opcode: u8, payload: &[u8], mask: [u8; 4]) -> Vec<u8> {
    let first = if fin { 0x80 } else { 0 } | (opcode & 0x0f);
    let len = payload.len();
    let mut out = Vec::with_capacity(14 + len);
    out.push(first);
    if len < 126 {
        out.push(0x80 | (len as u8));
    } else if len <= u16::MAX as usize {
        out.push(0x80 | 126);
        out.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        out.push(0x80 | 127);
        out.extend_from_slice(&(len as u64).to_be_bytes());
    }
    out.extend_from_slice(&mask);
    for (i, byte) in payload.iter().enumerate() {
        out.push(byte ^ mask[i % 4]);
    }
    out
}

pub fn encode_text_frame(text: &str, mask: [u8; 4]) -> Vec<u8> {
    encode_frame(true, OP_TEXT, text.as_bytes(), mask)
}

pub fn encode_control_frame(opcode: u8, payload: &[u8], mask: [u8; 4]) -> Vec<u8> {
    let capped = &payload[..payload.len().min(125)];
    encode_frame(true, opcode, capped, mask)
}

pub struct WsConnection {
    reader: BufReader<TcpStream>,
}

impl WsConnection {
    pub async fn connect(port: u16, app_id: &str) -> io::Result<(Self, String)> {
        let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port);
        Self::connect_addr(addr, port, app_id).await
    }

    pub async fn connect_addr(
        addr: SocketAddr,
        host_port: u16,
        app_id: &str,
    ) -> io::Result<(Self, String)> {
        let stream = timeout(CONNECT_TIMEOUT, TcpStream::connect(addr))
            .await
            .map_err(|_| io::Error::new(ErrorKind::TimedOut, "WebSocket connect timeout"))??;
        let _ = stream.set_nodelay(true);
        let mut reader = BufReader::new(stream);

        let key = websocket_key();
        let req = upgrade_request(host_port, app_id, &key);
        timeout(IO_TIMEOUT, reader.get_mut().write_all(req.as_bytes()))
            .await
            .map_err(|_| io::Error::new(ErrorKind::TimedOut, "WebSocket request timeout"))??;
        timeout(IO_TIMEOUT, reader.get_mut().flush())
            .await
            .map_err(|_| io::Error::new(ErrorKind::TimedOut, "WebSocket flush timeout"))??;

        let mut status_line = String::new();
        let n = timeout(IO_TIMEOUT, reader.read_line(&mut status_line))
            .await
            .map_err(|_| io::Error::new(ErrorKind::TimedOut, "WebSocket status timeout"))??;
        if n == 0 || !is_upgrade_accepted(&status_line) {
            return Err(io::Error::new(
                ErrorKind::ConnectionRefused,
                format!("WebSocket upgrade rejected: {}", status_line.trim()),
            ));
        }

        for _ in 0..MAX_HEADER_LINES {
            let mut line = String::new();
            let read = timeout(IO_TIMEOUT, reader.read_line(&mut line))
                .await
                .map_err(|_| io::Error::new(ErrorKind::TimedOut, "WebSocket header timeout"))??;
            if read == 0 {
                return Err(io::Error::new(
                    ErrorKind::UnexpectedEof,
                    "EOF in WebSocket response headers",
                ));
            }
            if line == "\r\n" || line == "\n" {
                break;
            }
        }

        let mut conn = Self { reader };
        let reply = conn.read_text().await?;
        if is_error_reply(&reply) {
            return Err(io::Error::new(
                ErrorKind::PermissionDenied,
                format!("Discord RPC rejected handshake: {reply}"),
            ));
        }
        Ok((conn, reply))
    }

    pub async fn send_text(&mut self, text: &str) -> io::Result<()> {
        let bytes = encode_text_frame(text, mask_seed());
        timeout(IO_TIMEOUT, self.reader.get_mut().write_all(&bytes))
            .await
            .map_err(|_| io::Error::new(ErrorKind::TimedOut, "WebSocket write timeout"))??;
        timeout(IO_TIMEOUT, self.reader.get_mut().flush())
            .await
            .map_err(|_| io::Error::new(ErrorKind::TimedOut, "WebSocket flush timeout"))??;
        Ok(())
    }

    pub async fn read_text(&mut self) -> io::Result<String> {
        let mut message: Option<Vec<u8>> = None;
        loop {
            let mut header = [0u8; 2];
            timeout(IO_TIMEOUT, self.reader.read_exact(&mut header))
                .await
                .map_err(|_| io::Error::new(ErrorKind::TimedOut, "WebSocket read timeout"))??;
            let fin = (header[0] & 0x80) != 0;
            let opcode = header[0] & 0x0f;
            let masked = (header[1] & 0x80) != 0;
            let len_code = header[1] & 0x7f;

            let payload_len = match len_code {
                0..=125 => len_code as usize,
                126 => {
                    let mut ext = [0u8; 2];
                    timeout(IO_TIMEOUT, self.reader.read_exact(&mut ext))
                        .await
                        .map_err(|_| {
                            io::Error::new(ErrorKind::TimedOut, "WebSocket length timeout")
                        })??;
                    u16::from_be_bytes(ext) as usize
                }
                _ => {
                    let mut ext = [0u8; 8];
                    timeout(IO_TIMEOUT, self.reader.read_exact(&mut ext))
                        .await
                        .map_err(|_| {
                            io::Error::new(ErrorKind::TimedOut, "WebSocket length timeout")
                        })??;
                    usize::try_from(u64::from_be_bytes(ext)).map_err(|_| {
                        io::Error::new(ErrorKind::InvalidData, "WebSocket frame overflow")
                    })?
                }
            };
            if payload_len > MAX_FRAME {
                return Err(io::Error::new(
                    ErrorKind::InvalidData,
                    "WebSocket frame too large",
                ));
            }
            let mask = if masked {
                let mut m = [0u8; 4];
                timeout(IO_TIMEOUT, self.reader.read_exact(&mut m))
                    .await
                    .map_err(|_| io::Error::new(ErrorKind::TimedOut, "WebSocket mask timeout"))??;
                Some(m)
            } else {
                None
            };
            let mut payload = vec![0u8; payload_len];
            if payload_len > 0 {
                timeout(IO_TIMEOUT, self.reader.read_exact(&mut payload))
                    .await
                    .map_err(|_| {
                        io::Error::new(ErrorKind::TimedOut, "WebSocket payload timeout")
                    })??;
                if let Some(m) = mask {
                    for (i, byte) in payload.iter_mut().enumerate() {
                        *byte ^= m[i % 4];
                    }
                }
            }

            match opcode {
                OP_PING => {
                    let pong = encode_control_frame(OP_PONG, &payload, mask_seed());
                    let _ = timeout(IO_TIMEOUT, self.reader.get_mut().write_all(&pong)).await;
                    let _ = timeout(IO_TIMEOUT, self.reader.get_mut().flush()).await;
                }
                OP_PONG => {}
                OP_CLOSE => {
                    return Err(io::Error::new(
                        ErrorKind::UnexpectedEof,
                        "WebSocket closed by peer",
                    ));
                }
                OP_TEXT => {
                    if fin && message.is_none() {
                        return Ok(String::from_utf8_lossy(&payload).into_owned());
                    }
                    message = Some(payload);
                }
                OP_CONT => {
                    let Some(buf) = message.as_mut() else {
                        continue;
                    };
                    if buf.len() + payload.len() > MAX_FRAME {
                        return Err(io::Error::new(
                            ErrorKind::InvalidData,
                            "WebSocket fragmented message too large",
                        ));
                    }
                    buf.extend_from_slice(&payload);
                    if fin {
                        let full = message.take().unwrap_or_default();
                        return Ok(String::from_utf8_lossy(&full).into_owned());
                    }
                }
                _ => {}
            }
        }
    }

    pub async fn close(mut self) {
        let frame = encode_control_frame(OP_CLOSE, &[], mask_seed());
        let _ = timeout(
            Duration::from_millis(500),
            self.reader.get_mut().write_all(&frame),
        )
        .await;
        let _ = timeout(Duration::from_millis(500), self.reader.get_mut().flush()).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    fn server_frame(fin: bool, opcode: u8, payload: &[u8]) -> Vec<u8> {
        let first = if fin { 0x80 } else { 0 } | (opcode & 0x0f);
        let mut out = Vec::new();
        out.push(first);
        if payload.len() < 126 {
            out.push(payload.len() as u8);
        } else if payload.len() <= u16::MAX as usize {
            out.push(126);
            out.extend_from_slice(&(payload.len() as u16).to_be_bytes());
        } else {
            out.push(127);
            out.extend_from_slice(&(payload.len() as u64).to_be_bytes());
        }
        out.extend_from_slice(payload);
        out
    }

    fn decode_masked_client_frame(raw: &[u8]) -> (u8, Vec<u8>) {
        let opcode = raw[0] & 0x0f;
        let masked = (raw[1] & 0x80) != 0;
        assert!(masked);
        let len_code = raw[1] & 0x7f;
        let (len, off) = match len_code {
            0..=125 => (len_code as usize, 2),
            126 => (u16::from_be_bytes([raw[2], raw[3]]) as usize, 4),
            _ => (
                u64::from_be_bytes(raw[2..10].try_into().unwrap()) as usize,
                10,
            ),
        };
        let mask = &raw[off..off + 4];
        let mut payload = raw[off + 4..off + 4 + len].to_vec();
        for (i, b) in payload.iter_mut().enumerate() {
            *b ^= mask[i % 4];
        }
        (opcode, payload)
    }

    #[test]
    fn encodes_and_unmasks_short_and_medium_frames() {
        let short = encode_text_frame("hello", [1, 2, 3, 4]);
        assert_eq!(
            decode_masked_client_frame(&short),
            (OP_TEXT, b"hello".to_vec())
        );

        let medium_text = "a".repeat(300);
        let medium = encode_text_frame(&medium_text, [9, 8, 7, 6]);
        assert_eq!(
            decode_masked_client_frame(&medium),
            (OP_TEXT, medium_text.into_bytes())
        );

        let close = encode_control_frame(OP_CLOSE, &[], [5, 5, 5, 5]);
        assert_eq!(decode_masked_client_frame(&close), (OP_CLOSE, Vec::new()));
    }

    #[test]
    fn validates_upgrade_status_and_error_replies() {
        assert!(is_upgrade_accepted("HTTP/1.1 101 Switching Protocols\r\n"));
        assert!(!is_upgrade_accepted("HTTP/1.1 403 Forbidden\r\n"));
        assert!(!is_upgrade_accepted(""));
        assert!(is_error_reply(
            r#"{"evt":"ERROR","data":{"message":"bad"}}"#
        ));
        assert!(!is_error_reply(r#"{"evt":"READY"}"#));
        assert!(!is_error_reply("not json"));
    }

    #[tokio::test]
    async fn connects_reads_fragmented_ping_and_replies_via_tcp_listener() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 1024];
            let n = sock.read(&mut buf).await.unwrap();
            let req = String::from_utf8_lossy(&buf[..n]);
            assert!(req.contains("GET /?v=1&client_id=1572029542556631160&encoding=json"));
            assert!(!req.to_ascii_lowercase().contains("origin:"));

            // Send HTTP 101 + piggybacked READY in one write.
            let mut first_batch = b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n".to_vec();
            first_batch.extend_from_slice(&server_frame(true, OP_TEXT, br#"{"evt":"READY"}"#));
            sock.write_all(&first_batch).await.unwrap();

            // Read client SET_ACTIVITY frame.
            let n = sock.read(&mut buf).await.unwrap();
            let (opcode, payload) = decode_masked_client_frame(&buf[..n]);
            assert_eq!(opcode, OP_TEXT);
            assert!(String::from_utf8_lossy(&payload).contains("SET_ACTIVITY"));

            // Respond with Ping first, then a fragmented text frame.
            let mut reply_batch = Vec::new();
            reply_batch.extend_from_slice(&server_frame(true, OP_PING, b"hi"));
            reply_batch.extend_from_slice(&server_frame(false, OP_TEXT, br#"{"cmd":"SET_"#));
            reply_batch.extend_from_slice(&server_frame(true, OP_CONT, br#"ACTIVITY"}"#));
            sock.write_all(&reply_batch).await.unwrap();

            // Client should reply with Pong, then later send Close.
            let mut recv_buf = Vec::new();
            let mut tmp = [0u8; 256];
            while recv_buf.len() < 8 {
                let k = sock.read(&mut tmp).await.unwrap();
                if k == 0 {
                    break;
                }
                recv_buf.extend_from_slice(&tmp[..k]);
            }
            let (pong_op, pong_payload) = decode_masked_client_frame(&recv_buf);
            assert_eq!(pong_op, OP_PONG);
            assert_eq!(pong_payload, b"hi");
        });

        let (mut conn, ready) =
            WsConnection::connect_addr(addr, addr.port(), "1572029542556631160")
                .await
                .unwrap();
        assert_eq!(ready, r#"{"evt":"READY"}"#);

        conn.send_text(r#"{"cmd":"SET_ACTIVITY"}"#).await.unwrap();
        let reply = conn.read_text().await.unwrap();
        assert_eq!(reply, r#"{"cmd":"SET_ACTIVITY"}"#);
        conn.close().await;
        server.await.unwrap();
    }
}
