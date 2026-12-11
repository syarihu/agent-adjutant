//! Just enough HTTP/2 (RFC 9113) to be a client of one local server over cleartext, "with prior
//! knowledge": no upgrade and no TLS, the connection starts with the preface.
//!
//! Hand-rolled for the reason `http.rs` is: the Android emulator's control service is gRPC on a
//! loopback port, and an HTTP/2 crate would bring an async runtime into a binary that has none.
//! What a client of one server on the same machine needs is small, so only that is here: one
//! request in flight at a time (see `Connection`), no push, no priorities, no server-initiated
//! streams.
//!
//! Flow control is where a client like this goes wrong, so it is done in one place and the
//! caller cannot get it wrong. Every DATA byte received is given back to the connection and the
//! stream at once, before the frame is handed on — a caller that throws a frame away (a stream
//! it cancelled, a message it does not want) cannot leave the peer's window closed. What is
//! sent is cut to the peer's window, and when that is empty the connection reads the peer's
//! frames until it opens.
//!
//! Writes go through one mutex, so that `Stopper` can cancel a call from another thread
//! without cutting into a frame the reader thread is in the middle of writing.
//!
//! A leaf: standard library and its own input (`hpack`).

use crate::infra::hpack;
use std::collections::VecDeque;
use std::fmt;
use std::io::{self, BufReader, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const PREFACE: &[u8] = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n";

/// The window this side advertises for each stream, and for the connection. A screenshot is a
/// megabyte or more, and with the protocol's default of 64 KiB the sender would stop after
/// every 4 frames and wait for a round trip. Every byte is credited back as it arrives, so the
/// number is only about throughput: what the peer may have in flight, not what is kept.
pub const INITIAL_WINDOW: u32 = 1 << 20;

/// The window every connection and stream starts with, before any SETTINGS.
const DEFAULT_WINDOW: i64 = 65_535;
const MAX_WINDOW: i64 = (1 << 31) - 1;

/// The largest frame the peer may send: the protocol's default, which this side never raises.
const MAX_FRAME_IN: usize = 16_384;
/// The smallest and largest `SETTINGS_MAX_FRAME_SIZE` a peer may announce.
const MIN_FRAME_OUT: usize = 16_384;
const MAX_FRAME_OUT: usize = (1 << 24) - 1;
/// What is sent in one frame, whatever the peer allows: a bound on a buffer, not on a message.
const FRAME_OUT: usize = 64 * 1024;

/// How long a write may take before the connection is given up on. The peer is on this machine:
/// a write that stops for this long is a peer that has stopped reading.
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);

/// The most of the peer's data that is held for `next_event` while a send waits for the peer's window
/// to open. What arrives then is credited back at once, so the peer is not slowed by this number: it
/// only keeps a peer that answers before it has read the request from filling memory. It is the
/// order of `grpc::MAX_MESSAGE`, which is the most a caller takes in one piece.
const MAX_PENDING_BYTES: usize = 20 * 1024 * 1024;
/// The most events held then, whatever their size: a frame with no data is an event too.
const MAX_PENDING_EVENTS: usize = 4096;

const T_DATA: u8 = 0x0;
const T_HEADERS: u8 = 0x1;
const T_PRIORITY: u8 = 0x2;
const T_RST_STREAM: u8 = 0x3;
const T_SETTINGS: u8 = 0x4;
const T_PUSH_PROMISE: u8 = 0x5;
const T_PING: u8 = 0x6;
const T_GOAWAY: u8 = 0x7;
const T_WINDOW_UPDATE: u8 = 0x8;
const T_CONTINUATION: u8 = 0x9;

const F_END_STREAM: u8 = 0x1;
const F_ACK: u8 = 0x1;
const F_END_HEADERS: u8 = 0x4;
const F_PADDED: u8 = 0x8;
const F_PRIORITY: u8 = 0x20;

/// The error code for a stream that is no longer wanted.
pub const CANCEL: u32 = 0x8;

const S_ENABLE_PUSH: u16 = 0x2;
const S_INITIAL_WINDOW_SIZE: u16 = 0x4;
const S_MAX_FRAME_SIZE: u16 = 0x5;
const S_MAX_HEADER_LIST_SIZE: u16 = 0x6;

/// Why a connection cannot be used any further. Whatever one of these is, the connection is
/// finished: the caller drops it and makes another.
#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    /// The peer closed the connection between two frames.
    Closed,
    /// The connection ended inside a frame.
    Truncated,
    /// The peer said it is going away (`GOAWAY`), with its error code.
    GoAway(u32),
    /// The peer broke the protocol, or sent what this client does not take.
    Protocol(&'static str),
    Hpack(hpack::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "connection failed: {e}"),
            Error::Closed => f.write_str("the peer closed the connection"),
            Error::Truncated => f.write_str("the connection ended in the middle of a frame"),
            Error::GoAway(code) => write!(f, "the peer sent GOAWAY (error code {code})"),
            Error::Protocol(why) => write!(f, "HTTP/2 protocol error: {why}"),
            Error::Hpack(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Error::Io(e)
    }
}

impl From<hpack::Error> for Error {
    fn from(e: hpack::Error) -> Self {
        Error::Hpack(e)
    }
}

/// What a stream's peer sent that the caller is to see.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// A complete header block: the response's head, or its trailers.
    Headers {
        stream: u32,
        headers: Vec<(String, String)>,
        end_stream: bool,
    },
    Data {
        stream: u32,
        data: Vec<u8>,
        end_stream: bool,
    },
    /// The peer ended the stream with `RST_STREAM`.
    Reset { stream: u32, code: u32 },
}

impl Event {
    /// What the event holds, for the bound on what is queued.
    fn size(&self) -> usize {
        match self {
            Event::Data { data, .. } => data.len(),
            // A field costs its name, its value and 32 octets, as HPACK counts an entry: a block of
            // many small fields is bounded by the same cap.
            Event::Headers { headers, .. } => {
                headers.iter().map(|(n, v)| n.len() + v.len() + 32).sum()
            }
            Event::Reset { .. } => 0,
        }
    }
}

/// What a `Stopper` and the connection both hold.
struct Shared {
    writer: Mutex<TcpStream>,
    /// A handle to the same socket that is never locked, so that closing it cannot wait on a
    /// write.
    socket: TcpStream,
    /// The stream a request is in flight on, or 0.
    active: AtomicU32,
}

