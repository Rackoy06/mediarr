//! Expiry, the session cap and throttling, with invented clock readings.

use super::*;

fn after(start: Now, seconds: u64) -> Now {
    Now {
        monotonic: start.monotonic + Duration::from_secs(seconds),
        wall: start.wall + Duration::from_secs(seconds),
    }
}

#[test]
fn a_session_ends_when_idle_or_too_old_on_either_clock() {
    let start = Now::read();
    let token = [1; 32];
    let mut sessions = Sessions::default();
    sessions.insert(token, start, false);
    assert!(sessions.touch(&token, after(start, IDLE.as_secs() - 1)));
    assert!(!sessions.touch(&token, after(start, 2 * IDLE.as_secs())));

    // Kept in use, it still ends after its lifetime.
    sessions.insert(token, start, false);
    let mut at = 0;
    while at + 600 < LIFETIME.as_secs() {
        at += 600;
        assert!(sessions.touch(&token, after(start, at)), "{at}");
    }
    assert!(!sessions.touch(&token, after(start, LIFETIME.as_secs())));

    // Only one clock moving is enough, as after sleep or a clock change.
    for now in [
        Now {
            wall: start.wall + IDLE,
            ..start
        },
        Now {
            monotonic: start.monotonic + IDLE,
            ..start
        },
    ] {
        sessions.insert(token, start, false);
        assert!(!sessions.touch(&token, now));
    }
    sessions.insert(token, start, false);
    let set_back = Now {
        wall: start.wall - LIFETIME,
        ..after(start, 1)
    };
    assert!(sessions.touch(&token, set_back));
}

#[test]
fn a_ninth_session_ends_the_oldest_and_others_are_unaffected() {
    let start = Now::read();
    let mut sessions = Sessions::default();
    for number in 0..=8u8 {
        sessions.insert([number; 32], after(start, number.into()), false);
    }
    let now = after(start, 9);
    assert_eq!(sessions.0.len(), MAX_SESSIONS);
    assert!(!sessions.touch(&[0; 32], now));
    assert!(sessions.touch(&[1; 32], now));
    sessions.remove(&[1; 32]);
    assert!(!sessions.touch(&[1; 32], now));
    assert!(sessions.touch(&[8; 32], now));
    let mut near = [8; 32];
    near[31] = 9;
    assert!(!sessions.touch(&near, now));
}

#[test]
fn failures_bring_doubling_delays_and_then_a_stop() {
    let mut throttle = Throttle::default();
    let mut now = Instant::now();
    for _ in 0..FREE_FAILURES {
        throttle.admit(now).unwrap();
    }
    let mut waits = Vec::new();
    while throttle.failures < MAX_FAILURES {
        let Err(Refusal::Delayed(wait)) = throttle.admit(now) else {
            panic!("admitted during a delay");
        };
        waits.push(wait);
        // Refused attempts are not counted and do not extend the delay.
        assert_eq!(throttle.admit(now), Err(Refusal::Delayed(wait)));
        now += Duration::from_secs(wait);
        throttle.admit(now).unwrap();
    }
    assert_eq!(waits[..5], [1, 2, 4, 8, 16]);
    assert_eq!(waits.last(), Some(&MAX_DELAY.as_secs()));
    now += LIFETIME;
    assert_eq!(throttle.admit(now), Err(Refusal::Locked));
}

#[test]
fn on_a_network_delays_are_short_and_never_end_in_a_stop() {
    let mut throttle = Throttle {
        policy: LAN,
        ..Throttle::default()
    };
    let mut now = Instant::now();
    for _ in 0..3 * MAX_FAILURES {
        match throttle.admit(now) {
            Ok(()) => {}
            Err(Refusal::Delayed(wait)) => {
                assert!(wait <= LAN_MAX_DELAY.as_secs(), "{wait}");
                now += Duration::from_secs(wait);
                throttle.admit(now).unwrap();
            }
            Err(other) => panic!("{other:?}"),
        }
    }
    throttle.clear();
    assert_eq!(throttle.policy.max_delay, LAN_MAX_DELAY);
    assert_eq!(throttle.admit(now), Ok(()));
}

#[test]
fn a_network_session_outlasts_a_week_of_use_but_not_a_week_unused() {
    let start = Now::read();
    let token = [1; 32];
    let mut sessions = Sessions(Vec::new(), LAN);
    sessions.insert(token, start, false);
    let day = 24 * 60 * 60;
    for days in [6, 12, 18, 24, 29] {
        assert!(sessions.touch(&token, after(start, days * day)), "{days}");
    }
    assert!(!sessions.touch(&token, after(start, 30 * day)));
    sessions.insert(token, start, false);
    assert!(!sessions.touch(&token, after(start, 7 * day)));
}

