//! The Android emulators running on this machine, and the few messages of the emulator's
//! control service (gRPC) that the board uses to show one and to touch it.
//!
//! An emulator announces itself with a file, `pid_<pid>.ini`, in a directory of its own
//! (`default_dir`): its name, its serial, and — since it serves gRPC on a loopback port — the
//! port and a token. So nothing here needs `adb`, nor an `adb` server to be running. The file
//! of an emulator that crashed stays behind, so the process is looked at too.
//!
//! What leaves this module for a page is an `id`, a `name` and whether the emulator can be
//! controlled; the port and the token do not. The id is made of what the file says and is checked
//! again wherever one arrives from outside (`valid_id`), and it is only ever compared with the
//! ids of a fresh `list`: it is never made into a path, a host or a port.
//!
//! The control service is the `EmulatorController` of the emulator's own
//! `emulator_controller.proto`. Only the calls this crate makes are here (`getStatus`, `streamScreenshot`, `setVmState`,
//! `sendTouch`, `sendKey` and `setClipboard`), with the fields of each message it fills or reads and no more; field numbers are written beside the code that
//! uses them.
//!
//! A leaf: standard library, `libc` and the leaves `grpc` and `protobuf`.

use crate::infra::grpc::{self, Client};
use crate::infra::protobuf as pb;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::Read;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};

/// The longest id an emulator is given, and the longest one that is accepted.
const MAX_ID: usize = 64;
/// An ini file is a few hundred bytes; one larger than this is not one.
const MAX_INI: u64 = 64 * 1024;

// ── discovery ────────────────────────────────────────────────────────

/// What it takes to talk to one emulator. The token is a credential: it is not in `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub struct Control {
    pub port: u16,
    token: String,
}

impl std::fmt::Debug for Control {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Control")
            .field("port", &self.port)
            .field("token", &"<hidden>")
            .finish()
    }
}

impl Control {
    /// The service listens on the loopback interface, and nothing else is ever dialled.
    pub fn addr(&self) -> SocketAddr {
        SocketAddr::from((Ipv4Addr::LOCALHOST, self.port))
    }
}

/// A running emulator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Emulator {
    pub id: String,
    pub name: String,
    /// The AVD it runs, as `emulator -avd` names it (`avd.id` of its announcement), when that has
    /// the shape of one.
    pub avd: Option<String>,
    pub pid: u32,
    /// The console port in the announcement's `port.serial`, which `adb` names the emulator by
    /// (`emulator-<port>`); `None` where the file has no usable one.
    pub port: Option<u16>,
    /// `None` when the file does not say how to reach it (no port or no token, an older
    /// emulator, or a file that is half written): it is listed, but cannot be shown.
    pub control: Option<Control>,
}

impl Emulator {
    /// The name `adb -s` takes for this emulator.
    pub fn adb_serial(&self) -> Option<String> {
        self.port.map(|port| format!("emulator-{port}"))
    }

    pub fn controllable(&self) -> bool {
        self.control.is_some()
    }
}

/// Whether `id` has the shape of an id this module makes: letters, digits, `.`, `_` and `-`,
/// at most 64 of them. Checked on whatever a page sends, before it is looked up.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// The directory emulators announce themselves in. It is where the emulator puts them, which
/// is the Android SDK's own convention and not part of any promise: on macOS it is checked
/// against an emulator, on Linux it follows the emulator's source (`$XDG_RUNTIME_DIR`, then
/// `/tmp/android-$USER`) and has not been checked against a running one.
pub fn default_dir() -> Option<PathBuf> {
    dir_for(
        cfg!(target_os = "macos"),
        std::env::var_os("HOME"),
        std::env::var_os("XDG_RUNTIME_DIR"),
        std::env::var_os("USER"),
    )
}

fn dir_for(
    macos: bool,
    home: Option<OsString>,
    xdg_runtime: Option<OsString>,
    user: Option<OsString>,
) -> Option<PathBuf> {
    let nonempty = |v: Option<OsString>| v.filter(|v| !v.is_empty());
    if macos {
        let home = nonempty(home)?;
        return Some(PathBuf::from(home).join("Library/Caches/TemporaryItems/avd/running"));
    }
    if let Some(runtime) = nonempty(xdg_runtime) {
        return Some(PathBuf::from(runtime).join("avd/running"));
    }
    let user = nonempty(user)?;
    let mut tmp = OsString::from("/tmp/android-");
    tmp.push(user);
    Some(PathBuf::from(tmp).join("avd/running"))
}

/// A process that is alive. Another user's process answers `EPERM`, and is alive.
pub fn alive(pid: u32) -> bool {
    #[cfg(unix)]
    {
        let Ok(pid) = i32::try_from(pid) else {
            return false;
        };
        // SAFETY: signal 0 only checks that the process exists.
        unsafe {
            libc::kill(pid, 0) == 0
                || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
        }
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
        true
    }
}

/// `key=value` lines. A line that is not one is skipped; a later line wins.
fn parse_ini(text: &str) -> BTreeMap<&str, &str> {
    text.lines()
        .filter_map(|line| line.split_once('='))
        .map(|(k, v)| (k.trim(), v.trim()))
        .collect()
}

