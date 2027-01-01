use std::{
    io::{Read, Write},
    net::{Ipv4Addr, TcpListener},
    thread,
};

use super::*;

const TOKEN: &str = "eyJhbGciOiJIUzI1NiJ9.eyJhdWQiOiJ0ZXN0In0.signature";

/// Answers each body in turn, one connection each, and hands back what it was sent.
fn server(replies: Vec<(&'static str, &'static str)>) -> (String, thread::JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let served = thread::spawn(move || {
        let mut requests = Vec::new();
        for (status, body) in replies {
            let (mut stream, _) = listener.accept().unwrap();
            let mut sent = Vec::new();
            let mut piece = [0; 1024];
            while !sent.windows(4).any(|end| end == b"\r\n\r\n") {
                let read = stream.read(&mut piece).unwrap();
                assert!(read > 0);
                sent.extend_from_slice(&piece[..read]);
            }
            let reply = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(reply.as_bytes()).unwrap();
            requests.push(String::from_utf8(sent).unwrap());
        }
        requests
    });
    (url, served)
}

fn under_test(directory: &Path, url: &str) -> Tmdb {
    let mut tmdb = Tmdb::new(directory);
    tmdb.test_api = Some(url.to_owned());
    tmdb
}

fn token() -> Zeroizing<String> {
    Zeroizing::new(TOKEN.to_owned())
}

const FOUND: &str = r#"{"page":1,"results":[
 {"id":1,"media_type":"movie","title":"Same Name","release_date":"1999-03-01","overview":"A film.","poster_path":"/abcDEF123.jpg","original_language":"en","genre_ids":[16],"adult":false},
 {"id":1,"media_type":"tv","name":"Same Name","first_air_date":"1999-04-01","overview":"","poster_path":null,"original_language":"ja","genre_ids":[16,18]},
 {"id":2,"media_type":"person","name":"Same Name"},
 {"id":3,"media_type":"movie","title":"Unfit","adult":true},
 {"id":4,"media_type":"tv","name":"Odd","first_air_date":"","poster_path":"/../../x.jpg"}
]}"#;

