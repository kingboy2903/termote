# Copy link

Status: built. Scope: the GPUI desktop app (`crates/client/src/web_link.rs`,
`crates/app/src/workspace/pane_link.rs`). Port of upstream #1513 ("copy a link to the pane on screen in the
desktop app"), which did it for the Wails app and the PWA's More menu.

## What it does

- **Copy link to this pane** (the pane's menu in the rail) and **Copy link to this tab** (a tab's context menu)
  copy a link another device opens: the server's web address joined with the PWA's deep link,
  `<origin>/#/s/<session>/<tab>[/<pane>][?view=chat]` (`formatDeepLink` in `pwa/src/utils/deep-link.ts`). The
  pane is named only where the backend picks panes per device (`caps.clientSideSelect`: Herdr, Zellij,
  herdr-core), as the PWA's address bar does; `?view=chat` when the pane shows Chat.
- Settings → Shortcuts lists **Copy link to this pane** with no key; the user can give it one.
- The address is the one `termote url` and the Wails app's **Copy &lt;address&gt;** pick: Tailscale's, else
  Cloudflare's, else the first LAN address, else this computer's. It is read from the target's own
  `termote status --json --no-probe` (again without `--no-probe` for an older Termote) at each copy, so the
  app never keeps an old one.
- "Link copied" shows for a moment after a copy.

## Web off and other refusals

Upstream hides the item while there is no address. Here the item stays and a copy without one copies nothing
and says why, as the app does not poll the server's status:

- Web access off (`start --web=false`): "web access is off, so no other device can open one", naming
  `termote restart --web`.
- The server not running or not healthy.
- The status not readable: the CLI's text goes to the log only.

## Security

Only the address's origin is used (scheme and host, no user info, path or query; control characters and
whitespace refused, http and https only). The link never carries the password or a sign-in token; the browser
that opens it signs in as any other. See the **Web off** entry of
[`docs/security-invariants/access.md`](../../docs/security-invariants/access.md).

Not ported: upstream's `?machine=` part (the GPUI app has no Machines).
