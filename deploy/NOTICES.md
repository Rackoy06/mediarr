# Third-party notices

Mediarr is licensed under the GNU Affero General Public License 3.0 only (`LICENSE`). Its source
is at <https://github.com/Rackoy06/mediarr>.

Mediarr's program includes other people's software. Their licence and notice files are in
this folder, copied from the sources used for this build:

- `crates/`: Rust libraries compiled into the program, one folder for each version. The
  SQLite library that `libsqlite3-sys` compiles in is in the public domain.
- `web/`: the Svelte and Vite parts of the web page.
- `rust/`: the Rust standard library.

The base image is Google's distroless `cc-debian13`; its Debian packages keep their notices
in `/usr/share/doc`.

## TMDB

Titles and posters come from TMDB. This product uses the TMDB API but is not endorsed or certified
by TMDB. The TMDB logo in the interface is TMDB's trademark, shown for that attribution only; it is
not covered by Mediarr's licence.
