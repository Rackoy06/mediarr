# ADR-019: Finding films, shows and anime

1 January 2027. Owner's request; design approved by GPT.

## Decision

One search covers films, shows and anime, using TMDB's multi search. People are dropped.
Anime is whatever TMDB lists as Japanese animation; it is a film or a series like any other.
Choosing a title shows its seasons and episodes, and releases are searched only on request,
through Prowlarr (ADR-018), with text the reader can change. Nothing is added to a library,
monitored or downloaded.

The administrator enters their own TMDB API Read Access Token. It is saved in `tmdb.json`,
readable by its owner only, and sent as a bearer header to `api.themoviedb.org` over verified
TLS and to nothing else. No token is shipped with Mediarr.

Posters are fetched by Mediarr from `image.tmdb.org` without the token, by a file name checked
to be a single JPEG or PNG name, up to 1 MiB, four at a time, and only with a session. The
reply's first bytes must be those of a JPEG or PNG. A browser may keep one for a day; Mediarr
keeps none. The browser therefore contacts nobody but Mediarr, and the content policy is
unchanged.

The TMDB notice is shown under the titles. Setup is for non-commercial use under TMDB's terms
(<https://developer.themoviedb.org/docs/faq>,
<https://developer.themoviedb.org/docs/image-basics>).

## Not done

- TMDB's approved logo: their logo page refuses automated downloads, so only the notice is
  shown for now.
- Anime numbering and alternative names: an episode search uses `SxxEyy` with TMDB's name as a
  starting point.
- The real TMDB host cannot be replaced in a built image, so the container checks do not
  exercise it; unit tests use a stand-in.