impl Shared {
    fn write(&self, bytes: &[u8]) -> io::Result<()> {
        let mut writer = self.writer.lock().unwrap_or_else(|e| e.into_inner());
        writer.write_all(bytes)?;
        writer.flush()
    }
}

/// Ends a connection's current call from another thread: `RST_STREAM(CANCEL)` for the stream in
/// flight, then the socket is shut, which fails whatever the connection's thread is reading.
#[derive(Clone)]
pub struct Stopper(Arc<Shared>);

impl Stopper {
    pub fn stop(&self) {
        let stream = self.0.active.swap(0, Ordering::SeqCst);
        if stream != 0 {
            let frame = frame(T_RST_STREAM, 0, stream, &CANCEL.to_be_bytes());
            // The lock is only ever held for one short write, but a peer that has stopped
            // reading holds it up to the write timeout; so it is tried for a moment and then
            // the socket is shut regardless.
            for _ in 0..20 {
                match self.0.writer.try_lock() {
                    Ok(mut writer) => {
                        let _ = writer.write_all(&frame);
                        let _ = writer.flush();
                        break;
                    }
                    Err(std::sync::TryLockError::Poisoned(e)) => {
                        let _ = e.into_inner().write_all(&frame);
                        break;
                    }
                    Err(std::sync::TryLockError::WouldBlock) => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                }
            }
        }
        let _ = self.0.socket.shutdown(Shutdown::Both);
    }
}

fn frame(ty: u8, flags: u8, stream: u32, payload: &[u8]) -> Vec<u8> {
    let len = payload.len() as u32;
    let mut out = Vec::with_capacity(9 + payload.len());
    out.extend_from_slice(&len.to_be_bytes()[1..]);
    out.push(ty);
    out.push(flags);
    out.extend_from_slice(&(stream & 0x7fff_ffff).to_be_bytes());
    out.extend_from_slice(payload);
    out
}

struct RawFrame {
    ty: u8,
    flags: u8,
    stream: u32,
    payload: Vec<u8>,
}

/// A header block that has started and is waiting for its `CONTINUATION`s.
struct Partial {
    stream: u32,
    end_stream: bool,
    block: Vec<u8>,
}

/// A client connection that carries one request at a time: `open_stream`, `send_data`, then
/// `next_event` until the stream ends. A call that is left unfinished is cancelled with
/// `cancel`; frames that arrive for a stream that is not the current one are credited and
/// dropped.
pub struct Connection {
    reader: BufReader<TcpStream>,
    shared: Arc<Shared>,
    decoder: hpack::Decoder,
    partial: Option<Partial>,
    pending: VecDeque<Event>,
    /// The bytes of data and headers in `pending`.
    pending_bytes: usize,
    /// What `set_read_timeout` was given, and the time by which the current call must be done.
    read_timeout: Option<Duration>,
    deadline: Option<Instant>,
    next_stream: u32,
    last_stream: u32,
    active: u32,
    conn_window: i64,
    stream_window: i64,
    peer_initial_window: i64,
    peer_max_frame: usize,
}

impl Connection {
    /// Open a connection to `addr` and send the preface and this side's SETTINGS.
    pub fn connect(addr: SocketAddr, timeout: Duration) -> Result<Connection, Error> {
        Connection::new(TcpStream::connect_timeout(&addr, timeout)?)
    }

    pub fn new(stream: TcpStream) -> Result<Connection, Error> {
        stream.set_nodelay(true)?;
        stream.set_write_timeout(Some(WRITE_TIMEOUT))?;
        let shared = Arc::new(Shared {
            socket: stream.try_clone()?,
            writer: Mutex::new(stream.try_clone()?),
            active: AtomicU32::new(0),
        });
        let mut settings = Vec::new();
        for (id, value) in [
            // The peer may not push: this client has nowhere to put what it pushes.
            (S_ENABLE_PUSH, 0),
            (S_INITIAL_WINDOW_SIZE, INITIAL_WINDOW),
            (S_MAX_HEADER_LIST_SIZE, hpack::MAX_HEADER_LIST as u32),
        ] {
            settings.extend_from_slice(&id.to_be_bytes());
            settings.extend_from_slice(&value.to_be_bytes());
        }
        // Preface, SETTINGS and the connection's window in one write, so that the peer sees a
        // whole opening at once.
        let mut opening = PREFACE.to_vec();
        opening.extend(frame(T_SETTINGS, 0, 0, &settings));
        let grow = (i64::from(INITIAL_WINDOW) - DEFAULT_WINDOW) as u32;
        opening.extend(frame(T_WINDOW_UPDATE, 0, 0, &grow.to_be_bytes()));
        shared.write(&opening)?;
        Ok(Connection {
            reader: BufReader::with_capacity(64 * 1024, stream),
            shared,
            decoder: hpack::Decoder::default(),
            partial: None,
            pending: VecDeque::new(),
            pending_bytes: 0,
            read_timeout: None,
            deadline: None,
            next_stream: 1,
            last_stream: 0,
            active: 0,
            conn_window: DEFAULT_WINDOW,
            stream_window: DEFAULT_WINDOW,
            peer_initial_window: DEFAULT_WINDOW,
            peer_max_frame: MIN_FRAME_OUT,
        })
    }

    /// How long a read may wait, or `None` to wait for ever. A read that times out fails the
    /// connection, since it may have stopped inside a frame.
    pub fn set_read_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()> {
        self.read_timeout = timeout;
        self.reader.get_ref().set_read_timeout(timeout)
    }

    /// The time by which what is being done must be, or `None`. It is looked at before each frame is
    /// read, and a read waits no longer than what is left of it, so a peer that keeps sending frames
    /// that mean nothing (PING, SETTINGS, a window update) cannot keep a caller waiting past it: the
    /// read that finds it passed fails with a timeout, which, like any, ends the connection. It is a
    /// bound per frame, not per byte: a frame that arrives a little at a time can outlast it.
    pub fn set_deadline(&mut self, deadline: Option<Instant>) {
        self.deadline = deadline;
    }

