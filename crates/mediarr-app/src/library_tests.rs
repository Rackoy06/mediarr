use super::*;
use crate::storage;

fn title(kind: &str, seasons: u32) -> TitleRow {
    TitleRow {
        kind: kind.to_owned(),
        tmdb_id: 7,
        title: "Made Up".to_owned(),
        year: Some(1999),
        poster: None,
        anime: false,
        monitored: true,
        seasons,
    }
}

fn film() -> Target {
    Target {
        kind: Kind::Movie,
        tmdb_id: 7,
        season: None,
        episode: None,
    }
}

fn season(number: u32) -> Target {
    Target {
        kind: Kind::Show,
        tmdb_id: 7,
        season: Some(number),
        episode: None,
    }
}

#[tokio::test]
async fn a_film_and_a_show_of_one_number_are_kept_apart_across_a_restart() {
    let directory = tempfile::tempdir().unwrap();
    storage::init(directory.path()).unwrap();
    let client = QBittorrent::new(directory.path());
    {
        let mut store = storage::open(directory.path()).unwrap();
        store.add_title(&title("movie", 0)).unwrap();
        store.add_title(&title("movie", 0)).unwrap();
        store.add_title(&title("show", 2)).unwrap();
        store.set_have(film().key(), true).unwrap();
        store.set_have(season(1).key(), true).unwrap();
    }
    let store = Arc::new(Mutex::new(storage::open(directory.path()).unwrap()));
    let library = Library::new(Arc::clone(&store));
    let listed = library.list(&client).await.unwrap();
    assert_eq!(listed.len(), 2);
    let of = |kind: &str| listed.iter().find(|entry| entry.row.kind == kind).unwrap();
    assert_eq!(of("movie").state, State::Have);
    assert_eq!(of("movie").units.len(), 1);
    assert_eq!(of("show").state, State::Partial);

    // A torrent that cannot be asked about is unknown, not missing and not finished.
    library
        .with(|store| store.set_grab(season(2).key(), Some(("ab", "http://qbit:8080"))))
        .await
        .unwrap();
    let listed = library.list(&client).await.unwrap();
    assert!(listed.iter().any(|entry| entry.state == State::Unknown));
    library
        .with(|store| {
            store.set_completed(season(2).key())?;
            store.remove_title("movie", 7)
        })
        .await
        .unwrap();
    let listed = library.list(&client).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].state, State::Downloaded);
}
