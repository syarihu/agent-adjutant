//! Asking a running emulator to shut down.

use super::env::Env;
use crate::infra::avd;
use crate::infra::emulator;
use std::time::Duration;

/// How long the emulator may take to answer the call that ends it.
const STOP_TIMEOUT: Duration = Duration::from_secs(10);

/// What came of asking an emulator to shut down.
#[derive(Debug, PartialEq, Eq)]
pub enum StopOutcome {
    /// The emulator took the call.
    Stopped,
    /// The id is not one an emulator has.
    BadId,
    /// No emulator of that id runs.
    NotFound,
    /// The emulators' directory could not be read.
    Discovery,
    /// The emulator offers no remote control.
    NoControl,
    /// The emulator did not take the call.
    Unreachable,
}

/// Ask the emulator `id` (of a fresh discovery, as the screen's is) to shut down, over gRPC `setVmState`.
pub fn stop(env: &Env, id: &str) -> StopOutcome {
    if !emulator::valid_id(id) {
        return StopOutcome::BadId;
    }
    let Some(dir) = &env.emulators else {
        return StopOutcome::NotFound;
    };
    let found = match emulator::find(dir, id) {
        Ok(Some(found)) => found,
        Ok(None) => return StopOutcome::NotFound,
        Err(_) => return StopOutcome::Discovery,
    };
    let Some(control) = found.control else {
        return StopOutcome::NoControl;
    };
    // An emulator that is stopped on purpose is not a start that failed: its claim says it came up, if it was seen
    // to, before it goes.
    if let Some(name) = &found.avd {
        avd::note_up(&env.claims, std::slice::from_ref(name));
    }
    let result = emulator::connect(&control).and_then(|mut client| {
        client.set_read_timeout(Some(STOP_TIMEOUT)).ok();
        client.set_call_timeout(Some(STOP_TIMEOUT));
        emulator::shutdown(&mut client)
    });
    match result {
        Ok(()) => StopOutcome::Stopped,
        Err(_) => StopOutcome::Unreachable,
    }
}

#[cfg(test)]
mod tests {
    use super::super::env::fixture::dirs;
    use super::*;
    use crate::infra::h2::fake::{Peer, listen};
    use crate::infra::protobuf as pb;
    use std::sync::{Arc, Mutex};

    #[test]
    fn stopping_asks_the_emulator_to_shut_down_and_refuses_what_it_cannot() {
        // A scripted emulator that records the VmRunState it is given.
        let (listener, addr) = listen();
        let states = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&states);
        std::thread::spawn(move || {
            let mut peer = Peer::accept(&listener);
            while let Some(req) = peer.try_read_request() {
                let path = req
                    .headers
                    .iter()
                    .find(|(k, _)| k == ":path")
                    .map(|(_, v)| v.clone())
                    .unwrap_or_default();
                if path.ends_with("/setVmState") {
                    let state = pb::fields(req.body.get(5..).unwrap_or(&[]))
                        .next()
                        .and_then(|f| f.ok())
                        .and_then(|f| f.as_uint());
                    seen.lock().unwrap().push(state);
                }
                peer.send_head(req.stream);
                peer.send_data(req.stream, &[0, 0, 0, 0, 0], 16_384, false);
                peer.send_trailers(req.stream, 0, "");
            }
        });
        let d = dirs(addr.port(), true);
        assert_eq!(stop(&d.env, "5554-Pixel_9_API_36"), StopOutcome::Stopped);
        assert_eq!(*states.lock().unwrap(), [Some(5)], "SHUTDOWN");
        assert_eq!(stop(&d.env, "9999-None"), StopOutcome::NotFound);
        assert_eq!(stop(&d.env, "../x"), StopOutcome::BadId);
        assert_eq!(stop(&d.env, ""), StopOutcome::BadId);
    }

    #[test]
    fn an_emulator_that_cannot_be_reached_or_has_no_control_is_told_apart() {
        let closed = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let d = dirs(closed, true);
        let id = "5554-Pixel_9_API_36";
        assert_eq!(stop(&d.env, id), StopOutcome::Unreachable);
        std::fs::write(
            d.env
                .emulators
                .as_ref()
                .unwrap()
                .join(format!("pid_{}.ini", std::process::id())),
            "avd.id=Pixel_9_API_36\nport.serial=5554\n",
        )
        .unwrap();
        assert_eq!(stop(&d.env, id), StopOutcome::NoControl);
    }

    #[test]
    fn an_unreadable_directory_is_not_a_missing_emulator() {
        let mut d = dirs(1, true);
        let file = d.env.logs.parent().unwrap().join("a-file");
        std::fs::write(&file, "x").unwrap();
        d.env.emulators = Some(file);
        assert_eq!(stop(&d.env, "5554-Pixel_9_API_36"), StopOutcome::Discovery);
        d.env.emulators = None;
        assert_eq!(stop(&d.env, "5554-Pixel_9_API_36"), StopOutcome::NotFound);
    }
}