    fn apply_deadline(&self) -> Result<(), Error> {
        let Some(deadline) = self.deadline else {
            return Ok(());
        };
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(Error::Io(io::Error::new(
                io::ErrorKind::TimedOut,
                "the call took too long",
            )));
        }
        let wait = self.read_timeout.map_or(left, |t| t.min(left));
        self.reader.get_ref().set_read_timeout(Some(wait))?;
        Ok(())
    }

    pub fn stopper(&self) -> Stopper {
        Stopper(Arc::clone(&self.shared))
    }

    fn set_active(&mut self, stream: u32) {
        self.active = stream;
        self.shared.active.store(stream, Ordering::SeqCst);
    }

    /// Whether a request is in flight: it has been opened and its peer has not ended it.
    #[cfg(test)]
    pub fn in_flight(&self) -> bool {
        self.active != 0
    }

    /// Start a request. `headers` are written in full, with pseudo-headers first.
    pub fn open_stream(
        &mut self,
        headers: &[(&str, &str)],
        end_stream: bool,
    ) -> Result<u32, Error> {
        if self.next_stream > 0x7fff_fffd {
            return Err(Error::Protocol(
                "this connection has used all its stream ids",
            ));
        }
        let id = self.next_stream;
        self.next_stream += 2;
        self.last_stream = id;
        self.set_active(id);
        self.stream_window = self.peer_initial_window;

        let mut block = Vec::new();
        for (name, value) in headers {
            hpack::encode_literal(&mut block, name, value);
        }
        let end = if end_stream { F_END_STREAM } else { 0 };
        let mut out = Vec::new();
        let mut chunks = block.chunks(self.peer_max_frame).peekable();
        let first = chunks.next().unwrap_or(&[]);
        let more = chunks.peek().is_some();
        out.extend(frame(
            T_HEADERS,
            end | if more { 0 } else { F_END_HEADERS },
            id,
            first,
        ));
        while let Some(chunk) = chunks.next() {
            let last = chunks.peek().is_none();
            out.extend(frame(
                T_CONTINUATION,
                if last { F_END_HEADERS } else { 0 },
                id,
                chunk,
            ));
        }
        self.shared.write(&out)?;
        Ok(id)
    }

    /// Send `data` on `stream`, cut to the peer's windows. When a window is empty the peer's
    /// frames are read until it opens; what they carry for the caller waits for `next_event`.
    pub fn send_data(
        &mut self,
        stream: u32,
        mut data: &[u8],
        end_stream: bool,
    ) -> Result<(), Error> {
        let mut ended = false;
        while !ended {
            if self.active != stream {
                // The peer ended or reset the stream meanwhile; `next_event` says which.
                return Ok(());
            }
            let room = self
                .conn_window
                .min(self.stream_window)
                .min(self.peer_max_frame.min(FRAME_OUT) as i64);
            let n = if data.is_empty() {
                0
            } else if room > 0 {
                data.len().min(room as usize)
            } else {
                self.wait_for_window()?;
                continue;
            };
            let (chunk, rest) = data.split_at(n);
            data = rest;
            ended = data.is_empty();
            let flags = if ended && end_stream { F_END_STREAM } else { 0 };
            if n > 0 || flags != 0 {
                self.shared.write(&frame(T_DATA, flags, stream, chunk))?;
                self.conn_window -= n as i64;
                self.stream_window -= n as i64;
            }
        }
        Ok(())
    }

    fn wait_for_window(&mut self) -> Result<(), Error> {
        let raw = self.read_frame()?;
        if let Some(event) = self.handle(raw)? {
            self.pending_bytes += event.size();
            if self.pending_bytes > MAX_PENDING_BYTES || self.pending.len() >= MAX_PENDING_EVENTS {
                return Err(Error::Protocol(
                    "the peer sent too much before its window for the request opened",
                ));
            }
            self.pending.push_back(event);
        }
        Ok(())
    }

    /// End the request in flight without waiting for its peer: `RST_STREAM(CANCEL)`. What the
    /// peer has sent since is credited and dropped as it arrives.
    pub fn cancel(&mut self) {
        if self.active != 0 {
            let _ = self
                .shared
                .write(&frame(T_RST_STREAM, 0, self.active, &CANCEL.to_be_bytes()));
            self.set_active(0);
        }
        self.pending.clear();
        self.pending_bytes = 0;
    }

    /// The next thing the current stream's peer sent. Everything else the connection needs to
    /// do on the way (SETTINGS, PING, window updates, the streams that are not current) is
    /// done without returning.
    pub fn next_event(&mut self) -> Result<Event, Error> {
        loop {
            if let Some(event) = self.pending.pop_front() {
                self.pending_bytes = self.pending_bytes.saturating_sub(event.size());
                return Ok(event);
            }
            let raw = self.read_frame()?;
            if let Some(event) = self.handle(raw)? {
                return Ok(event);
            }
        }
    }

    fn read_frame(&mut self) -> Result<RawFrame, Error> {
        self.apply_deadline()?;
        let mut head = [0u8; 9];
        loop {
            match self.reader.read(&mut head[..1]) {
                Ok(0) => return Err(Error::Closed),
                Ok(_) => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e.into()),
            }
        }
        read_exact(&mut self.reader, &mut head[1..])?;
        let len = u32::from_be_bytes([0, head[0], head[1], head[2]]) as usize;
        if len > MAX_FRAME_IN {
            return Err(Error::Protocol(
                "a frame is larger than SETTINGS_MAX_FRAME_SIZE",
            ));
        }
        let mut payload = vec![0u8; len];
        read_exact(&mut self.reader, &mut payload)?;
        Ok(RawFrame {
            ty: head[3],
            flags: head[4],
            stream: u32::from_be_bytes([head[5], head[6], head[7], head[8]]) & 0x7fff_ffff,
            payload,
        })
    }

    fn handle(&mut self, raw: RawFrame) -> Result<Option<Event>, Error> {
        if let Some(partial) = &self.partial
            && (raw.ty != T_CONTINUATION || raw.stream != partial.stream)
        {
            return Err(Error::Protocol(
                "a header block is interrupted by another frame",
            ));
        }
        match raw.ty {
            T_DATA => self.on_data(raw),
            T_HEADERS => self.on_headers(raw),
            T_CONTINUATION => self.on_continuation(raw),
            T_PRIORITY => Ok(None),
            T_RST_STREAM => {
                if raw.stream == 0 || raw.payload.len() != 4 {
                    return Err(Error::Protocol("a malformed RST_STREAM"));
                }
                let code = u32::from_be_bytes([
                    raw.payload[0],
                    raw.payload[1],
                    raw.payload[2],
                    raw.payload[3],
                ]);
                if raw.stream == self.active {
                    self.set_active(0);
                    return Ok(Some(Event::Reset {
                        stream: raw.stream,
                        code,
                    }));
                }
                Ok(None)
            }
            T_SETTINGS => self.on_settings(raw).map(|()| None),
            T_PUSH_PROMISE => Err(Error::Protocol("a push, which was refused in SETTINGS")),
            T_PING => {
                if raw.stream != 0 || raw.payload.len() != 8 {
                    return Err(Error::Protocol("a malformed PING"));
                }
                if raw.flags & F_ACK == 0 {
                    self.shared.write(&frame(T_PING, F_ACK, 0, &raw.payload))?;
                }
                Ok(None)
            }
            T_GOAWAY => {
                if raw.stream != 0 || raw.payload.len() < 8 {
                    return Err(Error::Protocol("a malformed GOAWAY"));
                }
                Err(Error::GoAway(u32::from_be_bytes([
                    raw.payload[4],
                    raw.payload[5],
                    raw.payload[6],
                    raw.payload[7],
                ])))
            }
            T_WINDOW_UPDATE => {
                if raw.payload.len() != 4 {
                    return Err(Error::Protocol("a malformed WINDOW_UPDATE"));
                }
                let add = i64::from(
                    u32::from_be_bytes([
                        raw.payload[0],
                        raw.payload[1],
                        raw.payload[2],
                        raw.payload[3],
                    ]) & 0x7fff_ffff,
                );
                if add == 0 {
                    return Err(Error::Protocol("a WINDOW_UPDATE of zero"));
                }
                if raw.stream == 0 {
                    self.conn_window += add;
                    if self.conn_window > MAX_WINDOW {
                        return Err(Error::Protocol("the connection window overflows"));
                    }
                } else if raw.stream == self.active {
                    self.stream_window += add;
                    if self.stream_window > MAX_WINDOW {
                        return Err(Error::Protocol("a stream window overflows"));
                    }
                }
                Ok(None)
            }
            // A frame type this client does not know is ignored, as the protocol says.
            _ => Ok(None),
        }
    }

    fn on_settings(&mut self, raw: RawFrame) -> Result<(), Error> {
        if raw.stream != 0 {
            return Err(Error::Protocol("SETTINGS on a stream"));
        }
        if raw.flags & F_ACK != 0 {
            return Ok(());
        }
        // `is_multiple_of` is newer than the stable this builds on.
        #[allow(clippy::manual_is_multiple_of)]
        let ragged = raw.payload.len() % 6 != 0;
        if ragged {
            return Err(Error::Protocol("a malformed SETTINGS"));
        }
        for entry in raw.payload.chunks(6) {
            let id = u16::from_be_bytes([entry[0], entry[1]]);
            let value = u32::from_be_bytes([entry[2], entry[3], entry[4], entry[5]]);
            match id {
                S_INITIAL_WINDOW_SIZE => {
                    if i64::from(value) > MAX_WINDOW {
                        return Err(Error::Protocol("an initial window that is too large"));
                    }
                    // A change reaches the stream that is open, which may go negative.
                    let delta = i64::from(value) - self.peer_initial_window;
                    self.peer_initial_window = i64::from(value);
                    if self.active != 0 {
                        self.stream_window += delta;
                        if self.stream_window > MAX_WINDOW {
                            return Err(Error::Protocol("a stream window overflows"));
                        }
                    }
                }
                S_MAX_FRAME_SIZE => {
                    let size = value as usize;
                    if !(MIN_FRAME_OUT..=MAX_FRAME_OUT).contains(&size) {
                        return Err(Error::Protocol("a SETTINGS_MAX_FRAME_SIZE out of range"));
                    }
                    self.peer_max_frame = size;
                }
                // The table size of the peer's decoder does not matter to a client that never
                // indexes; the rest do not change what is sent.
                _ => {}
            }
        }
        self.shared.write(&frame(T_SETTINGS, F_ACK, 0, &[]))?;
        Ok(())
    }

    /// The part of a DATA or HEADERS payload that is not padding (or the priority that HEADERS
    /// may carry).
    fn unpad(raw: &RawFrame, priority: bool) -> Result<&[u8], Error> {
        let mut body = &raw.payload[..];
        let mut pad = 0usize;
        if raw.flags & F_PADDED != 0 {
            let (&n, rest) = body
                .split_first()
                .ok_or(Error::Protocol("a padded frame without a pad length"))?;
            pad = usize::from(n);
            body = rest;
        }
        if priority && raw.flags & F_PRIORITY != 0 {
            body = body
                .get(5..)
                .ok_or(Error::Protocol("a HEADERS cut inside its priority"))?;
        }
        if pad > body.len() {
            return Err(Error::Protocol("padding longer than its frame"));
        }
        Ok(&body[..body.len() - pad])
    }

    fn on_data(&mut self, raw: RawFrame) -> Result<Option<Event>, Error> {
        if raw.stream == 0 {
            return Err(Error::Protocol("DATA on stream 0"));
        }
        if raw.stream > self.last_stream {
            return Err(Error::Protocol("DATA on a stream that was never opened"));
        }
        let end_stream = raw.flags & F_END_STREAM != 0;
        // What counts against the window is the whole payload, padding included.
        let counted = raw.payload.len() as u32;
        let data = Self::unpad(&raw, false)?.to_vec();
        if counted > 0 {
            let mut credit = frame(T_WINDOW_UPDATE, 0, 0, &counted.to_be_bytes());
            if raw.stream == self.active && !end_stream {
                credit.extend(frame(
                    T_WINDOW_UPDATE,
                    0,
                    raw.stream,
                    &counted.to_be_bytes(),
                ));
            }
            self.shared.write(&credit)?;
        }
        if raw.stream != self.active {
            return Ok(None);
        }
        if end_stream {
            self.set_active(0);
        }
        Ok(Some(Event::Data {
            stream: raw.stream,
            data,
            end_stream,
        }))
    }

    fn on_headers(&mut self, raw: RawFrame) -> Result<Option<Event>, Error> {
        if raw.stream == 0 {
            return Err(Error::Protocol("HEADERS on stream 0"));
        }
        if raw.stream > self.last_stream {
            return Err(Error::Protocol("HEADERS on a stream that was never opened"));
        }
        let fragment = Self::unpad(&raw, true)?.to_vec();
        let end_stream = raw.flags & F_END_STREAM != 0;
        if raw.flags & F_END_HEADERS != 0 {
            return self.headers_done(raw.stream, end_stream, &fragment);
        }
        self.partial = Some(Partial {
            stream: raw.stream,
            end_stream,
            block: fragment,
        });
        Ok(None)
    }

    fn on_continuation(&mut self, raw: RawFrame) -> Result<Option<Event>, Error> {
        let Some(mut partial) = self.partial.take() else {
            return Err(Error::Protocol("CONTINUATION without a header block"));
        };
        partial.block.extend_from_slice(&raw.payload);
        if partial.block.len() > hpack::MAX_HEADER_LIST {
            return Err(Error::Hpack(hpack::Error::TooLarge));
        }
        if raw.flags & F_END_HEADERS == 0 {
            self.partial = Some(partial);
            return Ok(None);
        }
        self.headers_done(partial.stream, partial.end_stream, &partial.block)
    }

    /// A header block is complete. It goes through the decoder whichever stream it is for, so
    /// that the table stays in step with the peer's.
    fn headers_done(
        &mut self,
        stream: u32,
        end_stream: bool,
        block: &[u8],
    ) -> Result<Option<Event>, Error> {
        let headers = self.decoder.decode(block)?;
        if stream != self.active {
            return Ok(None);
        }
        if end_stream {
            self.set_active(0);
        }
        Ok(Some(Event::Headers {
            stream,
            headers,
            end_stream,
        }))
    }
}

