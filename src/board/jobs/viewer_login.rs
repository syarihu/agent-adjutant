//! The GitHub login `gh` is logged in as, for the persona chat view.
//!
//! One `gh api user --jq .login`, read in the background the first time the work document asks for
//! it and kept in memory for the rest of the resident server's life. The work document never waits
//! for it: until it is read, the `me` field is left out. Failures back off on `owner_icons`'
//! retry schedule.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::infra::gh::GhRun;

use super::owner_icons::retry_after;
use super::valid_login;

/// How `gh` is run, handed in so that a test does not reach GitHub.
type Gh<'a> = &'a dyn Fn(&[&str], Instant) -> Result<GhRun, String>;

const READ_TIMEOUT: Duration = Duration::from_secs(10);

/// The viewer's GitHub login once read, and whether a read is out or waiting out a failure.
#[derive(Default)]
pub struct ViewerLogin {
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    login: Option<String>,
    asking: bool,
    /// How many reads in a row failed.
    failures: u32,
    retry_at: Option<Instant>,
}

/// Clears `asking` if the read thread ends before recording a result.
struct Unmark<'a> {
    viewer: &'a ViewerLogin,
    armed: bool,
}

impl Drop for Unmark<'_> {
    fn drop(&mut self) {
        if self.armed {
            let mut state = self.viewer.state.lock().unwrap_or_else(|e| e.into_inner());
            state.asking = false;
        }
    }
}

impl ViewerLogin {
    /// The login once read, never waiting.
    pub fn look(&self) -> Option<String> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .login
            .clone()
    }

    /// Read the viewer's login in one background thread if it is due. Nothing is started once the
    /// login is known, while a read is out, or before a failed read's retry time.
    pub fn want(self: &Arc<Self>) {
        {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if !due(&state, Instant::now()) {
                return;
            }
            state.asking = true;
        }
        let viewer = Arc::clone(self);
        std::thread::spawn(move || {
            // If the thread panics before `record`, `asking` is cleared so a later poll can try again.
            let mut guard = Unmark {
                viewer: &viewer,
                armed: true,
            };
            // Not under the lock: `gh` can take its whole deadline.
            let read = read_login();
            viewer.record(read, Instant::now());
            guard.armed = false;
        });
    }

    #[cfg(test)]
    fn should_ask(&self, now: Instant) -> bool {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        due(&state, now)
    }

    fn record(&self, read: Result<String, String>, now: Instant) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.asking = false;
        match read {
            Ok(login) => {
                state.login = Some(login);
                state.failures = 0;
                state.retry_at = None;
            }
            Err(_) => {
                state.failures = state.failures.saturating_add(1);
                state.retry_at = Some(now + retry_after(state.failures));
            }
        }
    }
}

/// Whether a read is due at `now`: not yet known, not currently being read, and not waiting out a
/// failure.
fn due(state: &State, now: Instant) -> bool {
    state.login.is_none() && !state.asking && !state.retry_at.is_some_and(|at| now < at)
}

fn read_login() -> Result<String, String> {
    read_with(&|args, deadline| crate::infra::gh::run(None, args, deadline))
}

/// Ask GitHub who `gh` is logged in as. A failed run, an empty answer or a value that is not a
/// GitHub login is an `Err`.
fn read_with(gh: Gh) -> Result<String, String> {
    let args = ["api", "--hostname", super::HOST, "user", "--jq", ".login"];
    let run = gh(&args, Instant::now() + READ_TIMEOUT)?;
    if !run.ok {
        return Err(run.stderr.trim().to_string());
    }
    let login = run.stdout.trim();
    if !valid_login(login) {
        return Err(format!("not a GitHub login: {login}"));
    }
    Ok(login.to_string())
}

#[cfg(test)]
mod tests;