#[test]
fn tokens_have_one_written_form() {
    let token = random().unwrap();
    assert_ne!(token, random().unwrap());
    assert_eq!(from_hex(&hex(&token)), Some(token));
    for bad in [
        String::new(),
        "a".repeat(63),
        "a".repeat(65),
        "A".repeat(64),
        "g".repeat(64),
        "é".repeat(32),
        format!("+{}", "a".repeat(63)),
    ] {
        assert_eq!(from_hex(&bad), None, "{bad}");
    }
}

#[tokio::test]
async fn a_verified_attempt_keeps_others_out_until_its_session_is_issued() {
    const PASSWORD: &str = "zebra-quilt-canary-7391";
    let directory = tempfile::tempdir().unwrap();
    crate::storage::init(directory.path()).unwrap();
    let mut store = crate::storage::open(directory.path()).unwrap();
    store
        .create_first_account("sam", &accounts::hash(PASSWORD).unwrap())
        .unwrap();
    let list = directory.path().join(blocklist::FILE);
    std::fs::write(&list, "made-up entry\n").unwrap();
    #[cfg(unix)]
    std::fs::set_permissions(&list, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
    let state = Arc::new(SignIn::new(&store, directory.path(), 8967).unwrap());
    let entry = |text: &str| Zeroizing::new(text.to_owned());
    let attempt = |password: &str| Arc::clone(&state).sign_in(entry("sam"), entry(password), false);

    let permit = Arc::clone(&state)
        .check(entry("sam"), entry(PASSWORD))
        .await
        .unwrap();
    // Verified but not yet issued: a later attempt is turned away, uncounted.
    assert_eq!(
        attempt("walnut-ferry-canary-4826").await,
        Err(Refusal::Busy)
    );
    assert_eq!(locked(&state.throttle).failures, 1);
    let _ = state.issue(permit, false).unwrap();
    assert_eq!(locked(&state.throttle).failures, 0);
    assert_eq!(
        attempt("walnut-ferry-canary-4826").await,
        Err(Refusal::Invalid)
    );
    assert_eq!(locked(&state.throttle).failures, 1);
}

#[tokio::test]
async fn a_remembered_session_outlasts_a_restart_until_signed_out_or_a_new_password() {
    let directory = tempfile::tempdir().unwrap();
    let account = || Account {
        username: "sam".to_owned(),
        hash: "first-hash".to_owned(),
    };
    let build = |account: Account| {
        let lan = Address::Lan(Allowed::new("").unwrap());
        Arc::new(SignIn::build(directory.path(), Some(account), None, lan, LAN).unwrap())
    };
    let state = build(account());
    let permit = || Arc::clone(&state.verifier).try_acquire_owned().unwrap();
    let kept = Arc::clone(&state).start(permit(), true).await.unwrap();
    let passing = Arc::clone(&state).start(permit(), false).await.unwrap();
    assert!(state.remembered_for(&kept).is_some());
    assert!(state.remembered_for(&passing).is_none());
    let written = std::fs::read_to_string(directory.path().join(REMEMBERED)).unwrap();
    assert!(!written.contains(&hex(&kept)));
    // Neither time nor newer sessions end it.
    for session in &mut locked(&state.sessions).0 {
        session.used.wall -= LAN_LIFETIME;
        session.created.wall -= LAN_LIFETIME;
    }
    for _ in 0..MAX_SESSIONS {
        Arc::clone(&state).start(permit(), false).await.unwrap();
    }
    assert!(state.authenticated(&kept));

    let restarted = build(account());
    assert!(restarted.authenticated(&kept));
    assert!(!restarted.authenticated(&passing));
    let renewed = Account {
        username: "sam".to_owned(),
        hash: "second-hash".to_owned(),
    };
    assert!(!build(renewed).authenticated(&kept));
    assert!(Arc::clone(&restarted).sign_out(&kept).await);
    assert!(!build(account()).authenticated(&kept));

    let again = build(account());
    let permit = Arc::clone(&again.verifier).try_acquire_owned().unwrap();
    let other = Arc::clone(&again).start(permit, true).await.unwrap();
    assert!(Arc::clone(&again).sign_out_everywhere().await);
    assert!(!again.authenticated(&other));
    assert!(!build(account()).authenticated(&other));
    std::fs::write(directory.path().join(REMEMBERED), "not sessions").unwrap();
    assert!(!build(account()).authenticated(&other));
}