/// `read_exact` that says an end inside a frame as `Truncated`.
fn read_exact(reader: &mut impl Read, buf: &mut [u8]) -> Result<(), Error> {
    reader.read_exact(buf).map_err(|e| match e.kind() {
        io::ErrorKind::UnexpectedEof => Error::Truncated,
        _ => Error::Io(e),
    })
}

/// A scripted peer for the tests of this module and of `grpc`: it reads this client's frames
/// and sends whatever a test says, honouring the client's windows the way a real server does.
#[cfg(test)]
pub(crate) mod fake {
    use super::*;
    use std::net::TcpListener;

    pub(crate) struct Peer {
        pub stream: TcpStream,
        pub decoder: hpack::Decoder,
        /// What the client has let this peer send: the connection's window and the current
        /// stream's.
        pub conn_window: i64,
        pub stream_window: i64,
        pub initial_window: i64,
        pub saw_settings_ack: bool,
        pub pings_acked: u32,
        pub rst: Vec<(u32, u32)>,
    }

    pub(crate) fn listen() -> (TcpListener, SocketAddr) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        (listener, addr)
    }

    /// A frame as the peer reads it: type, flags, stream and payload.
    pub(crate) type Raw = (u8, u8, u32, Vec<u8>);

    pub(crate) struct Request {
        pub stream: u32,
        pub headers: Vec<(String, String)>,
        pub body: Vec<u8>,
        pub ended: bool,
    }

    impl Peer {
        /// Accept, read the preface and the client's opening, and answer with SETTINGS.
        pub fn accept(listener: &TcpListener) -> Peer {
            let (stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            let mut peer = Peer {
                stream,
                decoder: hpack::Decoder::default(),
                conn_window: DEFAULT_WINDOW,
                stream_window: DEFAULT_WINDOW,
                initial_window: DEFAULT_WINDOW,
                saw_settings_ack: false,
                pings_acked: 0,
                rst: Vec::new(),
            };
            let mut preface = [0u8; 24];
            peer.stream.read_exact(&mut preface).unwrap();
            assert_eq!(&preface[..], PREFACE);
            let (ty, _, _, payload) = peer.read_frame().unwrap();
            assert_eq!(ty, T_SETTINGS, "the client opens with SETTINGS");
            peer.apply_settings(&payload);
            peer.send(T_SETTINGS, 0, 0, &[]);
            peer
        }

        fn apply_settings(&mut self, payload: &[u8]) {
            for entry in payload.chunks(6) {
                let id = u16::from_be_bytes([entry[0], entry[1]]);
                let value = u32::from_be_bytes([entry[2], entry[3], entry[4], entry[5]]);
                if id == S_INITIAL_WINDOW_SIZE {
                    self.stream_window += i64::from(value) - self.initial_window;
                    self.initial_window = i64::from(value);
                }
                if id == S_ENABLE_PUSH {
                    assert_eq!(value, 0);
                }
            }
        }

        pub fn send(&mut self, ty: u8, flags: u8, stream: u32, payload: &[u8]) {
            self.stream
                .write_all(&frame(ty, flags, stream, payload))
                .unwrap();
        }

        pub fn send_headers(&mut self, stream: u32, headers: &[(&str, &str)], flags: u8) {
            let mut block = Vec::new();
            for (n, v) in headers {
                hpack::encode_literal(&mut block, n, v);
            }
            self.send(T_HEADERS, flags | F_END_HEADERS, stream, &block);
        }

        /// A response head: `:status 200` and the gRPC content type.
        pub fn send_head(&mut self, stream: u32) {
            self.send_headers(
                stream,
                &[(":status", "200"), ("content-type", "application/grpc")],
                0,
            );
        }

        pub fn send_trailers(&mut self, stream: u32, status: u32, message: &str) {
            let status = status.to_string();
            let mut headers = vec![("grpc-status", status.as_str())];
            if !message.is_empty() {
                headers.push(("grpc-message", message));
            }
            self.send_headers(stream, &headers, F_END_STREAM);
        }

        pub fn read_frame(&mut self) -> std::io::Result<Raw> {
            let mut head = [0u8; 9];
            self.stream.read_exact(&mut head)?;
            let len = u32::from_be_bytes([0, head[0], head[1], head[2]]) as usize;
            let mut payload = vec![0u8; len];
            self.stream.read_exact(&mut payload)?;
            Ok((
                head[3],
                head[4],
                u32::from_be_bytes([head[5], head[6], head[7], head[8]]) & 0x7fff_ffff,
                payload,
            ))
        }

        /// Read one frame and do what a server does with it on its own: windows, SETTINGS and
        /// PING. A frame that is the test's to see is returned.
        pub fn step(&mut self) -> std::io::Result<Option<Raw>> {
            let (ty, flags, stream, payload) = self.read_frame()?;
            match ty {
                T_SETTINGS if flags & F_ACK != 0 => self.saw_settings_ack = true,
                T_SETTINGS => {
                    self.apply_settings(&payload);
                    self.send(T_SETTINGS, F_ACK, 0, &[]);
                }
                T_WINDOW_UPDATE => {
                    let add = i64::from(
                        u32::from_be_bytes([payload[0], payload[1], payload[2], payload[3]])
                            & 0x7fff_ffff,
                    );
                    if stream == 0 {
                        self.conn_window += add;
                    } else {
                        self.stream_window += add;
                    }
                }
                T_PING if flags & F_ACK != 0 => self.pings_acked += 1,
                T_RST_STREAM => {
                    let code = u32::from_be_bytes([payload[0], payload[1], payload[2], payload[3]]);
                    self.rst.push((stream, code));
                    return Ok(Some((ty, flags, stream, payload)));
                }
                _ => return Ok(Some((ty, flags, stream, payload))),
            }
            Ok(None)
        }

        /// Read a whole request: its headers and body up to the end of the stream.
        pub fn read_request(&mut self) -> Request {
            self.try_read_request().expect("a request")
        }

        /// The next request, or `None` once the client has hung up.
        pub fn try_read_request(&mut self) -> Option<Request> {
            let mut request = Request {
                stream: 0,
                headers: Vec::new(),
                body: Vec::new(),
                ended: false,
            };
            loop {
                let Some((ty, flags, stream, payload)) = self.step().ok()? else {
                    continue;
                };
                match ty {
                    T_HEADERS => {
                        assert!(flags & F_END_HEADERS != 0);
                        request.stream = stream;
                        request.headers = self.decoder.decode(&payload).unwrap();
                        self.stream_window = self.initial_window;
                    }
                    T_DATA => {
                        request.body.extend_from_slice(&payload);
                        // The client's own receive credit for this peer's data.
                        let n = payload.len() as u32;
                        if n > 0 {
                            self.send(T_WINDOW_UPDATE, 0, 0, &n.to_be_bytes());
                            self.send(T_WINDOW_UPDATE, 0, stream, &n.to_be_bytes());
                        }
                    }
                    // The client's cancel of an earlier stream.
                    T_RST_STREAM => continue,
                    other => panic!("unexpected frame type {other} while reading a request"),
                }
                if flags & F_END_STREAM != 0 {
                    request.ended = true;
                    return Some(request);
                }
            }
        }

        /// Send `data` as DATA frames of at most `frame_size`, stopping to read the client's
        /// WINDOW_UPDATEs whenever the windows it has allowed are used up.
        pub fn send_data(&mut self, stream: u32, mut data: &[u8], frame_size: usize, end: bool) {
            while !data.is_empty() {
                let room = self
                    .conn_window
                    .min(self.stream_window)
                    .min(frame_size as i64);
                if room <= 0 {
                    self.step().unwrap();
                    continue;
                }
                let n = data.len().min(room as usize);
                let last = n == data.len();
                let flags = if last && end { F_END_STREAM } else { 0 };
                self.send(T_DATA, flags, stream, &data[..n]);
                self.conn_window -= n as i64;
                self.stream_window -= n as i64;
                data = &data[n..];
            }
        }

        /// Say the connection is over (a FIN) without the reset that closing with unread
        /// frames would send, which could take frames the client has not read yet with it.
        pub fn close(&mut self) {
            let _ = self.stream.shutdown(Shutdown::Write);
        }
    }

    /// A PING frame, which asks for an answer and means nothing else.
    pub(crate) fn ping_frame() -> Vec<u8> {
        frame(T_PING, 0, 0, b"12345678")
    }

    /// Run `script` on a thread with the accepted peer, then wait for the client to hang up
    /// before the socket is closed, for the reason `Peer::close` says.
    pub(crate) fn serve(
        listener: TcpListener,
        script: impl FnOnce(&mut Peer) + Send + 'static,
    ) -> std::thread::JoinHandle<()> {
        std::thread::spawn(move || {
            let mut peer = Peer::accept(&listener);
            script(&mut peer);
            let mut sink = [0u8; 4096];
            while matches!(peer.stream.read(&mut sink), Ok(n) if n > 0) {}
        })
    }
}

