//! WebSocket (RFC 6455), as Kubernetes streams exec and attach over it: the upgrade's
//! accept key, the `channel.k8s.io` subprotocols, frames, and a server session that hands
//! each channel's data on.
//!
//! Each message carries one channel. Its first byte is the channel's number (0 input,
//! 1 output, 2 error output, 3 the error stream, 4 terminal sizes), then the data. The
//! base64 protocols send text messages: the number as a digit, then the data in base64.

use std::io::{Read, Write};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

/// What the accept key adds to the client's key.
const GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
/// The largest message this side reads.
const MAX_MESSAGE: usize = 1 << 24;

const CONTINUATION: u8 = 0x0;
const TEXT: u8 = 0x1;
const BINARY: u8 = 0x2;
const CLOSE: u8 = 0x8;
const PING: u8 = 0x9;
const PONG: u8 = 0xa;

/// The channel number of v5's close signal: `[255, n]` ends the client's channel n.
const CLOSE_SIGNAL: u8 = 255;
/// The status code of a normal close.
pub const NORMAL_CLOSE: [u8; 2] = 1000u16.to_be_bytes();

/// The `Sec-WebSocket-Accept` value for the client's `Sec-WebSocket-Key`.
pub fn accept_key(key: &str) -> String {
    let mut input = key.trim().as_bytes().to_vec();
    input.extend_from_slice(GUID.as_bytes());
    crate::base64::encode(&super::sha1::digest(&input))
}

/// A subprotocol: how messages carry the channels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Protocol {
    /// Its name; "" for a client that names none.
    pub name: &'static str,
    pub version: u8,
    pub base64: bool,
}

const fn protocol(name: &'static str, version: u8, base64: bool) -> Protocol {
    Protocol {
        name,
        version,
        base64,
    }
}

/// The protocols served: the ones the kubelet's own streaming server has.
pub const PROTOCOLS: [Protocol; 5] = [
    protocol("v5.channel.k8s.io", 5, false),
    protocol("v4.channel.k8s.io", 4, false),
    protocol("v4.base64.channel.k8s.io", 4, true),
    protocol("channel.k8s.io", 1, false),
    protocol("base64.channel.k8s.io", 1, true),
];

/// What a client that names no protocol gets: binary channels, as `channel.k8s.io`.
const UNNAMED: Protocol = protocol("", 1, false);

/// The protocol for the client's offer: the first one it names that this side speaks, as
/// Kubernetes picks; [`UNNAMED`] when it names none; None when it names only others.
pub fn choose(offered: &[String]) -> Option<Protocol> {
    if offered.iter().all(|o| o.is_empty()) {
        return Some(UNNAMED);
    }
    offered
        .iter()
        .find_map(|o| PROTOCOLS.iter().find(|p| p.name == o).copied())
}

impl Protocol {
    /// A server frame with data on a channel.
    pub fn encode(&self, channel: u8, data: &[u8]) -> Vec<u8> {
        if self.base64 {
            let mut text = vec![b'0'.wrapping_add(channel)];
            text.extend_from_slice(crate::base64::encode(data).as_bytes());
            return frame(TEXT, &text);
        }
        let mut message = vec![channel];
        message.extend_from_slice(data);
        frame(BINARY, &message)
    }

    /// The channel and data of a client's message; None for one that is not valid.
    pub fn decode(&self, message: &[u8]) -> Option<(u8, Vec<u8>)> {
        let (&first, rest) = message.split_first()?;
        if !self.base64 {
            return Some((first, rest.to_vec()));
        }
        let channel = first.checked_sub(b'0').filter(|c| *c <= 9)?;
        let data = crate::base64::decode(std::str::from_utf8(rest).ok()?)?;
        Some((channel, data))
    }

    /// What the error stream carries for a command's status (Kubernetes' Status object, as
    /// JSON): v4 and v5 the object; earlier versions its message, and nothing on success.
    pub fn status(&self, status: &str) -> Option<String> {
        if self.version >= 4 {
            return Some(status.to_string());
        }
        let Ok(value) = serde_json::from_str::<serde_json::Value>(status) else {
            return Some(status.to_string());
        };
        if value["status"] == "Success" {
            return None;
        }
        Some(value["message"].as_str().unwrap_or(status).to_string())
    }
}

fn bad(why: &str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, format!("WebSocket: {why}"))
}

/// One frame from the client, unmasked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub fin: bool,
    pub opcode: u8,
    pub payload: Vec<u8>,
}

