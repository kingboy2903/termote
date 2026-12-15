//! The link to a Termote server: one long-lived `termote desktop-link`
//! process whose stdio, after a greeting line, carries a yamux session. Each
//! connection the app makes is a stream on it, which the link joins to the
//! server's desktop socket. Mirrors desktop/internal/core/transport.go.

use crate::target::Target;
use async_process::{Child, ChildStdin, ChildStdout, Stdio};
use futures::channel::oneshot;
use futures::future::{BoxFuture, FutureExt};
use futures::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, BufReader};
use futures::{StreamExt, select};
use std::io;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

/// The start of the line desktop-link writes first, followed by its version
/// (desktopGreeting in server/desktop_socket.go).
pub const GREETING: &str = "TERMOTE-DESKTOP 1 ";

/// The first Termote with desktop-link.
pub const LINK_FIRST_VERSION: &str = "2.38.0";

/// Why the link could not start.
#[derive(Clone, Debug)]
pub enum LinkError {
    /// No Termote command could be run there.
    Missing(String),
    /// That Termote predates desktop-link.
    Old(String),
    /// What the command said on stderr, or what went wrong.
    Failed(String),
}

impl std::fmt::Display for LinkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LinkError::Missing(m) => write!(f, "Termote is not installed: {m}"),
            LinkError::Old(v) => write!(
                f,
                "termote {v} is older than {LINK_FIRST_VERSION}, which the desktop app needs"
            ),
            LinkError::Failed(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for LinkError {}

/// On Windows, keeps a console window from opening for the child.
pub fn hide_window(_cmd: &mut async_process::Command) {
    #[cfg(windows)]
    {
        use async_process::windows::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        _cmd.creation_flags(CREATE_NO_WINDOW);
    }
}

type OpenReply = oneshot::Sender<io::Result<yamux::Stream>>;

/// A running link. Cloning shares it; it ends when the process ends or
/// [`Link::close`] is called.
#[derive(Clone)]
pub struct Link {
    open_tx: async_channel::Sender<OpenReply>,
    closed: Arc<AtomicBool>,
    version: Arc<str>,
}

impl Link {
    /// Starts `termote desktop-link` on target. Returns the link and the
    /// future that drives it, which the caller spawns on any executor and
    /// which ends when the link does.
    pub async fn start(target: &Target) -> Result<(Link, BoxFuture<'static, ()>), LinkError> {
        let argv = target.command(&["desktop-link"]);
        let mut cmd = async_process::Command::new(&argv[0]);
        cmd.args(&argv[1..])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        hide_window(&mut cmd);
        let mut child = cmd.spawn().map_err(|e| {
            if e.kind() == io::ErrorKind::NotFound {
                LinkError::Missing(e.to_string())
            } else {
                LinkError::Failed(e.to_string())
            }
        })?;
        let stdin = child.stdin.take().expect("piped stdin");
        let stdout = child.stdout.take().expect("piped stdout");
        let mut stderr = child.stderr.take().expect("piped stderr");
        let mut reader = BufReader::with_capacity(64 << 10, stdout);

        // wsl.exe may first have to start the WSL VM.
        let mut line = String::new();
        let greeted = {
            let read = reader.read_line(&mut line).fuse();
            let timeout = FutureExt::fuse(async_io::Timer::after(Duration::from_secs(45)));
            futures::pin_mut!(read, timeout);
            select! {
                r = read => r.is_ok(),
                _ = timeout => false,
            }
        } && line.starts_with(GREETING);
        if !greeted {
            if let Some(v) = old_termote(&line) {
                let _ = child.kill();
                return Err(LinkError::Old(v));
            }
            let _ = child.kill();
            let status = child.status().await.ok();
            let mut err = Vec::new();
            let _ = (&mut stderr).take(4096).read_to_end(&mut err).await;
            let msg = String::from_utf8_lossy(&err)
                .lines()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("")
                .trim()
                .to_string();
            let missing = target.shell()
                && (status.and_then(|s| s.code()) == Some(127) || msg.ends_with("termote: not found"));
            let msg = if msg.is_empty() { "termote desktop-link did not start".to_string() } else { msg };
            return Err(if missing { LinkError::Missing(msg) } else { LinkError::Failed(msg) });
        }
        let version: Arc<str> = line[GREETING.len()..].trim().into();
        let conn = yamux::Connection::new(
            Duplex { r: reader, w: stdin },
            yamux::Config::default(),
            yamux::Mode::Client,
        );
        let (open_tx, open_rx) = async_channel::unbounded::<OpenReply>();
        let closed = Arc::new(AtomicBool::new(false));
        let driver = drive(conn, open_rx, child, stderr, closed.clone()).boxed();
        Ok((Link { open_tx, closed, version }, driver))
    }

    /// The version of the Termote the link runs, from its greeting.
    pub fn version(&self) -> &str {
        &self.version
    }

    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst) || self.open_tx.is_closed()
    }

    /// Opens a new connection to the server.
    pub async fn open(&self) -> io::Result<yamux::Stream> {
        let (tx, rx) = oneshot::channel();
        self.open_tx
            .send(tx)
            .await
            .map_err(|_| io::Error::new(io::ErrorKind::NotConnected, "the link to Termote was closed"))?;
        rx.await
            .map_err(|_| io::Error::new(io::ErrorKind::NotConnected, "the link to Termote was closed"))?
    }

    /// Ends the link and the process with it.
    pub fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
        self.open_tx.close();
    }
}