#[cfg(test)]
mod tests {
    use super::fake::*;
    use super::*;

    fn connect(addr: SocketAddr) -> Connection {
        let mut c = Connection::connect(addr, Duration::from_secs(5)).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        c
    }

    const REQUEST: &[(&str, &str)] = &[(":method", "POST"), (":path", "/x")];

    #[test]
    fn the_opening_is_the_preface_settings_and_a_bigger_connection_window() {
        let (listener, addr) = listen();
        let server = serve(listener, |peer| {
            // `accept` already checked the preface and that SETTINGS comes first.
            let (ty, _, stream, payload) = peer.read_frame().unwrap();
            assert_eq!((ty, stream), (T_WINDOW_UPDATE, 0));
            let add = u32::from_be_bytes([payload[0], payload[1], payload[2], payload[3]]);
            assert_eq!(i64::from(add), i64::from(INITIAL_WINDOW) - DEFAULT_WINDOW);
        });
        let c = connect(addr);
        drop(c);
        server.join().unwrap();
    }

    #[test]
    fn a_ping_is_answered_and_settings_are_acknowledged() {
        let (listener, addr) = listen();
        let server = serve(listener, |peer| {
            peer.send(T_PING, 0, 0, b"12345678");
            peer.send_headers(1, &[(":status", "200")], F_END_STREAM);
            while peer.pings_acked == 0 || !peer.saw_settings_ack {
                peer.step().unwrap();
            }
        });
        let mut c = connect(addr);
        let id = c.open_stream(REQUEST, true).unwrap();
        assert_eq!(id, 1);
        match c.next_event().unwrap() {
            Event::Headers {
                headers,
                end_stream,
                ..
            } => {
                assert!(end_stream);
                assert_eq!(headers, vec![(":status".to_string(), "200".to_string())]);
            }
            other => panic!("{other:?}"),
        }
        drop(c);
        server.join().unwrap();
    }