/// The pid in `pid_<pid>.ini`.
fn pid_of(file_name: &str) -> Option<u32> {
    let digits = file_name.strip_prefix("pid_")?.strip_suffix(".ini")?;
    (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
        .then(|| digits.parse().ok())
        .flatten()
}

/// A token is sent in a header: visible ASCII and nothing else.
fn usable_token(token: &str) -> bool {
    !token.is_empty() && token.len() <= 4096 && token.bytes().all(|b| (0x21..=0x7e).contains(&b))
}

/// The text of an ini file, if it is a regular file. A FIFO or a device named like one would block
/// a blocking open for ever, and the listing with it, so the file is opened without waiting and is
/// looked at once it is open (so that it cannot change between a look and the open).
fn read_ini(path: &Path) -> std::io::Result<String> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK);
    }
    let file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(std::io::Error::other("not a regular file"));
    }
    let mut bytes = Vec::new();
    file.take(MAX_INI).read_to_end(&mut bytes)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn entry(pid: u32, ini: Option<&str>) -> Emulator {
    let fields = ini.map(parse_ini).unwrap_or_default();
    let get = |key: &str| fields.get(key).copied().filter(|v| !v.is_empty());
    let serial = get("port.serial").filter(|s| s.bytes().all(|b| b.is_ascii_digit()));
    let port = serial.and_then(|s| s.parse::<u16>().ok());
    let avd = get("avd.id");
    // The serial and the AVD together: the serial is what tells two running ones of the same
    // AVD apart, and the AVD is what tells which it is when the serial is reused. Anything in
    // the AVD's id that an id may not hold is replaced, so that the id has the shape a page's
    // is checked for.
    let id = match (serial, avd) {
        (Some(serial), Some(avd)) => {
            let avd: String = avd
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                        c
                    } else {
                        '_'
                    }
                })
                .collect();
            let mut id = format!("{serial}-{avd}");
            id.truncate(MAX_ID);
            id
        }
        _ => format!("pid{pid}"),
    };
    let name = get("avd.name")
        .or(avd)
        .map(str::to_string)
        .unwrap_or_else(|| format!("Emulator (pid {pid})"));
    let control = match (
        get("grpc.port").and_then(|p| p.parse::<u16>().ok()),
        get("grpc.token"),
    ) {
        (Some(port), Some(token)) if port != 0 && usable_token(token) => Some(Control {
            port,
            token: token.to_string(),
        }),
        _ => None,
    };
    Emulator {
        id,
        name,
        avd: avd.filter(|a| valid_id(a)).map(str::to_string),
        pid,
        port,
        control,
    }
}

/// `base` with the pid after it, within `MAX_ID`: the base is cut to leave room for the suffix, so
/// that a base already at the limit does not lose it. A number follows if even that is taken.
fn unique_id(base: &str, pid: u32, taken: impl Fn(&str) -> bool) -> String {
    let mut suffix = format!("-p{pid}");
    let mut n = 1;
    loop {
        let keep = MAX_ID.saturating_sub(suffix.len());
        // The id is ASCII, so any cut is on a boundary.
        let id = format!("{}{suffix}", &base[..base.len().min(keep)]);
        if !taken(&id) {
            return id;
        }
        suffix = format!("-p{pid}-{n}");
        n += 1;
    }
}

/// The emulators announced in `dir` whose process is alive, by pid. A file that cannot be read,
/// or is half written, is listed as an emulator that cannot be controlled, and never keeps the
/// others from being listed. A directory that is not there is none running; any other failure to
/// read it is an error, which is not the same as none.
pub fn list(dir: &Path) -> std::io::Result<Vec<Emulator>> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    // An entry that cannot be read from the directory is an error, not an entry left out: a
    // list that is missing emulators must not pass for the whole.
    let entries = entries.collect::<std::io::Result<Vec<_>>>()?;
    let mut found: Vec<(u32, PathBuf)> = entries
        .into_iter()
        .filter_map(|e| {
            let pid = pid_of(e.file_name().to_str()?)?;
            Some((pid, e.path()))
        })
        .filter(|(pid, _)| alive(*pid))
        .collect();
    found.sort();
    let mut out: Vec<Emulator> = Vec::new();
    for (pid, path) in found {
        let ini = read_ini(&path).ok();
        let mut emulator = entry(pid, ini.as_deref());
        // Two files that make the same id (an emulator that left one behind and a new one of the
        // same serial and AVD): the id has to name one.
        if out.iter().any(|o| o.id == emulator.id) {
            emulator.id = unique_id(&emulator.id, pid, |id| out.iter().any(|o| o.id == id));
        }
        out.push(emulator);
    }
    Ok(out)
}

/// The emulator `id` names in a fresh listing of `dir`, or `None` for an id that is not one, in
/// shape or in fact. A directory that cannot be read is an error.
pub fn find(dir: &Path, id: &str) -> std::io::Result<Option<Emulator>> {
    if !valid_id(id) {
        return Ok(None);
    }
    Ok(list(dir)?.into_iter().find(|e| e.id == id))
}

// ── the control service ──────────────────────────────────────────────

