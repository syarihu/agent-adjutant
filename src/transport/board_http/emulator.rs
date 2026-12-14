//! The Android emulators a board can show, over a WebSocket: the list of them, and the screen of
//! one with the touches and keys that go the other way.
//!
//! The page names an emulator by an id from the list and nothing more. The port and the token
//! of its control service come from the emulator's own announcement file, are used here, and
//! never leave this process; the connection is always to the loopback interface. So a page can
//! make the server dial whatever it likes no more than it can name a file.
//!
//! One WebSocket is one view of one emulator, and is served by three threads and two gRPC
//! connections, because each blocks on something else:
//!
//! - the connection's own thread reads the page and sends what it asks for — touches and keys —
//!   over the *input* connection, one call at a time, so that they reach the emulator in the
//!   order they were made;
//! - the *reader* owns the *screen* connection and reads its stream of pictures, which it hands
//!   to the writer through a mailbox that holds the latest one only;
//! - the *writer* sends what the mailbox holds, so that a page that is slow to read costs older
//!   pictures, never the emulator's stream, and never the touches.
//!
//! When the page asks for another size the screen connection is thrown away and a new one is
//! opened, as a cancelled stream cannot be taken up again. Whatever ends the view — the page
//! closing, an error, a new size — lifts a finger that is down first, and then cancels the
//! stream (`RST_STREAM`) and closes both connections, so that the emulator is never left
//! holding a touch or a stream for a page that is gone.
//!
//! The close codes the page is told, beside the standard ones, in the 4000 range that is for
//! applications (4404 and 4410 are the terminal's too, for the same two meanings):
//!
//! - 4404: the emulator is not in the list any more (its process or its file is gone);
//! - 4401: the emulator refused the token (gRPC `UNAUTHENTICATED`);
//! - 4503: it could not be reached, or it does not offer control (no port or token announced);
//! - 4410: it was there and has gone, or failed while the view ran (its stream ended, an input call failed, it sent `GOAWAY` or reset the call, or
//!   the connection broke).
//!
//! Everything the page can send is a short JSON text message (WebSocket messages are capped
//! by `ws::MAX_MESSAGE`): `size`, `touch`, `key` (a word of the fixed table in `emulator::Key`),
//! `text` (typed) and `paste` (put on the emulator's clipboard and pasted); anything else is
//! ignored, as is a text or a paste that is empty or longer than its cap.

use crate::infra::http::Request;
use std::io::{BufReader, Write};
use std::net::TcpStream;

#[cfg(unix)]
pub(super) use imp::serve;

