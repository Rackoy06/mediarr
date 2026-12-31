//! Connection handling with explicit limits.
//!
//! This replaces `axum::serve`, which offers no header or write timeout, connection
//! cap or shutdown deadline.

use std::{
    future::{Future, poll_fn},
    io,
    net::{Ipv4Addr, Ipv6Addr, SocketAddr},
    pin::pin,
    sync::Arc,
    task::Poll,
    time::Duration,
};

use axum::Router;
use hyper::server::conn::http1;
use hyper_util::{
    rt::{TokioIo, TokioTimer},
    server::graceful::GracefulShutdown,
    service::TowerToHyperService,
};
use tokio::{
    net::{TcpListener, TcpStream},
    sync::Semaphore,
    task::JoinSet,
    time,
};

use crate::write_timeout::WriteTimeout;

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Connections beyond this wait in the operating system's backlog.
    pub max_connections: usize,
    /// Time allowed to receive a complete request head, including on idle connections.
    pub header_read: Duration,
    pub max_head_bytes: usize,
    /// Longest a response write may wait without the client accepting any data.
    pub write_stall: Duration,
    /// Time in-flight requests get to finish after shutdown starts.
    pub shutdown_grace: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_connections: 256,
            header_read: Duration::from_secs(15),
            max_head_bytes: 32 * 1024,
            write_stall: Duration::from_secs(30),
            // Docker kills a container 10 seconds after asking it to stop.
            shutdown_grace: Duration::from_secs(5),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum ShutdownOutcome {
    Drained,
    /// The grace period ended with connections still open; they were dropped.
    TimedOut,
}

/// Takes a port on both loopback addresses, so that no other program can be listening
/// on either when a browser follows a `.localhost` name. Both or neither.
pub async fn bind_loopback(port: u16) -> io::Result<Vec<TcpListener>> {
    let mut listeners = Vec::with_capacity(2);
    for address in [
        SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
        SocketAddr::from((Ipv6Addr::LOCALHOST, port)),
    ] {
        let listener = TcpListener::bind(address).await.map_err(|error| {
            io::Error::new(
                error.kind(),
                format!("Sign-in needs port {port} on both loopback addresses. Cannot listen on {address}: {error}"),
            )
        })?;
        listeners.push(listener);
    }
    Ok(listeners)
}

/// The next connection from any of the listeners, taking turns at which is asked first.
async fn accept_any(
    listeners: &[TcpListener],
    first: usize,
) -> io::Result<(TcpStream, SocketAddr)> {
    poll_fn(|context| {
        for offset in 0..listeners.len() {
            let listener = &listeners[(first + offset) % listeners.len()];
            if let Poll::Ready(accepted) = listener.poll_accept(context) {
                return Poll::Ready(accepted);
            }
        }
        Poll::Pending
    })
    .await
}

/// Serves requests until `shutdown` completes, then drains for at most the grace period.
pub async fn serve(
    listener: TcpListener,
    router: Router,
    shutdown: impl Future<Output = ()>,
    limits: Limits,
) -> ShutdownOutcome {
    serve_all(vec![listener], router, shutdown, limits).await
}