/// Read one of the client's frames: masked, as a client must send them.
pub fn read_frame(r: &mut impl Read) -> std::io::Result<Frame> {
    let mut head = [0u8; 2];
    r.read_exact(&mut head)?;
    // No extension was agreed, so no reserved bit may be set.
    if head[0] & 0x70 != 0 {
        return Err(bad("reserved bits set"));
    }
    if head[1] & 0x80 == 0 {
        return Err(bad("unmasked client frame"));
    }
    let len = match head[1] & 0x7f {
        126 => {
            let mut b = [0u8; 2];
            r.read_exact(&mut b)?;
            u64::from(u16::from_be_bytes(b))
        }
        127 => {
            let mut b = [0u8; 8];
            r.read_exact(&mut b)?;
            u64::from_be_bytes(b)
        }
        n => u64::from(n),
    };
    let len = usize::try_from(len)
        .ok()
        .filter(|n| *n <= MAX_MESSAGE)
        .ok_or_else(|| bad("message too long"))?;
    let mut mask = [0u8; 4];
    r.read_exact(&mut mask)?;
    let mut payload = vec![0u8; len];
    r.read_exact(&mut payload)?;
    for (b, m) in payload.iter_mut().zip(mask.iter().cycle()) {
        *b ^= m;
    }
    Ok(Frame {
        fin: head[0] & 0x80 != 0,
        opcode: head[0] & 0x0f,
        payload,
    })
}

/// A server frame: final, unmasked.
pub fn frame(opcode: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + 10);
    out.push(0x80 | opcode);
    match payload.len() {
        n @ 0..=125 => out.push(n as u8),
        n if n <= 0xffff => {
            out.push(126);
            out.extend_from_slice(&(n as u16).to_be_bytes());
        }
        n => {
            out.push(127);
            out.extend_from_slice(&(n as u64).to_be_bytes());
        }
    }
    out.extend_from_slice(payload);
    out
}

/// What the client sent, its fragments put together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    Data(Vec<u8>),
    Ping(Vec<u8>),
    Close(Vec<u8>),
}

/// The client's messages. Control frames may come between the fragments of a message.
pub struct Reader<R> {
    input: R,
    /// A fragmented message, until its last fragment.
    partial: Option<Vec<u8>>,
}

impl<R: Read> Reader<R> {
    pub fn new(input: R) -> Reader<R> {
        Reader {
            input,
            partial: None,
        }
    }

    pub fn message(&mut self) -> std::io::Result<Message> {
        loop {
            let f = read_frame(&mut self.input)?;
            if f.opcode & 0x8 != 0 && (!f.fin || f.payload.len() > 125) {
                return Err(bad("control frame fragmented or too long"));
            }
            match f.opcode {
                PING => return Ok(Message::Ping(f.payload)),
                PONG => {}
                CLOSE => return Ok(Message::Close(f.payload)),
                TEXT | BINARY if self.partial.is_none() => {
                    if f.fin {
                        return Ok(Message::Data(f.payload));
                    }
                    self.partial = Some(f.payload);
                }
                CONTINUATION => {
                    let mut message = self.partial.take().ok_or_else(|| bad("stray fragment"))?;
                    if message.len() + f.payload.len() > MAX_MESSAGE {
                        return Err(bad("message too long"));
                    }
                    message.extend_from_slice(&f.payload);
                    if f.fin {
                        return Ok(Message::Data(message));
                    }
                    self.partial = Some(message);
                }
                _ => return Err(bad("unexpected frame")),
            }
        }
    }
}

/// The sending side of a session, shared by the threads that write. Nothing goes out
/// after the close frame.
pub struct Writer {
    out: Mutex<Option<Box<dyn Write + Send>>>,
    protocol: Protocol,
}

impl Writer {
    pub fn new(out: Box<dyn Write + Send>, protocol: Protocol) -> Writer {
        Writer {
            out: Mutex::new(Some(out)),
            protocol,
        }
    }

    pub fn protocol(&self) -> Protocol {
        self.protocol
    }

    fn send(&self, frame: &[u8]) -> std::io::Result<()> {
        let mut out = self.out.lock().unwrap_or_else(|e| e.into_inner());
        let Some(out) = out.as_mut() else {
            return Err(std::io::ErrorKind::BrokenPipe.into());
        };
        out.write_all(frame)?;
        out.flush()
    }

    /// Data on a channel, as one message.
    pub fn data(&self, channel: u8, bytes: &[u8]) -> std::io::Result<()> {
        self.send(&self.protocol.encode(channel, bytes))
    }