    #[test]
    fn padding_priority_and_continuation_are_taken() {
        let (listener, addr) = listen();
        let server = serve(listener, |peer| {
            peer.read_request();
            // HEADERS with PADDED and PRIORITY, split over a CONTINUATION.
            let mut block = Vec::new();
            hpack::encode_literal(&mut block, ":status", "200");
            hpack::encode_literal(&mut block, "x-a", "1");
            let (a, b) = block.split_at(5);
            let mut payload = vec![3u8]; // pad length
            payload.extend_from_slice(&[0, 0, 0, 0, 16]); // priority
            payload.extend_from_slice(a);
            payload.extend_from_slice(&[0, 0, 0]);
            peer.send(T_HEADERS, F_PADDED | F_PRIORITY, 1, &payload);
            peer.send(T_CONTINUATION, F_END_HEADERS, 1, b);
            // DATA with padding: 2 bytes of data and 4 of padding.
            peer.send(T_DATA, F_PADDED, 1, &[4, b'h', b'i', 0, 0, 0, 0]);
            peer.send(T_DATA, F_END_STREAM, 1, b"!");
        });
        let mut c = connect(addr);
        let id = c.open_stream(REQUEST, false).unwrap();
        c.send_data(id, b"x", true).unwrap();
        let seen: Vec<Event> = (0..3).map(|_| c.next_event().unwrap()).collect();
        assert_eq!(
            seen[0],
            Event::Headers {
                stream: 1,
                headers: vec![
                    (":status".to_string(), "200".to_string()),
                    ("x-a".to_string(), "1".to_string())
                ],
                end_stream: false
            }
        );
        assert_eq!(
            seen[1],
            Event::Data {
                stream: 1,
                data: b"hi".to_vec(),
                end_stream: false
            }
        );
        assert_eq!(
            seen[2],
            Event::Data {
                stream: 1,
                data: b"!".to_vec(),
                end_stream: true
            }
        );
        assert!(!c.in_flight());
        drop(c);
        server.join().unwrap();
    }