#[cfg(not(unix))]
pub(super) fn serve(
    _req: &Request,
    mut stream: TcpStream,
    _reader: BufReader<TcpStream>,
) -> std::io::Result<()> {
    crate::infra::http::json(&mut stream, 404, r#"{"error":"no such route"}"#)
}

#[cfg(unix)]
mod imp {
    use super::*;
    use crate::infra::emulator::{self, Control, Device, Emulator, Key};
    use crate::infra::grpc;
    use crate::infra::h2::Stopper;
    use crate::infra::ws;
    use serde_json::json;
    use std::collections::VecDeque;
    use std::io::Read;
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicUsize, Ordering};
    use std::sync::{Arc, Condvar, Mutex};
    use std::thread::JoinHandle;
    use std::time::{Duration, Instant};

    /// Views open at once, over every board: each is three threads and two connections to an
    /// emulator, and a stream of pictures that costs the emulator to encode.
    const MAX_SCREENS: usize = 4;
    static OPEN: AtomicUsize = AtomicUsize::new(0);
    /// Numbers the fingers of the views of this process, so that two views of one emulator (two
    /// windows of the board) never press and lift each other's. The emulator takes any
    /// non-negative number and maps it to a slot of its own.
    static NEXT_FINGER: AtomicI32 = AtomicI32::new(1);

    const CLOSE_NOT_FOUND: u16 = 4404;
    const CLOSE_UNAUTHENTICATED: u16 = 4401;
    const CLOSE_UNREACHABLE: u16 = 4503;
    const CLOSE_GONE: u16 = 4410;

    /// The size of the pictures asked for when the page does not say.
    const DEFAULT_SIZE: (u32, u32) = (360, 640);
    /// The smallest and largest a picture may be asked to be, before it is cut to the display.
    const MIN_SIDE: u32 = 16;
    const MAX_SIDE: u32 = 4096;

    /// How long the emulator may take to answer a touch, a key or the status: each wait, and the call as a whole, which
    /// is checked as each frame is read (a frame that trickles in a little at a time can outlast it). It is on this
    /// machine: an answer that takes this long is not coming.
    const CALL_TIMEOUT: Duration = Duration::from_secs(10);

    /// The most a `text` may be, in UTF-8 bytes: a typed key or a word of an input method.
    const MAX_TEXT_BYTES: usize = 1024;
    /// The most a `paste` may be, in UTF-8 bytes. It travels in one WebSocket message, which is
    /// capped at 1 MiB, with room to spare for the JSON escaping.
    const MAX_PASTE_BYTES: usize = 64 * 1024;

    /// The least time between one clipboard paste's `Paste` key and the next `setClipboard`.
    /// Measured on an emulator: `setClipboard` followed at once by `Paste`, repeated, made six
    /// in a row all paste the last text, as the emulator reads the clipboard after the key has
    /// been answered; with 150 ms after each `Paste` they came in order, with 50 ms they did not.
    /// `getClipboard` answers at once and does not tell when it is safe. This is twice what worked.
    const PASTE_GAP: Duration = Duration::from_millis(300);

    /// Silence this long is answered with a ping, and three in a row end the connection (as the
    /// terminal's does): a page that is looking at a still screen sends nothing.
    const KEEPALIVE: Duration = Duration::from_secs(30);

    /// A slot among `max` of `open`, given back when this goes out of scope.
    struct Slot(&'static AtomicUsize);

    impl Slot {
        fn take(open: &'static AtomicUsize, max: usize) -> Option<Slot> {
            // A compare_exchange loop, as the terminal's, so that it builds on older stable too.
            let mut n = open.load(Ordering::SeqCst);
            while n < max {
                match open.compare_exchange_weak(n, n + 1, Ordering::SeqCst, Ordering::SeqCst) {
                    Ok(_) => return Some(Slot(open)),
                    Err(now) => n = now,
                }
            }
            None
        }
    }

    impl Drop for Slot {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::SeqCst);
        }
    }

    /// What the socket is written through: the connection's thread answers pings, the writer
    /// sends pictures, and a frame must not be cut into by another's.
    type Wire = Arc<Mutex<TcpStream>>;

    fn send(wire: &Wire, frame: &[u8]) -> std::io::Result<()> {
        let mut stream = wire.lock().unwrap_or_else(|e| e.into_inner());
        stream.write_all(frame)?;
        stream.flush()
    }

    fn shutdown(wire: &Wire) {
        if let Ok(stream) = wire.lock() {
            let _ = stream.shutdown(std::net::Shutdown::Both);
        }
    }

    // ── the list ─────────────────────────────────────────────────────

    // ── the handshake ────────────────────────────────────────────────

    pub(in crate::transport::board_http) fn serve(
        req: &Request,
        stream: TcpStream,
        reader: BufReader<TcpStream>,
    ) -> std::io::Result<()> {
        serve_in(
            emulator::default_dir().as_deref(),
            &OPEN,
            req,
            stream,
            reader,
        )
    }

    /// Answer the handshake for the emulator the request names in a fresh listing of `dir`, and
    /// relay it. An id that is not one, or names nothing, is refused before the handshake.
    fn serve_in(
        dir: Option<&Path>,
        open: &'static AtomicUsize,
        req: &Request,
        mut stream: TcpStream,
        mut reader: BufReader<TcpStream>,
    ) -> std::io::Result<()> {
        let refuse = |stream: &mut TcpStream, status: u16, why: &str| {
            crate::infra::http::json(stream, status, &json!({ "error": why }).to_string())
        };
        let accept = match ws::accept_key(&req.headers) {
            Ok(accept) => accept,
            Err(why) => return refuse(&mut stream, 400, why),
        };
        let Some(id) = req.param("id").filter(|id| emulator::valid_id(id)) else {
            return refuse(&mut stream, 400, "an emulator id is required");
        };
        let Some(dir) = dir else {
            return refuse(&mut stream, 404, "no such emulator");
        };
        let found = match emulator::find(dir, id) {
            Ok(Some(found)) => found,
            Ok(None) => return refuse(&mut stream, 404, "no such emulator"),
            Err(_) => return refuse(&mut stream, 500, "cannot read the emulators' directory"),
        };
        let Some(_slot) = Slot::take(open, MAX_SCREENS) else {
            return refuse(&mut stream, 503, "too many open emulator views");
        };
        // From here on the socket carries frames, for as long as the page keeps the view open.
        stream.set_read_timeout(Some(KEEPALIVE))?;
        stream.set_write_timeout(Some(KEEPALIVE))?;
        stream.set_nodelay(true)?;
        stream.write_all(ws::handshake_response(&accept).as_bytes())?;
        let wire: Wire = Arc::new(Mutex::new(stream));

        let size = match (side(req, "w"), side(req, "h")) {
            (Some(w), Some(h)) => (w, h),
            _ => DEFAULT_SIZE,
        };
        match Session::open(&found, dir, size, &wire) {
            Ok(session) => session.run(&wire, &mut reader),
            Err((code, why)) => {
                let _ = send(&wire, &ws::encode_close(code, &why));
                refuse_gracefully(&wire, &mut reader);
                Ok(())
            }
        }
    }

    fn side(req: &Request, name: &str) -> Option<u32> {
        req.param(name)?.parse::<u32>().ok()
    }

    /// After a close frame that refuses the view: what the page sent last may still be on its
    /// way, and closing with it unread resets the connection, which can take the close frame
    /// with it. So the sending side is shut, and what the page sends is read until it closes.
    fn refuse_gracefully(wire: &Wire, reader: &mut BufReader<TcpStream>) {
        let drained = {
            let stream = wire.lock().unwrap_or_else(|e| e.into_inner());
            let _ = stream.shutdown(std::net::Shutdown::Write);
            stream.set_read_timeout(Some(Duration::from_secs(1)))
        };
        if drained.is_err() {
            return;
        }
        let mut buf = [0u8; 1024];
        let until = std::time::Instant::now() + Duration::from_secs(2);
        while std::time::Instant::now() < until && matches!(reader.read(&mut buf), Ok(n) if n > 0) {
        }
    }

    // ── what the page says ───────────────────────────────────────────

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Phase {
        Down,
        Move,
        Up,
        Cancel,
    }

    #[derive(Debug, Clone, PartialEq)]
    enum Input {
        /// The size the page's canvas is drawn at, in pixels.
        Size(u32, u32),
        /// One finger, at a point of the picture as a fraction of its width and height.
        Touch(Phase, f64, f64),
        Key(Key),
        /// Characters to type.
        Text(String),
        /// Characters to put on the clipboard and paste.
        Paste(String),
    }

    /// A control message from the page, or `None` for any other.
    fn parse_control(text: &str) -> Option<Input> {
        let value: serde_json::Value = serde_json::from_str(text).ok()?;
        match value.get("type")?.as_str()? {
            "size" => {
                let (w, h) = (number(value.get("w")?)?, number(value.get("h")?)?);
                // Clamped to a range here, and to the display when it is used.
                Some(Input::Size(
                    w.clamp(f64::from(MIN_SIDE), f64::from(MAX_SIDE)) as u32,
                    h.clamp(f64::from(MIN_SIDE), f64::from(MAX_SIDE)) as u32,
                ))
            }
            "touch" => {
                let phase = match value.get("phase")?.as_str()? {
                    "down" => Phase::Down,
                    "move" => Phase::Move,
                    "up" => Phase::Up,
                    "cancel" => Phase::Cancel,
                    _ => return None,
                };
                Some(Input::Touch(
                    phase,
                    number(value.get("x")?)?,
                    number(value.get("y")?)?,
                ))
            }
            "key" => Some(Input::Key(Key::parse(value.get("key")?.as_str()?)?)),
            "text" => Some(Input::Text(text_of(&value, MAX_TEXT_BYTES)?)),
            "paste" => Some(Input::Paste(text_of(&value, MAX_PASTE_BYTES)?)),
            _ => None,
        }
    }

    /// The `text` of a message: a string that is not empty and has at most `max` bytes.
    fn text_of(value: &serde_json::Value, max: usize) -> Option<String> {
        let text = value.get("text")?.as_str()?;
        (!text.is_empty() && text.len() <= max).then(|| text.to_string())
    }

    /// Whether `sendKey` can type this text: only printable ASCII gets through it, and the
    /// emulator drops the rest without an error, so anything else goes by the clipboard.
    fn types_directly(text: &str) -> bool {
        text.bytes().all(|b| (0x20..=0x7e).contains(&b))
    }

    /// How much longer to wait before the next clipboard paste, given when the last one's
    /// `Paste` key was sent: nothing for the first.
    fn paste_wait(last: Option<Instant>, now: Instant) -> Duration {
        match last {
            Some(at) => PASTE_GAP.saturating_sub(now.saturating_duration_since(at)),
            None => Duration::ZERO,
        }
    }

    /// A finite number; JSON has no other kind, but a large integer may not be an `f64` exactly,
    /// which is of no matter for a size or a point.
    fn number(value: &serde_json::Value) -> Option<f64> {
        value.as_f64().filter(|n| n.is_finite())
    }

    /// The size of picture to ask for: what the page's canvas is, cut to the display's longer
    /// side (an emulator does not make a picture larger than its screen worth) and to the
    /// bounds.
    fn stream_size(device: Device, size: (u32, u32)) -> (u32, u32) {
        let cap = device.width.max(device.height).clamp(MIN_SIDE, MAX_SIDE);
        (size.0.clamp(MIN_SIDE, cap), size.1.clamp(MIN_SIDE, cap))
    }

    /// A point of the picture as a fraction (0 to 1 across and down) in device pixels, which is
    /// what the emulator takes, kept inside the display. A fraction outside 0 to 1, or not a
    /// number, is cut to the nearest edge.
    ///
    /// `rotation` is the picture's, as the emulator numbers it. A rotated picture is the device
    /// turned, and touches are given in the device's own, unturned pixels, so the point is turned
    /// back. The directions of the turns are what the emulator's numbering suggests and are not
    /// checked against an emulator that has been rotated.
    fn to_device(device: Device, rotation: u32, x: f64, y: f64) -> (i32, i32) {
        let unit = |v: f64| {
            if v.is_finite() {
                v.clamp(0.0, 1.0)
            } else {
                0.0
            }
        };
        let (u, v) = (unit(x), unit(y));
        let (nx, ny) = match rotation {
            1 => (1.0 - v, u),
            2 => (1.0 - u, 1.0 - v),
            3 => (v, 1.0 - u),
            _ => (u, v),
        };
        let at = |n: f64, side: u32| {
            let last = f64::from(side.saturating_sub(1));
            ((n * last).round() as i32).clamp(0, last as i32)
        };
        (at(nx, device.width), at(ny, device.height))
    }

    // ── what the emulator says ───────────────────────────────────────

    /// The close for a call that failed while the view was being opened. The reason is a fixed
    /// word for its kind: nothing the emulator said (a gRPC message, an error's text) is passed
    /// on to the page.
    fn open_close(e: &grpc::Error) -> (u16, String) {
        match e {
            grpc::Error::Status(s) if s.code == grpc::STATUS_UNAUTHENTICATED => (
                CLOSE_UNAUTHENTICATED,
                "the emulator refused the token".to_string(),
            ),
            _ => (CLOSE_UNREACHABLE, "cannot reach the emulator".to_string()),
        }
    }

    /// The close for a call that failed once the view was running: the emulator went. Fixed
    /// words too.
    fn run_close(e: &grpc::Error) -> (u16, String) {
        match e {
            grpc::Error::Status(s) if s.code == grpc::STATUS_UNAUTHENTICATED => (
                CLOSE_UNAUTHENTICATED,
                "the emulator refused the token".to_string(),
            ),
            _ => (CLOSE_GONE, "the emulator went away".to_string()),
        }
    }

    // ── the mailbox ──────────────────────────────────────────────────

    /// Between the reader and the writer: texts to send in order, and the one picture that is the
    /// latest. A picture that arrives while another waits replaces it.
    #[derive(Default)]
    struct Mailbox {
        state: Mutex<MailState>,
        ready: Condvar,
    }

    #[derive(Default)]
    struct MailState {
        texts: VecDeque<String>,
        picture: Option<Vec<u8>>,
        closed: bool,
    }

    /// Notes of the screen's state are a handful; a page that is not reading must not make them
    /// pile up.
    const MAX_NOTES: usize = 16;

    impl Mailbox {
        fn lock(&self) -> std::sync::MutexGuard<'_, MailState> {
            self.state.lock().unwrap_or_else(|e| e.into_inner())
        }

        fn text(&self, text: String) {
            let mut state = self.lock();
            if state.texts.len() >= MAX_NOTES {
                state.texts.pop_front();
            }
            state.texts.push_back(text);
            self.ready.notify_one();
        }

        fn picture(&self, png: Vec<u8>) {
            self.lock().picture = Some(png);
            self.ready.notify_one();
        }

        /// The display went off: a picture that has not been sent is of a screen that is not
        /// there, and must not follow the note.
        fn display_off(&self, text: String) {
            let mut state = self.lock();
            state.picture = None;
            if state.texts.len() >= MAX_NOTES {
                state.texts.pop_front();
            }
            state.texts.push_back(text);
            self.ready.notify_one();
        }

        fn close(&self) {
            self.lock().closed = true;
            self.ready.notify_all();
        }

        /// What is to be sent next, waiting for it; `None` once closed.
        fn take(&self) -> Option<(Vec<String>, Option<Vec<u8>>)> {
            let mut state = self.lock();
            loop {
                if state.closed {
                    return None;
                }
                if !state.texts.is_empty() || state.picture.is_some() {
                    let texts = state.texts.drain(..).collect();
                    return Some((texts, state.picture.take()));
                }
                state = self.ready.wait(state).unwrap_or_else(|e| e.into_inner());
            }
        }
    }

    fn display_text(on: bool) -> String {
        json!({ "type": "display", "on": on }).to_string()
    }

    fn device_text(device: Device, rotation: u32) -> String {
        json!({ "type": "device", "w": device.width, "h": device.height, "rotation": rotation })
            .to_string()
    }

    // ── the view ─────────────────────────────────────────────────────

    /// What the three threads share.
    struct Shared {
        wire: Wire,
        /// Set by whoever sends the close frame, so that it is sent once.
        closing: AtomicBool,
        mailbox: Mailbox,
        /// The rotation of the latest picture, for the touches.
        rotation: AtomicU32,
        /// Whether the page was last told the display is off. It is the connection's, not a
        /// reader's: a reader that starts again (a new size) must not say what the page was
        /// told already, nor leave it unsaid that the display came back meanwhile.
        display_off: AtomicBool,
    }

    impl Shared {
        /// Tell the page why the view ends, once, and close the socket, which ends whoever
        /// reads it.
        fn close(&self, code: u16, why: &str) {
            // The close frame and the shutdown are one step under the lock the frames are written
            // with. Whoever takes the lock first wins the swap and writes the frame; one that comes
            // after finds it claimed and only shuts, which is then after the frame.
            let stream = self.wire.lock().unwrap_or_else(|e| e.into_inner());
            if !self.closing.swap(true, Ordering::SeqCst) {
                let mut writer: &TcpStream = &stream;
                let _ = writer.write_all(&ws::encode_close(code, why));
                let _ = writer.flush();
            }
            let _ = stream.shutdown(std::net::Shutdown::Both);
        }

        /// A write failed: the page is gone or too slow, and a frame may have been written in
        /// part, so nothing more can be written to the socket. No frame is sent; the socket is
        /// shut, which ends the thread that reads the page, and the view's end runs as for any.
        fn abort(&self) {
            let stream = self.wire.lock().unwrap_or_else(|e| e.into_inner());
            self.closing.store(true, Ordering::SeqCst);
            let _ = stream.shutdown(std::net::Shutdown::Both);
        }

        /// Write a frame of the stream (a picture, a note), unless the close frame has been
        /// claimed. `closing` is read under the lock the frame is written with, and the close
        /// frame is written under it too, so nothing of the stream follows the close frame.
        fn send_open(&self, frame: &[u8]) -> std::io::Result<()> {
            let mut stream = self.wire.lock().unwrap_or_else(|e| e.into_inner());
            if self.closing.load(Ordering::SeqCst) {
                return Err(std::io::ErrorKind::BrokenPipe.into());
            }
            let written = stream.write_all(frame).and_then(|()| stream.flush());
            if written.is_err() {
                // A frame may be half written: nothing may follow it. The view is marked closed
                // and the socket shut while this lock is still held, so that no pong or close
                // frame is written into the rest of it.
                self.closing.store(true, Ordering::SeqCst);
                let _ = stream.shutdown(std::net::Shutdown::Both);
            }
            written
        }
    }

    /// The screen connection and the thread that reads it.
    struct Screen {
        stop: Arc<AtomicBool>,
        stopper: Stopper,
        thread: JoinHandle<()>,
    }

    impl Screen {
        fn start(
            control: &Control,
            device: Device,
            size: (u32, u32),
            shared: &Arc<Shared>,
        ) -> Result<Screen, grpc::Error> {
            let client = emulator::connect(control)?;
            let stopper = client.stopper();
            let stop = Arc::new(AtomicBool::new(false));
            let (width, height) = stream_size(device, size);
            // Fallible: a thread that cannot be made is an error of opening the screen (which ends the view by its normal way),
            // not a panic that leaves the writer and the page's socket behind.
            let thread = {
                let (stop, shared) = (Arc::clone(&stop), Arc::clone(shared));
                std::thread::Builder::new()
                    .spawn(move || read_screen(client, device, (width, height), &stop, &shared))
                    .map_err(|e| grpc::Error::Transport(crate::infra::h2::Error::Io(e)))?
            };
            Ok(Screen {
                stop,
                stopper,
                thread,
            })
        }

        /// Cancel the stream, close the connection and wait for the reader to be done.
        fn stop(self) {
            self.stop.store(true, Ordering::SeqCst);
            self.stopper.stop();
            let _ = self.thread.join();
        }
    }

    /// Read pictures until the stream ends, and put each in the mailbox. An end that nobody
    /// asked for is the view's end.
    fn read_screen(
        mut client: grpc::Client,
        device: Device,
        (width, height): (u32, u32),
        stop: &AtomicBool,
        shared: &Shared,
    ) {
        let outcome = (|| {
            let mut screen = emulator::stream_screen(&mut client, width, height)?;
            let mut rotation = None;
            while let Some(frame) = screen.next_frame()? {
                if frame.is_blank() {
                    if !shared.display_off.swap(true, Ordering::SeqCst) {
                        shared.mailbox.display_off(display_text(false));
                    }
                    continue;
                }
                if shared.display_off.swap(false, Ordering::SeqCst) {
                    shared.mailbox.text(display_text(true));
                }
                if rotation != Some(frame.rotation) {
                    rotation = Some(frame.rotation);
                    shared.rotation.store(frame.rotation, Ordering::SeqCst);
                    shared.mailbox.text(device_text(device, frame.rotation));
                }
                shared.mailbox.picture(frame.png);
            }
            Ok::<(), grpc::Error>(())
        })();
        // Stopped on purpose: the connection was shut under it, which is what it reports.
        if stop.load(Ordering::SeqCst) {
            return;
        }
        let (code, why) = match outcome {
            Ok(()) => (CLOSE_GONE, "the emulator ended the stream".to_string()),
            Err(e) => run_close(&e),
        };
        shared.close(code, &why);
    }

    /// Sends what the mailbox holds, texts first, until it is closed or the page cannot be
    /// written to.
    fn write_screen(shared: &Shared) {
        while let Some((texts, picture)) = shared.mailbox.take() {
            let notes = texts.iter().map(|t| ws::encode(ws::OP_TEXT, t.as_bytes()));
            let picture = picture.map(|png| ws::encode(ws::OP_BINARY, &png));
            for frame in notes.chain(picture) {
                if shared.send_open(&frame).is_err() {
                    // The view ends: see `Shared::abort`.
                    shared.abort();
                    return;
                }
            }
        }
    }

    /// One finger, as the emulator has been told of it.
    #[derive(Default)]
    struct Pointer {
        /// Where the finger is, while it is down.
        down: Option<(i32, i32)>,
        /// A move that has not been sent: only the latest is kept.
        pending: Option<(i32, i32)>,
    }

    struct Session {
        control: Control,
        device: Device,
        input: grpc::Client,
        shared: Arc<Shared>,
        screen: Option<Screen>,
        size: (u32, u32),
        pointer: Pointer,
        /// When this view last pressed `Paste`: see `PASTE_GAP`.
        last_paste: Option<Instant>,
        /// The number of this view's finger.
        finger: i32,
        writer: Option<JoinHandle<()>>,
    }

    impl Session {
        /// Connect to the emulator, ask it for the display's size and start the screen, or say
        /// why not as a close code.
        fn open(
            found: &Emulator,
            dir: &Path,
            size: (u32, u32),
            wire: &Wire,
        ) -> Result<Session, (u16, String)> {
            let Some(control) = found.control.clone() else {
                return Err((
                    CLOSE_UNREACHABLE,
                    "this emulator does not offer remote control".to_string(),
                ));
            };
            let gone = |e: &grpc::Error| {
                // A connection that fails may be an emulator that has just exited.
                if matches!(emulator::find(dir, &found.id), Ok(None)) {
                    (CLOSE_NOT_FOUND, "no such emulator".to_string())
                } else {
                    open_close(e)
                }
            };
            let mut input = emulator::connect(&control).map_err(|e| gone(&e))?;
            input
                .set_read_timeout(Some(CALL_TIMEOUT))
                .map_err(|_| (CLOSE_UNREACHABLE, "cannot reach the emulator".to_string()))?;
            // And the whole of a call, which the read timeout does not bound: an emulator that
            // keeps sending frames that mean nothing would hold this thread, the way out and the
            // slot for ever.
            input.set_call_timeout(Some(CALL_TIMEOUT));
            let device = emulator::status(&mut input).map_err(|e| gone(&e))?;
            let shared = Arc::new(Shared {
                wire: Arc::clone(wire),
                closing: AtomicBool::new(false),
                mailbox: Mailbox::default(),
                rotation: AtomicU32::new(0),
                display_off: AtomicBool::new(false),
            });
            let screen = Screen::start(&control, device, size, &shared).map_err(|e| gone(&e))?;
            let writer = {
                let shared = Arc::clone(&shared);
                std::thread::spawn(move || write_screen(&shared))
            };
            Ok(Session {
                control,
                device,
                input,
                shared,
                screen: Some(screen),
                size,
                pointer: Pointer::default(),
                last_paste: None,
                finger: NEXT_FINGER.fetch_add(1, Ordering::SeqCst) & i32::MAX,
                writer: Some(writer),
            })
        }

        fn point(&self, x: f64, y: f64) -> (i32, i32) {
            to_device(
                self.device,
                self.shared.rotation.load(Ordering::SeqCst),
                x,
                y,
            )
        }

        fn touch(&mut self, x: i32, y: i32, down: bool) -> Result<(), grpc::Error> {
            emulator::send_touch(&mut self.input, self.finger, x, y, down)
        }

        /// Send the move that was held back, if there is one.
        fn flush_move(&mut self) -> Result<(), grpc::Error> {
            if let Some((x, y)) = self.pointer.pending.take()
                && self.pointer.down.is_some()
            {
                self.pointer.down = Some((x, y));
                self.touch(x, y, true)?;
            }
            Ok(())
        }

        /// Lift a finger that is down, where it was last: the emulator would otherwise hold the
        /// touch for as long as it runs.
        fn lift(&mut self) -> Result<(), grpc::Error> {
            let at = self.pointer.pending.take().or(self.pointer.down.take());
            self.pointer.down = None;
            match at {
                Some((x, y)) => self.touch(x, y, false),
                None => Ok(()),
            }
        }

        /// Put `text` on the emulator's clipboard and paste it. Waits first until `PASTE_GAP` has
        /// passed since the last paste, so that this one's text is not read in place of an
        /// earlier one's.
        fn paste(&mut self, text: &str) -> Result<(), grpc::Error> {
            let wait = paste_wait(self.last_paste, Instant::now());
            if !wait.is_zero() {
                std::thread::sleep(wait);
            }
            emulator::set_clipboard(&mut self.input, text)?;
            emulator::send_key(&mut self.input, Key::Paste)?;
            self.last_paste = Some(Instant::now());
            Ok(())
        }

        /// Do what the page said. A move is held back so that only the latest of a run of them
        /// is sent (`flush_move`, before whatever comes next that is not one); a finger going
        /// down or up is always sent.
        fn apply(&mut self, message: Input) -> Result<(), grpc::Error> {
            match message {
                Input::Touch(Phase::Move, x, y) => {
                    if self.pointer.down.is_some() {
                        self.pointer.pending = Some(self.point(x, y));
                    }
                }
                Input::Touch(Phase::Down, x, y) => {
                    self.flush_move()?;
                    let (x, y) = self.point(x, y);
                    self.pointer.down = Some((x, y));
                    self.touch(x, y, true)?;
                }
                Input::Touch(Phase::Up, x, y) => {
                    self.flush_move()?;
                    if self.pointer.down.is_some() {
                        let (x, y) = self.point(x, y);
                        self.pointer = Pointer::default();
                        self.touch(x, y, false)?;
                    }
                }
                Input::Touch(Phase::Cancel, ..) => {
                    self.flush_move()?;
                    self.lift()?;
                }
                Input::Key(key) => {
                    self.flush_move()?;
                    emulator::send_key(&mut self.input, key)?;
                }
                Input::Text(text) => {
                    self.flush_move()?;
                    if types_directly(&text) {
                        emulator::send_text(&mut self.input, &text)?;
                    } else {
                        self.paste(&text)?;
                    }
                }
                Input::Paste(text) => {
                    self.flush_move()?;
                    self.paste(&text)?;
                }
                // Applied once the whole batch has been read: see `restart`.
                Input::Size(..) => {}
            }
            Ok(())
        }

        /// Open the screen again at another size. A finger that is down is lifted first, as the
        /// page's picture under it is about to change. `Ok(false)` is a view that has closed
        /// meanwhile: nothing more is to be sent for it.
        fn restart(&mut self, size: (u32, u32)) -> Result<bool, (u16, String)> {
            let wanted = stream_size(self.device, size);
            if wanted == stream_size(self.device, self.size) {
                self.size = size;
                return Ok(true);
            }
            self.lift().map_err(|e| run_close(&e))?;
            if let Some(screen) = self.screen.take() {
                screen.stop();
            }
            self.size = size;
            // A view that has been closed meanwhile does not get a stream.
            if self.shared.closing.load(Ordering::SeqCst) {
                return Ok(false);
            }
            let screen = Screen::start(&self.control, self.device, size, &self.shared)
                .map_err(|e| open_close(&e))?;
            self.screen = Some(screen);
            Ok(true)
        }

        /// Read the page until it or the emulator ends the view, then take everything down.
        fn run(mut self, wire: &Wire, reader: &mut BufReader<TcpStream>) -> std::io::Result<()> {
            let failure = self.serve_page(reader);
            if let Some((code, why)) = failure {
                self.shared.close(code, &why);
            }
            // The one place this ends, however it got here: a finger is lifted, the stream
            // is cancelled and the connections are closed.
            let _ = self.lift();
            if let Some(screen) = self.screen.take() {
                screen.stop();
            }
            self.shared.mailbox.close();
            if let Some(writer) = self.writer.take() {
                let _ = writer.join();
            }
            shutdown(wire);
            Ok(())
        }

        /// The page's side of the connection. `Some` is a close to tell the page, `None` is an
        /// end that has been told already (or one the page asked for).
        fn serve_page(&mut self, reader: &mut BufReader<TcpStream>) -> Option<(u16, String)> {
            let mut decoder = ws::Decoder::new();
            let mut buf = [0u8; 16 * 1024];
            let mut silent = 0;
            loop {
                match reader.read(&mut buf) {
                    Ok(0) => return None,
                    Ok(n) => {
                        silent = 0;
                        decoder.push(&buf[..n]);
                    }
                    Err(e)
                        if matches!(
                            e.kind(),
                            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                        ) =>
                    {
                        silent += 1;
                        if silent >= 3
                            || self
                                .shared
                                .send_open(&ws::encode(ws::OP_PING, b""))
                                .is_err()
                        {
                            return None;
                        }
                        continue;
                    }
                    Err(_) => return None,
                }
                // A size is held until the next message that is not a size, and applied before it:
                // what the page sent after a size is meant for the screen it asked for. A run of
                // sizes is one restart, at the last.
                let mut size = None;
                loop {
                    match decoder.next() {
                        Ok(None) => break,
                        Ok(Some(ws::Message::Text(text))) => {
                            let Some(message) = parse_control(&text) else {
                                continue;
                            };
                            // The view has ended (the stream, a failed write, the page's close):
                            // what was decoded from the same read is not sent on. A finger that
                            // is down is lifted by the cleanup, as it is for any end.
                            if self.shared.closing.load(Ordering::SeqCst) {
                                return None;
                            }
                            if let Input::Size(w, h) = message {
                                size = Some((w, h));
                                continue;
                            }
                            if let Some(size) = size.take() {
                                match self.restart(size) {
                                    Err(close) => return Some(close),
                                    Ok(false) => return None,
                                    Ok(true) => {}
                                }
                            }
                            if let Err(e) = self.apply(message) {
                                return Some(run_close(&e));
                            }
                        }
                        Ok(Some(ws::Message::Binary(_) | ws::Message::Pong(_))) => {}
                        Ok(Some(ws::Message::Ping(payload))) => {
                            if self
                                .shared
                                .send_open(&ws::encode(ws::OP_PONG, &payload))
                                .is_err()
                            {
                                return None;
                            }
                        }
                        Ok(Some(ws::Message::Close { code, .. })) => {
                            let code = code.unwrap_or(ws::CLOSE_NORMAL);
                            // The echo is the one close frame (and what is queued for the page is
                            // not written after it).
                            self.shared.close(code, "");
                            return None;
                        }
                        Err(e) => {
                            return Some((e.close_code(), e.reason().to_string()));
                        }
                    }
                }
                if self.shared.closing.load(Ordering::SeqCst) {
                    return None;
                }
                // What was held back goes before a size that came last is applied.
                if let Err(e) = self.flush_move() {
                    return Some(run_close(&e));
                }
                if let Some(size) = size {
                    match self.restart(size) {
                        Err(close) => return Some(close),
                        Ok(false) => return None,
                        Ok(true) => {}
                    }
                }
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::infra::h2::fake::{Peer, listen};
        use crate::infra::{h2, protobuf as pb};

        const DEVICE: Device = Device {
            width: 1080,
            height: 2424,
        };

        #[test]
        fn control_messages_are_read_clamped_and_anything_else_is_ignored() {
            assert_eq!(
                parse_control(r#"{"type":"size","w":270,"h":606}"#),
                Some(Input::Size(270, 606))
            );
            assert_eq!(
                parse_control(r#"{"type":"size","w":1,"h":999999}"#),
                Some(Input::Size(MIN_SIDE, MAX_SIDE))
            );
            assert_eq!(
                parse_control(r#"{"type":"size","w":270.7,"h":606.2}"#),
                Some(Input::Size(270, 606))
            );
            for (word, phase) in [
                ("down", Phase::Down),
                ("move", Phase::Move),
                ("up", Phase::Up),
                ("cancel", Phase::Cancel),
            ] {
                assert_eq!(
                    parse_control(&format!(
                        r#"{{"type":"touch","phase":"{word}","x":0.25,"y":0.5}}"#
                    )),
                    Some(Input::Touch(phase, 0.25, 0.5))
                );
            }
            assert_eq!(
                parse_control(r#"{"type":"key","key":"back"}"#),
                Some(Input::Key(Key::Back))
            );
            assert_eq!(
                parse_control(r#"{"type":"key","key":"home"}"#),
                Some(Input::Key(Key::Home))
            );
            assert_eq!(
                parse_control(r#"{"type":"key","key":"recents"}"#),
                Some(Input::Key(Key::Recents))
            );
            assert_eq!(
                parse_control(r#"{"type":"key","key":"enter"}"#),
                Some(Input::Key(Key::Enter))
            );
            assert_eq!(
                parse_control(r#"{"type":"text","text":"a日"}"#),
                Some(Input::Text("a日".into()))
            );
            assert_eq!(
                parse_control(r#"{"type":"paste","text":"a\nb"}"#),
                Some(Input::Paste("a\nb".into()))
            );
            // At the cap, counted in bytes: 341 three-byte characters and one ASCII make 1024.
            let at_text = format!("{}a", "日".repeat(341));
            assert_eq!(at_text.len(), MAX_TEXT_BYTES);
            assert_eq!(
                parse_control(&format!(r#"{{"type":"text","text":"{at_text}"}}"#)),
                Some(Input::Text(at_text))
            );
            let over_text = "日".repeat(342);
            assert!(over_text.len() > MAX_TEXT_BYTES && over_text.chars().count() < MAX_TEXT_BYTES);
            assert_eq!(
                parse_control(&format!(r#"{{"type":"text","text":"{over_text}"}}"#)),
                None
            );
            let at_paste = format!("{}a", "日".repeat(21845));
            assert_eq!(at_paste.len(), MAX_PASTE_BYTES);
            assert_eq!(
                parse_control(&format!(r#"{{"type":"paste","text":"{at_paste}"}}"#)),
                Some(Input::Paste(at_paste))
            );
            let over_paste = "日".repeat(21846);
            assert_eq!(
                parse_control(&format!(r#"{{"type":"paste","text":"{over_paste}"}}"#)),
                None
            );
            for other in [
                r#"{"type":"text","text":""}"#,
                r#"{"type":"text","text":5}"#,
                r#"{"type":"text"}"#,
                r#"{"type":"paste","text":""}"#,
                r#"{"type":"paste","text":null}"#,
                r#"{"type":"paste"}"#,
                r#"{"type":"key","key":"paste"}"#,
                r#"{"type":"key","key":"power"}"#,
                r#"{"type":"key","key":"GoHome"}"#,
                r#"{"type":"key"}"#,
                r#"{"type":"touch","phase":"hover","x":0,"y":0}"#,
                r#"{"type":"touch","phase":"down","x":"0","y":0}"#,
                r#"{"type":"touch","phase":"down","x":0}"#,
                r#"{"type":"size","w":-5,"h":"x"}"#,
                r#"{"type":"resize","cols":1,"rows":1}"#,
                r#"{"type":5}"#,
                "[]",
                "touch",
                "",
            ] {
                assert_eq!(parse_control(other), None, "{other:?}");
            }
        }

        #[test]
        fn only_printable_ascii_is_typed_and_the_rest_goes_by_the_clipboard() {
            for text in ["a", "hello, World ~!", " ", "{\"x\": 1}"] {
                assert!(types_directly(text), "{text:?}");
            }
            for text in ["日本", "é", "a\nb", "a\tb", "a\u{7f}", "a\u{1f600}"] {
                assert!(!types_directly(text), "{text:?}");
            }
        }

        #[test]
        fn a_paste_waits_only_for_what_is_left_of_the_gap_since_the_last() {
            let now = Instant::now();
            assert_eq!(paste_wait(None, now), Duration::ZERO);
            assert_eq!(paste_wait(Some(now), now), PASTE_GAP);
            assert_eq!(
                paste_wait(Some(now), now + Duration::from_millis(100)),
                PASTE_GAP - Duration::from_millis(100)
            );
            assert_eq!(paste_wait(Some(now), now + PASTE_GAP), Duration::ZERO);
            assert_eq!(paste_wait(Some(now), now + PASTE_GAP * 3), Duration::ZERO);
        }

        #[test]
        fn the_picture_size_is_cut_to_the_display_and_the_bounds() {
            assert_eq!(stream_size(DEVICE, (270, 606)), (270, 606));
            assert_eq!(stream_size(DEVICE, (4096, 4096)), (2424, 2424));
            assert_eq!(stream_size(DEVICE, (1, 1)), (MIN_SIDE, MIN_SIDE));
            let small = Device {
                width: 100,
                height: 50,
            };
            assert_eq!(stream_size(small, (4096, 20)), (100, 20));
        }

        #[test]
        fn a_point_is_mapped_to_device_pixels_and_kept_inside_the_display() {
            // The corners and the middle of an upright display.
            assert_eq!(to_device(DEVICE, 0, 0.0, 0.0), (0, 0));
            assert_eq!(to_device(DEVICE, 0, 1.0, 1.0), (1079, 2423));
            assert_eq!(to_device(DEVICE, 0, 0.5, 0.5), (540, 1212));
            assert_eq!(to_device(DEVICE, 0, 0.25, 0.75), (270, 1817));
            // Outside it, or not a number, is cut to an edge and cannot leave the display.
            assert_eq!(to_device(DEVICE, 0, -3.0, 7.5), (0, 2423));
            assert_eq!(to_device(DEVICE, 0, f64::NAN, f64::INFINITY), (0, 0));
            assert_eq!(to_device(DEVICE, 0, f64::NEG_INFINITY, 1e300), (0, 2423));
            for rotation in [0, 1, 2, 3, 9] {
                for (x, y) in [(-1.0, -1.0), (2.0, 2.0), (0.3, 0.9), (f64::NAN, 0.5)] {
                    let (px, py) = to_device(DEVICE, rotation, x, y);
                    assert!(
                        (0..1080).contains(&px) && (0..2424).contains(&py),
                        "{rotation}"
                    );
                }
            }
            // A turned picture: its top-left is another corner of the device.
            assert_eq!(to_device(DEVICE, 1, 0.0, 0.0), (1079, 0));
            assert_eq!(to_device(DEVICE, 2, 0.0, 0.0), (1079, 2423));
            assert_eq!(to_device(DEVICE, 3, 0.0, 0.0), (0, 2423));
            // A device that is a pixel wide has nowhere else to put it.
            let thin = Device {
                width: 1,
                height: 1,
            };
            assert_eq!(to_device(thin, 0, 0.9, 0.9), (0, 0));
        }

        #[test]
        fn a_slow_page_gets_the_latest_picture_only_and_notes_before_it() {
            let mailbox = Mailbox::default();
            mailbox.picture(b"one".to_vec());
            mailbox.picture(b"two".to_vec());
            mailbox.text("note".to_string());
            mailbox.picture(b"three".to_vec());
            let (texts, picture) = mailbox.take().unwrap();
            assert_eq!(texts, vec!["note".to_string()]);
            assert_eq!(picture, Some(b"three".to_vec()));
            // The display going off drops the picture that has not been sent.
            mailbox.picture(b"four".to_vec());
            mailbox.display_off(display_text(false));
            let (texts, picture) = mailbox.take().unwrap();
            assert_eq!(texts, vec![display_text(false)]);
            assert_eq!(picture, None);
            // Notes do not pile up for a page that is not reading.
            for n in 0..100 {
                mailbox.text(n.to_string());
            }
            assert_eq!(mailbox.take().unwrap().0.len(), MAX_NOTES);
            mailbox.close();
            assert!(mailbox.take().is_none());
        }

        #[test]
        fn the_slots_are_capped_and_given_back() {
            static COUNT: AtomicUsize = AtomicUsize::new(0);
            let held: Vec<_> = (0..MAX_SCREENS)
                .map(|_| Slot::take(&COUNT, MAX_SCREENS).expect("a slot"))
                .collect();
            assert!(Slot::take(&COUNT, MAX_SCREENS).is_none());
            drop(held);
            assert_eq!(COUNT.load(Ordering::SeqCst), 0);
            assert!(Slot::take(&COUNT, MAX_SCREENS).is_some());
        }

        #[test]
        fn the_close_codes_are_the_ones_the_page_reads_and_each_failure_has_its_own() {
            assert_eq!(MAX_SCREENS, 4);
            assert_eq!(
                [
                    CLOSE_NOT_FOUND,
                    CLOSE_UNAUTHENTICATED,
                    CLOSE_UNREACHABLE,
                    CLOSE_GONE
                ],
                [4404, 4401, 4503, 4410]
            );
            let refused = grpc::Error::Status(grpc::Status {
                code: grpc::STATUS_UNAUTHENTICATED,
                message: "no".to_string(),
            });
            assert_eq!(open_close(&refused).0, CLOSE_UNAUTHENTICATED);
            assert_eq!(run_close(&refused).0, CLOSE_UNAUTHENTICATED);
            let down = grpc::Error::Transport(h2::Error::Closed);
            assert_eq!(open_close(&down).0, CLOSE_UNREACHABLE);
            for gone in [
                grpc::Error::Transport(h2::Error::Closed),
                grpc::Error::Transport(h2::Error::GoAway(0)),
                grpc::Error::Reset(8),
            ] {
                assert_eq!(run_close(&gone).0, CLOSE_GONE);
            }
        }

        // ── against a scripted emulator ──────────────────────────────

        fn grpc_message(bytes: &[u8]) -> Vec<u8> {
            let mut out = vec![0];
            out.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
            out.extend_from_slice(bytes);
            out
        }

        fn status_message() -> Vec<u8> {
            let mut out = Vec::new();
            for (k, v) in [("hw.lcd.width", "1080"), ("hw.lcd.height", "2424")] {
                pb::put_message(&mut out, 8, |entry| {
                    pb::put_string(entry, 1, k);
                    pb::put_string(entry, 2, v);
                });
            }
            out
        }

        fn image_message(png: &[u8], width: u32, height: u32) -> Vec<u8> {
            let mut out = Vec::new();
            pb::put_message(&mut out, 1, |format| {
                pb::put_uint(format, 3, u64::from(width));
                pb::put_uint(format, 4, u64::from(height));
            });
            pb::put_bytes(&mut out, 4, png);
            out
        }

        /// What the scripted emulator saw.
        #[derive(Default)]
        struct Seen {
            /// (x, y, pressure) of each touch.
            touches: Vec<(i32, i32, i32)>,
            /// The finger number of each touch.
            fingers: Vec<i32>,
            keys: Vec<String>,
            /// The size asked of each screen stream, and whether it was cancelled.
            streams: Vec<(u64, u64)>,
            cancelled: usize,
        }

        fn header(req: &crate::infra::h2::fake::Request, name: &str) -> String {
            req.headers
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.clone())
                .unwrap_or_default()
        }

        /// How the scripted emulator behaves.
        #[derive(Clone, Copy, PartialEq)]
        enum Mode {
            /// Every screen stream sends a picture, a blank one and a picture.
            Normal,
            /// Every call is answered with UNAUTHENTICATED.
            Refuse,
            /// The first stream ends on a blank picture (the display went off) and holds; the
            /// ones after it open on a picture (the display came back).
            DisplayOffThenOn,
        }

        /// An emulator on a loopback port that serves the four calls, one thread for each
        /// connection it is given.
        fn fake_emulator(mode: Mode) -> (u16, Arc<Mutex<Seen>>) {
            let (listener, addr) = listen();
            let seen = Arc::new(Mutex::new(Seen::default()));
            let record = Arc::clone(&seen);
            std::thread::spawn(move || {
                loop {
                    let mut peer = Peer::accept(&listener);
                    let seen = Arc::clone(&record);
                    std::thread::spawn(move || serve_connection(&mut peer, &seen, mode));
                }
            });
            (addr.port(), seen)
        }

        fn serve_connection(peer: &mut Peer, seen: &Arc<Mutex<Seen>>, mode: Mode) {
            while let Some(req) = peer.try_read_request() {
                let method = header(&req, ":path");
                let method = method.rsplit('/').next().unwrap_or("").to_string();
                if mode == Mode::Refuse {
                    peer.send_headers(
                        req.stream,
                        &[
                            (":status", "200"),
                            ("content-type", "application/grpc"),
                            ("grpc-status", "16"),
                            ("grpc-message", "bad token"),
                        ],
                        0x1,
                    );
                    continue;
                }
                let body = req.body.get(5..).unwrap_or(&[]).to_vec();
                peer.send_head(req.stream);
                match method.as_str() {
                    "getStatus" => {
                        peer.send_data(req.stream, &grpc_message(&status_message()), 16_384, false);
                    }
                    "sendTouch" => {
                        let touch = pb::fields(&body)
                            .next()
                            .and_then(|f| f.ok())
                            .and_then(|f| f.as_bytes().map(<[u8]>::to_vec))
                            .unwrap_or_default();
                        let value = |n: u32| {
                            pb::fields(&touch)
                                .filter_map(Result::ok)
                                .find(|f| f.number == n)
                                .and_then(|f| f.as_uint())
                                .unwrap_or(0) as i32
                        };
                        {
                            let mut seen = seen.lock().unwrap();
                            seen.touches.push((value(1), value(2), value(4)));
                            seen.fingers.push(value(3));
                        }
                        peer.send_data(req.stream, &grpc_message(b""), 16_384, false);
                    }
                    "sendKey" => {
                        let key = pb::fields(&body)
                            .filter_map(Result::ok)
                            .find(|f| f.number == 4)
                            .and_then(|f| f.as_str().map(str::to_string))
                            .unwrap_or_default();
                        seen.lock().unwrap().keys.push(key);
                        peer.send_data(req.stream, &grpc_message(b""), 16_384, false);
                    }
                    "streamScreenshot" => {
                        let fields: Vec<_> = pb::fields(&body).filter_map(Result::ok).collect();
                        let get = |n: u32| {
                            fields
                                .iter()
                                .find(|f| f.number == n)
                                .and_then(|f| f.as_uint())
                                .unwrap_or(0)
                        };
                        let first = {
                            let mut seen = seen.lock().unwrap();
                            seen.streams.push((get(3), get(4)));
                            seen.streams.len() == 1
                        };
                        let (w, h) = (get(3) as u32, get(4) as u32);
                        let pictures = match (mode, first) {
                            (Mode::DisplayOffThenOn, true) => vec![
                                image_message(b"\x89PNG one", w, h),
                                image_message(b"", 0, 0),
                            ],
                            (Mode::DisplayOffThenOn, false) => {
                                vec![image_message(b"\x89PNG two", w, h)]
                            }
                            _ => vec![
                                image_message(b"\x89PNG one", w, h),
                                image_message(b"", 0, 0),
                                image_message(b"\x89PNG two", w, h),
                            ],
                        };
                        for message in pictures {
                            peer.send_data(req.stream, &grpc_message(&message), 16_384, false);
                        }
                        // Until the client cancels or hangs up.
                        while peer.step().is_ok() {}
                        if !peer.rst.is_empty() {
                            seen.lock().unwrap().cancelled += 1;
                        }
                        return;
                    }
                    other => panic!("unexpected call {other}"),
                }
                peer.send_trailers(req.stream, 0, "");
            }
        }

        fn ini_dir(grpc_port: u16, token: &str) -> tempfile::TempDir {
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(
                dir.path().join(format!("pid_{}.ini", std::process::id())),
                format!(
                    "avd.id=Test_AVD\nport.serial=5554\navd.name=Test\ngrpc.port={grpc_port}\ngrpc.token={token}\n"
                ),
            )
            .unwrap();
            dir
        }

        fn ws_request(id: Option<&str>, size: Option<(u32, u32)>) -> Request {
            let mut query = Vec::new();
            if let Some(id) = id {
                query.push(("id".to_string(), id.to_string()));
            }
            if let Some((w, h)) = size {
                query.push(("w".to_string(), w.to_string()));
                query.push(("h".to_string(), h.to_string()));
            }
            Request {
                method: String::from("GET"),
                path: "/api/emulators/screen".to_string(),
                query,
                headers: [
                    ("Connection", "Upgrade"),
                    ("Upgrade", "websocket"),
                    ("Sec-WebSocket-Version", "13"),
                    ("Sec-WebSocket-Key", "dGhlIHNhbXBsZSBub25jZQ=="),
                ]
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
                body: Vec::new(),
            }
        }

        /// A page: it connects to `serve_in` over a real socket.
        struct Page {
            socket: TcpStream,
            server: JoinHandle<std::io::Result<()>>,
            head: String,
        }

        fn open_page(dir: &Path, request: Request) -> Page {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let mut socket = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            let (server, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            let dir = dir.to_path_buf();
            let server = std::thread::spawn(move || {
                let reader = BufReader::new(server.try_clone().unwrap());
                // A count of its own, so that tests running together do not fill the real one.
                let open: &'static AtomicUsize = Box::leak(Box::new(AtomicUsize::new(0)));
                serve_in(Some(&dir), open, &request, server, reader)
            });
            // The head of the answer: a 101, or the refusal.
            let mut head = Vec::new();
            let mut byte = [0u8; 1];
            while !head.ends_with(b"\r\n\r\n") {
                if socket.read(&mut byte).unwrap_or(0) == 0 {
                    break;
                }
                head.push(byte[0]);
            }
            // A refusal carries a body; read the rest of it too.
            if !String::from_utf8_lossy(&head).starts_with("HTTP/1.1 101") {
                let mut rest = Vec::new();
                let _ = socket.read_to_end(&mut rest);
                head.extend(rest);
            }
            Page {
                socket,
                server,
                head: String::from_utf8_lossy(&head).into_owned(),
            }
        }

        impl Page {
            /// A client frame, which is masked.
            fn masked(opcode: u8, payload: &[u8]) -> Vec<u8> {
                let key = [0x11, 0x22, 0x33, 0x44];
                let mut out = vec![0x80 | opcode];
                match payload.len() {
                    n @ 0..=125 => out.push(0x80 | n as u8),
                    n => {
                        out.push(0x80 | 126);
                        out.extend_from_slice(&(n as u16).to_be_bytes());
                    }
                }
                out.extend_from_slice(&key);
                out.extend(payload.iter().enumerate().map(|(i, b)| b ^ key[i % 4]));
                out
            }

            fn send(&mut self, opcode: u8, payload: &[u8]) {
                self.socket
                    .write_all(&Self::masked(opcode, payload))
                    .unwrap();
            }

            /// Several messages in one write, so that the server reads them together.
            fn say_together(&mut self, messages: &[&str]) {
                let bytes: Vec<u8> = messages
                    .iter()
                    .flat_map(|m| Self::masked(ws::OP_TEXT, m.as_bytes()))
                    .collect();
                self.socket.write_all(&bytes).unwrap();
            }

            fn say(&mut self, json: &str) {
                self.send(ws::OP_TEXT, json.as_bytes());
            }

            /// The next frame from the server: its opcode and payload, or `None` at the end.
            fn frame(&mut self) -> Option<(u8, Vec<u8>)> {
                let mut head = [0u8; 2];
                self.socket.read_exact(&mut head).ok()?;
                let len = match head[1] & 0x7f {
                    126 => {
                        let mut b = [0u8; 2];
                        self.socket.read_exact(&mut b).ok()?;
                        usize::from(u16::from_be_bytes(b))
                    }
                    127 => {
                        let mut b = [0u8; 8];
                        self.socket.read_exact(&mut b).ok()?;
                        u64::from_be_bytes(b) as usize
                    }
                    n => usize::from(n),
                };
                let mut payload = vec![0u8; len];
                self.socket.read_exact(&mut payload).ok()?;
                Some((head[0] & 0x0f, payload))
            }

            /// Frames until a close, which is returned as its code and reason.
            fn until_close(&mut self) -> Option<(u16, String)> {
                while let Some((opcode, payload)) = self.frame() {
                    if opcode == ws::OP_CLOSE {
                        let code = u16::from_be_bytes([payload[0], payload[1]]);
                        return Some((code, String::from_utf8_lossy(&payload[2..]).into_owned()));
                    }
                }
                None
            }
        }

        fn wait_for(what: &str, mut ready: impl FnMut() -> bool) {
            let until = std::time::Instant::now() + Duration::from_secs(10);
            while !ready() {
                assert!(
                    std::time::Instant::now() < until,
                    "timed out waiting for {what}"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
        }

        #[test]
        fn a_view_shows_the_screen_passes_touches_and_keys_and_lifts_the_finger_at_the_end() {
            let (port, seen) = fake_emulator(Mode::Normal);
            let dir = ini_dir(port, "tok");
            let mut page = open_page(
                dir.path(),
                ws_request(Some("5554-Test_AVD"), Some((270, 606))),
            );
            assert!(page.head.starts_with("HTTP/1.1 101"), "{}", page.head);

            // Pictures arrive as binary frames and the state of the screen as text. Only the
            // latest picture is kept for a reader that is behind, so what is checked is the
            // order of the notes and that the last picture is the last one sent.
            let mut notes = Vec::new();
            let mut last_picture = Vec::new();
            while last_picture != b"\x89PNG two" {
                let (opcode, payload) = page.frame().expect("the screen goes on");
                match opcode {
                    ws::OP_TEXT => notes.push(String::from_utf8(payload).unwrap()),
                    ws::OP_BINARY => last_picture = payload,
                    other => panic!("opcode {other}"),
                }
            }
            let device = json!({"type":"device","w":1080,"h":2424,"rotation":0}).to_string();
            let off = display_text(false);
            let on = display_text(true);
            let at = |note: &String| notes.iter().position(|n| n == note);
            assert!(at(&device).is_some(), "{notes:?}");
            assert!(at(&off).is_some() && at(&on).is_some(), "{notes:?}");
            assert!(at(&off) < at(&on), "{notes:?}");
            assert_eq!(seen.lock().unwrap().streams, vec![(270, 606)]);

            // A drag: down, two moves (of which only the latest has to arrive), up.
            for (phase, v) in [("down", 0.5), ("move", 0.6), ("move", 0.7), ("up", 0.7)] {
                page.say(&format!(
                    r#"{{"type":"touch","phase":"{phase}","x":{v},"y":{v}}}"#
                ));
            }
            wait_for("the drag", || {
                seen.lock().unwrap().touches.len() >= 3
                    && seen
                        .lock()
                        .unwrap()
                        .touches
                        .last()
                        .is_some_and(|t| t.2 == 0)
            });
            {
                let touches = seen.lock().unwrap().touches.clone();
                assert_eq!(touches[0], (540, 1212, 1024), "{touches:?}");
                assert_eq!(
                    touches[touches.len() - 2],
                    (755, 1696, 1024),
                    "the latest move is sent: {touches:?}"
                );
                assert_eq!(*touches.last().unwrap(), (755, 1696, 0), "{touches:?}");
                assert!(touches.len() <= 4);
            }

            // Keys come from a fixed table; a word that is not in it is not sent.
            page.say(r#"{"type":"key","key":"home"}"#);
            page.say(r#"{"type":"key","key":"power"}"#);
            page.say(r#"{"type":"key","key":"back"}"#);
            wait_for("the keys", || seen.lock().unwrap().keys.len() >= 2);
            assert_eq!(seen.lock().unwrap().keys, vec!["GoHome", "GoBack"]);

            // Another size opens the screen again, and the old stream is cancelled.
            page.say(r#"{"type":"size","w":135,"h":303}"#);
            wait_for("the second stream", || {
                seen.lock().unwrap().streams.len() == 2
            });
            assert_eq!(seen.lock().unwrap().streams[1], (135, 303));
            wait_for("the first stream's cancel", || {
                seen.lock().unwrap().cancelled == 1
            });
            // And pictures go on, from the new stream.
            let mut again = false;
            while !again {
                let (opcode, payload) = page.frame().expect("the screen goes on");
                again = opcode == ws::OP_BINARY && payload == b"\x89PNG two";
            }

            // The page goes away with a finger down: the emulator is told it was lifted.
            let before = seen.lock().unwrap().touches.len();
            page.say(r#"{"type":"touch","phase":"down","x":0.1,"y":0.1}"#);
            wait_for("the touch", || seen.lock().unwrap().touches.len() > before);
            page.send(ws::OP_CLOSE, &1000u16.to_be_bytes());
            while page.frame().is_some() {}
            page.server.join().unwrap().unwrap();
            wait_for("the second stream's cancel", || {
                seen.lock().unwrap().cancelled == 2
            });
            let touches = seen.lock().unwrap().touches.clone();
            assert_eq!(touches[before], (108, 242, 1024));
            assert_eq!(*touches.last().unwrap(), (108, 242, 0), "{touches:?}");
        }

        #[test]
        fn no_text_of_the_emulators_is_passed_on_in_a_close_reason() {
            let secret = "tok-SECRET /Users/someone/.android".repeat(8);
            let status = grpc::Error::Status(grpc::Status {
                code: 14,
                message: secret.clone(),
            });
            let io = grpc::Error::Transport(h2::Error::Io(std::io::Error::other(secret.clone())));
            let proto = grpc::Error::Protocol("a detail of the protocol");
            for e in [&status, &io, &proto, &grpc::Error::Reset(8)] {
                for (_, why) in [open_close(e), run_close(e)] {
                    assert!(!why.contains("SECRET") && !why.contains("Users"), "{why}");
                    assert!(!why.contains("protocol"), "{why}");
                    assert!(why.len() <= 123, "{why}");
                }
            }
            assert_eq!(open_close(&status).1, "cannot reach the emulator");
            assert_eq!(run_close(&status).1, "the emulator went away");
        }

        #[test]
        fn a_size_is_applied_before_what_the_page_sent_after_it() {
            let (port, seen) = fake_emulator(Mode::Normal);
            let dir = ini_dir(port, "tok");
            let mut page = open_page(
                dir.path(),
                ws_request(Some("5554-Test_AVD"), Some((270, 606))),
            );
            assert!(page.head.starts_with("HTTP/1.1 101"), "{}", page.head);
            wait_for("the first stream", || {
                seen.lock().unwrap().streams.len() == 1
            });
            // One read holds both: the finger goes down on the screen of the new size, so the
            // restart that the size brings must come first and not lift it.
            page.say_together(&[
                r#"{"type":"size","w":135,"h":303}"#,
                r#"{"type":"touch","phase":"down","x":0.5,"y":0.5}"#,
            ]);
            wait_for("the second stream", || {
                seen.lock().unwrap().streams.len() == 2
            });
            wait_for("the touch", || !seen.lock().unwrap().touches.is_empty());
            std::thread::sleep(Duration::from_millis(300));
            let touches = seen.lock().unwrap().touches.clone();
            assert_eq!(
                touches,
                vec![(540, 1212, 1024)],
                "pressed once and not lifted"
            );
            page.send(ws::OP_CLOSE, &1000u16.to_be_bytes());
            while page.frame().is_some() {}
            page.server.join().unwrap().unwrap();
            // The lift at the end is the only one.
            wait_for("the lift", || seen.lock().unwrap().touches.len() == 2);
            assert_eq!(seen.lock().unwrap().touches.last().unwrap().2, 0);
        }

        #[test]
        fn each_view_has_a_finger_of_its_own() {
            let (port, seen) = fake_emulator(Mode::Normal);
            let dir = ini_dir(port, "tok");
            let mut pages: Vec<Page> = (0..2)
                .map(|_| open_page(dir.path(), ws_request(Some("5554-Test_AVD"), None)))
                .collect();
            for page in &mut pages {
                page.say(r#"{"type":"touch","phase":"down","x":0.2,"y":0.2}"#);
                page.say(r#"{"type":"touch","phase":"up","x":0.2,"y":0.2}"#);
            }
            wait_for("four touches", || seen.lock().unwrap().touches.len() == 4);
            let (touches, fingers) = {
                let seen = seen.lock().unwrap();
                (seen.touches.clone(), seen.fingers.clone())
            };
            assert!(fingers.iter().all(|f| *f > 0), "{fingers:?}");
            let mut distinct = fingers.clone();
            distinct.sort();
            distinct.dedup();
            assert_eq!(distinct.len(), 2, "{fingers:?}");
            // A finger's press and lift carry the same number.
            for number in distinct {
                let own: Vec<i32> = touches
                    .iter()
                    .zip(&fingers)
                    .filter(|(_, f)| **f == number)
                    .map(|(t, _)| t.2)
                    .collect();
                assert_eq!(own.len(), 2);
                assert!(own.contains(&1024) && own.contains(&0), "{own:?}");
            }
            for mut page in pages {
                page.send(ws::OP_CLOSE, &1000u16.to_be_bytes());
                while page.frame().is_some() {}
                page.server.join().unwrap().unwrap();
            }
        }

        #[test]
        fn a_display_that_comes_back_during_a_restart_is_told_to_the_page() {
            let (port, seen) = fake_emulator(Mode::DisplayOffThenOn);
            let dir = ini_dir(port, "tok");
            let mut page = open_page(
                dir.path(),
                ws_request(Some("5554-Test_AVD"), Some((270, 606))),
            );
            assert!(page.head.starts_with("HTTP/1.1 101"), "{}", page.head);
            let off = display_text(false);
            let on = display_text(true);
            let mut notes = Vec::new();
            while !notes.contains(&off) {
                let (opcode, payload) = page.frame().expect("the screen goes on");
                if opcode == ws::OP_TEXT {
                    notes.push(String::from_utf8(payload).unwrap());
                }
            }
            // The display is off, and the page asks for another size: the stream starts again.
            page.say(r#"{"type":"size","w":135,"h":303}"#);
            wait_for("the second stream", || {
                seen.lock().unwrap().streams.len() == 2
            });
            let mut picture = Vec::new();
            while picture != b"\x89PNG two" {
                let (opcode, payload) = page.frame().expect("the screen goes on");
                match opcode {
                    ws::OP_TEXT => notes.push(String::from_utf8(payload).unwrap()),
                    _ => picture = payload,
                }
            }
            assert!(
                notes.contains(&on),
                "the page was not told the display is on: {notes:?}"
            );
            page.send(ws::OP_CLOSE, &1000u16.to_be_bytes());
            while page.frame().is_some() {}
            page.server.join().unwrap().unwrap();
        }

        #[test]
        fn nothing_of_the_stream_is_written_after_the_close_frame() {
            for _ in 0..5 {
                let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
                let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
                let (server, _) = listener.accept().unwrap();
                let shared = Arc::new(Shared {
                    wire: Arc::new(Mutex::new(server)),
                    closing: AtomicBool::new(false),
                    mailbox: Mailbox::default(),
                    rotation: AtomicU32::new(0),
                    display_off: AtomicBool::new(false),
                });
                // A writer that has pictures queued while the page's close is echoed.
                let writer = {
                    let shared = Arc::clone(&shared);
                    std::thread::spawn(move || {
                        let picture = ws::encode(ws::OP_BINARY, &[7u8; 200]);
                        let mut sent = 0;
                        while shared.send_open(&picture).is_ok() {
                            sent += 1;
                        }
                        sent
                    })
                };
                // The page reads as it goes, as one that is keeping up does: the writer holds the
                // lock while a write waits for room, and `close` waits for the lock.
                let reader = std::thread::spawn(move || {
                    let mut got = Vec::new();
                    client.read_to_end(&mut got).unwrap();
                    got
                });
                std::thread::sleep(Duration::from_millis(2));
                shared.close(1000, "");
                let sent = writer.join().unwrap();
                assert!(shared.send_open(b"late").is_err());
                let got = reader.join().unwrap();
                // `sent` pictures of 204 bytes, and then the close frame, and not a byte more.
                let picture = 4 + 200;
                assert_eq!(got.len(), sent * picture + 4, "{sent}");
                assert_eq!(&got[got.len() - 4..], &[0x88, 0x02, 0x03, 0xe8]);
            }
        }

        /// A `Shared` over a connected socket, and the other end of it.
        fn shared_pair() -> (Arc<Shared>, TcpStream) {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            let (server, _) = listener.accept().unwrap();
            let shared = Arc::new(Shared {
                wire: Arc::new(Mutex::new(server)),
                closing: AtomicBool::new(false),
                mailbox: Mailbox::default(),
                rotation: AtomicU32::new(0),
                display_off: AtomicBool::new(false),
            });
            (shared, client)
        }

        #[test]
        fn two_that_close_at_once_leave_one_close_frame_with_the_winners_code() {
            for _ in 0..50 {
                let (shared, mut client) = shared_pair();
                let barrier = Arc::new(std::sync::Barrier::new(2));
                let threads: Vec<_> = [CLOSE_GONE, CLOSE_UNAUTHENTICATED]
                    .into_iter()
                    .map(|code| {
                        let (shared, barrier) = (Arc::clone(&shared), Arc::clone(&barrier));
                        std::thread::spawn(move || {
                            barrier.wait();
                            shared.close(code, "x");
                        })
                    })
                    .collect();
                for t in threads {
                    t.join().unwrap();
                }
                let mut got = Vec::new();
                client.read_to_end(&mut got).unwrap();
                // Exactly one close frame: 2 bytes of header, the code and the reason.
                assert_eq!(got.len(), 2 + 2 + 1, "{got:?}");
                assert_eq!(got[0], 0x88);
                let code = u16::from_be_bytes([got[2], got[3]]);
                assert!(
                    [CLOSE_GONE, CLOSE_UNAUTHENTICATED].contains(&code),
                    "{code}"
                );
            }
        }

        #[test]
        fn a_write_that_fails_ends_the_whole_view() {
            let (shared, mut client) = shared_pair();
            shared
                .wire
                .lock()
                .unwrap()
                .set_write_timeout(Some(Duration::from_millis(200)))
                .unwrap();
            // A picture too large for the socket's buffers, to a page that reads nothing: the
            // write times out part way through, and that is the end of the view, not of the
            // writer alone.
            shared.mailbox.picture(vec![0u8; 64 << 20]);
            write_screen(&shared);
            assert!(shared.closing.load(Ordering::SeqCst));
            assert!(shared.send_open(b"x").is_err(), "nothing more is written");
            // The socket is shut, which is what ends the thread that reads the page: its other
            // end reads what was sent and then the end of the stream.
            let mut rest = Vec::new();
            client.read_to_end(&mut rest).unwrap();
            assert!(rest.len() < 64 << 20, "the picture was not cut short");
        }

        #[test]
        fn keepalives_and_pongs_are_not_written_after_the_close_frame() {
            let (shared, mut client) = shared_pair();
            shared.close(1000, "");
            assert!(shared.send_open(&ws::encode(ws::OP_PING, b"")).is_err());
            assert!(shared.send_open(&ws::encode(ws::OP_PONG, b"p")).is_err());
            let mut got = Vec::new();
            client.read_to_end(&mut got).unwrap();
            assert_eq!(got, [0x88, 0x02, 0x03, 0xe8]);
            let source = include_str!("emulator.rs");
            let serve_page = &source[source.find("fn serve_page(").unwrap()..];
            let serve_page = &serve_page[..serve_page.find("\n        }\n    }\n").unwrap()];
            assert!(
                !serve_page.contains("send(wire"),
                "an unguarded send in the page's loop"
            );
        }

        #[test]
        fn a_failed_write_marks_the_view_closed_while_the_lock_is_still_held() {
            let (shared, _client) = shared_pair();
            shared
                .wire
                .lock()
                .unwrap()
                .set_write_timeout(Some(Duration::from_millis(200)))
                .unwrap();
            assert!(shared.send_open(&vec![0u8; 64 << 20]).is_err());
            // Nothing else is written, though `abort` was not called: the pong and the close
            // frame of the page's own thread find the view closed.
            assert!(shared.closing.load(Ordering::SeqCst));
            assert!(shared.send_open(&ws::encode(ws::OP_PONG, b"")).is_err());
        }

        #[test]
        fn what_was_decoded_after_the_view_closed_is_not_sent_on() {
            let (port, seen) = fake_emulator(Mode::Normal);
            let dir = ini_dir(port, "tok");
            let found = emulator::find(dir.path(), "5554-Test_AVD")
                .unwrap()
                .unwrap();
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let mut page = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            let (server, _) = listener.accept().unwrap();
            let wire: Wire = Arc::new(Mutex::new(server.try_clone().unwrap()));
            let mut session = Session::open(&found, dir.path(), (270, 606), &wire).unwrap();
            // The view ends (the stream, say) before what the page sent in the same read is applied.
            session.shared.closing.store(true, Ordering::SeqCst);
            page.write_all(&Page::masked(
                ws::OP_TEXT,
                br#"{"type":"touch","phase":"down","x":0.5,"y":0.5}"#,
            ))
            .unwrap();
            let mut reader = BufReader::new(server);
            assert_eq!(session.serve_page(&mut reader), None);
            std::thread::sleep(Duration::from_millis(200));
            assert!(seen.lock().unwrap().touches.is_empty());
            session.shared.mailbox.close();
            if let Some(screen) = session.screen.take() {
                screen.stop();
            }
        }

        #[test]
        fn a_restart_that_finds_the_view_closed_says_so_and_opens_no_stream() {
            let (port, seen) = fake_emulator(Mode::Normal);
            let dir = ini_dir(port, "tok");
            let found = emulator::find(dir.path(), "5554-Test_AVD")
                .unwrap()
                .unwrap();
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let _page = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            let (server, _) = listener.accept().unwrap();
            let wire: Wire = Arc::new(Mutex::new(server));
            let mut session = Session::open(&found, dir.path(), (270, 606), &wire).unwrap();
            wait_for("the first stream", || {
                seen.lock().unwrap().streams.len() == 1
            });
            assert!(matches!(session.restart((270, 606)), Ok(true)), "same size");
            session.shared.closing.store(true, Ordering::SeqCst);
            assert!(matches!(session.restart((135, 303)), Ok(false)));
            assert!(session.screen.is_none());
            std::thread::sleep(Duration::from_millis(200));
            assert_eq!(seen.lock().unwrap().streams.len(), 1, "no second stream");
            session.shared.mailbox.close();
        }

        #[test]
        fn an_emulator_that_refuses_the_token_closes_with_4401() {
            let (port, _) = fake_emulator(Mode::Refuse);
            let dir = ini_dir(port, "wrong");
            let mut page = open_page(dir.path(), ws_request(Some("5554-Test_AVD"), None));
            assert!(page.head.starts_with("HTTP/1.1 101"), "{}", page.head);
            let (code, _) = page.until_close().expect("a close frame");
            assert_eq!(code, 4401);
            page.server.join().unwrap().unwrap();
        }

        #[test]
        fn an_emulator_that_cannot_be_reached_or_controlled_closes_with_4503() {
            // A port nothing listens on.
            let closed = {
                let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
                l.local_addr().unwrap().port()
            };
            let dir = ini_dir(closed, "tok");
            let mut page = open_page(dir.path(), ws_request(Some("5554-Test_AVD"), None));
            assert_eq!(page.until_close().map(|c| c.0), Some(4503));
            page.server.join().unwrap().unwrap();

            // An emulator whose file has no token.
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(
                dir.path().join(format!("pid_{}.ini", std::process::id())),
                "avd.id=Test_AVD\nport.serial=5554\ngrpc.port=8554\n",
            )
            .unwrap();
            let mut page = open_page(dir.path(), ws_request(Some("5554-Test_AVD"), None));
            assert_eq!(page.until_close().map(|c| c.0), Some(4503));
            page.server.join().unwrap().unwrap();
        }

        #[test]
        fn an_id_that_is_not_one_or_names_nothing_is_refused_before_the_handshake() {
            let dir = ini_dir(1, "tok");
            for (id, status) in [
                (None, "400"),
                (Some(""), "400"),
                (Some("../../etc"), "400"),
                (Some("5554 Test"), "400"),
                (Some("9999-Nothing"), "404"),
            ] {
                let page = open_page(dir.path(), ws_request(id, None));
                assert!(
                    page.head.starts_with(&format!("HTTP/1.1 {status}")),
                    "{id:?}: {}",
                    page.head
                );
                page.server.join().unwrap().unwrap();
            }
            // No directory to look in is no emulator.
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            let (server, _) = listener.accept().unwrap();
            let reader = BufReader::new(server.try_clone().unwrap());
            serve_in(None, &OPEN, &ws_request(Some("a"), None), server, reader).unwrap();
            let mut got = String::new();
            client.read_to_string(&mut got).unwrap();
            assert!(got.starts_with("HTTP/1.1 404"), "{got}");
        }
    }
}
