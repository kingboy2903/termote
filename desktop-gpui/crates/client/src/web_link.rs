//! A link to a pane another device opens: the server's web address (the one
//! `termote url` and the Wails app's Copy <address> pick: Tailscale, else
//! Cloudflare, else the first LAN address, else this computer's) joined with
//! the PWA's deep link to the pane (pwa/src/utils/deep-link.ts). Read from
//! `termote status --json --no-probe` on the target, as the Wails app does
//! (desktop/internal/core/webtoggle.go#WebLinks upstream). A link never
//! carries the password, a sign-in token, user info or the address's query:
//! only its origin.

use crate::api::Client;
use crate::http::segment;
use serde::Deserialize;

/// What `status --json` says, as far as the address goes.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct ServerStatus {
    pub running: bool,
    pub status: String,
    pub web: bool,
    pub urls: ServerUrls,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct ServerUrls {
    pub local: String,
    /// null from a server with none.
    pub lan: Option<Vec<String>>,
    pub tailscale: String,
    pub cloudflare: String,
}

/// Where a link to a pane can point.
#[derive(Clone, Debug, PartialEq)]
pub enum WebAddress {
    /// The origin another device most likely reaches ("https://host:port").
    Origin(String),
    /// The web port is off (start --web=false): no address opens anywhere.
    WebOff,
    /// The server does not answer its health check.
    NotRunning,
}

/// The origin of an http or https address: no user info, no control
/// character, a host; None for anything else.
pub fn origin(raw: &str) -> Option<String> {
    if raw.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return None;
    }
    let prefix = |p: &str| raw.get(..p.len()).is_some_and(|s| s.eq_ignore_ascii_case(p));
    let (scheme, rest) = if prefix("https://") {
        ("https", &raw[8..])
    } else if prefix("http://") {
        ("http", &raw[7..])
    } else {
        return None;
    };
    let host = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    if host.is_empty() || host.contains(['@', '\\']) || host.starts_with(':') {
        return None;
    }
    Some(format!("{scheme}://{host}"))
}

impl ServerStatus {
    /// The address a link goes on, from this status (WebLinks' copy).
    pub fn web_address(&self) -> WebAddress {
        if !self.running || self.status != "ok" {
            return WebAddress::NotRunning;
        }
        if !self.web {
            return WebAddress::WebOff;
        }
        let u = &self.urls;
        let lan = u.lan.as_ref().and_then(|l| l.first()).map_or("", String::as_str);
        [u.tailscale.as_str(), u.cloudflare.as_str(), lan, u.local.as_str()]
            .into_iter()
            .find_map(origin)
            .map_or(WebAddress::WebOff, WebAddress::Origin)
    }
}

/// The link to `tab` of `group` (and `pane`, given only where the backend
/// picks panes per device), in `view` ("terminal", the default, is left
/// out), on `origin`: formatDeepLink's `#/s/<group>/<tab>[/<pane>][?view=]`.
pub fn pane_link(origin: &str, group: &str, tab: &str, pane: Option<&str>, view: Option<&str>) -> String {
    let mut link = format!("{origin}/#/s/{}/{}", segment(group), segment(tab));
    if let Some(p) = pane {
        link.push('/');
        link.push_str(&segment(p));
    }
    if let Some(v) = view.filter(|v| *v != "terminal") {
        link.push_str("?view=");
        link.push_str(&segment(v));
    }
    link
}

impl Client {
    /// The target's server status, read with its own CLI (`status --json
    /// --no-probe`; again without --no-probe for a Termote that lacks it).
    /// The answer counts whatever the exit code (1 when not running).
    pub async fn server_status(&self) -> Result<ServerStatus, String> {
        let (out, err) = self.run_cli(&["status", "--json", "--no-probe"]).await?;
        let (out, err) = if out.is_empty() && err.contains("-no-probe") {
            self.run_cli(&["status", "--json"]).await?
        } else {
            (out, err)
        };
        match serde_json::from_slice::<ServerStatus>(&out) {
            Ok(s) if !out.is_empty() => Ok(s),
            _ => {
                let msg = err.lines().find(|l| !l.trim().is_empty()).unwrap_or("termote status gave no answer");
                Err(msg.trim().to_string())
            }
        }
    }