    #[test]
    fn what_is_sent_is_cut_to_the_peers_window_and_waits_for_it_to_open() {
        let (listener, addr) = listen();
        let server = serve(listener, |peer| {
            let (ty, _, _, _) = loop {
                if let Some(f) = peer.step().unwrap() {
                    break f;
                }
            };
            assert_eq!(ty, T_HEADERS);
            // Take 65535 bytes and no more, then open the window and take the rest.
            let mut got = 0usize;
            while got < 65_535 {
                if let Some((T_DATA, _, _, payload)) = peer.step().unwrap() {
                    got += payload.len();
                }
            }
            assert_eq!(
                got, 65_535,
                "the client stays within the window it was given"
            );
            peer.send(T_WINDOW_UPDATE, 0, 0, &100_000u32.to_be_bytes());
            peer.send(T_WINDOW_UPDATE, 0, 1, &100_000u32.to_be_bytes());
            let mut ended = false;
            while !ended {
                if let Some((T_DATA, flags, _, payload)) = peer.step().unwrap() {
                    got += payload.len();
                    ended = flags & F_END_STREAM != 0;
                }
            }
            assert_eq!(got, 150_000);
        });
        let mut c = connect(addr);
        let id = c.open_stream(REQUEST, false).unwrap();
        c.send_data(id, &vec![7u8; 150_000], true).unwrap();
        drop(c);
        server.join().unwrap();
    }

