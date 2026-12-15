//! Against a running throwaway server: link, auto pair, snapshot, a tab,
//! and its terminal stream. Run with that server's HOME and XDG dirs.

use termote_client::stream::{self, StreamEvent, StreamInput};
use termote_client::{Client, Link, SigninResult, Target};

fn main() {
    smol::block_on(async {
        let (link, driver) = Link::start(&Target::Local).await.expect("link");
        smol::spawn(driver).detach();
        println!("link up, server {}", link.version());
        let dir = std::env::temp_dir().join(format!("termote-gpui-smoke-{}", std::process::id()));
        let client = Client::new(Target::Local, link, Some(dir.join("cookies.json")));

        let before = client.health().await;
        println!("health before sign-in: {:?}", before.as_ref().map(|h| &h.version).map_err(|e| e.status));
        if before.as_ref().is_err_and(|e| e.unauthorized()) {
            let r = client.auto_pair().await;
            println!("auto pair: {r:?}");
            assert_eq!(r, SigninResult::Ok);
        }
        let h = client.health().await.expect("health");
        println!("health: {} api {} backend {}", h.version, h.api_version, h.backend);

        let snap = client.snapshot().await.expect("snapshot");
        println!("caps role={:?} groups={}", snap.caps.role, snap.groups.len());
        let group = snap.groups.first().expect("a group").clone();
        let tab_id = client.new_tab(&group.id, "gpui-smoke", None).await.expect("new tab");
        println!("new tab {tab_id}");
        let snap = client.snapshot().await.expect("snapshot 2");
        let tab = snap.groups.iter().flat_map(|g| &g.tabs).find(|t| t.name == "gpui-smoke").expect("tab").clone();
        let pane = tab.active_pane().expect("pane").id.clone();
        client.select(&pane).await.expect("select");
        client.rename_pane(&pane, "smoke pane").await.expect("rename pane");

        let (tx, rx, pump) = stream::open(&client, &pane, 100, 30).await.expect("stream");
        smol::spawn(pump).detach();
        let mut seen = Vec::new();
        let mut sent = false;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        while std::time::Instant::now() < deadline {
            let ev = futures::select! {
                ev = futures::FutureExt::fuse(rx.recv()) => ev.expect("event"),
                _ = futures::FutureExt::fuse(smol::Timer::after(std::time::Duration::from_millis(500))) => {
                    if !sent { tx.send(StreamInput::Bytes(b"echo GPUI_$((40+2))\r".to_vec())).await.unwrap(); sent = true; }
                    continue;
                }
            };
            match ev {
                StreamEvent::Output(b) => {
                    seen.extend_from_slice(&b);
                    if String::from_utf8_lossy(&seen).contains("GPUI_42") { break; }
                }
                other => panic!("stream ended: {other:?}"),
            }
        }
        assert!(String::from_utf8_lossy(&seen).contains("GPUI_42"), "no echo in output");
        println!("stream echo ok ({} bytes)", seen.len());
        tx.send(StreamInput::Resize(120, 40)).await.unwrap();
        let text = client.pane_text(&pane, 50).await.expect("pane text");
        assert!(text.text.contains("GPUI_42"));
        println!("pane text ok");
        client.split(&pane, "right").await.expect("split");
        client.close_tab(&client.snapshot().await.unwrap().groups.iter().flat_map(|g| g.tabs.clone()).find(|t| t.name == "gpui-smoke").unwrap()).await.expect("close tab");
        println!("split + close tab ok");
        match client.devices().await {
            Ok(d) => println!("devices: {:?}", d.iter().map(|d| (&d.name, d.current)).collect::<Vec<_>>()),
            Err(e) if e.status == 501 => println!("devices: none without sign-in"),
            Err(e) => panic!("devices: {e}"),
        }
        let _ = tx.send(StreamInput::Close).await;
        if snap.caps.auth {
            client.logout().await.expect("logout");
            assert!(client.health().await.is_err_and(|e| e.unauthorized()));
        }
        println!("logout ok; ALL OK");
        let _ = std::fs::remove_dir_all(dir);
    });
}