    /// Where a link to a pane can point now.
    pub async fn web_address(&self) -> Result<WebAddress, String> {
        Ok(self.server_status().await?.web_address())
    }

    async fn run_cli(&self, args: &[&str]) -> Result<(Vec<u8>, String), String> {
        let argv = self.target.command(args);
        let mut cmd = async_process::Command::new(&argv[0]);
        cmd.args(&argv[1..])
            .stdin(async_process::Stdio::null())
            .stdout(async_process::Stdio::piped())
            .stderr(async_process::Stdio::piped());
        crate::link::hide_window(&mut cmd);
        let out = cmd.output().await.map_err(|e| e.to_string())?;
        Ok((out.stdout, String::from_utf8_lossy(&out.stderr).into_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(json: &str) -> ServerStatus {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn origin_keeps_scheme_and_host_only() {
        assert_eq!(origin("https://box.tail.ts.net/").as_deref(), Some("https://box.tail.ts.net"));
        assert_eq!(origin("http://192.168.1.4:7680/?x=1#h").as_deref(), Some("http://192.168.1.4:7680"));
        assert_eq!(origin("HTTP://[::1]:7680").as_deref(), Some("http://[::1]:7680"));
        assert_eq!(origin("https://user:pw@host/"), None);
        assert_eq!(origin("javascript:alert(1)"), None);
        assert_eq!(origin("https:///x"), None);
        assert_eq!(origin("https://ho st/"), None);
        assert_eq!(origin("https://host\n/"), None);
        assert_eq!(origin(""), None);
    }

    #[test]
    fn address_picks_tailscale_then_cloudflare_then_lan_then_local() {
        let s = status(
            r#"{"running":true,"status":"ok","web":true,"urls":{"local":"http://127.0.0.1:7680","lan":["http://10.0.0.2:7680"],
               "tailscale":"https://box.ts.net","cloudflare":"https://t.example.com"}}"#,
        );
        assert_eq!(s.web_address(), WebAddress::Origin("https://box.ts.net".into()));
        let s = status(r#"{"running":true,"status":"ok","web":true,"urls":{"local":"http://127.0.0.1:7680","lan":["http://10.0.0.2:7680"],"cloudflare":"https://t.example.com"}}"#);
        assert_eq!(s.web_address(), WebAddress::Origin("https://t.example.com".into()));
        let s = status(r#"{"running":true,"status":"ok","web":true,"urls":{"local":"http://127.0.0.1:7680","lan":["http://10.0.0.2:7680"]}}"#);
        assert_eq!(s.web_address(), WebAddress::Origin("http://10.0.0.2:7680".into()));
        let s = status(r#"{"running":true,"status":"ok","web":true,"urls":{"local":"http://127.0.0.1:7680","lan":[]}}"#);
        assert_eq!(s.web_address(), WebAddress::Origin("http://127.0.0.1:7680".into()));
        // A bad address is passed over.
        let s = status(r#"{"running":true,"status":"ok","web":true,"urls":{"local":"http://127.0.0.1:7680","tailscale":"https://u@x"}}"#);
        assert_eq!(s.web_address(), WebAddress::Origin("http://127.0.0.1:7680".into()));
    }

    #[test]
    fn no_address_with_the_web_port_off_or_no_server() {
        let off = status(r#"{"running":true,"status":"ok","web":false,"urls":{"local":"","lan":null}}"#);
        assert_eq!(off.web_address(), WebAddress::WebOff);
        let down = status(r#"{"running":false,"status":"","web":true,"urls":{"local":"http://127.0.0.1:7680"}}"#);
        assert_eq!(down.web_address(), WebAddress::NotRunning);
        let unauth = status(r#"{"running":true,"status":"unauthorized","web":true}"#);
        assert_eq!(unauth.web_address(), WebAddress::NotRunning);
    }

    #[test]
    fn link_matches_the_pwa_deep_link() {
        assert_eq!(pane_link("https://h", "$1", "@2", None, None), "https://h/#/s/%241/%402");
        assert_eq!(pane_link("https://h", "w1", "t 1", Some("p/2"), Some("chat")), "https://h/#/s/w1/t%201/p%2F2?view=chat");
        assert_eq!(pane_link("http://h:1", "g", "t", Some("p"), Some("terminal")), "http://h:1/#/s/g/t/p");
    }
}