const SERVICE: &str = "/android.emulation.control.EmulatorController/";

pub fn connect(control: &Control) -> Result<Client, grpc::Error> {
    Client::connect(control.addr(), Some(&control.token))
}

/// `connect`, giving up after `timeout`.
pub fn connect_within(
    control: &Control,
    timeout: std::time::Duration,
) -> Result<Client, grpc::Error> {
    Client::connect_within(control.addr(), Some(&control.token), timeout)
}

/// What the page needs to know of the device itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Device {
    /// The display in device pixels, which is what touches are given in.
    pub width: u32,
    pub height: u32,
}

/// `getStatus`: the emulator's state, of which the display's size is read: `hw.lcd.width` and
/// `hw.lcd.height`. They are in `platformConfig = 8`, a `map<string, string>`, where the
/// proto says to look; the emulator checked (37.2) does not fill that, and has the same pairs in
/// `hardwareConfig = 5`, an `EntryList` (`entry = 1`, of messages of `key = 1` and `value = 2`)
/// the proto marks deprecated. Both are read, so that an emulator that fills either is served.
pub fn status(client: &mut Client) -> Result<Device, grpc::Error> {
    let answer = client.unary(&format!("{SERVICE}getStatus"), &[])?;
    parse_status(&answer).ok_or(grpc::Error::Protocol("the status has no display size"))
}

/// `getStatus`'s `booted` (`bool booted = 3` of `EmulatorStatus`): whether Android has finished booting. A
/// field that is absent is false, as proto3 leaves a false bool out.
pub fn booted(client: &mut Client) -> Result<bool, grpc::Error> {
    let answer = client.unary(&format!("{SERVICE}getStatus"), &[])?;
    Ok(parse_booted(&answer))
}

fn parse_booted(message: &[u8]) -> bool {
    pb::fields(message)
        .filter_map(Result::ok)
        .any(|f| f.number == 3 && f.as_uint().is_some_and(|v| v != 0))
}

/// The key and value of an `Entry` (or of a map entry, which has the same two fields).
fn key_value(entry: &[u8]) -> (Option<&str>, Option<&str>) {
    let (mut key, mut value) = (None, None);
    for part in pb::fields(entry).filter_map(Result::ok) {
        match part.number {
            1 => key = part.as_str(),
            2 => value = part.as_str(),
            _ => {}
        }
    }
    (key, value)
}

fn parse_status(message: &[u8]) -> Option<Device> {
    let (mut width, mut height) = (None, None);
    let mut take = |entry: &[u8], over: bool| {
        let (key, value) = key_value(entry);
        let number = value.and_then(|v| v.parse::<u32>().ok());
        match key {
            Some("hw.lcd.width") if over || width.is_none() => width = number,
            Some("hw.lcd.height") if over || height.is_none() => height = number,
            _ => {}
        }
    };
    for field in pb::fields(message).filter_map(Result::ok) {
        match (field.number, field.as_bytes()) {
            // The map, which wins over the list when both have the key.
            (8, Some(entry)) => take(entry, true),
            (5, Some(list)) => {
                for item in pb::fields(list).filter_map(Result::ok) {
                    if let (1, Some(entry)) = (item.number, item.as_bytes()) {
                        take(entry, false);
                    }
                }
            }
            _ => {}
        }
    }
    match (width, height) {
        (Some(width), Some(height)) if width > 0 && height > 0 => Some(Device { width, height }),
        _ => None,
    }
}

/// An `ImageFormat` asking for PNG that fits in `width` by `height`. `ImageFormat` has
/// `format = 1` (PNG is 0), `width = 3` and `height = 4`. The emulator only scales when it is
/// given both, and both are maxima: the picture keeps its proportions.
fn image_format(width: u32, height: u32) -> Vec<u8> {
    let mut out = Vec::new();
    pb::put_uint(&mut out, 1, 0);
    pb::put_uint(&mut out, 3, u64::from(width));
    pb::put_uint(&mut out, 4, u64::from(height));
    out
}

/// One picture of the display.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    /// The display's rotation as the emulator numbers it: 0 portrait, 1 landscape, 2 reverse
    /// portrait, 3 reverse landscape.
    pub rotation: u32,
    pub png: Vec<u8>,
}

impl Frame {
    /// The emulator sends an image of no size while the display is off.
    pub fn is_blank(&self) -> bool {
        self.width == 0 || self.height == 0 || self.png.is_empty()
    }
}

/// `Image`: `format = 1` (an `ImageFormat`, whose `rotation = 2` is a `Rotation` that has
/// `rotation = 1`, and `width = 3`, `height = 4`) and `image = 4`, the bytes.
fn parse_frame(message: &[u8]) -> Result<Frame, grpc::Error> {
    let bad = |_| grpc::Error::Protocol("an image message is malformed");
    let mut frame = Frame {
        width: 0,
        height: 0,
        rotation: 0,
        png: Vec::new(),
    };
    for field in pb::fields(message) {
        let field = field.map_err(bad)?;
        match field.number {
            1 => {
                let format = field
                    .as_bytes()
                    .ok_or(grpc::Error::Protocol("an image message is malformed"))?;
                for part in pb::fields(format) {
                    let part = part.map_err(bad)?;
                    match part.number {
                        2 => {
                            for turn in pb::fields(part.as_bytes().unwrap_or(&[])).flatten() {
                                if turn.number == 1 {
                                    frame.rotation = turn.as_uint().unwrap_or(0) as u32;
                                }
                            }
                        }
                        3 => frame.width = part.as_uint().unwrap_or(0) as u32,
                        4 => frame.height = part.as_uint().unwrap_or(0) as u32,
                        _ => {}
                    }
                }
            }
            4 => frame.png = field.as_bytes().unwrap_or(&[]).to_vec(),
            _ => {}
        }
    }
    Ok(frame)
}