    /// A command's status on the error channel, as the protocol carries it.
    pub fn status(&self, channel: u8, status: &str) -> std::io::Result<()> {
        match self.protocol.status(status) {
            Some(text) => self.data(channel, text.as_bytes()),
            None => Ok(()),
        }
    }

    pub fn pong(&self, payload: &[u8]) -> std::io::Result<()> {
        self.send(&frame(PONG, payload))
    }

    /// The close frame with this payload (a status code): the last frame.
    pub fn close(&self, payload: &[u8]) -> std::io::Result<()> {
        let mut out = self.out.lock().unwrap_or_else(|e| e.into_inner());
        let Some(mut out) = out.take() else {
            return Ok(());
        };
        out.write_all(&frame(CLOSE, payload))?;
        out.flush()
    }
}

/// The client's input channels, by number: data until the client ends one (`None`).
pub type Channels = Vec<Option<Sender<Option<Vec<u8>>>>>;

/// Read the client's messages until it goes: each channel's data to its sender (on a
/// channel without one, it is dropped), pings answered, a close answered. With v5,
/// `[255, n]` ends channel n. Runs on the caller's thread.
pub fn serve(input: impl Read, writer: Arc<Writer>, mut channels: Channels) {
    let protocol = writer.protocol();
    let mut reader = Reader::new(input);
    while let Ok(message) = reader.message() {
        match message {
            Message::Data(bytes) => match protocol.decode(&bytes) {
                Some((CLOSE_SIGNAL, end)) if protocol.version >= 5 => {
                    let ended = end
                        .first()
                        .and_then(|n| channels.get_mut(usize::from(*n)))
                        .and_then(Option::take);
                    if let Some(tx) = ended {
                        let _ = tx.send(None);
                    }
                }
                Some((channel, data)) if !data.is_empty() => {
                    if let Some(Some(tx)) = channels.get(usize::from(channel)) {
                        let _ = tx.send(Some(data));
                    }
                }
                // Empty, or not valid: as Kubernetes does, it is dropped.
                _ => {}
            },
            Message::Ping(payload) => {
                if writer.pong(&payload).is_err() {
                    break;
                }
            }
            Message::Close(payload) => {
                // The client's status code back, as RFC 6455 suggests.
                let _ = writer.close(payload.get(..2).unwrap_or_default());
                break;
            }
        }
    }
    for tx in channels.into_iter().flatten() {
        let _ = tx.send(None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    /// A client's frame, masked.
    fn masked(fin: bool, opcode: u8, payload: &[u8]) -> Vec<u8> {
        let mask = [0x37, 0xfa, 0x21, 0x3d];
        let mut out = vec![(if fin { 0x80 } else { 0 }) | opcode];
        match payload.len() {
            n @ 0..=125 => out.push(0x80 | n as u8),
            n if n <= 0xffff => {
                out.push(0x80 | 126);
                out.extend_from_slice(&(n as u16).to_be_bytes());
            }
            n => {
                out.push(0x80 | 127);
                out.extend_from_slice(&(n as u64).to_be_bytes());
            }
        }
        out.extend_from_slice(&mask);
        out.extend(payload.iter().zip(mask.iter().cycle()).map(|(b, m)| b ^ m));
        out
    }

    #[derive(Clone, Default)]
    struct Shared(Arc<Mutex<Vec<u8>>>);

    impl Write for Shared {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// Server frames: opcode and payload.
    fn server_frames(mut b: &[u8]) -> Vec<(u8, Vec<u8>)> {
        let mut out = Vec::new();
        while !b.is_empty() {
            assert_eq!(b[0] & 0x80, 0x80, "final");
            assert_eq!(b[1] & 0x80, 0, "unmasked");
            let (len, at) = match b[1] {
                126 => (u16::from_be_bytes([b[2], b[3]]) as usize, 4),
                127 => (
                    u64::from_be_bytes(b[2..10].try_into().unwrap()) as usize,
                    10,
                ),
                n => (n as usize, 2),
            };
            out.push((b[0] & 0x0f, b[at..at + len].to_vec()));
            b = &b[at + len..];
        }
        out
    }

    #[test]
    fn the_accept_key_is_rfc_6455s() {
        assert_eq!(
            accept_key("dGhlIHNhbXBsZSBub25jZQ=="),
            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
        );
    }

    #[test]
    fn masked_frames_are_read_with_every_length_form() {
        // RFC 6455's example: a masked "Hello".
        let hello = [
            0x81, 0x85, 0x37, 0xfa, 0x21, 0x3d, 0x7f, 0x9f, 0x4d, 0x51, 0x58,
        ];
        assert_eq!(
            read_frame(&mut &hello[..]).unwrap(),
            Frame {
                fin: true,
                opcode: TEXT,
                payload: b"Hello".to_vec()
            }
        );
        for len in [0, 125, 126, 300, 0xffff, 0x10000, 70_000] {
            let payload: Vec<u8> = (0..len).map(|i| i as u8).collect();
            let wire = masked(true, BINARY, &payload);
            let f = read_frame(&mut &wire[..]).unwrap();
            assert_eq!(f.payload, payload, "{len}");
        }
    }

    #[test]
    fn unmasked_oversized_and_reserved_frames_are_refused() {
        let unmasked = frame(BINARY, b"hi");
        assert!(read_frame(&mut &unmasked[..]).is_err());
        // A length past the limit is refused before its payload is read.
        let mut huge = vec![0x82, 0x80 | 127];
        huge.extend_from_slice(&(MAX_MESSAGE as u64 + 1).to_be_bytes());
        huge.extend_from_slice(&[0; 4]);
        let err = read_frame(&mut &huge[..]).unwrap_err();
        assert!(err.to_string().contains("too long"), "{err}");
        let mut reserved = masked(true, BINARY, b"x");
        reserved[0] |= 0x40;
        assert!(read_frame(&mut &reserved[..]).is_err());
    }

    #[test]
    fn server_frames_use_the_shortest_length_form() {
        assert_eq!(frame(BINARY, b"ab"), [0x82, 2, b'a', b'b']);
        let mid = frame(BINARY, &[0; 300]);
        assert_eq!(mid[..4], [0x82, 126, 0x01, 0x2c]);
        let big = frame(BINARY, &[0; 70_000]);
        assert_eq!(big[..10], [0x82, 127, 0, 0, 0, 0, 0, 0x01, 0x11, 0x70]);
        assert_eq!(big.len(), 70_010);
    }

    #[test]
    fn fragments_are_put_together_around_control_frames() {
        let mut wire = masked(false, BINARY, b"\x01hel");
        wire.extend(masked(true, PING, b"p"));
        wire.extend(masked(false, CONTINUATION, b"lo "));
        wire.extend(masked(true, PONG, b""));
        wire.extend(masked(true, CONTINUATION, b"there"));
        let mut r = Reader::new(&wire[..]);
        assert_eq!(r.message().unwrap(), Message::Ping(b"p".to_vec()));
        assert_eq!(
            r.message().unwrap(),
            Message::Data(b"\x01hello there".to_vec())
        );
        assert!(r.message().is_err(), "the end of the input");
    }

    #[test]
    fn stray_or_interleaved_fragments_are_refused() {
        let stray = masked(true, CONTINUATION, b"x");
        assert!(Reader::new(&stray[..]).message().is_err());
        let mut two = masked(false, BINARY, b"a");
        two.extend(masked(true, BINARY, b"b"));
        assert!(Reader::new(&two[..]).message().is_err());
        let long_ping = masked(true, PING, &[0; 126]);
        assert!(Reader::new(&long_ping[..]).message().is_err());
    }

    #[test]
    fn base64_and_binary_channels_round_trip() {
        let binary = PROTOCOLS[1];
        assert_eq!(binary.decode(b"\x00abc"), Some((0, b"abc".to_vec())));
        assert_eq!(
            server_frames(&binary.encode(1, b"out")),
            [(BINARY, b"\x01out".to_vec())]
        );
        let base64 = PROTOCOLS[2];
        assert_eq!(base64.name, "v4.base64.channel.k8s.io");
        assert_eq!(
            server_frames(&base64.encode(2, b"err")),
            [(TEXT, b"2ZXJy".to_vec())]
        );
        assert_eq!(base64.decode(b"0aGk="), Some((0, b"hi".to_vec())));
        assert_eq!(base64.decode(b"4"), Some((4, Vec::new())));
        assert_eq!(base64.decode(b"x"), None);
        assert_eq!(base64.decode(b"0***"), None);
        assert_eq!(binary.decode(b""), None);
    }

    #[test]
    fn the_clients_order_picks_the_protocol() {
        let offer =
            |names: &[&str]| -> Vec<String> { names.iter().map(|n| n.to_string()).collect() };
        let picked = |names: &[&str]| choose(&offer(names)).map(|p| p.name);
        assert_eq!(picked(&["channel.k8s.io"]), Some("channel.k8s.io"));
        assert_eq!(
            picked(&["v4.channel.k8s.io", "v5.channel.k8s.io"]),
            Some("v4.channel.k8s.io")
        );
        assert_eq!(
            picked(&["unknown", "v4.base64.channel.k8s.io"]),
            Some("v4.base64.channel.k8s.io")
        );
        // None named: binary, as `channel.k8s.io`, with no name to answer.
        assert_eq!(choose(&[]), Some(UNNAMED));
        assert_eq!(choose(&offer(&[""])), Some(UNNAMED));
        assert_eq!(picked(&["v9.channel.k8s.io"]), None);
        for p in PROTOCOLS {
            assert_eq!(choose(&offer(&[p.name])), Some(p));
            assert_eq!(p.base64, p.name.contains("base64"));
        }
    }

    #[test]
    fn statuses_follow_the_protocol_version() {
        let failure = r#"{"metadata":{},"status":"Failure","message":"exit code 3"}"#;
        let success = r#"{"metadata":{},"status":"Success"}"#;
        let v4 = PROTOCOLS[1];
        let v1 = choose(&["channel.k8s.io".to_string()]).unwrap();
        assert_eq!(v4.status(failure).as_deref(), Some(failure));
        assert_eq!(v4.status(success).as_deref(), Some(success));
        assert_eq!(v1.status(failure).as_deref(), Some("exit code 3"));
        assert_eq!(v1.status(success), None);
    }

    /// What each input channel received.
    type Received = Vec<Vec<Option<Vec<u8>>>>;

    /// Serve `wire` with `inputs` channels: what they received, and what the server sent.
    fn session(protocol: Protocol, wire: &[u8], inputs: usize) -> (Received, Vec<u8>) {
        let out = Shared::default();
        let writer = Arc::new(Writer::new(Box::new(out.clone()), protocol));
        let (senders, receivers): (Channels, Vec<_>) = (0..inputs)
            .map(|_| {
                let (tx, rx) = channel();
                (Some(tx), rx)
            })
            .unzip();
        serve(wire, writer, senders);
        let got = receivers.iter().map(|rx| rx.try_iter().collect()).collect();
        let sent = out.0.lock().unwrap().clone();
        (got, sent)
    }

    #[test]
    fn a_session_passes_channels_answers_pings_and_closes() {
        let mut wire = masked(true, BINARY, b"\x00input");
        wire.extend(masked(true, BINARY, b"\x04{\"Width\":80,\"Height\":24}"));
        wire.extend(masked(true, BINARY, b"\x00"));
        wire.extend(masked(true, BINARY, b"\x09ignored"));
        wire.extend(masked(true, PING, b"hb"));
        wire.extend(masked(true, CLOSE, &[0x03, 0xe8, b'b', b'y', b'e']));
        wire.extend(masked(true, BINARY, b"\x00after the close"));
        let (got, sent) = session(PROTOCOLS[1], &wire, 5);
        assert_eq!(got[0], [Some(b"input".to_vec()), None]);
        assert_eq!(
            got[4],
            [Some(br#"{"Width":80,"Height":24}"#.to_vec()), None]
        );
        assert_eq!(
            server_frames(&sent),
            [(PONG, b"hb".to_vec()), (CLOSE, vec![0x03, 0xe8])]
        );
    }

    #[test]
    fn v5s_close_signal_ends_a_channel() {
        let mut wire = masked(true, BINARY, b"\x00last");
        wire.extend(masked(true, BINARY, &[CLOSE_SIGNAL, 0]));
        wire.extend(masked(true, BINARY, b"\x00late"));
        let (got, _) = session(PROTOCOLS[0], &wire, 1);
        assert_eq!(got[0], [Some(b"last".to_vec()), None]);
        // Before v5, 255 is a channel like any other: one that does not exist.
        let (got, _) = session(PROTOCOLS[1], &wire, 1);
        assert_eq!(
            got[0],
            [Some(b"last".to_vec()), Some(b"late".to_vec()), None]
        );
    }

    #[test]
    fn nothing_goes_out_after_the_close() {
        let out = Shared::default();
        let writer = Writer::new(Box::new(out.clone()), PROTOCOLS[1]);
        writer.data(1, b"x").unwrap();
        writer.close(&NORMAL_CLOSE).unwrap();
        writer.close(&NORMAL_CLOSE).unwrap();
        assert!(writer.data(1, b"y").is_err());
        let sent = out.0.lock().unwrap().clone();
        assert_eq!(
            server_frames(&sent),
            [(BINARY, b"\x01x".to_vec()), (CLOSE, NORMAL_CLOSE.to_vec())]
        );
    }
}