/// The version named by Termote's help heading, which a Termote without
/// desktop-link prints before refusing the command, when it is older than
/// LINK_FIRST_VERSION.
fn old_termote(line: &str) -> Option<String> {
    let rest = line.strip_prefix("Termote v")?;
    let (v, _) = rest.split_once(" - ")?;
    version_before(v, LINK_FIRST_VERSION).then(|| v.to_string())
}

/// Whether version a comes before release b (both X.Y.Z; a pre-release of b
/// comes before it).
pub fn version_before(a: &str, b: &str) -> bool {
    let (core, pre) = a.split_once('-').unwrap_or((a, ""));
    let x: Vec<u64> = core.split('.').map(|n| n.parse().unwrap_or(0)).collect();
    let y: Vec<u64> = b.split('.').map(|n| n.parse().unwrap_or(0)).collect();
    for i in 0..3 {
        let (n, m) = (x.get(i).copied().unwrap_or(0), y.get(i).copied().unwrap_or(0));
        if n != m {
            return n < m;
        }
    }
    !pre.is_empty()
}

/// Polls the yamux connection: opens the streams asked for, refuses the
/// server's (it opens none), and ends the process once the session ends.
async fn drive(
    mut conn: yamux::Connection<Duplex>,
    open_rx: async_channel::Receiver<OpenReply>,
    mut child: Child,
    stderr: async_process::ChildStderr,
    closed: Arc<AtomicBool>,
) {
    // Drain stderr so the child never blocks on a full pipe.
    let drain = async move {
        let mut sink = futures::io::sink();
        let _ = futures::io::copy(stderr, &mut sink).await;
    };
    let mut pending: std::collections::VecDeque<OpenReply> = Default::default();
    let mut open_rx = Box::pin(open_rx);
    let session = futures::future::poll_fn(|cx: &mut Context<'_>| {
        if closed.load(Ordering::SeqCst) {
            return Poll::Ready(());
        }
        loop {
            match open_rx.poll_next_unpin(cx) {
                Poll::Ready(Some(tx)) => pending.push_back(tx),
                Poll::Ready(None) => return Poll::Ready(()),
                Poll::Pending => break,
            }
        }
        while !pending.is_empty() {
            match conn.poll_new_outbound(cx) {
                Poll::Ready(r) => {
                    let tx = pending.pop_front().unwrap();
                    let _ = tx.send(r.map_err(|e| io::Error::other(e.to_string())));
                }
                Poll::Pending => break,
            }
        }
        loop {
            match conn.poll_next_inbound(cx) {
                Poll::Ready(Some(Ok(stream))) => drop(stream),
                Poll::Ready(Some(Err(_))) | Poll::Ready(None) => return Poll::Ready(()),
                Poll::Pending => return Poll::Pending,
            }
        }
    });
    // The session ends the link; stderr ends only once the process did.
    futures::pin_mut!(drain);
    futures::future::select(session, drain).await;
    closed.store(true, Ordering::SeqCst);
    open_rx.close();
    for tx in pending {
        let _ = tx.send(Err(io::Error::new(io::ErrorKind::NotConnected, "the link to Termote was closed")));
    }
    let _ = futures::future::poll_fn(|cx| conn.poll_close(cx)).await;
    drop(conn);
    // Closing stdin ends the link's session and the process; one that does
    // not go within 3 s is stopped.
    let exited = child.status().fuse();
    let timeout = FutureExt::fuse(async_io::Timer::after(Duration::from_secs(3)));
    futures::pin_mut!(exited, timeout);
    select! {
        _ = exited => {},
        _ = timeout => { let _ = child.kill(); }
    }
}

/// The child's stdout (behind the reader that read the greeting) and stdin,
/// as the one connection yamux runs on.
struct Duplex {
    r: BufReader<ChildStdout>,
    w: ChildStdin,
}

impl AsyncRead for Duplex {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut [u8]) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.r).poll_read(cx, buf)
    }
}

impl AsyncWrite for Duplex {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.w).poll_write(cx, buf)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.w).poll_flush(cx)
    }
    fn poll_close(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.w).poll_close(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert!(version_before("2.37.9", "2.38.0"));
        assert!(version_before("2.38.0-rc.1", "2.38.0"));
        assert!(!version_before("2.38.0", "2.38.0"));
        assert!(!version_before("3.0.0", "2.38.0"));
    }

    #[test]
    fn old_help_line() {
        assert_eq!(old_termote("Termote v2.10.0 - Terminal + Remote\n").as_deref(), Some("2.10.0"));
        assert_eq!(old_termote("Termote v2.40.0 - x"), None);
        assert_eq!(old_termote("garbage"), None);
    }
}
