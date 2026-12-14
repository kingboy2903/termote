//! A small HTTP/1.1 client for one request per link stream (Connection:
//! close). The server is Go's net/http: answers come with Content-Length,
//! chunked, or until the stream closes.

use futures::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use std::io;

/// The Host the server takes on the desktop socket (server/guard.go).
pub const SERVER_HOST: &str = "termote.desktop";
/// What a page of the server's own sends as Origin.
pub const SERVER_ORIGIN: &str = "http://termote.desktop";

/// The most a response body may hold.
const MAX_BODY: usize = 32 << 20;
const MAX_HEADER_LINE: usize = 16 << 10;
const MAX_HEADERS: usize = 100;

pub struct Request<'a> {
    pub method: &'a str,
    pub path: &'a str,
    pub headers: Vec<(&'a str, String)>,
    pub body: Option<(&'a str, Vec<u8>)>,
}

#[derive(Debug)]
pub struct Head {
    pub status: u16,
    pub headers: Vec<(String, String)>,
}

impl Head {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> {
        self.headers
            .iter()
            .filter(move |(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

#[derive(Debug)]
pub struct Response {
    pub head: Head,
    pub body: Vec<u8>,
}

/// A response whose body is read as it comes (the desktop events stream).
pub struct Streaming<S> {
    pub head: Head,
    body: Body<S>,
}

enum Framing {
    Length(u64),
    Chunked { left: u64, done: bool },
    UntilClose,
}

struct Body<S> {
    r: BufReader<S>,
    framing: Framing,
}

impl<S: AsyncRead + Unpin> Body<S> {
    /// The next piece of the body; None at its end.
    async fn next(&mut self) -> io::Result<Option<Vec<u8>>> {
        let mut buf = vec![0u8; 16 << 10];
        match &mut self.framing {
            Framing::Length(0) => Ok(None),
            Framing::Length(left) => {
                let want = (*left).min(buf.len() as u64) as usize;
                let n = self.r.read(&mut buf[..want]).await?;
                if n == 0 {
                    return Err(io::ErrorKind::UnexpectedEof.into());
                }
                *left -= n as u64;
                buf.truncate(n);
                Ok(Some(buf))
            }
            Framing::UntilClose => {
                let n = self.r.read(&mut buf).await?;
                if n == 0 {
                    return Ok(None);
                }
                buf.truncate(n);
                Ok(Some(buf))
            }
            Framing::Chunked { left, done } => {
                if *done {
                    return Ok(None);
                }
                if *left == 0 {
                    let line = read_line(&mut self.r).await?;
                    let size = line.split(';').next().unwrap_or("").trim();
                    let size = u64::from_str_radix(size, 16)
                        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "bad chunk size"))?;
                    if size == 0 {
                        // Trailers, then the empty line.
                        while !read_line(&mut self.r).await?.is_empty() {}
                        *done = true;
                        return Ok(None);
                    }
                    *left = size;
                }
                let want = (*left).min(buf.len() as u64) as usize;
                let n = self.r.read(&mut buf[..want]).await?;
                if n == 0 {
                    return Err(io::ErrorKind::UnexpectedEof.into());
                }
                *left -= n as u64;
                if *left == 0 {
                    read_line(&mut self.r).await?; // the chunk's CRLF
                }
                buf.truncate(n);
                Ok(Some(buf))
            }
        }
    }
}

impl<S: AsyncRead + Unpin> Streaming<S> {
    pub async fn next(&mut self) -> io::Result<Option<Vec<u8>>> {
        self.body.next().await
    }

    pub async fn read_all(mut self) -> io::Result<Response> {
        let mut body = Vec::new();
        while let Some(piece) = self.body.next().await? {
            if body.len() + piece.len() > MAX_BODY {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "response too large"));
            }
            body.extend_from_slice(&piece);
        }
        Ok(Response { head: self.head, body })
    }
}

async fn read_line<R: AsyncRead + Unpin>(r: &mut BufReader<R>) -> io::Result<String> {
    let mut line = Vec::new();
    let n = r.take(MAX_HEADER_LINE as u64).read_until(b'\n', &mut line).await?;
    if n == 0 {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    if line.last() != Some(&b'\n') {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "header line too long"));
    }
    while matches!(line.last(), Some(b'\n' | b'\r')) {
        line.pop();
    }
    String::from_utf8(line).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "header not UTF-8"))
}

