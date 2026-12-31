"""A made-up test server for Mediarr's development search. Not an indexer.

Usage: python -I scripts/search_fixture.py [PORT]     (default 8968)

Listens on 127.0.0.1 only and answers GET /api?t=search&q=... with invented entries that
contain the text. It has no files and offers nothing to download. These words make it
misbehave, to see how Mediarr copes:

    error    an error reply (Mediarr then waits before asking again)
    broken   half a reply
    slow     no reply for 30 seconds
    hostile  titles that look like markup

Stop it with Ctrl+C.
"""

import sys
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, urlsplit
from xml.sax.saxutils import escape, quoteattr

# Title, size in bytes, publication date and seeders. All invented.
ENTRIES = [
    ("Invented Harbour S01E01 1080p", 1_610_612_736, "Mon, 05 Oct 2026 10:00:00 +0000", 12),
    ("Invented Harbour S01E02 1080p", 1_503_238_553, "Mon, 12 Oct 2026 10:00:00 +0000", 9),
    ("Invented Harbour S01 Complete 720p", 8_589_934_592, "Sat, 28 Nov 2026 18:30:00 +0000", 3),
    ("Paper Lanterns (2025) 2160p", 21_474_836_480, "Tue, 01 Sep 2026 08:00:00 +0000", 41),
    ("Paper Lanterns (2025) 1080p", 9_663_676_416, "Tue, 01 Sep 2026 08:15:00 +0000", 77),
    ("The Quiet Orchard - Fictional Sessions [FLAC]", 367_001_600, "Fri, 03 Jul 2026 21:00:00 +0000", 5),
]
HOSTILE = [
    ("hostile <img src=x onerror=alert(1)>", 1, "Thu, 31 Dec 2026 00:00:00 +0000", 1),
    ("hostile <a href='http://example.invalid/'>download</a>", 2, "Thu, 31 Dec 2026 00:00:00 +0000", 1),
    ("hostile " + "unbroken" * 40, 3, "Thu, 31 Dec 2026 00:00:00 +0000", 1),
]


def feed(entries):
    items = "".join(
        f"<item><title>{escape(title)}</title><pubDate>{date}</pubDate>"
        f"<torznab:attr name=\"size\" value={quoteattr(str(size))}/>"
        f"<torznab:attr name=\"seeders\" value={quoteattr(str(seeders))}/></item>"
        for title, size, date, seeders in entries
    )
    return (
        '<?xml version="1.0" encoding="UTF-8"?><rss version="2.0" '
        'xmlns:torznab="http://torznab.com/schemas/2015/feed">'
        f"<channel>{items}</channel></rss>"
    ).encode()


class Handler(BaseHTTPRequestHandler):
    def reply(self, status, body):
        self.send_response(status)
        self.send_header("Content-Type", "application/rss+xml; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Connection", "close")
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        url = urlsplit(self.path)
        asked = parse_qs(url.query)
        if url.path != "/api" or asked.get("t") != ["search"]:
            self.reply(404, b"")
            return
        text = asked.get("q", [""])[0].strip().lower()
        if text == "error":
            self.reply(200, b'<error code="900" description="made-up failure"/>')
        elif text == "broken":
            self.reply(200, feed(ENTRIES)[:200])
        elif text == "slow":
            time.sleep(30)
            self.reply(200, feed([]))
        elif text == "hostile":
            self.reply(200, feed(HOSTILE))
        else:
            self.reply(200, feed([e for e in ENTRIES if text in e[0].lower()]))

    def log_message(self, *_):
        pass  # Search text is not written down.


class Server(ThreadingHTTPServer):
    daemon_threads = True
    allow_reuse_address = False

    def handle_error(self, request, client_address):
        pass  # Mediarr gave up on a slow reply.


def main():
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 8968
    with Server(("127.0.0.1", port), Handler) as server:
        print(f"Made-up test server on 127.0.0.1:{server.server_port}. Ctrl+C stops it.", flush=True)
        try:
            server.serve_forever()
        except KeyboardInterrupt:
            pass


if __name__ == "__main__":
    main()
