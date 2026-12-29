package main

import (
	"context"
	"encoding/json"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

// planRoutes serves the plan limits routes of f behind writeGuard.
func planRoutes(t *testing.T, f *planFixture) http.Handler {
	t.Helper()
	a := newAgentAPI(nil)
	a.allowed = parseAllowedHosts("", false)
	a.planLimits = f.p
	mux := http.NewServeMux()
	a.registerPlanLimitsRoutes(mux)
	return writeGuard(a.allowed, mux)
}

func TestPlanLimitsRoutes(t *testing.T) {
	f := newPlanFixture(t)
	f.withStatusline()
	h := planRoutes(t, f)
	pending := filepath.Join(f.home, "pane-claude")
	f.p.seen("claude", pending)

	rec := serve(h, apiRequest(http.MethodGet, "/api/mux/plan-limits", ""))
	if rec.Code != http.StatusOK || rec.Header().Get("Cache-Control") != "no-store" {
		t.Fatalf("GET = %d %v", rec.Code, rec.Header())
	}
	var v planLimitsView
	json.Unmarshal(rec.Body.Bytes(), &v)
	if len(v.Statusline.PendingDirs) != 1 || v.Statusline.PendingDirs[0].Name != pending ||
		v.Statusline.Default == nil || v.Statusline.Default.Name != canonicalDir(filepath.Join(f.home, ".claude")) {
		t.Fatalf("view = %s", rec.Body)
	}
	if strings.Contains(rec.Body.String(), `"consent"`) || strings.Contains(rec.Body.String(), `"places"`) {
		t.Fatalf("GET still has the consent: %s", rec.Body)
	}
	cross := apiRequest(http.MethodGet, "/api/mux/plan-limits", "")
	cross.Header.Set("Sec-Fetch-Site", "cross-site")
	if rec := serve(h, cross); rec.Code != http.StatusForbidden {
		t.Fatalf("cross-site GET = %d", rec.Code)
	}
	const p = "/api/mux/plan-limits/statusline"
	if rec := serve(h, asView(apiRequest(http.MethodPost, p, `{"enabled":true}`))); rec.Code != http.StatusForbidden {
		t.Errorf("view POST = %d", rec.Code)
	}
	cross = apiRequest(http.MethodPost, p, `{"enabled":true}`)
	cross.Header.Set("Sec-Fetch-Site", "cross-site")
	if rec := serve(h, cross); rec.Code != http.StatusForbidden {
		t.Errorf("cross-site POST = %d", rec.Code)
	}
	if rec := serve(h, asSession(apiRequest(http.MethodPost, p, `{"enabled":true,"dirs":["`+strings.Repeat("x", planLimitsBody)+`"]}`))); rec.Code != http.StatusRequestEntityTooLarge {
		t.Errorf("large POST = %d", rec.Code)
	}
	if rec := serve(h, asSession(apiRequest(http.MethodPost, p, `{}`))); rec.Code != http.StatusBadRequest {
		t.Errorf("POST without enabled = %d", rec.Code)
	}
	// The usage API's routes are gone.
	for _, gone := range []string{"/api/mux/plan-limits/consent", "/api/mux/plan-limits/refresh"} {
		if rec := serve(h, asSession(apiRequest(http.MethodPost, gone, `{"enabled":true}`))); rec.Code != http.StatusNotFound {
			t.Errorf("POST %s = %d", gone, rec.Code)
		}
	}
	// A view-only client: no path.
	rec = serve(h, asView(apiRequest(http.MethodGet, "/api/mux/plan-limits", "")))
	if rec.Code != http.StatusOK || strings.Contains(rec.Body.String(), f.home) {
		t.Fatalf("view-only GET = %d %s", rec.Code, rec.Body)
	}
}

func TestPlanLimitsStatuslineRoute(t *testing.T) {
	f := newPlanFixture(t)
	h := planRoutes(t, f)
	rec := serve(h, asSession(apiRequest(http.MethodPost, "/api/mux/plan-limits/statusline", `{"enabled":true}`)))
	if rec.Code != http.StatusConflict || !strings.Contains(rec.Body.String(), "plan_limits_statusline_native_only") {
		t.Fatalf("without a local socket = %d %s", rec.Code, rec.Body)
	}
	f.withStatusline()
	// An alias of the default dir is installed once.
	alias := filepath.Join(f.home, "alias-claude")
	if err := os.Symlink(filepath.Join(f.home, ".claude"), alias); err != nil {
		t.Skip(err)
	}
	f.p.seen("claude", alias)
	key := claudeAccountKey(canonicalDir(alias))
	rec = serve(h, asSession(apiRequest(http.MethodPost, "/api/mux/plan-limits/statusline", `{"enabled":true,"dirs":["`+key+`"]}`)))
	if rec.Code != http.StatusOK {
		t.Fatalf("install = %d %s", rec.Code, rec.Body)
	}
	if dirs := f.p.statusline.installedDirs(); len(dirs) != 1 {
		t.Fatalf("installed in %v", dirs)
	}
	// The report: only over the local socket.
	b, _ := json.Marshal(planReportInput{Dir: filepath.Join(f.home, ".claude"),
		Windows: []usageWindow{{UsedPercent: 12, WindowMinutes: 300, Kind: "session"}}})
	body := string(b)
	if rec := serve(h, apiRequest(http.MethodPost, "/api/mux/plan-limits/report", body)); rec.Code != http.StatusNotFound {
		t.Fatalf("report over TCP = %d", rec.Code)
	}
	if rec := serve(h, onLocalSocket(apiRequest(http.MethodPost, "/api/mux/plan-limits/report", body))); rec.Code != http.StatusNoContent {
		t.Fatalf("report = %d %s", rec.Code, rec.Body)
	}
	bad := `{"dir":"/x","windows":[{"usedPercent":1,"windowMinutes":300,"kind":"bogus"}]}`
	if rec := serve(h, onLocalSocket(apiRequest(http.MethodPost, "/api/mux/plan-limits/report", bad))); rec.Code != http.StatusBadRequest {
		t.Fatalf("bad report = %d", rec.Code)
	}
	if c, ok := accountOf(f.p.accountsFor(nil), "claude"); !ok || c.Source != "statusline" {
		t.Fatalf("account = %+v", c)
	}
	rec = serve(h, asSession(apiRequest(http.MethodPost, "/api/mux/plan-limits/statusline", `{"enabled":false}`)))
	if rec.Code != http.StatusOK || !strings.Contains(rec.Body.String(), `"outcome":"restored"`) {
		t.Fatalf("remove = %d %s", rec.Code, rec.Body)
	}
}

// The overview carries the status line's accounts, also without any pane.
func TestOverviewCarriesPlanLimits(t *testing.T) {
	f := newPlanFixture(t)
	s := f.withStatusline()
	dir := canonicalDir(filepath.Join(f.home, ".claude"))
	if err := s.install(dir); err != nil {
		t.Fatal(err)
	}
	f.p.report(dir, []usageWindow{{UsedPercent: 30, WindowMinutes: 300, Kind: "session"}})
	a := newAgentAPI(nil)
	a.allowed = parseAllowedHosts("", false)
	a.planLimits = f.p
	for _, req := range []*http.Request{apiRequest(http.MethodGet, "/api/mux/overview", ""), asView(apiRequest(http.MethodGet, "/api/mux/overview", ""))} {
		rec := serve(http.HandlerFunc(a.handleOverview), req)
		var res overviewResponse
		json.Unmarshal(rec.Body.Bytes(), &res)
		if len(res.Accounts) != 1 || res.Accounts[0].Source != "statusline" || strings.Contains(rec.Body.String(), f.home) {
			t.Fatalf("accounts = %s", rec.Body)
		}
	}
}

// A pane's Claude config dir gets the wrapper only once a signed-in browser
// names it by its key, from the GET's pendingDirs; a key the server never
// saw a pane run with names nothing.
func TestPlanLimitsStatuslinePaneDirs(t *testing.T) {
	f := newPlanFixture(t)
	h := planRoutes(t, f)
	s := f.withStatusline()
	pane := filepath.Join(f.home, "pane-claude")
	os.MkdirAll(pane, 0o700)
	f.p.seen("claude", pane)
	key := claudeAccountKey(canonicalDir(pane))
	other := claudeAccountKey(filepath.Join(f.home, "never-seen"))
	rec := serve(h, asSession(apiRequest(http.MethodPost, "/api/mux/plan-limits/statusline", `{"enabled":true,"dirs":["`+other+`"]}`)))
	if rec.Code != http.StatusOK || len(s.installedDirs()) != 1 {
		t.Fatalf("= %d %v", rec.Code, s.installedDirs())
	}
	if _, err := os.Stat(filepath.Join(pane, "settings.json")); err == nil {
		t.Fatal("wrote an unconfirmed pane dir's settings.json")
	}
	var v planLimitsView
	json.Unmarshal(serve(h, asSession(apiRequest(http.MethodGet, "/api/mux/plan-limits", ""))).Body.Bytes(), &v)
	if len(v.Statusline.PendingDirs) != 1 || v.Statusline.PendingDirs[0].Key != key {
		t.Fatalf("pending = %+v", v.Statusline.PendingDirs)
	}
	// Turning it on again with the pane's key confirms it.
	rec = serve(h, asSession(apiRequest(http.MethodPost, "/api/mux/plan-limits/statusline", `{"enabled":true,"dirs":["`+key+`"]}`)))
	if rec.Code != http.StatusOK || len(s.installedDirs()) != 2 {
		t.Fatalf("confirm = %d %v %s", rec.Code, s.installedDirs(), rec.Body)
	}
	if _, err := os.Stat(filepath.Join(pane, "settings.json")); err != nil {
		t.Fatalf("the confirmed pane dir: %v", err)
	}
	json.Unmarshal(serve(h, asSession(apiRequest(http.MethodGet, "/api/mux/plan-limits", ""))).Body.Bytes(), &v)
	if len(v.Statusline.PendingDirs) != 0 || len(v.Statusline.Installed) != 2 {
		t.Fatalf("after confirm = %+v", v.Statusline)
	}
	// Its report counts now.
	if !f.p.report(pane, []usageWindow{{UsedPercent: 5, WindowMinutes: 300, Kind: "session"}}) {
		t.Fatal("the confirmed pane dir's report was refused")
	}
}

// asSession makes req a browser's signed in with the password.
func asSession(req *http.Request) *http.Request {
	return req.WithContext(withAuth(req.Context(), authInfo{Kind: authSession, Role: roleFull, SessionID: "s1"}))
}

// The status line is turned on from a full browser signed in here only:
// never the CLI over the local socket (an agent in a pane) or Basic auth,
// nor a server without sign-in. Any full client turns it off; a view-only
// device does neither. Each full client sees the paths, and the GET says
// which of them may only turn it off.
func TestPlanLimitsOnTakesASignedInBrowser(t *testing.T) {
	socket := func(req *http.Request) *http.Request {
		req = onLocalSocket(req)
		return req.WithContext(withAuth(req.Context(), authInfo{Kind: authLocal, Role: roleFull}))
	}
	for _, c := range []struct {
		name   string
		as     func(*http.Request) *http.Request
		on     bool // may turn on
		off    bool // may turn off
		see    bool
		onCode string
	}{
		{"session", asSession, true, true, true, ""},
		{"device", func(r *http.Request) *http.Request {
			return r.WithContext(withAuth(r.Context(), authInfo{Kind: authDevice, Role: roleFull, DeviceID: "d1"}))
		}, true, true, true, ""},
		{"view device", asView, false, false, false, "view_only"},
		{"basic", func(r *http.Request) *http.Request {
			return r.WithContext(withAuth(r.Context(), authInfo{Kind: authBasic, Role: roleFull}))
		}, false, true, true, "plan_limits_browser_only"},
		{"socket", socket, false, true, true, "plan_limits_browser_only"},
		{"none", func(r *http.Request) *http.Request { return r }, false, true, true, "plan_limits_browser_only"},
	} {
		t.Run(c.name, func(t *testing.T) {
			f := newPlanFixture(t)
			s := f.withStatusline()
			h := planRoutes(t, f)
			const p = "/api/mux/plan-limits/statusline"
			rec := serve(h, c.as(apiRequest(http.MethodGet, "/api/mux/plan-limits", "")))
			var v planLimitsView
			json.Unmarshal(rec.Body.Bytes(), &v)
			if rec.Code != http.StatusOK || v.Full != c.on || v.BrowserOnly != (c.off && !c.on) || (v.Statusline.Default.Name != "") != c.see {
				t.Fatalf("GET = %d full %v browserOnly %v %s", rec.Code, v.Full, v.BrowserOnly, rec.Body)
			}
			settings := filepath.Join(f.home, ".claude", "settings.json")
			_, statErr := os.Stat(settings)
			hadSettings := statErr == nil
			// On.
			rec = serve(h, c.as(apiRequest(http.MethodPost, p, `{"enabled":true}`)))
			if c.on != (rec.Code == http.StatusOK) || (!c.on && (rec.Code != http.StatusForbidden || !strings.Contains(rec.Body.String(), c.onCode))) {
				t.Errorf("POST on = %d %s", rec.Code, rec.Body)
			}
			if !c.on {
				if len(s.installedDirs()) != 0 {
					t.Fatalf("turned on: %v", s.installedDirs())
				}
				if _, err := os.Stat(settings); (err == nil) != hadSettings {
					t.Fatal("wrote settings.json")
				}
				// What a browser turned on, to turn off below.
				if err := s.install(f.p.claudeDefaultDir()); err != nil {
					t.Fatal(err)
				}
			}
			// Off.
			rec = serve(h, c.as(apiRequest(http.MethodPost, p, `{"enabled":false}`)))
			if c.off != (rec.Code == http.StatusOK) || (!c.off && !strings.Contains(rec.Body.String(), "view_only")) {
				t.Errorf("POST off = %d %s", rec.Code, rec.Body)
			}
			if on := len(s.installedDirs()) != 0; on == c.off {
				t.Fatalf("after off: %v", s.installedDirs())
			}
		})
	}
}

// asBridge makes req another Termote's, of role r and origin there.
func asBridge(req *http.Request, r role, origin string) *http.Request {
	req = req.WithContext(context.WithValue(req.Context(), bridgeKey{}, true))
	return req.WithContext(withAuth(req.Context(), authInfo{Kind: authMachine, Role: r, OriginAuth: origin}))
}

// Turning the status line off names the config dirs only to a client the GET
// shows them to: another Termote's CLI over the bridge gets the keys and
// outcomes without the paths, a browser signed in here gets them too.
func TestPlanLimitsStatuslineOffHidesPaths(t *testing.T) {
	for _, c := range []struct {
		name string
		as   func(*http.Request) *http.Request
		see  bool
	}{
		{"bridge socket", func(r *http.Request) *http.Request { return asBridge(r, roleFull, "socket") }, false},
		{"session", asSession, true},
	} {
		t.Run(c.name, func(t *testing.T) {
			f := newPlanFixture(t)
			f.withStatusline()
			h := planRoutes(t, f)
			dir := f.p.claudeDefaultDir()
			if err := f.p.statusline.install(dir); err != nil {
				t.Fatal(err)
			}
			rec := serve(h, c.as(apiRequest(http.MethodPost, "/api/mux/plan-limits/statusline", `{"enabled":false}`)))
			var res struct {
				Results []planStatuslineResult `json:"results"`
			}
			json.Unmarshal(rec.Body.Bytes(), &res)
			if rec.Code != http.StatusOK || len(res.Results) != 1 || res.Results[0].Outcome == "" {
				t.Fatalf("off = %d %s", rec.Code, rec.Body)
			}
			if seen := strings.Contains(rec.Body.String(), `"name"`); seen != c.see || (c.see && res.Results[0].Name != dir) {
				t.Fatalf("name shown %v, want %v: %s", seen, c.see, rec.Body)
			}
		})
	}
}

// Through another Termote the GET and turning the status line off are a
// full client's; turning it on takes a browser signed in there, never its
// CLI, Basic auth or a server without sign-in there, nor its view role.
func TestPlanLimitsOverTheBridge(t *testing.T) {
	f := newPlanFixture(t)
	f.withStatusline()
	f.p.seen("claude", filepath.Join(f.home, "pane-claude"))
	h := planRoutes(t, f)
	const p = "/api/mux/plan-limits/statusline"
	for _, c := range []struct {
		r      role
		origin string
		full   bool
	}{{roleFull, "password", true}, {roleFull, "device", true}, {roleView, "password", false},
		{roleFull, "none", false}, {roleFull, "basic", false}, {roleFull, "socket", false}, {roleFull, "", false}} {
		rec := serve(h, asBridge(apiRequest(http.MethodGet, "/api/mux/plan-limits", ""), c.r, c.origin))
		var v planLimitsView
		json.Unmarshal(rec.Body.Bytes(), &v)
		if rec.Code != http.StatusOK || v.Full != c.full || v.BrowserOnly != (!c.full && c.r == roleFull) ||
			len(v.Statusline.PendingDirs) != 1 || (v.Statusline.PendingDirs[0].Name != "") != c.full {
			t.Errorf("GET as %s:%s = %d full %v %s", c.r, c.origin, rec.Code, v.Full, rec.Body)
		}
		rec = serve(h, asBridge(apiRequest(http.MethodPost, p, `{"enabled":false}`), c.r, c.origin))
		switch {
		case c.r == roleView:
			if rec.Code != http.StatusForbidden || !strings.Contains(rec.Body.String(), "view_only") {
				t.Errorf("view POST = %d %s", rec.Code, rec.Body)
			}
		default:
			// Off is any full client's.
			if rec.Code == http.StatusForbidden {
				t.Errorf("POST off as %s:%s = %d %s", c.r, c.origin, rec.Code, rec.Body)
			}
			on := serve(h, asBridge(apiRequest(http.MethodPost, p, `{"enabled":true}`), c.r, c.origin))
			if refused := on.Code == http.StatusForbidden && strings.Contains(on.Body.String(), "plan_limits_browser_only"); refused == c.full {
				t.Errorf("POST on as %s:%s = %d %s", c.r, c.origin, on.Code, on.Body)
			}
		}
	}
	// The status line a browser there turns on is audited as the bridge's.
	logs := captureLogs(t)
	rec := serve(h, asBridge(apiRequest(http.MethodPost, p, `{"enabled":true}`), roleFull, "device"))
	if rec.Code != http.StatusOK {
		t.Fatalf("on from a device there = %d %s", rec.Code, rec.Body)
	}
	if !strings.Contains(logs.String(), "plan_limits_statusline") || !strings.Contains(logs.String(), `via="machine:device"`) {
		t.Errorf("audit: %s", logs.String())
	}
	// The report stays the local socket's.
	rec = serve(h, asBridge(apiRequest(http.MethodPost, "/api/mux/plan-limits/report", `{"dir":"/x","windows":[]}`), roleFull, "password"))
	if rec.Code != http.StatusNotFound {
		t.Errorf("report over the bridge = %d %s", rec.Code, rec.Body)
	}
}

// The status line is offered to every install whose executable stays where
// settings.json names it, a checkout's included.
func TestPlanLimitsStatuslineInstallKinds(t *testing.T) {
	f := newPlanFixture(t)
	f.p.statusline = newStatuslineInstaller(filepath.Join(f.p.stateDir, "pl"), "/x/termote", "release")
	for kind, want := range map[string]string{"release": "", "homebrew": "", "checkout": "", "unknown": "unstable_install", "container": "unstable_install"} {
		f.p.statusline.kind = kind
		v := f.p.view(true)
		if v.Statusline.Reason != want || v.Statusline.Available != (want == "") {
			t.Errorf("%s: reason %q available %v", kind, v.Statusline.Reason, v.Statusline.Available)
		}
	}
}
