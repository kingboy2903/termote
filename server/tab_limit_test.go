package main

import (
	"context"
	"errors"
	"net/http"
	"strings"
	"testing"
	"time"
)

// twoTabs is a snapshot of two tabs in two groups
func twoTabs() Snapshot {
	return Snapshot{Groups: []Group{
		{ID: "a", Tabs: []Tab{{ID: "1"}}},
		{ID: "b", Tabs: []Tab{{ID: "2"}}},
	}}
}

// limitedHandler is a server whose saved limit is max
func limitedHandler(t *testing.T, m Mux, max int) http.Handler {
	t.Helper()
	cfg := testConfig(t)
	cfg.MaxTabs = max
	h, err := newServeHandler(cfg, m)
	if err != nil {
		t.Fatalf("newServeHandler: %v", err)
	}
	t.Cleanup(func() { tabLimit.set(0) })
	return h
}

func TestTabLimitRefusesANewTabPastIt(t *testing.T) {
	f := &fakeMux{snap: twoTabs()}
	h := limitedHandler(t, f, 2)
	rec := serve(h, apiRequest("POST", "/api/mux/tabs", `{"groupId":"a","name":"x"}`))
	if rec.Code != http.StatusConflict || decodeBody(t, rec)["code"] != "too_many_tabs" {
		t.Fatalf("at the limit: %d %s", rec.Code, rec.Body)
	}
	for _, c := range f.calls {
		if strings.HasPrefix(c, "new") {
			t.Fatalf("a tab was made: %q", f.calls)
		}
	}
	// A group comes with a tab: refused too
	rec = serve(h, apiRequest(http.MethodPost, "/api/mux/groups", `{"name":"more"}`))
	if rec.Code != http.StatusConflict || decodeBody(t, rec)["code"] != "too_many_tabs" {
		t.Fatalf("group at the limit: %d %s", rec.Code, rec.Body)
	}
}

func TestTabLimitLetsATabUnderIt(t *testing.T) {
	f := &fakeMux{snap: twoTabs()}
	h := limitedHandler(t, f, 3)
	if rec := serve(h, apiRequest("POST", "/api/mux/tabs", `{"groupId":"a","name":"x"}`)); rec.Code != http.StatusOK {
		t.Fatalf("under the limit: %d %s", rec.Code, rec.Body)
	}
	// The snapshot still shows two (a backend's cache lags): the tab just
	// made still counts
	rec := serve(h, apiRequest("POST", "/api/mux/tabs", `{"groupId":"a","name":"y"}`))
	if rec.Code != http.StatusConflict {
		t.Fatalf("the tab just made not counted: %d %s", rec.Code, rec.Body)
	}
}

func TestTabLimitOffMakesAnyTab(t *testing.T) {
	f := &fakeMux{snap: twoTabs()}
	h := limitedHandler(t, f, 0)
	if rec := serve(h, apiRequest("POST", "/api/mux/tabs", `{"groupId":"a","name":"x"}`)); rec.Code != http.StatusOK {
		t.Fatalf("no limit: %d %s", rec.Code, rec.Body)
	}
}

func TestTabCapMake(t *testing.T) {
	now := time.Date(2026, 11, 27, 0, 0, 0, 0, time.UTC)
	c := &tabCap{now: func() time.Time { return now }}
	c.set(3)
	f := &fakeMux{snap: twoTabs()}
	made := 0
	create := func() error { made++; return nil }
	ctx := context.Background()
	if err := c.make(ctx, f, 1, create); err != nil || made != 1 {
		t.Fatalf("first: %v, made %d", err, made)
	}
	if err := c.make(ctx, f, 1, create); !errors.Is(err, errTooManyTabs) || made != 1 {
		t.Fatalf("within the hold: %v, made %d", err, made)
	}
	// Past the hold the snapshot is trusted again
	now = now.Add(tabLimitHold)
	if err := c.make(ctx, f, 1, create); err != nil || made != 2 {
		t.Fatalf("past the hold: %v, made %d", err, made)
	}
	// A failed make counts nothing
	now = now.Add(tabLimitHold)
	boom := errors.New("boom")
	if err := c.make(ctx, f, 1, func() error { return boom }); err != boom {
		t.Fatalf("create error: %v", err)
	}
	if err := c.make(ctx, f, 1, create); err != nil || made != 3 {
		t.Fatalf("after a failed make: %v, made %d", err, made)
	}
	// Tabs that cannot be counted (no backend running) do not stop it
	f.err = errors.New("not running")
	now = now.Add(tabLimitHold)
	if err := c.make(ctx, f, 5, create); err != nil || made != 4 {
		t.Fatalf("count failed: %v, made %d", err, made)
	}
}

func TestEnvMaxTabs(t *testing.T) {
	for v, want := range map[string]int{"": 0, "50": 50, "-1": 0, "x": 0, "10001": 0, "10000": 10000} {
		if got := envMaxTabs(v); got != want {
			t.Errorf("envMaxTabs(%q) = %d, want %d", v, got, want)
		}
	}
}

func TestMaxTabsOption(t *testing.T) {
	tc := newTestCLI(t, "linux")
	o, set, err := tc.parseStartArgs([]string{"--max-tabs", "50"})
	if err != nil || o.maxTabs != 50 || !set["max-tabs"] {
		t.Fatalf("--max-tabs: %+v %v", o, err)
	}
	// Kept from the saved config unless given
	o = startOptions{}
	mergeSaved(&o, map[string]bool{}, &savedConfig{MaxTabs: 40})
	if o.maxTabs != 40 {
		t.Fatalf("saved limit not kept: %d", o.maxTabs)
	}
	o = startOptions{}
	mergeSaved(&o, map[string]bool{"max-tabs": true}, &savedConfig{MaxTabs: 40})
	if o.maxTabs != 0 {
		t.Fatalf("--max-tabs 0 did not override: %d", o.maxTabs)
	}
	for _, bad := range []int{-1, maxTabsLimit + 1} {
		o := startOptions{maxTabs: bad}
		if err := tc.validateStart(&o); err == nil {
			t.Errorf("--max-tabs %d accepted", bad)
		}
	}
}

func TestMaxTabsConfigRoundTrip(t *testing.T) {
	key := strings.Repeat("ab", 32)
	data, err := formatUnixConfig(savedConfig{MaxTabs: 50}, key)
	if err != nil {
		t.Fatal(err)
	}
	out, err := parseUnixConfig(data, func() string { return key })
	if err != nil || out.MaxTabs != 50 || serveConfigFromSaved(*out, 7680).MaxTabs != 50 {
		t.Fatalf("unix: %+v %v", out, err)
	}
	// No limit writes no key, so older configs stay byte for byte
	if b, _ := formatUnixConfig(savedConfig{}, key); strings.Contains(string(b), "MAX_TABS") {
		t.Fatalf("empty limit written:\n%s", b)
	}
	fakeDPAPI(t)
	data, err = formatWindowsConfig(savedConfig{MaxTabs: 50}, time.Now())
	if err != nil {
		t.Fatal(err)
	}
	if out, err := parseWindowsConfig(data); err != nil || out.MaxTabs != 50 {
		t.Fatalf("windows: %+v %v", out, err)
	}
}