#[tokio::test]
async fn a_token_is_saved_only_once_accepted_and_films_and_shows_are_found() {
    let directory = tempfile::tempdir().unwrap();
    let (url, served) = server(vec![("401 Unauthorized", "{}")]);
    let tmdb = under_test(directory.path(), &url);
    assert_eq!(tmdb.search("x").await, Err(Error::NotSet));
    assert_eq!(
        tmdb.connect(token()).await,
        Err(Error::Outbound(outbound::Error::Refused(401)))
    );
    served.join().unwrap();
    assert!(!directory.path().join(FILE).exists());
    assert!(!tmdb.configured());

    let (url, served) = server(vec![
        ("200 OK", r#"{"success":true}"#),
        ("200 OK", FOUND),
        ("200 OK", FOUND),
    ]);
    let tmdb = under_test(directory.path(), &url);
    tmdb.connect(token()).await.unwrap();
    let found = tmdb.search("same name").await.unwrap();
    assert_eq!(tmdb.trending().await.unwrap(), found);
    let sent = served.join().unwrap();
    assert!(sent[0].starts_with("GET /3/authentication HTTP/1.1\r\n"));
    assert!(sent[1].starts_with(
        "GET /3/search/multi?include_adult=false&page=1&query=same%20name HTTP/1.1\r\n"
    ));
    for request in &sent {
        assert!(request.contains(&format!("authorization: Bearer {TOKEN}\r\n")));
        assert!(!request.lines().next().unwrap().contains(TOKEN));
    }
    let seen: Vec<_> = found
        .iter()
        .map(|title| {
            (
                title.kind,
                title.id,
                title.year,
                title.anime,
                title.poster.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        seen,
        [
            (Kind::Movie, 1, Some(1999), false, Some("abcDEF123.jpg")),
            (Kind::Show, 1, Some(1999), true, None),
            (Kind::Show, 4, None, false, None),
        ]
    );
    assert!(directory.path().join(FILE).exists());
    assert!(Tmdb::new(directory.path()).configured());
    tmdb.forget().await.unwrap();
    assert!(!directory.path().join(FILE).exists());
    assert!(!tmdb.configured());
}

#[tokio::test]
async fn seasons_and_the_episodes_of_one_are_listed() {
    let directory = tempfile::tempdir().unwrap();
    let (url, served) = server(vec![
        ("200 OK", r#"{"success":true}"#),
        (
            "200 OK",
            r#"{"seasons":[{"season_number":0,"name":"Specials","episode_count":2},{"season_number":1,"name":"Season 1","episode_count":12}]}"#,
        ),
        (
            "200 OK",
            r#"{"episodes":[{"episode_number":1,"name":"First","air_date":"1999-04-01"},{"episode_number":2,"name":null,"air_date":""}]}"#,
        ),
    ]);
    let tmdb = under_test(directory.path(), &url);
    tmdb.connect(token()).await.unwrap();
    assert_eq!(tmdb.seasons(7).await.unwrap()[1].episodes, 12);
    let episodes = tmdb.episodes(7, 1).await.unwrap();
    assert_eq!(episodes[0].aired.as_deref(), Some("1999-04-01"));
    assert_eq!(episodes[1].aired, None);
    let sent = served.join().unwrap();
    assert!(sent[1].starts_with("GET /3/tv/7 HTTP/1.1\r\n"));
    assert!(sent[2].starts_with("GET /3/tv/7/season/1 HTTP/1.1\r\n"));
}

#[tokio::test]
async fn a_title_has_its_cast_and_what_to_watch_next() {
    let directory = tempfile::tempdir().unwrap();
    let (url, served) = server(vec![
        ("200 OK", r#"{"success":true}"#),
        (
            "200 OK",
            r#"{"id":5,"title":"Film","release_date":"2001-02-03","runtime":97,"vote_average":7.84,"vote_count":12,"backdrop_path":"/wide1.jpg","genres":[{"id":18,"name":"Drama"}],"credits":{"cast":[{"name":"Ann","character":"Hero","profile_path":"/face1.jpg"},{"name":"","character":"Nobody"}],"crew":[{"name":"Dee","job":"Director"},{"name":"Pat","job":"Editor"}]},"recommendations":{"results":[{"id":9,"title":"Next"}]}}"#,
        ),
        (
            "200 OK",
            r#"{"id":6,"name":"Show","vote_average":0.0,"vote_count":0,"created_by":[{"id":1,"name":"Cee"}],"aggregate_credits":{"cast":[{"name":"Bo","roles":[{"character":"Friend"}],"profile_path":"/../x.jpg"}]},"recommendations":{"results":[{"id":10,"media_type":"tv","name":"Another"}]}}"#,
        ),
    ]);
    let tmdb = under_test(directory.path(), &url);
    tmdb.connect(token()).await.unwrap();

    let film = tmdb.details(Kind::Movie, 5).await.unwrap();
    assert_eq!(
        (film.score, film.runtime, film.backdrop.as_deref()),
        (Some(78), Some(97), Some("wide1.jpg"))
    );
    assert_eq!(film.makers, ["Dee"]);
    assert_eq!(film.cast.len(), 1);
    assert_eq!(film.cast[0].role, "Hero");
    assert_eq!(film.similar[0].kind, Kind::Movie);

    let show = tmdb.details(Kind::Show, 6).await.unwrap();
    assert_eq!((show.score, show.runtime), (None, None));
    assert_eq!(show.makers, ["Cee"]);
    assert_eq!(
        (show.cast[0].role.as_str(), show.cast[0].photo.as_deref()),
        ("Friend", None)
    );
    assert_eq!(show.similar[0].title, "Another");

    let sent = served.join().unwrap();
    assert!(sent[1].starts_with("GET /3/movie/5?append_to_response=credits,recommendations "));
    assert!(
        sent[2].starts_with("GET /3/tv/6?append_to_response=aggregate_credits,recommendations ")
    );
}

#[tokio::test(start_paused = true)]
async fn a_poster_does_not_wait_its_turn_for_ever() {
    let directory = tempfile::tempdir().unwrap();
    let tmdb = Tmdb::new(directory.path());
    *locked(&tmdb.current) = Some(Arc::new(tmdb.endpoint(token()).unwrap()));
    let _all = tmdb.poster_slots.acquire_many(4).await.unwrap();
    assert_eq!(tmdb.poster("abc.jpg").await.err(), Some(Error::Busy));
}

#[test]
fn only_a_plain_picture_name_and_a_real_picture_pass() {
    assert!(is_poster("abc123.jpg"));
    for name in [
        "",
        ".jpg",
        "a/b.jpg",
        "..%2f.jpg",
        "a.svg",
        "a.jpg?x",
        "a..jpg",
        "a.JPG.exe",
    ] {
        assert!(!is_poster(name), "{name}");
    }
    assert_eq!(raster(&[0xFF, 0xD8, 0xFF, 0]).unwrap().kind, "image/jpeg");
    assert_eq!(raster(b"\x89PNG\r\n\x1a\n").unwrap().kind, "image/png");
    assert!(raster(b"<svg/>").is_err());
    // The real hosts are reached over https, with the token for the API only.
    assert!(Endpoint::bearer(API, token()).is_ok());
    assert!(Endpoint::images(IMAGES).is_ok());
}