/// `streamScreenshot`: the display as PNG pictures of at most `width` by `height`, one each
/// time it changes. Ends when the stream is dropped or stopped.
pub struct Screen<'a>(grpc::ServerStream<'a>);

pub fn stream_screen(
    client: &mut Client,
    width: u32,
    height: u32,
) -> Result<Screen<'_>, grpc::Error> {
    client
        .server_stream(
            &format!("{SERVICE}streamScreenshot"),
            &image_format(width, height),
        )
        .map(Screen)
}

impl Screen<'_> {
    /// The next picture, or `None` when the emulator ended the stream.
    pub fn next_frame(&mut self) -> Result<Option<Frame>, grpc::Error> {
        match self.0.next_message()? {
            Some(message) => parse_frame(&message).map(Some),
            None => Ok(None),
        }
    }
}

/// `setVmState` with `SHUTDOWN`: the emulator ends, as it does when it is closed from its own window.
/// `VmRunState` has `state = 1`, and `SHUTDOWN` is 5. The emulator may be gone before it answers, which
/// is the call having worked: a connection that ends then is not an error.
pub fn shutdown(client: &mut Client) -> Result<(), grpc::Error> {
    let mut state = Vec::new();
    pb::put_uint(&mut state, 1, 5);
    match client.unary(&format!("{SERVICE}setVmState"), &state) {
        Ok(_) => Ok(()),
        Err(grpc::Error::Transport(
            crate::infra::h2::Error::Closed | crate::infra::h2::Error::Truncated,
        )) => Ok(()),
        Err(e) => Err(e),
    }
}

/// A `TouchEvent` of one finger: `touches = 1`, a `Touch` that has `x = 1`, `y = 2`,
/// `identifier = 3` and `pressure = 4`. A pressure of 0 lifts the finger. The identifier names the
/// finger: the emulator maps each non-negative one it is given to a slot of its own, so fingers
/// of different views must not share one or they would lift each other's.
fn touch_event(x: i32, y: i32, pressure: i32, finger: i32) -> Vec<u8> {
    let mut out = Vec::new();
    pb::put_message(&mut out, 1, |touch| {
        pb::put_int32(touch, 1, x);
        pb::put_int32(touch, 2, y);
        pb::put_int32(touch, 3, finger);
        pb::put_int32(touch, 4, pressure);
    });
    out
}

/// What the emulator reads as a finger that is down.
const PRESSURE_DOWN: i32 = 1024;

/// `sendTouch`: finger number `finger` (not negative) is at (`x`, `y`) in device pixels, pressed or
/// lifted.
pub fn send_touch(
    client: &mut Client,
    finger: i32,
    x: i32,
    y: i32,
    down: bool,
) -> Result<(), grpc::Error> {
    let pressure = if down { PRESSURE_DOWN } else { 0 };
    client
        .unary(
            &format!("{SERVICE}sendTouch"),
            &touch_event(x, y, pressure, finger.max(0)),
        )
        .map(|_| ())
}

/// The keys a page may press. A fixed list: the page never sends the emulator a key name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Back,
    Home,
    Recents,
    Enter,
    Backspace,
    Delete,
    Tab,
    Left,
    Right,
    Up,
    Down,
    /// Pastes the clipboard into the focused field. Only the server presses it, after it has set
    /// the clipboard: `parse` never gives it, so a page cannot ask for it.
    Paste,
}

impl Key {
    /// The key a page's word names, or `None` for any other word.
    pub fn parse(word: &str) -> Option<Key> {
        Some(match word {
            "back" => Key::Back,
            "home" => Key::Home,
            "recents" => Key::Recents,
            "enter" => Key::Enter,
            "backspace" => Key::Backspace,
            "delete" => Key::Delete,
            "tab" => Key::Tab,
            "left" => Key::Left,
            "right" => Key::Right,
            "up" => Key::Up,
            "down" => Key::Down,
            _ => return None,
        })
    }

    /// The W3C key name the emulator takes in `KeyboardEvent.key`.
    fn name(self) -> &'static str {
        match self {
            Key::Back => "GoBack",
            Key::Home => "GoHome",
            Key::Recents => "AppSwitch",
            Key::Enter => "Enter",
            Key::Backspace => "Backspace",
            Key::Delete => "Delete",
            Key::Tab => "Tab",
            Key::Left => "ArrowLeft",
            Key::Right => "ArrowRight",
            Key::Up => "ArrowUp",
            Key::Down => "ArrowDown",
            Key::Paste => "Paste",
        }
    }
}

