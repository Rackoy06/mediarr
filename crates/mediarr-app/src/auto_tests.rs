//! Made-up titles against stand-in servers on loopback, with the time passed in.

use std::{
    sync::{Arc, Mutex},
    thread,
};

use zeroize::Zeroizing;

use super::*;
use crate::{
    downloads::tests::{Reply, ok, server, signed_in},
    qbittorrent::Categories,
    storage::{self, UnitKey},
};

/// 2027-01-01T00:00:00Z.
const AT: i64 = 1_798_761_600;
const HOUR: i64 = 60 * 60;

type Served = thread::JoinHandle<Vec<String>>;

struct World {
    directory: tempfile::TempDir,
    auto: Auto,
    downloads: Arc<Downloads>,
    library: Arc<Library>,
    prowlarr: Served,
    qbit: Served,
    tmdb: Served,
}

/// One release as Prowlarr lists it. `hash` is a single hexadecimal digit, repeated.
fn release(name: &str, hash: char, gib: u64, seeds: u32, category: u32) -> String {
    let hash = String::from(hash).repeat(40);
    let size = gib * GIB;
    format!(
        r#"{{"title":"{name}","indexer":"x","protocol":"torrent","size":{size},"seeders":{seeds},"categories":[{{"id":{category}}}],"magnetUrl":"magnet:?xt=urn:btih:{hash}"}}"#
    )
}

fn listed(releases: &[String]) -> Reply {
    ok(&format!("[{}]", releases.join(",")))
}

fn good() -> Reply {
    listed(&[release("Made.Up.1999.1080p.WEB-DL", 'a', 2, 9, 2000)])
}

