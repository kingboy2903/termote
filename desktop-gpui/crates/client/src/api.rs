//! The server's API over the link: requests made the way a page of the
//! server's own makes them (its Host, Origin on writes, Sec-Fetch-Site
//! same-origin), with the app's cookies.

use crate::cookies::CookieJar;
use crate::http::{self, Request, Response, SERVER_ORIGIN, segment};
use crate::link::Link;
use crate::target::{Target, device_name};
use crate::types::*;
use async_lock::Mutex;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;

/// What went wrong with a request.
#[derive(Clone, Debug)]
pub struct ApiError {
    /// 0 when the server was not reached.
    pub status: u16,
    pub code: Option<String>,
    pub message: String,
}

impl ApiError {
    fn io(e: impl std::fmt::Display) -> ApiError {
        ApiError { status: 0, code: None, message: e.to_string() }
    }
    pub fn unauthorized(&self) -> bool {
        self.status == 401
    }
    pub fn unreachable(&self) -> bool {
        self.status == 0
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match (&self.code, self.status) {
            (_, 0) => write!(f, "Termote is unreachable: {}", self.message),
            (Some(c), s) => write!(f, "{} ({c}, {s})", self.message),
            (None, s) => write!(f, "{} ({s})", self.message),
        }
    }
}

impl std::error::Error for ApiError {}

pub type ApiResult<T> = Result<T, ApiError>;

/// A refused agent message: the error, and for input_has_draft the text the
/// terminal's input box already holds, as the server read it (cut short).
#[derive(Clone, Debug)]
pub struct MessageError {
    pub api: ApiError,
    pub draft: Option<String>,
}

impl MessageError {
    fn of(res: &Response) -> MessageError {
        let v: Value = serde_json::from_slice(&res.body).unwrap_or(Value::Null);
        let draft = v.get("draft").and_then(Value::as_str).filter(|d| !d.trim().is_empty()).map(str::to_string);
        MessageError { api: Client::error_of(res), draft }
    }
}

impl From<ApiError> for MessageError {
    fn from(api: ApiError) -> MessageError {
        MessageError { api, draft: None }
    }
}

impl std::ops::Deref for MessageError {
    type Target = ApiError;
    fn deref(&self) -> &ApiError {
        &self.api
    }
}

/// The answer to a sign-in.
#[derive(Clone, Debug, PartialEq)]
pub enum SigninResult {
    Ok,
    /// Wrong code or password.
    Wrong,
    /// Too many tries: wait.
    Busy,
    /// Too many devices, or already signed in.
    Conflict,
    /// Pairing is not available on this server.
    Unavailable,
    Failed(String),
}

/// One target's server, reached through its link.
#[derive(Clone)]
pub struct Client {
    pub target: Target,
    link: Link,
    cookies: Arc<Mutex<CookieJar>>,
}

impl Client {
    /// cookie_path: where this target's cookies are kept (None: memory).
    pub fn new(target: Target, link: Link, cookie_path: Option<PathBuf>) -> Client {
        Client { target, link, cookies: Arc::new(Mutex::new(CookieJar::load(cookie_path))) }
    }

    pub fn link(&self) -> &Link {
        &self.link
    }

    pub fn server_version(&self) -> &str {
        self.link.version()
    }

    pub async fn has_cookies(&self) -> bool {
        !self.cookies.lock().await.is_empty()
    }

    pub(crate) async fn cookie_header(&self) -> String {
        self.cookies.lock().await.header()
    }

    /// One request: its whole answer.
    pub async fn request(&self, method: &str, path: &str, body: Option<(&str, Vec<u8>)>) -> ApiResult<Response> {
        let stream = self.link.open().await.map_err(ApiError::io)?;
        let write = !matches!(method, "GET" | "HEAD");
        let mut headers = vec![("Accept", "application/json".to_string()), ("Sec-Fetch-Site", "same-origin".to_string())];
        let cookie = self.cookie_header().await;
        if !cookie.is_empty() {
            headers.push(("Cookie", cookie));
        }
        if write {
            headers.push(("Origin", SERVER_ORIGIN.to_string()));
        }
        let res = http::send(stream, Request { method, path, headers, body })
            .await
            .map_err(ApiError::io)?
            .read_all()
            .await
            .map_err(ApiError::io)?;
        self.cookies.lock().await.update(res.head.all("Set-Cookie"));
        Ok(res)
    }

