# Third-party notices

Mediarr's program includes other people's software. Their licence and notice files are in
this folder, copied from the sources used for this build:

- `crates/`: Rust libraries compiled into the program, one folder for each version. The
  SQLite library that `libsqlite3-sys` compiles in is in the public domain.
- `web/`: the Svelte and Vite parts of the web page.
- `rust/`: the Rust standard library.

The base image is Google's distroless `cc-debian13`; its Debian packages keep their notices
in `/usr/share/doc`.
