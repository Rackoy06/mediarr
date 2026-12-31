//! Ends a connection whose peer stops accepting data.
//!
//! The timer runs only while the socket refuses data and restarts whenever it takes
//! some, so it does not limit long responses or idle keep-alive connections.
//!
//! Writes are also split into chunks. Windows accepts a single send of any size into
//! kernel memory, which would hide a stalled peer and leave that memory unbounded.

use std::{
    future::Future,
    io::{self, IoSlice},
    pin::Pin,
    task::{Context, Poll},
    time::Duration,
};

use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    time::{self, Sleep},
};

const MAX_WRITE: usize = 64 * 1024;

pub(crate) struct WriteTimeout<S> {
    stream: S,
    timeout: Duration,
    /// Set while a write is waiting for the peer.
    stalled: Option<Pin<Box<Sleep>>>,
}

impl<S> WriteTimeout<S> {
    pub(crate) fn new(stream: S, timeout: Duration) -> Self {
        Self {
            stream,
            timeout,
            stalled: None,
        }
    }

    /// Passes on a finished operation, or fails one that has waited too long.
    fn watch<T>(&mut self, cx: &mut Context<'_>, poll: Poll<io::Result<T>>) -> Poll<io::Result<T>> {
        if poll.is_ready() {
            return poll;
        }
        let timeout = self.timeout;
        let timer = self
            .stalled
            .get_or_insert_with(|| Box::pin(time::sleep(timeout)));
        // Polling the timer also registers the task to be woken when it expires.
        timer.as_mut().poll(cx).map(|()| {
            Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "the peer stopped accepting data",
            ))
        })
    }

    /// Only accepted bytes count as progress; an empty flush succeeding does not.
    fn progressed(&mut self, poll: &Poll<io::Result<usize>>) {
        if matches!(poll, Poll::Ready(Ok(written)) if *written > 0) {
            self.stalled = None;
        }
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for WriteTimeout<S> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().stream).poll_read(cx, buffer)
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for WriteTimeout<S> {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        data: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        let chunk = &data[..data.len().min(MAX_WRITE)];
        let poll = Pin::new(&mut this.stream).poll_write(cx, chunk);
        this.progressed(&poll);
        this.watch(cx, poll)
    }

    fn poll_write_vectored(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        data: &[IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        if data.iter().map(|slice| slice.len()).sum::<usize>() > MAX_WRITE {
            // A short write is allowed, so send one capped chunk and let the caller continue.
            let first = data.iter().find(|slice| !slice.is_empty());
            return self.poll_write(cx, first.map_or(&[][..], |slice| &slice[..]));
        }
        let this = self.get_mut();
        let poll = Pin::new(&mut this.stream).poll_write_vectored(cx, data);
        this.progressed(&poll);
        this.watch(cx, poll)
    }

    fn is_write_vectored(&self) -> bool {
        self.stream.is_write_vectored()
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let poll = Pin::new(&mut this.stream).poll_flush(cx);
        this.watch(cx, poll)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let poll = Pin::new(&mut this.stream).poll_shutdown(cx);
        this.watch(cx, poll)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    const TIMEOUT: Duration = Duration::from_millis(100);

    #[tokio::test]
    async fn a_write_nobody_reads_times_out() {
        let (near, _far) = tokio::io::duplex(16);
        let mut stream = WriteTimeout::new(near, TIMEOUT);
        let error = stream.write_all(&[0; 64]).await.unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    }

    #[tokio::test]
    async fn each_accepted_byte_restarts_the_timer() {
        let (near, mut far) = tokio::io::duplex(16);
        let mut stream = WriteTimeout::new(near, Duration::from_millis(500));
        let reader = tokio::spawn(async move {
            let mut buffer = [0; 16];
            // Eight pauses of 100 ms exceed the timeout in total but not singly.
            for _ in 0..8 {
                time::sleep(Duration::from_millis(100)).await;
                far.read_exact(&mut buffer).await.unwrap();
            }
        });
        stream.write_all(&[0; 128]).await.unwrap();
        reader.await.unwrap();
    }

    #[tokio::test]
    async fn large_writes_are_split() {
        let (near, _far) = tokio::io::duplex(4 * MAX_WRITE);
        let mut stream = WriteTimeout::new(near, TIMEOUT);
        let data = vec![0; 2 * MAX_WRITE];
        assert_eq!(stream.write(&data).await.unwrap(), MAX_WRITE);
        let slices = [IoSlice::new(&[]), IoSlice::new(&data)];
        assert_eq!(stream.write_vectored(&slices).await.unwrap(), MAX_WRITE);
    }

    #[tokio::test]
    async fn time_without_a_pending_write_does_not_count() {
        let (near, mut far) = tokio::io::duplex(64);
        let mut stream = WriteTimeout::new(near, TIMEOUT);
        stream.write_all(b"first").await.unwrap();
        time::sleep(TIMEOUT * 3).await;
        stream.write_all(b"second").await.unwrap();
        let mut received = [0; 11];
        far.read_exact(&mut received).await.unwrap();
        assert_eq!(&received, b"firstsecond");
    }
}
