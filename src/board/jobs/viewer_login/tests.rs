use super::*;

#[test]
fn the_read_parses_and_trims_the_login_with_exact_gh_args() {
    let ran = |ok: bool, stdout: &str, stderr: &str| {
        let stdout = stdout.to_string();
        let stderr = stderr.to_string();
        move |args: &[&str], _| {
            assert_eq!(
                args,
                ["api", "--hostname", "github.com", "user", "--jq", ".login"]
            );
            Ok(GhRun {
                ok,
                stdout: stdout.clone(),
                stderr: stderr.clone(),
            })
        }
    };
    assert_eq!(
        read_with(&ran(true, "  Octo-Cat\n", "")),
        Ok("Octo-Cat".to_string())
    );
    assert_eq!(read_with(&ran(false, "", "boom\n")), Err("boom".into()));
    assert!(read_with(&|_, _| Err("gh missing".into())).is_err());
    for bad in ["", "  \n", "a/b", "-acme", "a b", &"a".repeat(40)] {
        assert!(read_with(&ran(true, bad, "")).is_err(), "{bad:?}");
    }
}

#[test]
fn failures_back_off_and_leave_look_as_none_until_a_read_succeeds() {
    let viewer = ViewerLogin::default();
    let now = Instant::now();
    assert!(viewer.should_ask(now));
    assert_eq!(viewer.look(), None);

    // First failure: wait retry_after(1), not asked before, asked at or after.
    viewer.record(Err("offline".into()), now);
    assert_eq!(viewer.look(), None);
    let wait1 = retry_after(1);
    assert!(!viewer.should_ask(now));
    assert!(!viewer.should_ask(now + wait1 - Duration::from_secs(1)));
    assert!(viewer.should_ask(now + wait1));

    // Second failure grows the wait.
    let t2 = now + wait1;
    viewer.record(Err("offline".into()), t2);
    assert_eq!(viewer.look(), None);
    let wait2 = retry_after(2);
    assert!(wait2 > wait1);
    assert!(!viewer.should_ask(t2 + wait2 - Duration::from_secs(1)));
    assert!(viewer.should_ask(t2 + wait2));

    // Third failure grows the wait again.
    let t3 = t2 + wait2;
    viewer.record(Err("offline".into()), t3);
    let wait3 = retry_after(3);
    assert!(wait3 > wait2);
    assert!(!viewer.should_ask(t3 + wait3 - Duration::from_secs(1)));
    assert!(viewer.should_ask(t3 + wait3));
}

#[test]
fn once_read_it_is_kept_and_never_asked_again() {
    let viewer = ViewerLogin::default();
    let now = Instant::now();
    viewer.record(Ok("OctoCat".into()), now);
    assert_eq!(viewer.look().as_deref(), Some("OctoCat"));
    assert!(!viewer.should_ask(now));
    assert!(!viewer.should_ask(now + Duration::from_secs(7 * 24 * 60 * 60)));
}

#[test]
fn a_read_in_flight_is_not_started_again_and_unmark_clears_it_on_drop() {
    let viewer = ViewerLogin::default();
    let now = Instant::now();
    viewer.state.lock().unwrap().asking = true;
    assert!(!viewer.should_ask(now));
    drop(Unmark {
        viewer: &viewer,
        armed: true,
    });
    assert!(viewer.should_ask(now));
}