    fn error_of(res: &Response) -> ApiError {
        let v: Value = serde_json::from_slice(&res.body).unwrap_or(Value::Null);
        ApiError {
            status: res.head.status,
            code: v.get("code").and_then(Value::as_str).map(str::to_string),
            message: v
                .get("error")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| format!("HTTP {}", res.head.status)),
        }
    }

    fn decode<T: DeserializeOwned>(res: Response) -> ApiResult<T> {
        if !(200..300).contains(&res.head.status) {
            return Err(Self::error_of(&res));
        }
        let body: &[u8] = if res.body.is_empty() { b"null" } else { &res.body };
        serde_json::from_slice(body).map_err(|e| ApiError { status: res.head.status, code: None, message: e.to_string() })
    }

    pub async fn get<T: DeserializeOwned>(&self, path: &str) -> ApiResult<T> {
        Self::decode(self.request("GET", path, None).await?)
    }

    /// A write with a JSON body (the server's writeGuard wants that type,
    /// even on a DELETE with no body).
    pub async fn send<T: DeserializeOwned>(&self, method: &str, path: &str, body: Option<Value>) -> ApiResult<T> {
        let bytes = body.map(|b| serde_json::to_vec(&b).unwrap_or_default()).unwrap_or_default();
        Self::decode(self.request(method, path, Some(("application/json", bytes))).await?)
    }

    async fn write(&self, method: &str, path: &str, body: Option<Value>) -> ApiResult<()> {
        self.send::<Value>(method, path, body).await.map(|_| ())
    }

    // --- sign-in -----------------------------------------------------------

    async fn form(&self, path: &str, pairs: &[(&str, &str)]) -> SigninResult {
        let body = http::query(pairs).into_bytes();
        match self.request("POST", path, Some(("application/x-www-form-urlencoded", body))).await {
            Ok(res) => match res.head.status {
                302 | 303 => SigninResult::Ok,
                401 => SigninResult::Wrong,
                429 => SigninResult::Busy,
                409 => SigninResult::Conflict,
                501 => SigninResult::Unavailable,
                // The server checks at most a few password hashes at once and
                // answers 503 past that; the password may be right.
                503 => SigninResult::Failed("The server is busy checking passwords: try again in a moment.".into()),
                s => SigninResult::Failed(format!("HTTP {s}")),
            },
            Err(e) => SigninResult::Failed(e.to_string()),
        }
    }

    /// Redeems a pairing code (`termote pair --role full`).
    pub async fn pair(&self, code: &str) -> SigninResult {
        let name = device_name();
        self.form("/pair", &[("code", code), ("name", &name)]).await
    }

    /// Signs in with the username and password.
    pub async fn login(&self, username: &str, password: &str) -> SigninResult {
        self.form("/login", &[("username", username), ("password", password), ("next", "/")]).await
    }

    /// Pairs without a typed code: runs the target's own
    /// `termote pair --json --role=full`, as the same OS user, and redeems
    /// the code it makes.
    pub async fn auto_pair(&self) -> SigninResult {
        let name = format!("--name={}", device_name());
        let argv = self
            .target
            .command(&["pair", "--json", "--role=full", &name, "--expires=never"]);
        let mut cmd = async_process::Command::new(&argv[0]);
        cmd.args(&argv[1..])
            .stdin(async_process::Stdio::null())
            .stdout(async_process::Stdio::piped())
            .stderr(async_process::Stdio::piped());
        crate::link::hide_window(&mut cmd);
        let out = match cmd.output().await {
            Ok(o) => o,
            Err(e) => return SigninResult::Failed(e.to_string()),
        };
        if !out.status.success() {
            let msg = String::from_utf8_lossy(&out.stderr);
            let msg = msg.lines().find(|l| !l.trim().is_empty()).unwrap_or("termote pair failed");
            return SigninResult::Failed(msg.trim().to_string());
        }
        let made: PairMade = match serde_json::from_slice(&out.stdout) {
            Ok(m) => m,
            Err(_) => return SigninResult::Failed("termote pair printed no code".into()),
        };
        if made.role != "full" || made.code.is_empty() {
            return SigninResult::Failed("termote pair made no full code".into());
        }
        self.pair(&made.code).await
    }

    /// Signs out: the server revokes this paired device; the cookies go.
    pub async fn logout(&self) -> ApiResult<()> {
        let r = self.write("POST", "/api/mux/logout", Some(json!({}))).await;
        self.cookies.lock().await.clear();
        r
    }

    // --- reads ---------------------------------------------------------------

    pub async fn health(&self) -> ApiResult<Health> {
        self.get("/api/mux/health").await
    }

    pub async fn snapshot(&self) -> ApiResult<Snapshot> {
        self.get("/api/mux/snapshot").await
    }

    /// Every agent pane's summary, or one pane's (the header's usage chip).
    /// Never asks for fresh plan limits (limits=1): it shows the numbers the
    /// server keeps, so the providers are only asked where the user turned
    /// plan limits on.
    pub async fn overview(&self, pane: Option<&str>) -> ApiResult<Overview> {
        match pane {
            Some(p) => self.get(&format!("/api/mux/overview?pane={}", segment(p))).await,
            None => self.get("/api/mux/overview").await,
        }
    }

    /// The pane's conversation: its tail (no cursor), what came after
    /// `cursor`, or with `before` the entries before that.
    pub async fn transcript(&self, pane: &str, cursor: Option<&str>, before: Option<&str>) -> ApiResult<Transcript> {
        let mut path = format!("/api/mux/panes/{}/agent/transcript", segment(pane));
        if let Some(b) = before {
            path.push_str(&format!("?before={}", segment(b)));
        } else if let Some(c) = cursor.filter(|c| !c.is_empty()) {
            path.push_str(&format!("?cursor={}", segment(c)));
        }
        self.get(&path).await
    }

    /// An image the user pasted into a message (GET …/agent/image?src=,
    /// server/agent_image.go): its bytes and type. src is the part's signed
    /// reference, as the transcript read gave it; nothing else names it.
    pub async fn agent_image(&self, pane: &str, src: &str) -> ApiResult<(Vec<u8>, String)> {
        let path = format!("/api/mux/panes/{}/agent/image?src={}", segment(pane), segment(src));
        let res = self.request("GET", &path, None).await?;
        if !(200..300).contains(&res.head.status) {
            return Err(Self::error_of(&res));
        }
        let ct = res.head.header("Content-Type").unwrap_or("").split(';').next().unwrap_or("").trim().to_string();
        Ok((res.body, ct))
    }

    pub async fn agent_prompt(&self, pane: &str) -> ApiResult<AgentPrompt> {
        self.get(&format!("/api/mux/panes/{}/agent/prompt", segment(pane))).await
    }

    /// Sends a message to the pane's agent, tied to the session `cursor`
    /// names. Ok(true): the agent queued it (202).
    pub async fn agent_message(&self, pane: &str, text: &str, cursor: &str) -> Result<bool, MessageError> {
        self.agent_message_with_images(pane, text, cursor, &[], &[], false).await
    }

    /// agent_message with uploaded images (ids from upload_image), each
    /// pasted at its UTF-8 byte offset into text (`at`, in order).
    /// replace_draft: clear a draft the terminal's input box holds first
    /// (the user chose to, after input_has_draft); the server does it only
    /// for an idle agent.
    pub async fn agent_message_with_images(
        &self,
        pane: &str,
        text: &str,
        cursor: &str,
        images: &[String],
        at: &[usize],
        replace_draft: bool,
    ) -> Result<bool, MessageError> {
        let mut body = json!({"text": text, "cursor": cursor});
        if !images.is_empty() {
            body["images"] = json!(images);
            body["at"] = json!(at);
        }
        if replace_draft {
            body["replaceDraft"] = json!(true);
        }
        self.post_message(pane, body).await
    }

    /// POST agent/message; a refusal keeps the draft the server read.
    async fn post_message(&self, pane: &str, body: Value) -> Result<bool, MessageError> {
        let body = serde_json::to_vec(&body).unwrap_or_default();
        let r = self
            .request("POST", &format!("/api/mux/panes/{}/agent/message", segment(pane)), Some(("application/json", body)))
            .await?;
        if !(200..300).contains(&r.head.status) {
            return Err(MessageError::of(&r));
        }
        let queued = r.head.status == 202;
        Ok(Self::decode::<Value>(r).map(|_| queued)?)
    }

    /// Submits the draft the terminal's input box holds, as Enter there:
    /// the "Send it" of an input_has_draft refusal. draft is the text that
    /// refusal showed; the server sends nothing when the box holds anything
    /// else (draft_changed), the agent works or a dialog is open.
    pub async fn agent_submit_draft(&self, pane: &str, cursor: &str, draft: &str) -> ApiResult<()> {
        self.write(
            "POST",
            &format!("/api/mux/panes/{}/agent/submit-draft", segment(pane)),
            Some(json!({"cursor": cursor, "draft": draft})),
        )
        .await
    }

    /// The first message of a Codex that has no session yet: text alone,
    /// with `starting` and no cursor (the server's startingSend). The server
    /// sends it only while the pane's composer shows empty, and answers
    /// session_changed once a session exists (send with its cursor then).
    pub async fn agent_first_message(&self, pane: &str, text: &str) -> Result<bool, MessageError> {
        self.post_message(pane, json!({"text": text, "starting": true})).await
    }

    /// Uploads an image (its raw bytes, never multipart) so an agent can
    /// read it: POST /api/mux/uploads. mime: image/png, image/jpeg,
    /// image/gif or image/webp; the server takes at most 10 MB.
    pub async fn upload_image(&self, bytes: Vec<u8>, mime: &str) -> ApiResult<crate::types::Upload> {
        Self::decode(self.request("POST", "/api/mux/uploads", Some((mime, bytes))).await?)
    }

    /// Starts kind (claude, codex, opencode) in the pane's shell, with prompt
    /// as its first message when given. new_tab: the pane's tab was made just
    /// now, so the server skips the C-c that clears a half-typed line (and
    /// waits for the new shell's prompt), as `termote agents start` does.
    pub async fn agent_start(&self, pane: &str, kind: &str, prompt: Option<&str>, new_tab: bool) -> ApiResult<()> {
        let mut body = json!({"kind": kind, "newTab": new_tab});
        if let Some(p) = prompt.filter(|p| !p.trim().is_empty()) {
            body["prompt"] = json!(p);
        }
        self.send::<Value>("POST", &format!("/api/mux/panes/{}/agent/start", segment(pane)), Some(body)).await.map(|_| ())
    }

    /// Resumes session `session` of agent (claude, codex, opencode) from the
    /// history: where "here" types the resume line into the pane's idle
    /// shell (409 pane_busy while something else runs there), "tab" opens a
    /// new tab of the pane's group.
    pub async fn agent_resume(&self, pane: &str, agent: &str, session: &str, where_: &str) -> ApiResult<()> {
        let body = json!({"agent": agent, "session": session, "where": where_});
        self.send::<Value>("POST", &format!("/api/mux/panes/{}/agent/resume", segment(pane)), Some(body)).await.map(|_| ())
    }

    /// Forks session `session` of agent into a new tab of the pane's group
    /// (the parent may still be running): the pane of the fork, which the
    /// server opens without focusing it. read_only is sent only when asked
    /// for: an older server does not know it (caps.resumeReadOnly).
    pub async fn agent_fork(&self, pane: &str, agent: &str, session: &str, read_only: bool) -> ApiResult<String> {
        let v: Value = self
            .send("POST", &format!("/api/mux/panes/{}/agent/resume", segment(pane)), Some(fork_body(agent, session, read_only)))
            .await?;
        pane_of(&v).ok_or_else(|| ApiError { status: 200, code: None, message: "the server named no pane for the new tab".into() })
    }

    /// Opens an ended session again in a new tab of the pane's group: its
    /// pane, and whether it was running there already (409 session_live
    /// names the pane).
    pub async fn agent_continue(&self, pane: &str, agent: &str, session: &str) -> ApiResult<(String, bool)> {
        let body = json!({"agent": agent, "session": session, "where": "tab"});
        let bytes = serde_json::to_vec(&body).unwrap_or_default();
        let res = self
            .request("POST", &format!("/api/mux/panes/{}/agent/resume", segment(pane)), Some(("application/json", bytes)))
            .await?;
        let live = res.head.status == 409;
        let named = serde_json::from_slice::<Value>(&res.body).ok().and_then(|v| pane_of(&v));
        match named {
            Some(p) if live || (200..300).contains(&res.head.status) => Ok((p, live)),
            _ => Err(Self::error_of(&res)),
        }
    }

    /// The newest part of the conversation of a session of the pane's
    /// folder, running or not.
    pub async fn history_transcript(&self, pane: &str, agent: &str, session: &str) -> ApiResult<Transcript> {
        let query = http::query(&[("agent", agent)]);
        self.get(&format!("/api/mux/panes/{}/agent/history/{}/transcript?{query}", segment(pane), segment(session))).await
    }

    /// The pane's latest start, as the server follows it (404 no_start: none).
    pub async fn agent_start_state(&self, pane: &str) -> ApiResult<StartState> {
        self.get(&format!("/api/mux/panes/{}/agent/start", segment(pane))).await
    }

    /// Ends the agent's turn (the server sends Esc, or OpenCode's abort).
    pub async fn agent_interrupt(&self, pane: &str, cursor: &str) -> ApiResult<()> {
        self.send::<Value>("POST", &format!("/api/mux/panes/{}/agent/interrupt", segment(pane)), Some(json!({"cursor": cursor})))
            .await
            .map(|_| ())
    }

    /// Answers the dialog promptId names. choice: an option's number,
    /// "cancel" (Esc), "next" (a multiSelect's Submit), {"step": n} (another
    /// tab), {"text": "..."} (the free-text option) or {"answer": {...}}
    /// (a form).
    pub async fn agent_answer(&self, pane: &str, prompt_id: &str, choice: Value) -> ApiResult<()> {
        self.send::<Value>(
            "POST",
            &format!("/api/mux/panes/{}/agent/answer", segment(pane)),
            Some(json!({"promptId": prompt_id, "choice": choice})),
        )
        .await
        .map(|_| ())
    }

    /// Whether work is about to go on by itself while no agent works (the
    /// app keeps the computer awake for it). An older server answers 404.
    pub async fn pending_work(&self) -> ApiResult<PendingWork> {
        self.get("/api/mux/pending-work").await
    }

    pub async fn host_stats(&self) -> ApiResult<HostStats> {
        self.get("/api/mux/system").await
    }

    pub async fn stream_token(&self) -> ApiResult<String> {
        #[derive(serde::Deserialize)]
        struct T {
            token: String,
        }
        Ok(self.get::<T>("/api/mux/stream-token").await?.token)
    }

    pub async fn pane_text(&self, pane: &str, lines: u32) -> ApiResult<PaneText> {
        self.get(&format!("/api/mux/panes/{}/text?lines={lines}", segment(pane))).await
    }

    pub async fn devices(&self) -> ApiResult<Vec<Device>> {
        #[derive(serde::Deserialize)]
        struct D {
            devices: Vec<Device>,
        }
        Ok(self.get::<D>("/api/mux/devices").await?.devices)
    }

    pub async fn revoke_device(&self, id: &str) -> ApiResult<()> {
        self.write("DELETE", &format!("/api/mux/devices/{}", segment(id)), None).await
    }

    // --- tabs, panes and groups ------------------------------------------------

    /// A new tab in session `group`; cwd: the folder it starts in (only
    /// where caps.tabCwd says the server takes one), else the session's.
    pub async fn new_tab(&self, group: &str, name: &str, cwd: Option<&str>) -> ApiResult<String> {
        let v: Value = self.send("POST", "/api/mux/tabs", Some(new_tab_body(group, name, cwd))).await?;
        Ok(v.get("id").and_then(Value::as_str).unwrap_or_default().to_string())
    }

    pub async fn rename_tab(&self, tab: &Tab, name: &str) -> ApiResult<()> {
        self.write("PATCH", &format!("/api/mux/tabs/{}", segment(&tab.id)), Some(json!({"name": name, "key": tab.key})))
            .await
    }

    pub async fn close_tab(&self, tab: &Tab) -> ApiResult<()> {
        let path = format!("/api/mux/tabs/{}?{}", segment(&tab.id), http::query(&[("key", &tab.key)]));
        self.write("DELETE", &path, None).await
    }

    /// Selects a tab, or a pane (its window, then the pane).
    pub async fn select(&self, id: &str) -> ApiResult<()> {
        self.write("POST", &format!("/api/mux/tabs/{}/select", segment(id)), None).await
    }

    pub async fn rename_pane(&self, pane: &str, name: &str) -> ApiResult<()> {
        self.write("PATCH", &format!("/api/mux/panes/{}", segment(pane)), Some(json!({"name": name}))).await
    }

    pub async fn close_pane(&self, pane: &str) -> ApiResult<()> {
        self.write("DELETE", &format!("/api/mux/panes/{}", segment(pane)), None).await
    }

    /// direction: "right" or "down".
    pub async fn split(&self, pane: &str, direction: &str) -> ApiResult<()> {
        self.write("POST", &format!("/api/mux/panes/{}/split", segment(pane)), Some(json!({"direction": direction})))
            .await
    }

    pub async fn zoom(&self, pane: &str) -> ApiResult<()> {
        self.write("POST", &format!("/api/mux/panes/{}/zoom", segment(pane)), Some(json!({"mode": "toggle"}))).await
    }

    /// direction: "prev" or "next".
    pub async fn swap(&self, pane: &str, direction: &str) -> ApiResult<()> {
        self.write("POST", &format!("/api/mux/panes/{}/swap", segment(pane)), Some(json!({"direction": direction})))
            .await
    }

    /// direction: left, right, up or down.
    pub async fn resize_pane(&self, pane: &str, direction: &str, amount: u32) -> ApiResult<()> {
        self.write(
            "POST",
            &format!("/api/mux/panes/{}/resize", segment(pane)),
            Some(json!({"direction": direction, "amount": amount})),
        )
        .await
    }

    pub async fn send_keys(&self, pane: &str, keys: &str) -> ApiResult<()> {
        self.write("POST", &format!("/api/mux/panes/{}/keys", segment(pane)), Some(json!({"keys": keys}))).await
    }

    pub async fn scroll(&self, pane: &str, lines: i32) -> ApiResult<()> {
        self.write("POST", &format!("/api/mux/panes/{}/scroll", segment(pane)), Some(json!({"lines": lines}))).await
    }

    pub async fn new_group(&self, name: &str, cwd: &str) -> ApiResult<String> {
        let v: Value = self.send("POST", "/api/mux/groups", Some(json!({"name": name, "cwd": cwd}))).await?;
        Ok(v.get("id").and_then(Value::as_str).unwrap_or_default().to_string())
    }

    pub async fn rename_group(&self, group: &str, name: &str) -> ApiResult<()> {
        self.write("PATCH", &format!("/api/mux/groups/{}", segment(group)), Some(json!({"name": name}))).await
    }

    pub async fn close_group(&self, group: &str) -> ApiResult<()> {
        self.write("DELETE", &format!("/api/mux/groups/{}", segment(group)), None).await
    }

    /// The checkouts of group's repository (caps.worktrees).
    pub async fn worktrees(&self, group: &str) -> ApiResult<WorktreeList> {
        self.get(&format!("/api/mux/worktrees?{}", http::query(&[("groupId", group)]))).await
    }

    /// Deletes the linked worktree group shows and closes the workspace.
    /// path and branch are what the user confirmed (from worktrees): the
    /// server removes nothing else. force: even with uncommitted changes.
    pub async fn remove_worktree(&self, group: &str, path: &str, branch: &str, force: bool) -> ApiResult<()> {
        self.write("DELETE", &format!("/api/mux/worktrees/{}", segment(group)), Some(json!({"force": force, "path": path, "branch": branch}))).await
    }

    // --- events ----------------------------------------------------------------

    /// Follows /api/mux/desktop/events: calls on_event for each event until
    /// the stream ends or on_event returns false.
    pub async fn follow_events(&self, mut on_event: impl FnMut(DesktopEvent) -> bool) -> ApiResult<()> {
        let stream = self.link.open().await.map_err(ApiError::io)?;
        let mut headers = vec![("Accept", "application/x-ndjson".to_string()), ("Sec-Fetch-Site", "same-origin".to_string())];
        let cookie = self.cookie_header().await;
        if !cookie.is_empty() {
            headers.push(("Cookie", cookie));
        }
        let mut res = http::send(stream, Request { method: "GET", path: "/api/mux/desktop/events", headers, body: None })
            .await
            .map_err(ApiError::io)?;
        if res.head.status != 200 {
            let status = res.head.status;
            let full = res.read_all().await.map_err(ApiError::io)?;
            let mut e = Self::error_of(&full);
            e.status = status;
            return Err(e);
        }
        let mut buf: Vec<u8> = Vec::new();
        while let Some(piece) = res.next().await.map_err(ApiError::io)? {
            buf.extend_from_slice(&piece);
            while let Some(nl) = buf.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = buf.drain(..=nl).collect();
                if let Ok(ev) = serde_json::from_slice::<DesktopEvent>(&line) {
                    if !on_event(ev) {
                        return Ok(());
                    }
                }
            }
            if buf.len() > 1 << 20 {
                buf.clear();
            }
        }
        Ok(())
    }
}