/// A `KeyboardEvent` that presses and releases: `codeType = 1` (Usb is 0), `eventType = 2`
/// (`keypress`, which is down and up) and `key = 4`.
fn key_event(key: Key) -> Vec<u8> {
    let mut out = Vec::new();
    pb::put_uint(&mut out, 1, 0);
    pb::put_uint(&mut out, 2, 2);
    pb::put_string(&mut out, 4, key.name());
    out
}

/// `sendKey`.
pub fn send_key(client: &mut Client, key: Key) -> Result<(), grpc::Error> {
    client
        .unary(&format!("{SERVICE}sendKey"), &key_event(key))
        .map(|_| ())
}

/// A `KeyboardEvent` that types `text`, which is `text = 5`. The emulator types printable ASCII
/// this way and drops anything else, so the caller sends the rest through the clipboard.
fn text_event(text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    pb::put_uint(&mut out, 1, 0);
    pb::put_uint(&mut out, 2, 2);
    pb::put_string(&mut out, 5, text);
    out
}

/// `sendKey` with a text to type.
pub fn send_text(client: &mut Client, text: &str) -> Result<(), grpc::Error> {
    client
        .unary(&format!("{SERVICE}sendKey"), &text_event(text))
        .map(|_| ())
}

/// A `ClipData`, which has `text = 1`.
fn clip_data(text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    pb::put_string(&mut out, 1, text);
    out
}

