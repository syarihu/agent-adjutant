//! A gRPC client over `h2`: the unary call and the server-streaming call, which is all the
//! Android emulator's control service needs from one.
//!
//! Hand-rolled for the reason `http.rs` is, and it is small because gRPC over HTTP/2 is: a
//! request is a POST whose body is length-prefixed messages, and a response is its messages
//! followed by trailers that carry the status. The trailers are the answer: a response that
//! ends without `grpc-status` is an error however many messages came before, and so is a stream
//! the peer reset, a `GOAWAY`, or a connection that ends mid-message. A server that refuses a
//! call at once (a bad token) sends the status in the head with nothing else — "trailers-only" —
//! and that is read as the same thing.
//!
//! Messages are never compressed: the request does not advertise `grpc-accept-encoding`, so a
//! server has no encoding to choose, and one that sets the compressed flag anyway is refused.
//!
//! A leaf: standard library and its own input (`h2`).

use crate::infra::h2::{self, Connection, Event, Stopper};
use std::collections::VecDeque;
use std::net::SocketAddr;
use std::time::Duration;

/// The longest message accepted, 16 MiB. The length in a message's prefix is the peer's number,
/// so it is checked before anything is reserved for it. A screenshot of the largest display an
/// emulator offers, as the PNG this crate asks for, is a few megabytes at the very most; the
/// raw formats are not asked for, as a 4K RGBA frame alone is 33 MB. A cap this size is
/// beyond any answer this client has a use for and still bounds what a misbehaving peer can
/// make it hold.
pub const MAX_MESSAGE: usize = 16 * 1024 * 1024;

/// The gRPC status codes this crate's callers tell apart.
pub const STATUS_OK: u32 = 0;
pub const STATUS_UNAUTHENTICATED: u32 = 16;

/// How long connecting may take. The server is on this machine.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);

/// What a call that did not succeed says, from the server's trailers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub code: u32,
    pub message: String,
}

#[derive(Debug)]
pub enum Error {
    /// The server answered, and the answer is a failure: the connection is still good.
    Status(Status),
    /// The connection failed, ended or broke the protocol: it is not usable any more.
    Transport(h2::Error),
    /// The server reset the stream (the code is HTTP/2's).
    Reset(u32),
    /// The response is not what gRPC allows.
    Protocol(&'static str),
    /// A message longer than `MAX_MESSAGE`, by the length it claimed.
    TooLarge(usize),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Status(s) if s.message.is_empty() => write!(f, "gRPC status {}", s.code),
            Error::Status(s) => write!(f, "gRPC status {}: {}", s.code, s.message),
            Error::Transport(e) => write!(f, "{e}"),
            Error::Reset(code) => write!(f, "the server reset the call (error code {code})"),
            Error::Protocol(why) => write!(f, "gRPC protocol error: {why}"),
            Error::TooLarge(n) => write!(f, "a message of {n} bytes is over the limit"),
        }
    }
}

impl std::error::Error for Error {}

impl From<h2::Error> for Error {
    fn from(e: h2::Error) -> Self {
        Error::Transport(e)
    }
}

/// One message with its 5-byte prefix: the compressed flag (0) and the length.
fn frame_message(message: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(5 + message.len());
    out.push(0);
    out.extend_from_slice(&(message.len() as u32).to_be_bytes());
    out.extend_from_slice(message);
    out
}

/// Cuts the bytes of a response body into messages. A message may arrive in any number of
/// pieces and a piece may hold several messages.
#[derive(Default)]
struct Assembler {
    buf: Vec<u8>,
}

