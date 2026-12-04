//! `gl gdb` — minimal gdb-remote (RSP) client (docs/07-gl-link-and-host-tools.md debug channel
//! complement). Connects to any gdb-remote stub — QEMU `-s`, or a future
//! device-side stub — over TCP and runs one-shot commands:
//!
//! ```text
//! gl gdb <host:port> read <hexaddr> <len>
//! gl gdb <host:port> write <hexaddr> <hexbytes>
//! gl gdb <host:port> regs | step | cont | break <hexaddr> | status
//! ```
//!
//! Wire format (E02/E14 gdb remote serial protocol): `$<payload>#<cksum>`
//! with `+`/`-` acking; payload hex-encoded for binary blobs.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

/// One RSP packet exchange. Returns the payload (acks stripped).
pub fn roundtrip(
    stream: &mut TcpStream,
    payload: &str,
    timeout: Duration,
) -> Result<String, String> {
    let frame = format!("${payload}#{}", cksum(payload));
    stream
        .set_read_timeout(Some(timeout))
        .map_err(|e| e.to_string())?;
    stream
        .write_all(frame.as_bytes())
        .map_err(|e| e.to_string())?;
    // Read until '#'+2 hex chars, honoring +/- acks interleaved.
    let mut buf = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        match stream.read(&mut byte) {
            Ok(0) => return Err("stub closed connection".into()),
            Ok(_) => {
                let b = byte[0];
                if b == b'+' || b == b'-' {
                    continue; // ack/nak — payload follows
                }
                if b == b'$' {
                    buf.clear();
                    continue;
                }
                if b == b'#' {
                    // need 2 more hex chars
                    let mut cs = [0u8; 2];
                    stream.read_exact(&mut cs).map_err(|e| e.to_string())?;
                    break;
                }
                buf.push(b);
            }
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut =>
            {
                return Err("stub timeout".into());
            }
            Err(e) => return Err(e.to_string()),
        }
    }
    // Send ack for the received packet.
    let _ = stream.write_all(b"+");
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

fn cksum(payload: &str) -> String {
    let sum: u8 = payload.bytes().fold(0u8, |a, b| a.wrapping_add(b));
    format!("{sum:02x}")
}

/// hex string → bytes (RSP `m`/`M`/`G` encoding).
pub fn unhex(s: &str) -> Result<Vec<u8>, String> {
    if !s.len().is_multiple_of(2) {
        return Err("odd-length hex".into());
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).map_err(|e| e.to_string()))
        .collect()
}

pub fn tohex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Parse `m addr,len` response hex → raw bytes.
pub fn read_mem(
    stream: &mut TcpStream,
    addr: u64,
    len: usize,
    timeout: Duration,
) -> Result<Vec<u8>, String> {
    let resp = roundtrip(stream, &format!("m{addr:x},{len:x}"), timeout)?;
    if resp.starts_with('E') {
        return Err(format!("stub error {resp}"));
    }
    unhex(&resp)
}

/// `qSupported` negotiation — tells the stub our packet size; failures are
/// non-fatal (older stubs just ignore it).
pub fn negotiate(stream: &mut TcpStream, timeout: Duration) {
    let _ = roundtrip(
        stream,
        "qSupported:multiprocess+;swbreak+;hwbreak+;vContSupported+",
        timeout,
    );
    let _ = roundtrip(stream, "QStartNoAckMode", timeout);
    let _ = roundtrip(stream, "!", timeout); // extended mode
    // From here the stub stops acking; our reader already tolerates it.
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cksum_known_vector() {
        // RSP spec example-ish: "qSupported" checksum is deterministic.
        assert_eq!(cksum(""), "00");
        assert_eq!(cksum("+"), "2b");
        assert_eq!(
            cksum("qSupported"),
            format!(
                "{:02x}",
                b"qSupported".iter().fold(0u8, |a, &b| a.wrapping_add(b))
            )
        );
    }

    #[test]
    fn hex_roundtrip() {
        assert_eq!(unhex("deadbeef").unwrap(), vec![0xde, 0xad, 0xbe, 0xef]);
        assert!(unhex("abc").is_err());
        assert_eq!(tohex(&[0, 255, 16]), "00ff10");
    }

    /// In-process fake RSP stub: answers `m`/`g`/`?`/`Z0` deterministically.
    #[test]
    fn roundtrip_against_fake_stub() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let srv = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut buf = Vec::new();
            let mut tmp = [0u8; 512];
            // Minimal frame reader.
            loop {
                let n = s.read(&mut tmp).unwrap();
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&tmp[..n]);
                // parse $...#xx frames out of the accumulated buffer
                while let Some(start) = buf.iter().position(|&b| b == b'$') {
                    let Some(rel) = buf[start..].iter().position(|&b| b == b'#') else {
                        break;
                    };
                    let hash = start + rel;
                    if hash + 3 > buf.len() {
                        break;
                    } // wait for cksum bytes
                    let payload = String::from_utf8_lossy(&buf[start + 1..hash]).into_owned();
                    buf.drain(..hash + 3);
                    let _ = s.write_all(b"+");
                    let resp: &str = match payload.as_str() {
                        "?" => "S05",
                        "qSupported:multiprocess+;swbreak+;hwbreak+;vContSupported+" => {
                            "PacketSize=4000"
                        }
                        "QStartNoAckMode" => "OK",
                        "!" => "OK",
                        p if p.starts_with('m') => "aabbccdd",
                        p if p.starts_with('Z') => "OK",
                        _ => "",
                    };
                    let fr = format!(
                        "${resp}#{:02x}",
                        resp.bytes().fold(0u8, |a, b| a.wrapping_add(b))
                    );
                    let _ = s.write_all(fr.as_bytes());
                }
            }
        });
        let mut c = TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
        negotiate(&mut c, Duration::from_secs(2));
        let st = roundtrip(&mut c, "?", Duration::from_secs(2)).unwrap();
        assert_eq!(st, "S05");
        let mem = read_mem(&mut c, 0x1000, 4, Duration::from_secs(2)).unwrap();
        assert_eq!(mem, vec![0xaa, 0xbb, 0xcc, 0xdd]);
        drop(c);
        srv.join().unwrap();
    }
}