/// `setClipboard`: the emulator's clipboard becomes `text`.
pub fn set_clipboard(client: &mut Client, text: &str) -> Result<(), grpc::Error> {
    client
        .unary(&format!("{SERVICE}setClipboard"), &clip_data(text))
        .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    const INI: &str = "avd.id=Pixel_9_API_36\nport.serial=5554\nport.adb=5555\navd.name=Pixel 9 API 36\n\
                       emulator.version=37.2.13.0\ngrpc.token=sEcReT-tok_en\ngrpc.port=8554\n";

    #[test]
    fn booted_is_field_three_and_an_absent_field_is_not_booted() {
        let mut yes = Vec::new();
        pb::put_uint(&mut yes, 1, 5);
        pb::put_uint(&mut yes, 3, 1);
        assert!(parse_booted(&yes));
        // proto3 leaves a false bool out, so what the emulator says before it has booted has no field 3.
        let mut absent = Vec::new();
        pb::put_uint(&mut absent, 1, 5);
        assert!(!parse_booted(&absent));
        assert!(!parse_booted(&[]));
        let mut explicit_false = Vec::new();
        pb::put_uint(&mut explicit_false, 3, 0);
        assert!(!parse_booted(&explicit_false));
    }

    #[test]
    fn the_adb_serial_is_made_of_the_console_port() {
        let e = entry(me(), Some(INI));
        assert_eq!(e.adb_serial().as_deref(), Some("emulator-5554"));
        assert_eq!(entry(me(), Some("avd.id=A\n")).adb_serial(), None);
    }

    /// This process's own pid, which is certainly alive.
    fn me() -> u32 {
        std::process::id()
    }

    fn write(dir: &Path, pid: u32, text: &str) {
        std::fs::write(dir.join(format!("pid_{pid}.ini")), text).unwrap();
    }

    /// A pid that is not alive: a child that has been waited for.
    #[cfg(unix)]
    fn dead_pid() -> u32 {
        let mut child = std::process::Command::new("true").spawn().unwrap();
        let pid = child.id();
        child.wait().unwrap();
        pid
    }

    #[test]
    fn an_emulator_is_listed_with_its_id_name_and_what_it_takes_to_reach_it() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), me(), INI);
        let found = list(dir.path()).unwrap();
        assert_eq!(found.len(), 1);
        let e = &found[0];
        assert_eq!(e.id, "5554-Pixel_9_API_36");
        assert_eq!(e.name, "Pixel 9 API 36");
        assert_eq!(e.avd.as_deref(), Some("Pixel_9_API_36"));
        assert_eq!(e.pid, me());
        assert!(e.controllable());
        let control = e.control.as_ref().unwrap();
        assert_eq!(control.addr(), "127.0.0.1:8554".parse().unwrap());
        // The token is not in what a log line would print.
        assert!(!format!("{e:?}").contains("sEcReT"));
        assert!(valid_id(&e.id));
    }

    /// Liveness is only looked at where `kill(pid, 0)` can be asked.
    #[cfg(unix)]
    #[test]
    fn a_dead_process_is_not_listed() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), dead_pid(), INI);
        assert!(list(dir.path()).unwrap().is_empty());
    }

    #[test]
    fn a_stray_file_and_a_missing_directory_are_not_listed() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("notes.txt"), "x").unwrap();
        std::fs::write(dir.path().join("pid_abc.ini"), INI).unwrap();
        std::fs::write(dir.path().join("pid_.ini"), INI).unwrap();
        assert!(list(dir.path()).unwrap().is_empty());
        assert!(list(&dir.path().join("none")).unwrap().is_empty());
    }

    /// Only a directory that is not there is "none running": a path that is not a directory
    /// is an error, which a caller does not read as an empty list.
    /// A FIFO named like an ini file would block a blocking open for ever.
    #[cfg(unix)]
    #[test]
    fn a_file_that_is_not_a_regular_file_is_listed_as_one_that_cannot_be_controlled() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(format!("pid_{}.ini", me()));
        let c = std::ffi::CString::new(path.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        let (tx, rx) = std::sync::mpsc::channel();
        let dir_path = dir.path().to_path_buf();
        std::thread::spawn(move || tx.send(list(&dir_path)).ok());
        let found = rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("the listing did not block on the FIFO")
            .unwrap();
        assert_eq!(found.len(), 1);
        assert!(!found[0].controllable());
    }

    /// Two entries whose ids are at the limit are still two ids.
    #[cfg(unix)]
    #[test]
    fn ids_stay_unique_when_the_base_is_already_at_the_limit() {
        let dir = tempfile::tempdir().unwrap();
        let text = format!("avd.id={}\nport.serial=5554\n", "a".repeat(200));
        write(dir.path(), me(), &text);
        write(dir.path(), std::os::unix::process::parent_id(), &text);
        let found = list(dir.path()).unwrap();
        assert_eq!(found.len(), 2);
        assert_ne!(found[0].id, found[1].id);
        for e in &found {
            assert!(valid_id(&e.id) && e.id.len() <= MAX_ID, "{}", e.id);
        }
        // And the helper keeps room for the suffix, and tries again if that is taken too.
        let base = "b".repeat(64);
        let id = unique_id(&base, 42, |_| false);
        assert_eq!(id.len(), 64);
        assert!(id.ends_with("-p42"));
        let next = unique_id(&base, 42, |c| c == id);
        assert_ne!(next, id);
        assert!(next.len() <= 64 && next.ends_with("-p42-1"), "{next}");
    }

    #[cfg(unix)]
    #[test]
    fn a_directory_that_cannot_be_read_is_an_error_not_an_empty_list() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a-file");
        std::fs::write(&file, "x").unwrap();
        assert!(list(&file).is_err());
        assert!(find(&file, "5554-A").is_err());
        // An id that cannot be one is none, with no directory read at all.
        assert!(find(&file, "../x").unwrap().is_none());
    }

    #[test]
    fn a_file_that_says_too_little_is_listed_as_one_that_cannot_be_controlled() {
        let dir = tempfile::tempdir().unwrap();
        let pid = me();
        for (text, controllable) in [
            ("avd.id=A\nport.serial=5554\navd.name=A\n", false),
            ("avd.id=A\nport.serial=5554\ngrpc.port=8554\n", false),
            (
                "avd.id=A\nport.serial=5554\ngrpc.port=0\ngrpc.token=t\n",
                false,
            ),
            (
                "avd.id=A\nport.serial=5554\ngrpc.port=99999\ngrpc.token=t\n",
                false,
            ),
            (
                "avd.id=A\nport.serial=5554\ngrpc.port=8554\ngrpc.token=has space\n",
                false,
            ),
            (
                "avd.id=A\nport.serial=5554\ngrpc.port=8554\ngrpc.token=t\n",
                true,
            ),
            ("", false),
            ("not an ini at all\n\u{0}\u{1}", false),
        ] {
            write(dir.path(), pid, text);
            let found = list(dir.path()).unwrap();
            assert_eq!(found.len(), 1, "{text:?}");
            assert_eq!(found[0].controllable(), controllable, "{text:?}");
            assert!(valid_id(&found[0].id), "{text:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_file_that_cannot_be_read_does_not_hide_the_others() {
        let dir = tempfile::tempdir().unwrap();
        // A directory where a file should be cannot be read as one.
        std::fs::create_dir(dir.path().join(format!("pid_{}.ini", me()))).unwrap();
        // The parent's pid is alive too, and is a different file.
        let parent = std::os::unix::process::parent_id();
        write(dir.path(), parent, INI);
        let found = list(dir.path()).unwrap();
        assert_eq!(found.len(), 2);
        let unreadable = found.iter().find(|e| e.pid == me()).unwrap();
        assert!(!unreadable.controllable());
        assert_eq!(unreadable.id, format!("pid{}", me()));
        assert!(
            found
                .iter()
                .find(|e| e.pid == parent)
                .unwrap()
                .controllable()
        );
    }

    #[cfg(unix)]
    #[test]
    fn ids_are_safe_to_compare_and_made_unique() {
        let dir = tempfile::tempdir().unwrap();
        let text = "avd.id=We ird/../Name\nport.serial=5554\ngrpc.port=1\ngrpc.token=t\n";
        write(dir.path(), me(), text);
        let parent = std::os::unix::process::parent_id();
        write(dir.path(), parent, text);
        let found = list(dir.path()).unwrap();
        assert_eq!(found.len(), 2);
        assert_ne!(found[0].id, found[1].id);
        for e in &found {
            assert!(valid_id(&e.id), "{}", e.id);
            assert!(!e.id.contains('/'));
        }
        // A long AVD id is cut.
        let long = format!("avd.id={}\nport.serial=1\n", "a".repeat(200));
        write(dir.path(), me(), &long);
        assert!(list(dir.path()).unwrap().iter().all(|e| e.id.len() <= 64));
    }

    #[test]
    fn find_only_answers_a_well_formed_id_that_a_fresh_listing_has() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), me(), INI);
        assert!(find(dir.path(), "5554-Pixel_9_API_36").unwrap().is_some());
        for id in [
            "",
            "nope",
            "../etc/passwd",
            "5554-Pixel 9 API 36",
            "a/b",
            &"x".repeat(65),
        ] {
            assert!(find(dir.path(), id).unwrap().is_none(), "{id:?}");
        }
        // Gone once the file is.
        std::fs::remove_file(dir.path().join(format!("pid_{}.ini", me()))).unwrap();
        assert!(find(dir.path(), "5554-Pixel_9_API_36").unwrap().is_none());
    }

    #[test]
    fn the_default_directory_follows_the_platform() {
        let s = |v: &str| Some(OsString::from(v));
        assert_eq!(
            dir_for(true, s("/Users/a"), None, None),
            Some(PathBuf::from(
                "/Users/a/Library/Caches/TemporaryItems/avd/running"
            ))
        );
        assert_eq!(dir_for(true, None, None, None), None);
        assert_eq!(
            dir_for(false, s("/home/a"), s("/run/user/1000"), s("a")),
            Some(PathBuf::from("/run/user/1000/avd/running"))
        );
        assert_eq!(
            dir_for(false, s("/home/a"), None, s("a")),
            Some(PathBuf::from("/tmp/android-a/avd/running"))
        );
        assert_eq!(dir_for(false, None, s(""), None), None);
    }

    #[test]
    fn the_messages_are_written_with_the_field_numbers_of_the_proto() {
        assert_eq!(
            pb::fields(&image_format(270, 606))
                .map(|f| {
                    let f = f.unwrap();
                    (f.number, f.as_uint().unwrap())
                })
                .collect::<Vec<_>>(),
            vec![(1, 0), (3, 270), (4, 606)]
        );
        // A touch: TouchEvent.touches[0] = Touch { x, y, identifier, pressure }.
        let touch = touch_event(540, 1200, PRESSURE_DOWN, 7);
        let outer: Vec<_> = pb::fields(&touch).map(Result::unwrap).collect();
        assert_eq!(outer.len(), 1);
        assert_eq!(outer[0].number, 1);
        let inner: Vec<_> = pb::fields(outer[0].as_bytes().unwrap())
            .map(|f| {
                let f = f.unwrap();
                (f.number, f.as_int32().unwrap())
            })
            .collect();
        assert_eq!(inner, vec![(1, 540), (2, 1200), (3, 7), (4, 1024)]);
        // A key press by name.
        let key = key_event(Key::Home);
        let fields: Vec<_> = pb::fields(&key).map(Result::unwrap).collect();
        assert_eq!(fields[1].as_uint(), Some(2), "keypress");
        assert_eq!(fields[2].number, 4);
        assert_eq!(fields[2].as_str(), Some("GoHome"));
        assert_eq!(Key::Back.name(), "GoBack");
        assert_eq!(Key::Recents.name(), "AppSwitch");
        // A text to type: KeyboardEvent.text, with no key.
        let typed = text_event("abc");
        let fields: Vec<_> = pb::fields(&typed).map(Result::unwrap).collect();
        assert_eq!(fields.len(), 3);
        assert_eq!(fields[1].as_uint(), Some(2), "keypress");
        assert_eq!(fields[2].number, 5);
        assert_eq!(fields[2].as_str(), Some("abc"));
        // The clipboard: ClipData.text.
        let clip = clip_data("日本");
        let fields: Vec<_> = pb::fields(&clip).map(Result::unwrap).collect();
        assert_eq!(fields.len(), 1);
        assert_eq!(fields[0].number, 1);
        assert_eq!(fields[0].as_str(), Some("日本"));
    }

    #[test]
    fn only_the_keys_of_the_fixed_table_are_known_and_paste_is_not_one_of_them() {
        for (word, key, name) in [
            ("back", Key::Back, "GoBack"),
            ("home", Key::Home, "GoHome"),
            ("recents", Key::Recents, "AppSwitch"),
            ("enter", Key::Enter, "Enter"),
            ("backspace", Key::Backspace, "Backspace"),
            ("delete", Key::Delete, "Delete"),
            ("tab", Key::Tab, "Tab"),
            ("left", Key::Left, "ArrowLeft"),
            ("right", Key::Right, "ArrowRight"),
            ("up", Key::Up, "ArrowUp"),
            ("down", Key::Down, "ArrowDown"),
        ] {
            assert_eq!(Key::parse(word), Some(key), "{word:?}");
            assert_eq!(key.name(), name);
        }
        assert_eq!(Key::Paste.name(), "Paste");
        for other in [
            "",
            "Back",
            "GoHome",
            "power",
            "menu",
            "back ",
            "a",
            "paste",
            "Paste",
            "Enter",
            "ArrowLeft",
        ] {
            assert_eq!(Key::parse(other), None, "{other:?}");
        }
    }

    #[test]
    fn the_display_size_is_read_from_the_platform_config() {
        let mut status = Vec::new();
        pb::put_string(&mut status, 1, "37.2.13");
        for (k, v) in [
            ("hw.lcd.density", "420"),
            ("hw.lcd.width", "1080"),
            ("hw.lcd.height", "2400"),
        ] {
            pb::put_message(&mut status, 8, |entry| {
                pb::put_string(entry, 1, k);
                pb::put_string(entry, 2, v);
            });
        }
        assert_eq!(
            parse_status(&status),
            Some(Device {
                width: 1080,
                height: 2400
            })
        );
        // No size, a size that is not a number, or zero.
        assert_eq!(parse_status(&[]), None);
        let mut bad = Vec::new();
        for (k, v) in [("hw.lcd.width", "wide"), ("hw.lcd.height", "2400")] {
            pb::put_message(&mut bad, 8, |entry| {
                pb::put_string(entry, 1, k);
                pb::put_string(entry, 2, v);
            });
        }
        assert_eq!(parse_status(&bad), None);
        assert_eq!(parse_status(&[0xff, 0xff]), None, "garbage is no size");
        // The deprecated list, which is where an emulator that was checked has them.
        let mut old = Vec::new();
        pb::put_message(&mut old, 5, |list| {
            for (k, v) in [("hw.lcd.width", "1080"), ("hw.lcd.height", "2424")] {
                pb::put_message(list, 1, |entry| {
                    pb::put_string(entry, 1, k);
                    pb::put_string(entry, 2, v);
                });
            }
        });
        assert_eq!(
            parse_status(&old),
            Some(Device {
                width: 1080,
                height: 2424
            })
        );
    }

    #[test]
    fn a_frame_is_read_with_its_size_rotation_and_bytes_and_a_blank_one_is_known() {
        let mut image = Vec::new();
        pb::put_message(&mut image, 1, |format| {
            pb::put_message(format, 2, |rotation| pb::put_uint(rotation, 1, 1));
            pb::put_uint(format, 3, 270);
            pb::put_uint(format, 4, 606);
        });
        pb::put_bytes(&mut image, 4, b"\x89PNG....");
        pb::put_uint(&mut image, 5, 42);
        let frame = parse_frame(&image).unwrap();
        assert_eq!((frame.width, frame.height, frame.rotation), (270, 606, 1));
        assert_eq!(frame.png, b"\x89PNG....");
        assert!(!frame.is_blank());

        let blank = parse_frame(&[]).unwrap();
        assert!(blank.is_blank());
        let mut zero = Vec::new();
        pb::put_message(&mut zero, 1, |f| {
            pb::put_uint(f, 3, 0);
            pb::put_uint(f, 4, 0);
        });
        assert!(parse_frame(&zero).unwrap().is_blank());
        assert!(
            parse_frame(&[0x0a, 0x09, 1]).is_err(),
            "cut short is an error"
        );
    }

    /// Against a running emulator, which the environment names by its ini file:
    ///
    /// `ADJ_EMULATOR_INI=$HOME/Library/Caches/TemporaryItems/avd/running/pid_<pid>.ini \
    ///  cargo test --lib infra::emulator -- --ignored --nocapture`
    ///
    /// It asks for the status and one picture, and touches nothing. The token is not printed.
    #[test]
    #[ignore = "needs a running emulator: set ADJ_EMULATOR_INI"]
    fn a_running_emulator_answers_status_and_streams_a_scaled_picture() {
        let Some(path) = std::env::var_os("ADJ_EMULATOR_INI") else {
            panic!("ADJ_EMULATOR_INI is not set");
        };
        let path = PathBuf::from(path);
        let pid =
            pid_of(path.file_name().unwrap().to_str().unwrap()).expect("a pid_<pid>.ini file");
        let text = read_ini(&path).unwrap();
        let emulator = entry(pid, Some(&text));
        println!(
            "emulator {:?} ({}), controllable: {}",
            emulator.name,
            emulator.id,
            emulator.controllable()
        );
        let control = emulator.control.expect("the ini has a gRPC port and token");

        let mut client = connect(&control).unwrap();
        client
            .set_read_timeout(Some(std::time::Duration::from_secs(10)))
            .unwrap();
        let device = status(&mut client).unwrap();
        println!("display {}x{}", device.width, device.height);
        assert!(device.width > 0 && device.height > 0);

        // A second connection takes the stream, as the relay does.
        let mut screen_client = connect(&control).unwrap();
        screen_client
            .set_read_timeout(Some(std::time::Duration::from_secs(10)))
            .unwrap();
        let mut screen = stream_screen(&mut screen_client, 270, 606).unwrap();
        let frame = screen.next_frame().unwrap().expect("a frame");
        println!(
            "frame {}x{} rotation {} {} bytes",
            frame.width,
            frame.height,
            frame.rotation,
            frame.png.len()
        );
        assert!(!frame.is_blank());
        assert_eq!(&frame.png[..8], b"\x89PNG\r\n\x1a\n");
        assert!(frame.width <= 606 && frame.height <= 606);
        // The status call still works on the first connection while the stream runs.
        assert_eq!(status(&mut client).unwrap(), device);
    }
}