impl Assembler {
    fn push(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    fn next(&mut self) -> Result<Option<Vec<u8>>, Error> {
        if self.buf.len() < 5 {
            return Ok(None);
        }
        if self.buf[0] != 0 {
            return Err(Error::Protocol("a compressed message"));
        }
        let len = u32::from_be_bytes([self.buf[1], self.buf[2], self.buf[3], self.buf[4]]) as usize;
        if len > MAX_MESSAGE {
            return Err(Error::TooLarge(len));
        }
        if self.buf.len() < 5 + len {
            // What is still to come is known now, so the buffer grows once rather than over
            // and over.
            self.buf.reserve(5 + len - self.buf.len());
            return Ok(None);
        }
        // Copied out at its own size and the consumed prefix drained, so that what a message keeps
        // is its own bytes and not the capacity of the buffer it came from (many small messages
        // in one frame would each hold the whole of it).
        let message = self.buf[5..5 + len].to_vec();
        self.buf.drain(..5 + len);
        if self.buf.is_empty() && self.buf.capacity() > 1 << 20 {
            self.buf = Vec::new();
        }
        Ok(Some(message))
    }

    fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }
}

/// `grpc-message` is percent-encoded text.
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        if bytes[i] == b'%'
            && let (Some(hi), Some(lo)) = (
                bytes.get(i + 1).and_then(|&b| hex(b)),
                bytes.get(i + 2).and_then(|&b| hex(b)),
            )
        {
            out.push((hi * 16 + lo) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, v)| v.as_str())
}

/// Where a response has got to.
#[derive(Default)]
struct State {
    assembler: Assembler,
    ready: VecDeque<Vec<u8>>,
    got_head: bool,
    finished: bool,
    /// The stream ended on DATA, so there will be no trailers: an error once what it held is
    /// taken.
    no_status: bool,
}

impl State {
    /// The status in the trailers (or the head, when that is all there is) ends the call.
    fn finish(&mut self, headers: &[(String, String)]) -> Result<(), Error> {
        let Some(code) = header(headers, "grpc-status") else {
            return Err(Error::Protocol("the response has no grpc-status"));
        };
        let code: u32 = code
            .trim()
            .parse()
            .map_err(|_| Error::Protocol("grpc-status is not a number"))?;
        if code != STATUS_OK {
            return Err(Error::Status(Status {
                code,
                message: percent_decode(header(headers, "grpc-message").unwrap_or("")),
            }));
        }
        if !self.assembler.is_empty() {
            return Err(Error::Protocol("the response ended inside a message"));
        }
        self.finished = true;
        Ok(())
    }

    /// The next message of the response, or `None` once it has ended with status OK.
    fn next_message(&mut self, conn: &mut Connection) -> Result<Option<Vec<u8>>, Error> {
        loop {
            if let Some(message) = self.ready.pop_front() {
                return Ok(Some(message));
            }
            if self.finished {
                return Ok(None);
            }
            if self.no_status {
                return Err(Error::Protocol("the response ended without grpc-status"));
            }
            match conn.next_event()? {
                Event::Headers {
                    headers,
                    end_stream,
                    ..
                } if !self.got_head => {
                    self.got_head = true;
                    if header(&headers, ":status") != Some("200") {
                        return Err(Error::Protocol("the HTTP status is not 200"));
                    }
                    if end_stream {
                        // Trailers-only: the status is in the head.
                        self.finish(&headers)?;
                    } else if header(&headers, "content-type")
                        .is_some_and(|t| !t.starts_with("application/grpc"))
                    {
                        return Err(Error::Protocol("the response is not gRPC"));
                    }
                }
                Event::Headers {
                    headers,
                    end_stream,
                    ..
                } => {
                    if !end_stream {
                        return Err(Error::Protocol("trailers without the end of the stream"));
                    }
                    self.finish(&headers)?;
                }
                Event::Data {
                    data, end_stream, ..
                } => {
                    if !self.got_head {
                        return Err(Error::Protocol("data before the response's head"));
                    }
                    self.assembler.push(&data);
                    while let Some(message) = self.assembler.next()? {
                        self.ready.push_back(message);
                    }
                    self.no_status = end_stream;
                }
                Event::Reset { code, .. } => return Err(Error::Reset(code)),
            }
        }
    }
}

/// A connection to one gRPC server. One call at a time: a call has to be finished (or its
/// `ServerStream` dropped) before the next is made, and then any number of calls follow one
/// another on the connection.
pub struct Client {
    conn: Connection,
    authority: String,
    /// The value of `authorization`, kept out of `Debug` and of every message.
    bearer: Option<String>,
    /// How long a unary call may take in all, or none.
    call_timeout: Option<Duration>,
}