/// Sends req on stream and reads the response's head.
pub async fn send<S: AsyncRead + AsyncWrite + Unpin>(mut stream: S, req: Request<'_>) -> io::Result<Streaming<S>> {
    let mut out = format!("{} {} HTTP/1.1\r\nHost: {SERVER_HOST}\r\nConnection: close\r\n", req.method, req.path);
    for (name, value) in &req.headers {
        if value.contains(['\r', '\n']) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "header with a line break"));
        }
        out.push_str(&format!("{name}: {value}\r\n"));
    }
    let body = match req.body {
        Some((content_type, body)) => {
            out.push_str(&format!("Content-Type: {content_type}\r\nContent-Length: {}\r\n", body.len()));
            body
        }
        None if !matches!(req.method, "GET" | "HEAD") => {
            out.push_str("Content-Length: 0\r\n");
            Vec::new()
        }
        None => Vec::new(),
    };
    out.push_str("\r\n");
    let mut bytes = out.into_bytes();
    bytes.extend_from_slice(&body);
    stream.write_all(&bytes).await?;
    stream.flush().await?;

    let mut r = BufReader::new(stream);
    let status_line = read_line(&mut r).await?;
    let mut parts = status_line.splitn(3, ' ');
    let (proto, code) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    if !proto.starts_with("HTTP/1.") {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "not an HTTP response"));
    }
    let status: u16 = code
        .parse()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "bad status"))?;
    let mut headers = Vec::new();
    loop {
        let line = read_line(&mut r).await?;
        if line.is_empty() {
            break;
        }
        if headers.len() >= MAX_HEADERS {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "too many headers"));
        }
        if let Some((n, v)) = line.split_once(':') {
            headers.push((n.trim().to_string(), v.trim().to_string()));
        }
    }
    let head = Head { status, headers };
    let framing = if req.method == "HEAD" || status == 204 || status == 304 || (100..200).contains(&status) {
        Framing::Length(0)
    } else if head
        .header("Transfer-Encoding")
        .is_some_and(|v| v.to_ascii_lowercase().contains("chunked"))
    {
        Framing::Chunked { left: 0, done: false }
    } else if let Some(n) = head.header("Content-Length").and_then(|v| v.parse::<u64>().ok()) {
        if n as usize > MAX_BODY {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "response too large"));
        }
        Framing::Length(n)
    } else {
        Framing::UntilClose
    };
    Ok(Streaming { head, body: Body { r, framing } })
}

/// Percent-encodes a path segment (ids hold `$`, `%`, `@`, `:`).
pub fn segment(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// A query string from pairs.
pub fn query(pairs: &[(&str, &str)]) -> String {
    form_urlencoded::Serializer::new(String::new()).extend_pairs(pairs).finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::io::Cursor;

    struct Fake {
        input: Cursor<Vec<u8>>,
        written: Vec<u8>,
    }
    impl AsyncRead for Fake {
        fn poll_read(
            mut self: std::pin::Pin<&mut Self>,
            cx: &mut std::task::Context<'_>,
            buf: &mut [u8],
        ) -> std::task::Poll<io::Result<usize>> {
            std::pin::Pin::new(&mut self.input).poll_read(cx, buf)
        }
    }
    impl AsyncWrite for Fake {
        fn poll_write(
            mut self: std::pin::Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
            buf: &[u8],
        ) -> std::task::Poll<io::Result<usize>> {
            self.written.extend_from_slice(buf);
            std::task::Poll::Ready(Ok(buf.len()))
        }
        fn poll_flush(self: std::pin::Pin<&mut Self>, _: &mut std::task::Context<'_>) -> std::task::Poll<io::Result<()>> {
            std::task::Poll::Ready(Ok(()))
        }
        fn poll_close(self: std::pin::Pin<&mut Self>, _: &mut std::task::Context<'_>) -> std::task::Poll<io::Result<()>> {
            std::task::Poll::Ready(Ok(()))
        }
    }

    fn get(answer: &str) -> io::Result<Response> {
        let fake = Fake { input: Cursor::new(answer.as_bytes().to_vec()), written: vec![] };
        futures::executor::block_on(async {
            send(fake, Request { method: "GET", path: "/x", headers: vec![], body: None })
                .await?
                .read_all()
                .await
        })
    }

    #[test]
    fn reads_chunked() {
        let r = get("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n").unwrap();
        assert_eq!(r.head.status, 200);
        assert_eq!(r.body, b"abcde");
    }

    #[test]
    fn reads_length_and_headers() {
        let r = get("HTTP/1.1 303 See Other\r\nSet-Cookie: a=1\r\nset-cookie: b=2\r\nContent-Length: 2\r\n\r\nokEXTRA").unwrap();
        assert_eq!(r.head.status, 303);
        assert_eq!(r.body, b"ok");
        assert_eq!(r.head.all("Set-Cookie").collect::<Vec<_>>(), ["a=1", "b=2"]);
    }

    #[test]
    fn encodes_segments() {
        assert_eq!(segment("$1:2"), "%241%3A2");
        assert_eq!(segment("%3"), "%253");
    }
}