/// POST /api/mux/tabs's body: cwd only when one is named (blank is none),
/// so a server before tabCwd sees the request it always did.
fn new_tab_body(group: &str, name: &str, cwd: Option<&str>) -> Value {
    match cwd.map(str::trim).filter(|c| !c.is_empty()) {
        Some(c) => json!({"groupId": group, "name": name, "cwd": c}),
        None => json!({"groupId": group, "name": name}),
    }
}

/// agent/resume's body for a fork: readOnly only when true.
fn fork_body(agent: &str, session: &str, read_only: bool) -> Value {
    let mut body = json!({"agent": agent, "session": session, "where": "tab", "fork": true});
    if read_only {
        body["readOnly"] = json!(true);
    }
    body
}

/// The pane an agent/resume answer names.
fn pane_of(v: &Value) -> Option<String> {
    v.get("paneId").and_then(Value::as_str).filter(|p| !p.is_empty()).map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fork_names_read_only_only_when_asked() {
        assert_eq!(fork_body("claude", "s1", false), json!({"agent": "claude", "session": "s1", "where": "tab", "fork": true}));
        assert_eq!(fork_body("codex", "s1", true)["readOnly"], json!(true));
        assert_eq!(pane_of(&json!({"tabId": "@3", "paneId": "%7"})).as_deref(), Some("%7"));
        assert_eq!(pane_of(&json!({"paneId": ""})), None);
    }

    #[test]
    fn new_tab_sends_cwd_only_when_named() {
        assert_eq!(new_tab_body("$1", "a/b", None), json!({"groupId": "$1", "name": "a/b"}));
        assert_eq!(new_tab_body("$1", "x", Some("  ")), json!({"groupId": "$1", "name": "x"}));
        assert_eq!(new_tab_body("$1", "x", Some(" ~/src ")), json!({"groupId": "$1", "name": "x", "cwd": "~/src"}));
    }
}