impl Client {
    /// Connect to `addr`, sending `token` as a bearer token with every call.
    pub fn connect(addr: SocketAddr, token: Option<&str>) -> Result<Client, Error> {
        Self::connect_within(addr, token, CONNECT_TIMEOUT)
    }

    /// `connect`, giving up after `timeout` (at most the usual time).
    pub fn connect_within(
        addr: SocketAddr,
        token: Option<&str>,
        timeout: Duration,
    ) -> Result<Client, Error> {
        Ok(Client {
            conn: Connection::connect(addr, timeout.min(CONNECT_TIMEOUT))?,
            authority: addr.to_string(),
            bearer: token.map(|t| format!("Bearer {t}")),
            call_timeout: None,
        })
    }

    /// How long a read may wait for the server, or `None` for ever.
    pub fn set_read_timeout(&mut self, timeout: Option<Duration>) -> std::io::Result<()> {
        self.conn.set_read_timeout(timeout)
    }

    /// How long a unary call may take in all. A read timeout bounds each wait, which a peer that
    /// keeps sending frames of no meaning (PING, SETTINGS) can renew for ever; this does not
    /// renew. A call over it fails as a timeout, and the connection is not to be used again.
    pub fn set_call_timeout(&mut self, timeout: Option<Duration>) {
        self.call_timeout = timeout;
    }

    /// A handle that cancels the current call and closes the connection from another thread.
    pub fn stopper(&self) -> Stopper {
        self.conn.stopper()
    }

    fn start(&mut self, path: &str, request: &[u8]) -> Result<(), Error> {
        // A call that was left unfinished is cancelled, so that its stream does not go on.
        self.conn.cancel();
        let mut headers = vec![
            (":method", "POST"),
            (":scheme", "http"),
            (":path", path),
            (":authority", self.authority.as_str()),
            ("content-type", "application/grpc"),
            ("te", "trailers"),
        ];
        if let Some(bearer) = &self.bearer {
            headers.push(("authorization", bearer.as_str()));
        }
        let stream = self.conn.open_stream(&headers, false)?;
        self.conn.send_data(stream, &frame_message(request), true)?;
        Ok(())
    }

    /// A call that takes one message and answers with one. `path` is
    /// `/<package>.<Service>/<Method>`.
    pub fn unary(&mut self, path: &str, request: &[u8]) -> Result<Vec<u8>, Error> {
        self.conn
            .set_deadline(self.call_timeout.map(|t| std::time::Instant::now() + t));
        let answer = self.unary_within(path, request);
        self.conn.set_deadline(None);
        answer
    }

    fn unary_within(&mut self, path: &str, request: &[u8]) -> Result<Vec<u8>, Error> {
        self.start(path, request)?;
        let mut state = State::default();
        let Some(answer) = state.next_message(&mut self.conn)? else {
            return Err(Error::Protocol("the response has no message"));
        };
        // The trailers, which is where a failure after the message would be.
        if state.next_message(&mut self.conn)?.is_some() {
            return Err(Error::Protocol(
                "a unary response has more than one message",
            ));
        }
        Ok(answer)
    }

    /// A call that takes one message and answers with many.
    pub fn server_stream(&mut self, path: &str, request: &[u8]) -> Result<ServerStream<'_>, Error> {
        self.start(path, request)?;
        Ok(ServerStream {
            client: self,
            state: State::default(),
        })
    }
}

/// The messages of a server-streaming call, one at a time. Dropped before its end, it cancels
/// the call.
pub struct ServerStream<'a> {
    client: &'a mut Client,
    state: State,
}

impl ServerStream<'_> {
    /// The next message, or `None` when the server ended the call with status OK.
    pub fn next_message(&mut self) -> Result<Option<Vec<u8>>, Error> {
        self.state.next_message(&mut self.client.conn)
    }
}

