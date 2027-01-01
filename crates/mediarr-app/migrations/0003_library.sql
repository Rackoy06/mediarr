CREATE TABLE library_titles (
    kind TEXT NOT NULL CHECK (kind IN ('movie', 'show')),
    tmdb_id INTEGER NOT NULL,
    title TEXT NOT NULL,
    year INTEGER,
    poster TEXT,
    anime INTEGER NOT NULL,
    monitored INTEGER NOT NULL,
    seasons INTEGER NOT NULL,
    added_at TEXT NOT NULL,
    PRIMARY KEY (kind, tmdb_id)
) STRICT;

-- What is wanted of a title: a film is season -1, and a whole season is episode -1.
CREATE TABLE library_units (
    kind TEXT NOT NULL,
    tmdb_id INTEGER NOT NULL,
    season INTEGER NOT NULL,
    episode INTEGER NOT NULL,
    have INTEGER NOT NULL DEFAULT 0,
    hash TEXT,
    client TEXT,
    completed INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (kind, tmdb_id, season, episode)
) STRICT;