/// Connected to stand-ins that give these replies after being connected to.
async fn world(found: Vec<Reply>, qbit: Vec<Reply>, tmdb: Vec<Reply>) -> World {
    let directory = tempfile::tempdir().unwrap();
    storage::init(directory.path()).unwrap();
    let store = Arc::new(Mutex::new(storage::open(directory.path()).unwrap()));
    let library = Arc::new(Library::new(store));

    let (url, prowlarr_served) = server(|_| {
        let mut replies = vec![ok(r#"{"appName":"Prowlarr","version":"2"}"#)];
        replies.extend(found);
        replies
    });
    let prowlarr = Arc::new(crate::prowlarr::tests::under_test(directory.path()));
    prowlarr
        .connect(&url, Zeroizing::new("0123456789abcdef".to_owned()))
        .await
        .unwrap();

    let (url, qbit_served) = server(|_| {
        let mut replies = signed_in().to_vec();
        replies.extend(qbit);
        replies
    });
    let mut downloads = Downloads::new(
        directory.path(),
        Arc::clone(&prowlarr),
        Some(Arc::clone(&library)),
    );
    downloads.client.loopback = true;
    let downloads = Arc::new(downloads);
    downloads
        .client
        .connect(
            &url,
            "admin",
            Zeroizing::new("canary-password".to_owned()),
            &Categories::default(),
        )
        .await
        .unwrap();

    let (url, tmdb_served) = server(|_| {
        let mut replies = vec![ok(r#"{"success":true}"#)];
        replies.extend(tmdb);
        replies
    });
    let tmdb = Arc::new(Tmdb::under_test(directory.path(), url));
    tmdb.connect(Zeroizing::new("token".to_owned()))
        .await
        .unwrap();

    let auto = Auto::new(Arc::clone(&library), Arc::clone(&downloads), prowlarr, tmdb);
    World {
        directory,
        auto,
        downloads,
        library,
        prowlarr: prowlarr_served,
        qbit: qbit_served,
        tmdb: tmdb_served,
    }
}

/// Adds a wanted title, switched on for itself.
async fn add(world: &World, kind: &'static str, id: u32, since: &str) {
    let since = since.to_owned();
    world
        .library
        .with(move |store| {
            store.add_title(&TitleRow {
                kind: kind.to_owned(),
                tmdb_id: id,
                title: "Made Up".to_owned(),
                year: Some(1999),
                poster: None,
                anime: false,
                monitored: true,
                seasons: u32::from(kind == "show"),
            })?;
            store.set_auto_title(&AutoTitle {
                kind: kind.to_owned(),
                tmdb_id: id,
                since,
                released: (kind == "movie").then(|| "1999-05-01".to_owned()),
            })
        })
        .await
        .unwrap();
}

fn on() -> AutoState {
    AutoState {
        enabled: true,
        ..AutoState::default()
    }
}

async fn switch_on(world: &World) {
    world.auto.choose(on()).await.unwrap();
}

/// The reserved units, as (season, episode).
async fn reserved(library: &Library) -> Vec<(i64, i64)> {
    library
        .with(|store| store.auto_grabbed())
        .await
        .unwrap()
        .iter()
        .map(|one| (one.season, one.episode))
        .collect()
}

fn film(id: u32) -> Target {
    Target {
        kind: Kind::Movie,
        tmdb_id: id,
        season: None,
        episode: None,
    }
}

fn adds(requests: &[String]) -> usize {
    requests
        .iter()
        .filter(|sent| sent.starts_with("POST /api/v2/torrents/add "))
        .count()
}

/// Sign in again, is it there, add it, is it there now.
fn takes_it() -> Vec<Reply> {
    let mut replies = signed_in().to_vec();
    replies.extend([ok("[]"), ok("Ok."), ok(r#"[{"hash":"x"}]"#)]);
    replies
}

#[test]
fn days_are_counted_in_the_calendar() {
    assert_eq!(date(0), "1970-01-01");
    assert_eq!(date(AT - 1), "2026-12-31");
    assert_eq!(date(AT), "2027-01-01");
    assert_eq!(date(1_835_395_200), "2028-02-29");
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_sought_until_it_is_switched_on() {
    let world = world(Vec::new(), Vec::new(), Vec::new()).await;
    add(&world, "movie", 7, "2027-01-01").await;
    world.auto.pass(AT).await;
    let state = world.auto.state().await.unwrap();
    assert!(!state.enabled);
    assert_eq!(world.prowlarr.join().unwrap().len(), 1);
    assert!(reserved(&world.library).await.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wanted_film_is_sent_once() {
    let world = world(vec![good()], takes_it(), Vec::new()).await;
    add(&world, "movie", 7, "2027-01-01").await;
    switch_on(&world).await;
    world.auto.pass(AT).await;
    assert_eq!(reserved(&world.library).await, [(-1, -1)]);
    world.auto.pass(AT + HOUR).await;
    world.auto.pass(AT + 7 * HOUR).await;
    assert_eq!(world.prowlarr.join().unwrap().len(), 2);
    assert_eq!(adds(&world.qbit.join().unwrap()), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn what_may_have_been_sent_is_never_replaced() {
    let mut replies = signed_in().to_vec();
    replies.extend([ok("[]"), ("500 Internal Server Error", "", String::new())]);
    replies.extend([ok("[]"), ok("[]"), ok("[]"), ok("[]")]);
    let world = world(vec![good()], replies, Vec::new()).await;
    add(&world, "movie", 7, "2027-01-01").await;
    switch_on(&world).await;
    world.auto.pass(AT).await;
    assert_eq!(reserved(&world.library).await, [(-1, -1)]);
    world.auto.pass(AT + 7 * HOUR).await;
    assert_eq!(world.prowlarr.join().unwrap().len(), 2);
    assert_eq!(adds(&world.qbit.join().unwrap()), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_send_that_never_left_gives_its_unit_back() {
    let refused = vec![("403 Forbidden", "", String::new())];
    let world = world(vec![good()], refused, Vec::new()).await;
    add(&world, "movie", 7, "2027-01-01").await;
    switch_on(&world).await;
    world.auto.pass(AT).await;
    assert!(reserved(&world.library).await.is_empty());
    assert_eq!(adds(&world.qbit.join().unwrap()), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_taken_while_a_download_by_hand_is_under_way() {
    let world = world(vec![good()], Vec::new(), Vec::new()).await;
    add(&world, "movie", 7, "2027-01-01").await;
    switch_on(&world).await;
    let by_hand = world.downloads.client.hold().unwrap();
    world.auto.pass(AT).await;
    drop(by_hand);
    assert!(reserved(&world.library).await.is_empty());
    assert_eq!(world.prowlarr.join().unwrap().len(), 2);
    assert_eq!(adds(&world.qbit.join().unwrap()), 0);
}

/// The last look before a send, which is what a change during a search meets.
#[tokio::test(flavor = "multi_thread")]
async fn a_change_made_while_searching_stops_the_send() {
    let world = world(Vec::new(), Vec::new(), Vec::new()).await;
    add(&world, "movie", 7, "2027-01-01").await;
    switch_on(&world).await;
    let used = world.auto.state().await.unwrap();

    // Switched off.
    world.auto.choose(AutoState::default()).await.unwrap();
    assert!(world.auto.admit(film(7), &used, AT).await.is_none());
    // Another profile.
    let smaller = AutoState {
        enabled: true,
        film_gib: 1,
        ..AutoState::default()
    };
    world.auto.choose(smaller).await.unwrap();
    assert!(world.auto.admit(film(7), &used, AT).await.is_none());
    switch_on(&world).await;
    // Marked as had, by hand or by a download of another release.
    let key = film(7).key();
    world
        .library
        .with(move |store| store.set_have(key, true))
        .await
        .unwrap();
    assert!(world.auto.admit(film(7), &used, AT).await.is_none());
    world
        .library
        .with(move |store| {
            store.set_have(key, false)?;
            store.set_grab(key, Some(("ab", "http://qbit:8080")))
        })
        .await
        .unwrap();
    assert!(world.auto.admit(film(7), &used, AT).await.is_none());
    world
        .library
        .with(move |store| {
            store.set_grab(key, None)?;
            store.clear_auto_title("movie", 7)
        })
        .await
        .unwrap();
    // Switched off for the title.
    assert!(world.auto.admit(film(7), &used, AT).await.is_none());
    // No longer wanted.
    add(&world, "movie", 7, "2027-01-01").await;
    world
        .library
        .with(|store| store.set_monitored("movie", 7, false))
        .await
        .unwrap();
    assert!(world.auto.admit(film(7), &used, AT).await.is_none());
    world
        .library
        .with(|store| store.remove_title("movie", 7))
        .await
        .unwrap();
    assert!(
        world
            .library
            .with(|store| store.auto_titles())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(reserved(&world.library).await.is_empty());

    add(&world, "movie", 7, "2027-01-01").await;
    let still = world.auto.admit(film(7), &used, AT).await.unwrap();
    assert!(world.auto.admit(film(7), &used, AT).await.is_none());
    // Switched off after being admitted: the last look says so.
    world.auto.choose(AutoState::default()).await.unwrap();
    assert!(!still.await);
}

#[tokio::test(flavor = "multi_thread")]
async fn no_more_than_ten_are_taken_in_a_day() {
    let world = world(Vec::new(), Vec::new(), Vec::new()).await;
    switch_on(&world).await;
    let used = world.auto.state().await.unwrap();
    for id in 1..=11 {
        add(&world, "movie", id, "2027-01-01").await;
    }
    for id in 1..=10 {
        assert!(
            world.auto.admit(film(id), &used, AT).await.is_some(),
            "{id}"
        );
    }
    assert!(world.auto.admit(film(11), &used, AT + HOUR).await.is_none());
    assert_eq!(reserved(&world.library).await.len(), 10);
    assert!(
        world
            .auto
            .admit(film(11), &used, AT + 23 * HOUR)
            .await
            .is_none()
    );
    assert!(
        world
            .auto
            .admit(film(11), &used, AT + 25 * HOUR)
            .await
            .is_some()
    );

    // The count is in the database, so it holds for whatever opens it next.
    let World {
        directory,
        auto,
        downloads,
        library,
        ..
    } = world;
    drop((auto, downloads, library));
    let mut store = storage::open(directory.path()).unwrap();
    assert_eq!(store.auto_grabbed().unwrap().len(), 11);
    let key = film(12).key();
    assert!(
        !store
            .reserve(key, AT + 25 * HOUR, AT + HOUR - DAY, 1)
            .unwrap()
    );
}

/// A restart, an update and a restored backup all start like this: the database says on,
/// and perhaps says nothing of what was sent since it was copied.
#[tokio::test(flavor = "multi_thread")]
async fn a_restored_configuration_does_not_switch_itself_on() {
    let directory = tempfile::tempdir().unwrap();
    storage::init(directory.path()).unwrap();
    storage::open(directory.path())
        .unwrap()
        .set_auto_state(&on())
        .unwrap();
    let world = world(Vec::new(), Vec::new(), Vec::new()).await;
    add(&world, "movie", 7, "2027-01-01").await;
    // The whole of what was copied, put into a process that has only just started.
    let restored = storage::open(directory.path())
        .unwrap()
        .auto_state()
        .unwrap();
    world
        .library
        .with(move |store| store.set_auto_state(&restored))
        .await
        .unwrap();
    assert!(!world.auto.armed());
    world.auto.pass(AT).await;
    assert!(world.auto.admit(film(7), &on(), AT).await.is_none());
    assert_eq!(world.prowlarr.join().unwrap().len(), 1);
    assert!(reserved(&world.library).await.is_empty());
}

/// A release chosen by hand, then an automatic one with another hash, and the reverse.
#[tokio::test(flavor = "multi_thread")]
async fn one_film_never_gets_a_second_release_beside_the_first() {
    let other = release("Made.Up.1999.1080p.BluRay", 'b', 2, 9, 2000);
    let mut qbit = takes_it();
    // By hand: sign in, and the first is still listed.
    qbit.extend(signed_in());
    qbit.push(ok(&format!(
        r#"[{{"hash":"{}","progress":0.5}}]"#,
        "a".repeat(40)
    )));
    let world = world(vec![good(), listed(&[other])], qbit, Vec::new()).await;
    add(&world, "movie", 7, "2027-01-01").await;
    switch_on(&world).await;
    world.auto.pass(AT).await;

    let link = world.auto.prowlarr.search("again").await.unwrap()[0]
        .link
        .clone()
        .unwrap();
    let session = [7; 32];
    let id = world.downloads.offer(session, link, None).unwrap();
    assert_eq!(
        world
            .downloads
            .grab(session, &id, None, Some(film(7)))
            .await,
        Err(downloads::Error::Claimed)
    );
    // Removed from the library and added again, it is still linked.
    world
        .library
        .with(|store| store.remove_title("movie", 7))
        .await
        .unwrap();
    add(&world, "movie", 7, "2027-01-01").await;
    let units = world
        .library
        .with(|store| store.library_units())
        .await
        .unwrap();
    assert_eq!(units[0].hash.as_deref(), Some("a".repeat(40).as_str()));
    assert!(world.auto.admit(film(7), &on(), AT + HOUR).await.is_none());
    assert_eq!(adds(&world.qbit.join().unwrap()), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_search_ends_the_pass() {
    let failed = ("500 Internal Server Error", "", String::new());
    let world = world(vec![failed], Vec::new(), Vec::new()).await;
    add(&world, "movie", 7, "2027-01-01").await;
    add(&world, "movie", 8, "2027-01-01").await;
    switch_on(&world).await;
    world.auto.pass(AT).await;
    assert_eq!(world.prowlarr.join().unwrap().len(), 2);
    assert!(reserved(&world.library).await.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn only_a_release_that_passes_every_rule_is_chosen() {
    let name = "Made.Up.1999.1080p.WEB-DL";
    let unfit = [
        release("Made.Up.1999.2160p.WEB-DL", '1', 2, 9, 2000),
        release("Made.Up.1999.1080p.CAM", '2', 2, 9, 2000),
        release("Made.Up.Again.1999.1080p.WEB-DL", '3', 2, 9, 2000),
        release(name, '4', 16, 9, 2000),
        release(name, '5', 2, 2, 2000),
        release(name, '6', 2, 9, 5000),
    ];
    let fit = [
        release("Made.Up.1999.720p.WEB-DL", '7', 1, 500, 2000),
        release(name, '8', 2, 3, 2000),
        release(name, '9', 2, 40, 2000),
    ];
    let mut both = unfit.to_vec();
    both.extend(fit);
    let world = world(vec![listed(&unfit), listed(&both)], Vec::new(), Vec::new()).await;
    let seek = Seek {
        title: TitleRow {
            kind: "movie".to_owned(),
            tmdb_id: 7,
            title: "Made Up".to_owned(),
            year: Some(1999),
            poster: None,
            anime: false,
            monitored: true,
            seasons: 0,
        },
        target: film(7),
    };
    let state = AutoState::default();
    let prowlarr = &world.auto.prowlarr;
    assert!(best(prowlarr.search("a").await.unwrap(), &seek, &state).is_none());
    let chosen = best(prowlarr.search("b").await.unwrap(), &seek, &state);
    let (link, sort) = chosen.unwrap();
    assert_eq!(sort, Sort::Film);
    let prepared = prowlarr.fetch(&link).await.unwrap();
    assert_eq!(prepared.hash, [0x99; 20]);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_episodes_aired_since_it_was_switched_on_are_due() {
    let seasons = r#"{"seasons":[{"season_number":0},{"season_number":1}]}"#;
    let episodes = r#"{"episodes":[
        {"episode_number":1,"air_date":"2026-12-01"},
        {"episode_number":2,"air_date":"2026-12-20"},
        {"episode_number":3,"air_date":"2027-01-01"},
        {"episode_number":4}]}"#;
    let world = world(Vec::new(), Vec::new(), vec![ok(seasons), ok(episodes)]).await;
    add(&world, "show", 7, "2026-12-20").await;
    let title = world
        .library
        .with(|store| store.library_titles())
        .await
        .unwrap()
        .remove(0);
    let auto = world
        .library
        .with(|store| store.auto_titles())
        .await
        .unwrap()
        .remove(0);
    let due = world.auto.due(&title, &auto, AT).await.unwrap();
    let due: Vec<_> = due
        .iter()
        .map(|seek| (seek.target.season, seek.target.episode))
        .collect();
    assert_eq!(due, [(Some(1), Some(2))]);
    // Asked again within hours, TMDB is left alone.
    assert!(
        world
            .auto
            .due(&title, &auto, AT + HOUR)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(world.tmdb.join().unwrap().len(), 3);
}

#[tokio::test]
async fn a_unit_can_be_reserved_once() {
    let directory = tempfile::tempdir().unwrap();
    storage::init(directory.path()).unwrap();
    let mut store = storage::open(directory.path()).unwrap();
    let key = UnitKey {
        kind: "show",
        tmdb_id: 7,
        season: 1,
        episode: 2,
    };
    assert!(store.reserve(key, AT, AT - DAY, DAILY_CAP).unwrap());
    assert!(
        !store
            .reserve(key, AT + 2 * DAY, AT + DAY, DAILY_CAP)
            .unwrap()
    );
    store.release(key).unwrap();
    assert!(store.reserve(key, AT, AT - DAY, DAILY_CAP).unwrap());
}

/// Another release by hand is refused while the first may yet arrive, and taken once the
/// first has been seen and then removed.
#[tokio::test(flavor = "multi_thread")]
async fn another_release_by_hand_waits_for_the_first_to_be_settled() {
    let other = release("Made.Up.1999.1080p.BluRay", 'b', 2, 9, 2000);
    let first = format!(r#"[{{"hash":"{}","progress":0.5}}]"#, "a".repeat(40));
    // The automatic add gets no usable answer.
    let mut qbit = signed_in().to_vec();
    qbit.extend([ok("[]"), ("500 Internal Server Error", "", String::new())]);
    qbit.extend([ok("[]"), ok("[]"), ok("[]"), ok("[]")]);
    // Not listed: refused. Listed: refused. Gone after being seen: added.
    qbit.extend(signed_in());
    qbit.push(ok("[]"));
    qbit.extend(signed_in());
    qbit.push(ok(&first));
    qbit.extend(signed_in());
    qbit.extend([ok("[]"), ok("[]"), ok("Ok."), ok(r#"[{"hash":"x"}]"#)]);
    let world = world(vec![good(), listed(&[other])], qbit, Vec::new()).await;
    add(&world, "movie", 7, "2027-01-01").await;
    switch_on(&world).await;
    world.auto.pass(AT).await;

    let link = world.auto.prowlarr.search("again").await.unwrap()[0]
        .link
        .clone()
        .unwrap();
    let session = [7; 32];
    let id = world.downloads.offer(session, link, None).unwrap();
    let by_hand = || world.downloads.grab(session, &id, None, Some(film(7)));
    assert_eq!(by_hand().await, Err(downloads::Error::Unknown));
    assert_eq!(by_hand().await, Err(downloads::Error::Claimed));
    assert_eq!(by_hand().await, Ok(downloads::Outcome::Added));
    assert_eq!(adds(&world.qbit.join().unwrap()), 2);
}

/// "I have it", ticked after a unit is admitted and before its torrent leaves.
#[tokio::test(flavor = "multi_thread")]
async fn marking_it_had_before_it_leaves_stops_the_send() {
    let world = world(Vec::new(), Vec::new(), Vec::new()).await;
    add(&world, "movie", 7, "2027-01-01").await;
    add(&world, "show", 8, "2027-01-01").await;
    switch_on(&world).await;
    let episode = Target {
        kind: Kind::Show,
        tmdb_id: 8,
        season: Some(1),
        episode: Some(2),
    };
    let season = Target {
        episode: None,
        ..episode
    };
    // The unit itself, and the whole season it is in.
    for (target, marked) in [(film(7), film(7)), (episode, season)] {
        let still = world.auto.admit(target, &on(), AT).await.unwrap();
        // The send notes its own link first, which is not taken for having it.
        let (key, had) = (target.key(), marked.key());
        world
            .library
            .with(move |store| {
                store.set_grab(key, Some(("ab", "http://qbit:8080")))?;
                store.set_have(had, true)
            })
            .await
            .unwrap();
        assert!(!still.await);
    }
}

/// An attempt of unknown outcome at one qBittorrent is not settled, or forgotten, by asking
/// another.
#[tokio::test(flavor = "multi_thread")]
async fn a_changed_client_leaves_the_earlier_attempt_unsettled() {
    let other = release("Made.Up.1999.1080p.BluRay", 'b', 2, 9, 2000);
    let mut qbit = signed_in().to_vec();
    qbit.extend([ok("[]"), ("500 Internal Server Error", "", String::new())]);
    qbit.extend([ok("[]"), ok("[]"), ok("[]"), ok("[]")]);
    let world = world(vec![good(), listed(&[other])], qbit, Vec::new()).await;
    add(&world, "movie", 7, "2027-01-01").await;
    switch_on(&world).await;
    world.auto.pass(AT).await;

    let (url, second) = server(|_| {
        let mut replies = signed_in().to_vec();
        replies.extend(signed_in());
        replies
    });
    world
        .downloads
        .client
        .connect(
            &url,
            "admin",
            Zeroizing::new("canary-password".to_owned()),
            &Categories::default(),
        )
        .await
        .unwrap();
    let link = world.auto.prowlarr.search("again").await.unwrap()[0]
        .link
        .clone()
        .unwrap();
    let session = [7; 32];
    let id = world.downloads.offer(session, link, None).unwrap();
    assert_eq!(
        world
            .downloads
            .grab(session, &id, None, Some(film(7)))
            .await,
        Err(downloads::Error::Elsewhere)
    );
    let records: Vec<serde_json::Value> =
        crate::secretfile::load_up_to(&world.directory.path().join("downloads.json"), 1 << 20)
            .unwrap()
            .unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0]["added"], false);
    assert_eq!(adds(&second.join().unwrap()), 0);
}
