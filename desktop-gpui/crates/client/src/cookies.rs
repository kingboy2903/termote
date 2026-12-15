//! The cookies the server set for the app, kept per target in a file only
//! the user can read. Only termote_* cookies are kept.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_COOKIES: usize = 16;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
struct Cookie {
    name: String,
    value: String,
    /// Unix seconds; None for a session cookie.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    expires: Option<u64>,
}

#[derive(Default)]
pub struct CookieJar {
    cookies: Vec<Cookie>,
    path: Option<PathBuf>,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn valid_name(n: &str) -> bool {
    n.starts_with("termote_")
        && n.len() <= 64
        && n.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
}

fn valid_value(v: &str) -> bool {
    v.len() <= 4096 && v.bytes().all(|b| (0x21..0x7f).contains(&b) && !matches!(b, b';' | b',' | b'"' | b'\\'))
}

impl CookieJar {
    /// The jar kept in path (None: in memory only).
    pub fn load(path: Option<PathBuf>) -> CookieJar {
        let mut cookies: Vec<Cookie> = path
            .as_ref()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        cookies.retain(|c| valid_name(&c.name) && valid_value(&c.value));
        let mut jar = CookieJar { cookies, path };
        jar.expire();
        jar
    }

    fn expire(&mut self) {
        let t = now();
        self.cookies.retain(|c| c.expires.is_none_or(|e| e > t));
    }

    /// The Cookie header to send; "" when there are none.
    pub fn header(&mut self) -> String {
        self.expire();
        self.cookies
            .iter()
            .map(|c| format!("{}={}", c.name, c.value))
            .collect::<Vec<_>>()
            .join("; ")
    }

    pub fn is_empty(&mut self) -> bool {
        self.expire();
        self.cookies.is_empty()
    }

    /// Takes the Set-Cookie headers of a response; saves when they changed.
    pub fn update<'a>(&mut self, set_cookies: impl Iterator<Item = &'a str>) {
        let before = self.cookies.clone();
        for line in set_cookies {
            let mut parts = line.split(';');
            let Some((name, value)) = parts.next().and_then(|p| p.split_once('=')) else { continue };
            let (name, value) = (name.trim(), value.trim().trim_matches('"'));
            if !valid_name(name) {
                continue;
            }
            let mut expires = None;
            let mut delete = value.is_empty();
            for attr in parts {
                let (k, v) = attr.split_once('=').unwrap_or((attr, ""));
                if k.trim().eq_ignore_ascii_case("max-age") {
                    match v.trim().parse::<i64>() {
                        Ok(n) if n <= 0 => delete = true,
                        Ok(n) => expires = Some(now() + n as u64),
                        Err(_) => {}
                    }
                }
            }
            self.cookies.retain(|c| c.name != name);
            if !delete && valid_value(value) {
                self.cookies.push(Cookie { name: name.into(), value: value.into(), expires });
            }
        }
        while self.cookies.len() > MAX_COOKIES {
            self.cookies.remove(0);
        }
        if self.cookies != before {
            self.save();
        }
    }

    /// Forgets every cookie (sign out).
    pub fn clear(&mut self) {
        self.cookies.clear();
        self.save();
    }

    fn save(&self) {
        let Some(path) = &self.path else { return };
        // Session cookies are kept too: the server's session lives 24h and
        // the app may restart meanwhile.
        let Ok(bytes) = serde_json::to_vec(&self.cookies) else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let tmp = path.with_extension("tmp");
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        if let Ok(mut f) = opts.open(&tmp) {
            use std::io::Write;
            if f.write_all(&bytes).is_ok() && f.sync_all().is_ok() {
                drop(f);
                let _ = std::fs::rename(&tmp, path);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_termote_cookies_only() {
        let mut jar = CookieJar::load(None);
        jar.update(
            [
                "termote_device_ab12cd34=tmd_x; Path=/; Max-Age=34560000; HttpOnly; SameSite=Strict",
                "other=1; Path=/",
                "termote_session=s1; Path=/; HttpOnly",
            ]
            .into_iter(),
        );
        assert_eq!(jar.header(), "termote_device_ab12cd34=tmd_x; termote_session=s1");
        jar.update(["termote_session=; Path=/; Max-Age=0"].into_iter());
        assert_eq!(jar.header(), "termote_device_ab12cd34=tmd_x");
    }

    #[test]
    fn saves_and_loads() {
        let dir = std::env::temp_dir().join(format!("termote-gpui-cookie-{}", std::process::id()));
        let path = dir.join("c.json");
        let mut jar = CookieJar::load(Some(path.clone()));
        jar.update(["termote_session=v; Max-Age=60"].into_iter());
        let mut again = CookieJar::load(Some(path));
        assert_eq!(again.header(), "termote_session=v");
        let _ = std::fs::remove_dir_all(dir);
    }
}