impl Drop for ServerStream<'_> {
    fn drop(&mut self) {
        self.client.conn.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::infra::h2::fake::*;
    use std::thread::JoinHandle;

    // The constants of the frame layer the scripts need.
    const F_END_STREAM: u8 = 0x1;
    const F_END_HEADERS: u8 = 0x4;
    const T_GOAWAY: u8 = 0x7;
    const T_RST_STREAM: u8 = 0x3;
    const T_CONTINUATION: u8 = 0x9;
    const T_HEADERS: u8 = 0x1;
    const T_DATA: u8 = 0x0;

    const PATH: &str = "/test.Service/Method";

    fn client(script: impl FnOnce(&mut Peer) + Send + 'static) -> (Client, JoinHandle<()>) {
        let (listener, addr) = listen();
        let server = serve(listener, script);
        let mut client = Client::connect(addr, Some("tok")).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        (client, server)
    }

    fn finish(client: Client, server: JoinHandle<()>) {
        drop(client);
        server.join().unwrap();
    }

    #[test]
    fn a_unary_call_sends_the_headers_and_body_grpc_wants_and_calls_follow_one_another() {
        let (mut c, server) = client(|peer| {
            for n in 0..2u32 {
                let req = peer.read_request();
                assert_eq!(req.stream, 1 + 2 * n);
                let get = |name: &str| {
                    req.headers
                        .iter()
                        .find(|(k, _)| k == name)
                        .map(|(_, v)| v.clone())
                };
                assert_eq!(get(":method").as_deref(), Some("POST"));
                assert_eq!(get(":scheme").as_deref(), Some("http"));
                assert_eq!(get(":path").as_deref(), Some(PATH));
                assert!(get(":authority").unwrap().starts_with("127.0.0.1:"));
                assert_eq!(get("content-type").as_deref(), Some("application/grpc"));
                assert_eq!(get("te").as_deref(), Some("trailers"));
                assert_eq!(get("authorization").as_deref(), Some("Bearer tok"));
                assert_eq!(req.body, frame_message(format!("ping{n}").as_bytes()));
                peer.send_head(req.stream);
                peer.send_data(
                    req.stream,
                    &frame_message(format!("pong{n}").as_bytes()),
                    16_384,
                    false,
                );
                peer.send_trailers(req.stream, 0, "");
            }
        });
        assert_eq!(c.unary(PATH, b"ping0").unwrap(), b"pong0");
        assert_eq!(c.unary(PATH, b"ping1").unwrap(), b"pong1");
        finish(c, server);
    }

    #[test]
    fn an_empty_message_is_a_message() {
        let (mut c, server) = client(|peer| {
            let req = peer.read_request();
            peer.send_head(req.stream);
            peer.send_data(req.stream, &frame_message(b""), 16_384, false);
            peer.send_trailers(req.stream, 0, "");
        });
        assert_eq!(c.unary(PATH, b"").unwrap(), Vec::<u8>::new());
        finish(c, server);
    }

    #[test]
    fn a_stream_is_read_message_by_message_across_many_frames() {
        let (mut c, server) = client(|peer| {
            let req = peer.read_request();
            peer.send_head(req.stream);
            for n in 0..50u8 {
                peer.send_data(req.stream, &frame_message(&[n; 20]), 16_384, false);
            }
            peer.send_trailers(req.stream, 0, "");
        });
        let mut stream = c.server_stream(PATH, b"go").unwrap();
        for n in 0..50u8 {
            assert_eq!(stream.next_message().unwrap().unwrap(), vec![n; 20]);
        }
        assert!(stream.next_message().unwrap().is_none());
        assert!(stream.next_message().unwrap().is_none(), "and stays ended");
        drop(stream);
        finish(c, server);
    }

    #[test]
    fn a_message_split_across_frames_and_two_in_one_frame_are_cut_right() {
        let mut body = frame_message(&[1u8; 1000]);
        body.extend(frame_message(&[2u8; 10]));
        body.extend(frame_message(&[3u8; 3]));
        let sent = body.clone();
        let (mut c, server) = client(move |peer| {
            let req = peer.read_request();
            peer.send_head(req.stream);
            // Cuts inside the first prefix, inside the first body, and inside the second prefix.
            let cuts = [0, 3, 7, 500, 1007, 1010, sent.len()];
            for pair in cuts.windows(2) {
                peer.send_data(req.stream, &sent[pair[0]..pair[1]], 16_384, false);
            }
            peer.send_trailers(req.stream, 0, "");
        });
        let mut stream = c.server_stream(PATH, b"").unwrap();
        assert_eq!(stream.next_message().unwrap().unwrap(), vec![1u8; 1000]);
        assert_eq!(stream.next_message().unwrap().unwrap(), vec![2u8; 10]);
        assert_eq!(stream.next_message().unwrap().unwrap(), vec![3u8; 3]);
        assert!(stream.next_message().unwrap().is_none());
        drop(stream);
        finish(c, server);
    }

    #[test]
    fn a_message_bigger_than_the_windows_arrives_because_every_byte_is_credited() {
        // Three times the window this side advertises for a stream, so the server has to stop
        // and wait for updates three times over.
        let size = 3 * h2::INITIAL_WINDOW as usize;
        let message: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
        let sent = message.clone();
        let (mut c, server) = client(move |peer| {
            let req = peer.read_request();
            peer.send_head(req.stream);
            peer.send_data(req.stream, &frame_message(&sent), 16_384, false);
            peer.send_trailers(req.stream, 0, "");
        });
        assert!(c.unary(PATH, b"").unwrap() == message);
        finish(c, server);
    }

    #[test]
    fn a_refusal_in_the_head_is_a_status_with_its_code_and_decoded_message() {
        let (mut c, server) = client(|peer| {
            let req = peer.read_request();
            peer.send_headers(
                req.stream,
                &[
                    (":status", "200"),
                    ("content-type", "application/grpc"),
                    ("grpc-status", "16"),
                    ("grpc-message", "bad%20token%21 %E3%81%82"),
                ],
                F_END_STREAM,
            );
            // The connection is still good for the next call.
            let req = peer.read_request();
            peer.send_head(req.stream);
            peer.send_data(req.stream, &frame_message(b"ok"), 16_384, false);
            peer.send_trailers(req.stream, 0, "");
        });
        match c.unary(PATH, b"") {
            Err(Error::Status(s)) => {
                assert_eq!(s.code, STATUS_UNAUTHENTICATED);
                assert_eq!(s.message, "bad token! \u{3042}");
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(c.unary(PATH, b"").unwrap(), b"ok");
        finish(c, server);
    }

    #[test]
    fn a_failure_after_some_messages_comes_after_the_messages() {
        let (mut c, server) = client(|peer| {
            let req = peer.read_request();
            peer.send_head(req.stream);
            peer.send_data(req.stream, &frame_message(b"one"), 16_384, false);
            peer.send_trailers(req.stream, 14, "gone");
        });
        let mut stream = c.server_stream(PATH, b"").unwrap();
        assert_eq!(stream.next_message().unwrap().unwrap(), b"one");
        assert!(matches!(
            stream.next_message(),
            Err(Error::Status(Status { code: 14, .. }))
        ));
        drop(stream);
        finish(c, server);
    }

    #[test]
    fn a_reset_goaway_and_end_of_file_are_errors() {
        let (mut c, server) = client(|peer| {
            let req = peer.read_request();
            peer.send_head(req.stream);
            peer.send(T_RST_STREAM, 0, req.stream, &8u32.to_be_bytes());
        });
        assert!(matches!(c.unary(PATH, b""), Err(Error::Reset(8))));
        finish(c, server);

        let (mut c, server) = client(|peer| {
            peer.read_request();
            let mut payload = 1u32.to_be_bytes().to_vec();
            payload.extend_from_slice(&0u32.to_be_bytes());
            peer.send(T_GOAWAY, 0, 0, &payload);
        });
        assert!(matches!(
            c.unary(PATH, b""),
            Err(Error::Transport(h2::Error::GoAway(0)))
        ));
        finish(c, server);

        // The connection ends in the middle of a message: the prefix says 100 bytes, 10 came.
        let (mut c, server) = client(|peer| {
            let req = peer.read_request();
            peer.send_head(req.stream);
            let mut partial = vec![0, 0, 0, 0, 100];
            partial.extend_from_slice(&[7u8; 10]);
            peer.send_data(req.stream, &partial, 16_384, false);
            peer.close();
        });
        assert!(matches!(
            c.unary(PATH, b""),
            Err(Error::Transport(h2::Error::Closed))
        ));
        finish(c, server);
    }

    #[test]
    fn a_response_that_ends_without_a_status_or_inside_a_message_is_an_error() {
        // Trailers without grpc-status.
        let (mut c, server) = client(|peer| {
            let req = peer.read_request();
            peer.send_head(req.stream);
            peer.send_data(req.stream, &frame_message(b"x"), 16_384, false);
            peer.send_headers(req.stream, &[("x-other", "1")], F_END_STREAM);
        });
        assert!(matches!(c.unary(PATH, b""), Err(Error::Protocol(_))));
        finish(c, server);

        // The stream ends on DATA, with no trailers.
        let (mut c, server) = client(|peer| {
            let req = peer.read_request();
            peer.send_head(req.stream);
            peer.send_data(req.stream, &frame_message(b"x"), 16_384, true);
        });
        assert!(matches!(c.unary(PATH, b""), Err(Error::Protocol(_))));
        finish(c, server);

        // Status OK with half a message before it.
        let (mut c, server) = client(|peer| {
            let req = peer.read_request();
            peer.send_head(req.stream);
            peer.send_data(req.stream, &frame_message(b"whole"), 16_384, false);
            peer.send_data(req.stream, &[0, 0, 0, 0, 9, 1], 16_384, false);
            peer.send_trailers(req.stream, 0, "");
        });
        assert!(matches!(c.unary(PATH, b""), Err(Error::Protocol(_))));
        finish(c, server);

        // A trailers-only answer that is not an answer, and an HTTP status that is not 200.
        let (mut c, server) = client(|peer| {
            let req = peer.read_request();
            peer.send_headers(req.stream, &[(":status", "200")], F_END_STREAM);
        });
        assert!(matches!(c.unary(PATH, b""), Err(Error::Protocol(_))));
        finish(c, server);
        let (mut c, server) = client(|peer| {
            let req = peer.read_request();
            peer.send_headers(req.stream, &[(":status", "503")], F_END_STREAM);
        });
        assert!(matches!(c.unary(PATH, b""), Err(Error::Protocol(_))));
        finish(c, server);
    }

    #[test]
    fn a_header_block_in_pieces_is_read_as_one() {
        let (mut c, server) = client(|peer| {
            let req = peer.read_request();
            let mut block = Vec::new();
            for (n, v) in [(":status", "200"), ("content-type", "application/grpc")] {
                crate::infra::hpack::encode_literal(&mut block, n, v);
            }
            let (a, b) = block.split_at(7);
            peer.send(T_HEADERS, 0, req.stream, a);
            peer.send(T_CONTINUATION, F_END_HEADERS, req.stream, b);
            peer.send_data(req.stream, &frame_message(b"x"), 16_384, false);
            let mut block = Vec::new();
            crate::infra::hpack::encode_literal(&mut block, "grpc-status", "0");
            let (a, b) = block.split_at(4);
            peer.send(T_HEADERS, F_END_STREAM, req.stream, a);
            peer.send(T_CONTINUATION, F_END_HEADERS, req.stream, b);
        });
        assert_eq!(c.unary(PATH, b"").unwrap(), b"x");
        finish(c, server);
    }

    #[test]
    fn a_message_over_the_cap_is_refused_before_it_is_held() {
        let (mut c, server) = client(|peer| {
            let req = peer.read_request();
            peer.send_head(req.stream);
            let mut prefix = vec![0u8];
            prefix.extend_from_slice(&((MAX_MESSAGE as u32) + 1).to_be_bytes());
            peer.send(T_DATA, 0, req.stream, &prefix);
        });
        assert!(matches!(c.unary(PATH, b""), Err(Error::TooLarge(n)) if n == MAX_MESSAGE + 1));
        finish(c, server);
        // And the compressed flag.
        let (mut c, server) = client(|peer| {
            let req = peer.read_request();
            peer.send_head(req.stream);
            peer.send(T_DATA, 0, req.stream, &[1, 0, 0, 0, 1, 0]);
        });
        assert!(matches!(c.unary(PATH, b""), Err(Error::Protocol(_))));
        finish(c, server);
    }

    #[test]
    fn dropping_a_stream_cancels_it_and_the_connection_goes_on() {
        let (mut c, server) = client(|peer| {
            let first = peer.read_request();
            peer.send_head(first.stream);
            peer.send_data(first.stream, &frame_message(b"one"), 16_384, false);
            let second = peer.read_request();
            assert!(peer.rst.contains(&(first.stream, h2::CANCEL)));
            peer.send_head(second.stream);
            peer.send_data(second.stream, &frame_message(b"two"), 16_384, false);
            peer.send_trailers(second.stream, 0, "");
        });
        let mut stream = c.server_stream(PATH, b"").unwrap();
        assert_eq!(stream.next_message().unwrap().unwrap(), b"one");
        drop(stream);
        assert_eq!(c.unary(PATH, b"").unwrap(), b"two");
        finish(c, server);
    }

    #[test]
    fn a_stream_is_stopped_from_another_thread() {
        let (told_tx, told_rx) = std::sync::mpsc::channel();
        let (mut c, server) = client(move |peer| {
            let req = peer.read_request();
            peer.send_head(req.stream);
            peer.send_data(req.stream, &frame_message(b"frame"), 16_384, false);
            told_tx.send(()).unwrap();
            loop {
                match peer.step() {
                    Ok(Some((T_RST_STREAM, _, stream, payload))) => {
                        assert_eq!(stream, req.stream);
                        assert_eq!(payload, h2::CANCEL.to_be_bytes());
                        return;
                    }
                    Ok(_) => {}
                    Err(e) => panic!("no RST_STREAM before the connection ended: {e}"),
                }
            }
        });
        c.set_read_timeout(None).unwrap();
        let stopper = c.stopper();
        let (got_tx, got_rx) = std::sync::mpsc::channel();
        let reader = std::thread::spawn(move || {
            let mut stream = c.server_stream(PATH, b"").unwrap();
            let mut seen = 0;
            let end = loop {
                match stream.next_message() {
                    Ok(Some(_)) => {
                        seen += 1;
                        got_tx.send(()).unwrap();
                    }
                    other => break other,
                }
            };
            (seen, end.is_err())
        });
        got_rx.recv().unwrap();
        told_rx.recv().unwrap();
        stopper.stop();
        assert_eq!(reader.join().unwrap(), (1, true));
        server.join().unwrap();
    }

    #[test]
    fn a_unary_call_has_a_deadline_that_frames_of_no_meaning_do_not_renew() {
        let (mut c, server) = client(|peer| {
            peer.read_request();
            use std::io::Write;
            while peer
                .stream
                .write_all(&crate::infra::h2::fake::ping_frame())
                .is_ok()
            {
                std::thread::sleep(Duration::from_millis(20));
            }
        });
        c.set_call_timeout(Some(Duration::from_millis(300)));
        let started = std::time::Instant::now();
        match c.unary(PATH, b"") {
            Err(Error::Transport(h2::Error::Io(e))) => {
                assert!(matches!(
                    e.kind(),
                    std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                ))
            }
            other => panic!("{other:?}"),
        }
        assert!(started.elapsed() < Duration::from_secs(3));
        finish(c, server);
    }

    #[test]
    fn many_small_messages_in_one_piece_do_not_each_hold_the_piece() {
        let mut body = Vec::new();
        for n in 0..2000u32 {
            body.extend(frame_message(&n.to_be_bytes()));
        }
        let mut assembler = Assembler::default();
        assembler.push(&body);
        let mut count = 0;
        while let Some(message) = assembler.next().unwrap() {
            assert_eq!(message, (count as u32).to_be_bytes());
            assert!(message.capacity() <= 16, "{}", message.capacity());
            count += 1;
        }
        assert_eq!(count, 2000);
        assert!(assembler.is_empty());
    }
}