    #[test]
    fn data_for_a_stream_that_was_cancelled_is_still_credited() {
        let (listener, addr) = listen();
        const JUNK: usize = 700 * 1024;
        let server = serve(listener, |peer| {
            let first = peer.read_request();
            peer.send_head(first.stream);
            // The client cancels, and this peer goes on sending. Together with the answer to the
            // next request it sends more than the connection's window, so it can only finish if
            // what the client dropped was credited back.
            peer.send_data(first.stream, &vec![0u8; JUNK], 16_384, false);
            let second = peer.read_request();
            peer.send_head(second.stream);
            peer.send_data(second.stream, &vec![1u8; JUNK], 16_384, false);
            peer.send_trailers(second.stream, 0, "");
            assert!(
                peer.rst
                    .iter()
                    .any(|&(s, c)| s == first.stream && c == CANCEL)
            );
        });
        let mut c = connect(addr);
        let id = c.open_stream(REQUEST, true).unwrap();
        assert!(matches!(c.next_event().unwrap(), Event::Headers { .. }));
        c.cancel();
        assert!(!c.in_flight());
        let id2 = c.open_stream(REQUEST, true).unwrap();
        assert_eq!(id2, id + 2);
        let mut got = 0;
        loop {
            match c.next_event().unwrap() {
                Event::Data { stream, data, .. } => {
                    assert_eq!(stream, id2);
                    got += data.len();
                }
                Event::Headers {
                    end_stream: true, ..
                } => break,
                Event::Headers { .. } => {}
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(got, JUNK);
        drop(c);
        server.join().unwrap();
    }

    #[test]
    fn a_stream_the_peer_resets_ends_with_a_reset_event() {
        let (listener, addr) = listen();
        let server = serve(listener, |peer| {
            let req = peer.read_request();
            peer.send(T_RST_STREAM, 0, req.stream, &2u32.to_be_bytes());
        });
        let mut c = connect(addr);
        c.open_stream(REQUEST, true).unwrap();
        assert_eq!(c.next_event().unwrap(), Event::Reset { stream: 1, code: 2 });
        assert!(!c.in_flight());
        drop(c);
        server.join().unwrap();
    }

    #[test]
    fn goaway_eof_and_a_cut_frame_are_errors_of_their_own() {
        // GOAWAY.
        let (listener, addr) = listen();
        let server = serve(listener, |peer| {
            peer.read_request();
            let mut payload = 1u32.to_be_bytes().to_vec();
            payload.extend_from_slice(&0xbu32.to_be_bytes());
            peer.send(T_GOAWAY, 0, 0, &payload);
        });
        let mut c = connect(addr);
        c.open_stream(REQUEST, true).unwrap();
        assert!(matches!(c.next_event(), Err(Error::GoAway(0xb))));
        drop(c);
        server.join().unwrap();

        // EOF between frames.
        let (listener, addr) = listen();
        let server = serve(listener, |peer| {
            peer.read_request();
            peer.close();
        });
        let mut c = connect(addr);
        c.open_stream(REQUEST, true).unwrap();
        assert!(matches!(c.next_event(), Err(Error::Closed)));
        drop(c);
        server.join().unwrap();

        // EOF inside a frame.
        let (listener, addr) = listen();
        let server = serve(listener, |peer| {
            peer.read_request();
            let whole = frame(T_DATA, 0, 1, &[0u8; 100]);
            peer.stream.write_all(&whole[..50]).unwrap();
            peer.close();
        });
        let mut c = connect(addr);
        c.open_stream(REQUEST, true).unwrap();
        assert!(matches!(c.next_event(), Err(Error::Truncated)));
        drop(c);
        server.join().unwrap();
    }

    #[test]
    fn a_push_a_huge_frame_and_data_on_a_stream_never_opened_are_refused() {
        let cases: [fn(&mut Peer); 3] = [
            |peer| peer.send(T_PUSH_PROMISE, F_END_HEADERS, 1, &[0, 0, 0, 2]),
            |peer| {
                let mut f = frame(T_DATA, 0, 1, &[]);
                f[..3].copy_from_slice(&[0x01, 0x00, 0x00]); // 65536 bytes
                peer.stream.write_all(&f).unwrap();
            },
            |peer| peer.send(T_DATA, 0, 9, b"x"),
        ];
        for case in cases {
            let (listener, addr) = listen();
            let server = serve(listener, move |peer| {
                peer.read_request();
                case(peer);
            });
            let mut c = connect(addr);
            c.open_stream(REQUEST, true).unwrap();
            assert!(matches!(c.next_event(), Err(Error::Protocol(_))));
            drop(c);
            server.join().unwrap();
        }
    }

    #[test]
    fn stopping_from_another_thread_cancels_the_stream_and_fails_the_read() {
        let (listener, addr) = listen();
        let (told_tx, told_rx) = std::sync::mpsc::channel();
        let server = serve(listener, move |peer| {
            let req = peer.read_request();
            peer.send_head(req.stream);
            told_tx.send(()).unwrap();
            // Wait for the cancel, which is the last thing the client says.
            loop {
                match peer.step() {
                    Ok(Some((T_RST_STREAM, _, stream, payload))) => {
                        assert_eq!(stream, req.stream);
                        assert_eq!(payload, CANCEL.to_be_bytes());
                        break;
                    }
                    Ok(_) => {}
                    Err(e) => panic!("no RST_STREAM before the connection ended: {e}"),
                }
            }
        });
        let mut c = connect(addr);
        c.set_read_timeout(None).unwrap();
        c.open_stream(REQUEST, true).unwrap();
        let stopper = c.stopper();
        assert!(matches!(c.next_event().unwrap(), Event::Headers { .. }));
        let reader = std::thread::spawn(move || c.next_event());
        told_rx.recv().unwrap();
        stopper.stop();
        assert!(reader.join().unwrap().is_err());
        server.join().unwrap();
    }

    #[test]
    fn what_is_queued_while_a_send_waits_for_the_window_is_bounded() {
        let (listener, addr) = listen();
        let server = serve(listener, |peer| {
            let req_stream = loop {
                if let Some((T_HEADERS, _, stream, _)) = peer.step().unwrap() {
                    break stream;
                }
            };
            // The window for the request never opens, and this peer answers at length instead.
            // Its own writes fail once the client gives up, which is the end of the script.
            let junk = vec![0u8; 2 * MAX_PENDING_BYTES];
            let mut left = &junk[..];
            while !left.is_empty() {
                let room = peer.conn_window.min(peer.stream_window).min(16_384);
                if room <= 0 {
                    if peer.step().is_err() {
                        return;
                    }
                    continue;
                }
                let n = left.len().min(room as usize);
                if peer
                    .stream
                    .write_all(&frame(T_DATA, 0, req_stream, &left[..n]))
                    .is_err()
                {
                    return;
                }
                peer.conn_window -= n as i64;
                peer.stream_window -= n as i64;
                left = &left[n..];
            }
        });
        let mut c = connect(addr);
        let id = c.open_stream(REQUEST, false).unwrap();
        let sent = c.send_data(id, &vec![7u8; 1 << 20], true);
        assert!(matches!(sent, Err(Error::Protocol(_))), "{sent:?}");
        drop(c);
        let _ = server.join();
    }

    #[test]
    fn frames_that_carry_nothing_are_counted_too() {
        let (listener, addr) = listen();
        let server = serve(listener, |peer| {
            let req_stream = loop {
                if let Some((T_HEADERS, _, stream, _)) = peer.step().unwrap() {
                    break stream;
                }
            };
            // Empty DATA frames take no window and add no bytes, only events.
            for _ in 0..3 * MAX_PENDING_EVENTS {
                if peer
                    .stream
                    .write_all(&frame(T_DATA, 0, req_stream, &[]))
                    .is_err()
                {
                    return;
                }
            }
        });
        let mut c = connect(addr);
        let id = c.open_stream(REQUEST, false).unwrap();
        let sent = c.send_data(id, &vec![7u8; 1 << 20], true);
        assert!(matches!(sent, Err(Error::Protocol(_))), "{sent:?}");
        drop(c);
        let _ = server.join();
    }

    #[test]
    fn a_deadline_ends_a_wait_that_the_peer_keeps_alive_with_frames_that_mean_nothing() {
        let (listener, addr) = listen();
        let server = serve(listener, |peer| {
            peer.read_request();
            // A PING every 20 ms, for ever (until the client has gone).
            while peer
                .stream
                .write_all(&frame(T_PING, 0, 0, b"12345678"))
                .is_ok()
            {
                std::thread::sleep(Duration::from_millis(20));
            }
        });
        let mut c = connect(addr);
        c.open_stream(REQUEST, true).unwrap();
        c.set_deadline(Some(Instant::now() + Duration::from_millis(300)));
        let started = Instant::now();
        match c.next_event() {
            Err(Error::Io(e)) => assert!(
                matches!(
                    e.kind(),
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                ),
                "{e:?}"
            ),
            other => panic!("{other:?}"),
        }
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "{:?}",
            started.elapsed()
        );
        drop(c);
        let _ = server.join();
    }

    #[test]
    fn a_header_field_is_charged_its_overhead_in_the_pending_budget() {
        let one = Event::Headers {
            stream: 1,
            headers: vec![("a".to_string(), "b".to_string())],
            end_stream: false,
        };
        assert_eq!(one.size(), 1 + 1 + 32);
        let many = Event::Headers {
            stream: 1,
            headers: vec![(String::new(), String::new()); 1000],
            end_stream: false,
        };
        assert_eq!(many.size(), 32_000, "empty fields are not free");
    }
}
