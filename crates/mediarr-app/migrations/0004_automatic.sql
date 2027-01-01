-- One row, absent until the settings are first saved. Absent means off.
CREATE TABLE auto_state (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    enabled INTEGER NOT NULL,
    resolutions TEXT NOT NULL,
    film_gib INTEGER NOT NULL,
    episode_gib INTEGER NOT NULL,
    min_seeds INTEGER NOT NULL
) STRICT;

-- Titles that may be downloaded without being asked for each time.
CREATE TABLE auto_titles (
    kind TEXT NOT NULL,
    tmdb_id INTEGER NOT NULL,
    since TEXT NOT NULL,
    released TEXT,
    PRIMARY KEY (kind, tmdb_id)
) STRICT;

-- When each unit, or title (season -2), was last looked for.
CREATE TABLE auto_searches (
    kind TEXT NOT NULL,
    tmdb_id INTEGER NOT NULL,
    season INTEGER NOT NULL,
    episode INTEGER NOT NULL,
    at INTEGER NOT NULL,
    PRIMARY KEY (kind, tmdb_id, season, episode)
) STRICT;

-- Written before anything is sent. A unit with a row is never sent for again.
CREATE TABLE auto_grabs (
    kind TEXT NOT NULL,
    tmdb_id INTEGER NOT NULL,
    season INTEGER NOT NULL,
    episode INTEGER NOT NULL,
    at INTEGER NOT NULL,
    PRIMARY KEY (kind, tmdb_id, season, episode)
) STRICT;