/// Like [`serve`] for several listeners, which share the limits.
pub async fn serve_all(
    listeners: Vec<TcpListener>,
    router: Router,
    shutdown: impl Future<Output = ()>,
    limits: Limits,
) -> ShutdownOutcome {
    let mut builder = http1::Builder::new();
    builder
        .timer(TokioTimer::new())
        .header_read_timeout(limits.header_read)
        .max_buf_size(limits.max_head_bytes);
    let service = TowerToHyperService::new(router);
    let graceful = GracefulShutdown::new();
    let permits = Arc::new(Semaphore::new(limits.max_connections));
    let mut connections = JoinSet::new();
    let mut shutdown = pin!(shutdown);
    let mut turn = 0;

    loop {
        while connections.try_join_next().is_some() {}
        let first = turn;
        turn = (turn + 1) % listeners.len().max(1);
        let accept = async {
            let permit = Arc::clone(&permits).acquire_owned().await;
            (permit, accept_any(&listeners, first).await)
        };
        let (permit, accepted) = tokio::select! {
            biased;
            () = &mut shutdown => break,
            accepted = accept => accepted,
        };
        let stream = match accepted {
            Ok((stream, _)) => stream,
            Err(error) => {
                // Usually file descriptor exhaustion or a client that already left.
                tracing::warn!(%error, "could not accept a connection");
                time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        let stream = TokioIo::new(WriteTimeout::new(stream, limits.write_stall));
        let connection = graceful.watch(builder.serve_connection(stream, service.clone()));
        connections.spawn(async move {
            let _permit = permit;
            if let Err(error) = connection.await {
                tracing::debug!(%error, "connection ended early");
            }
        });
    }

    drop(listeners);
    match time::timeout(limits.shutdown_grace, graceful.shutdown()).await {
        Ok(()) => ShutdownOutcome::Drained,
        Err(_) => {
            connections.shutdown().await;
            ShutdownOutcome::TimedOut
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::routing::get;
    use std::time::Instant;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        sync::{Notify, oneshot},
        task::JoinHandle,
    };

    /// Far more than the operating system buffers for one loopback connection.
    const LARGE: usize = 32 * 1024 * 1024;

    struct Running {
        address: SocketAddr,
        stop: oneshot::Sender<()>,
        server: JoinHandle<ShutdownOutcome>,
        entered: Arc<Notify>,
        release: Arc<Notify>,
    }

    async fn start(limits: Limits) -> Running {
        let entered = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let slow = {
            let (entered, release) = (Arc::clone(&entered), Arc::clone(&release));
            get(move || async move {
                entered.notify_one();
                release.notified().await;
                "finished"
            })
        };
        let router = Router::new()
            .route("/large", get(|| async { vec![b'x'; LARGE] }))
            .route("/fast", get(|| async { "fast" }))
            .route("/slow", slow);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (stop, stopped) = oneshot::channel::<()>();
        let shutdown = async move {
            let _ = stopped.await;
        };
        let server = tokio::spawn(serve(listener, router, shutdown, limits));
        Running {
            address,
            stop,
            server,
            entered,
            release,
        }
    }

    async fn request(address: SocketAddr, path: &str) -> TcpStream {
        let mut stream = TcpStream::connect(address).await.unwrap();
        let head = format!("GET {path} HTTP/1.1\r\nHost: test\r\n\r\n");
        stream.write_all(head.as_bytes()).await.unwrap();
        stream
    }

    #[tokio::test]
    async fn idle_connections_do_not_delay_shutdown() {
        let running = start(Limits::default()).await;
        let mut keep_alive = request(running.address, "/fast").await;
        let mut buffer = [0; 512];
        assert!(keep_alive.read(&mut buffer).await.unwrap() > 0);

        let started = Instant::now();
        running.stop.send(()).unwrap();
        assert_eq!(running.server.await.unwrap(), ShutdownOutcome::Drained);
        assert!(started.elapsed() < Duration::from_secs(1));
        assert!(TcpStream::connect(running.address).await.is_err());
    }

    #[tokio::test]
    async fn in_flight_request_finishes_during_shutdown() {
        let running = start(Limits::default()).await;
        let mut stream = request(running.address, "/slow").await;
        running.entered.notified().await;
        running.stop.send(()).unwrap();
        // The closed listener shows that shutdown has begun.
        while TcpStream::connect(running.address).await.is_ok() {
            time::sleep(Duration::from_millis(5)).await;
        }
        running.release.notify_one();

        let mut response = String::new();
        stream.read_to_string(&mut response).await.unwrap();
        assert!(response.starts_with("HTTP/1.1 200"), "{response}");
        assert!(response.ends_with("finished"), "{response}");
        assert_eq!(running.server.await.unwrap(), ShutdownOutcome::Drained);
    }

    #[tokio::test]
    async fn stuck_request_cannot_block_shutdown() {
        let grace = Duration::from_millis(200);
        let running = start(Limits {
            shutdown_grace: grace,
            ..Limits::default()
        })
        .await;
        let _stream = request(running.address, "/slow").await;
        running.entered.notified().await;

        let started = Instant::now();
        running.stop.send(()).unwrap();
        assert_eq!(running.server.await.unwrap(), ShutdownOutcome::TimedOut);
        assert!(started.elapsed() >= grace);
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[tokio::test]
    async fn incomplete_request_heads_time_out() {
        let running = start(Limits {
            header_read: Duration::from_millis(200),
            ..Limits::default()
        })
        .await;
        let mut stream = TcpStream::connect(running.address).await.unwrap();
        stream.write_all(b"GET /fast HTTP/1.1\r\n").await.unwrap();
        let mut response = Vec::new();
        let closed = time::timeout(Duration::from_secs(5), stream.read_to_end(&mut response));
        // The connection may close cleanly or be reset, but it must not stay open.
        let _ = closed.await.expect("the connection stayed open");
        assert!(!response.starts_with(b"HTTP/1.1 200"));
    }

    #[tokio::test]
    async fn connections_beyond_the_limit_wait_for_a_free_slot() {
        let running = start(Limits {
            max_connections: 1,
            ..Limits::default()
        })
        .await;
        let first = request(running.address, "/slow").await;
        running.entered.notified().await;
        let mut second = request(running.address, "/fast").await;
        let mut buffer = [0; 512];
        let early = time::timeout(Duration::from_millis(200), second.read(&mut buffer)).await;
        assert!(early.is_err(), "the second connection was served early");

        running.release.notify_one();
        drop(first);
        let served = time::timeout(Duration::from_secs(5), second.read(&mut buffer)).await;
        assert!(served.unwrap().unwrap() > 0);
    }

    #[tokio::test]
    async fn a_stalled_reader_loses_its_slot_and_others_are_served() {
        let write_stall = Duration::from_millis(500);
        let running = start(Limits {
            max_connections: 1,
            write_stall,
            ..Limits::default()
        })
        .await;
        let mut stalled = request(running.address, "/large").await;
        // Seeing the status line shows that this connection holds the only slot.
        let mut status = [0; 12];
        stalled.read_exact(&mut status).await.unwrap();
        assert_eq!(&status, b"HTTP/1.1 200");

        let started = Instant::now();
        let mut healthy = request(running.address, "/fast").await;
        let mut buffer = [0; 512];
        let read = time::timeout(Duration::from_secs(10), healthy.read(&mut buffer)).await;
        assert!(read.unwrap().unwrap() > 0);
        assert!(
            started.elapsed() >= write_stall / 2,
            "the slot was never held"
        );

        // The stalled response was cut off rather than completed.
        let mut rest = Vec::new();
        let ended = time::timeout(Duration::from_secs(10), stalled.read_to_end(&mut rest)).await;
        let _ = ended.expect("the stalled connection stayed open");
        assert!(rest.len() < LARGE);
    }

    #[tokio::test]
    async fn a_slow_but_steady_reader_receives_the_whole_response() {
        let write_stall = Duration::from_secs(1);
        // A short header limit shows that it does not cut off a response being sent.
        let running = start(Limits {
            write_stall,
            header_read: Duration::from_millis(500),
            ..Limits::default()
        })
        .await;
        let mut stream = request(running.address, "/large").await;
        let started = Instant::now();
        let mut buffer = vec![0; 64 * 1024];
        let (mut total, mut next_pause) = (0, 1024 * 1024);
        while total < LARGE {
            let read = stream.read(&mut buffer).await.unwrap();
            assert!(read > 0, "the response ended after {total} bytes");
            total += read;
            if total >= next_pause {
                next_pause += 1024 * 1024;
                time::sleep(Duration::from_millis(80)).await;
            }
        }
        // Proves the transfer outlasted the limit, so progress must reset it.
        assert!(started.elapsed() > write_stall * 2);
    }

    #[tokio::test]
    async fn keep_alive_outlives_the_write_limit() {
        let write_stall = Duration::from_millis(100);
        let running = start(Limits {
            write_stall,
            ..Limits::default()
        })
        .await;
        let mut stream = request(running.address, "/fast").await;
        let mut buffer = [0; 512];
        assert!(stream.read(&mut buffer).await.unwrap() > 0);
        time::sleep(write_stall * 4).await;
        stream
            .write_all(b"GET /fast HTTP/1.1\r\nHost: test\r\n\r\n")
            .await
            .unwrap();
        let read = stream.read(&mut buffer).await.unwrap();
        assert!(buffer[..read].starts_with(b"HTTP/1.1 200"));
    }
}
