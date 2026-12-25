package main

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

func pendingText(w pendingWork) string {
	s := fmt.Sprintf("%v %s", w.Pending, w.Reason)
	if w.Until != nil {
		s += " " + w.Until.Format(time.RFC3339)
	}
	return s
}

// wantPending fails unless a finds want at now: "false " or "true wakeup",
// with the time it lasts when it has one.
func wantPending(t *testing.T, a *agentAPI, now time.Time, want string) {
	t.Helper()
	snap, err := a.finishSnapshot(t.Context())
	if err != nil {
		t.Fatal(err)
	}
	if got := pendingText(a.pendingWork(snap, now)); got != want {
		t.Errorf("pending %q, want %q", got, want)
	}
}

func TestPendingFound(t *testing.T) {
	now := time.Date(2026, 12, 13, 1, 0, 0, 0, time.UTC)
	at := func(min int) time.Time { return now.Add(time.Duration(min) * time.Minute) }
	for name, c := range map[string]struct {
		add  func(p *pendingFound)
		want string
	}{
		"nothing":            {func(*pendingFound) {}, "false "},
		"over":               {func(p *pendingFound) { p.addUntil(pendingWakeup, now) }, "false "},
		"the later of two":   {func(p *pendingFound) { p.addUntil(pendingWakeup, at(20)); p.addUntil(pendingWakeup, at(5)) }, "true wakeup 2026-12-13T01:20:00Z"},
		"the first open one": {func(p *pendingFound) { p.add(pendingBackground); p.add("other") }, "true background"},
		"open, and a time":   {func(p *pendingFound) { p.addUntil(pendingWakeup, at(20)); p.add(pendingBackground) }, "true background 2026-12-13T01:20:00Z"},
	} {
		p := &pendingFound{now: now}
		c.add(p)
		if got := pendingText(p.work()); got != c.want {
			t.Errorf("%s: %q, want %q", name, got, c.want)
		}
	}
}

func TestPendingWorkSessions(t *testing.T) {
	background := scheduledRow("2026-12-13T01:00:01Z", `{"backgroundTaskId":"bsh1"}`)
	at := wakeupMade.Add(time.Minute)
	for name, c := range map[string]struct {
		rows string
		op   func(jt *jobsTest)
		now  time.Time
		want string
	}{
		"at rest":              {"", nil, at, "false "},
		"a wakeup":             {wakeupRow(t, "set"), nil, at, "true wakeup 2026-12-13T01:46:00Z"},
		"it is late":           {wakeupRow(t, "set"), nil, wakeupAt.Add(wakeupGrace - time.Second), "true wakeup 2026-12-13T01:46:00Z"},
		"it never came":        {wakeupRow(t, "set"), nil, wakeupAt.Add(wakeupGrace), "false "},
		"a background command": {background, nil, at, "true background"},
		"both":                 {wakeupRow(t, "set") + background, nil, at, "true background 2026-12-13T01:46:00Z"},
		"waits on a dialog":    {wakeupRow(t, "set") + background, func(jt *jobsTest) { setPaneStatus(jt.f, "blocked") }, at, "false "},
		"the session ended": {wakeupRow(t, "set") + background, func(jt *jobsTest) {
			jt.f.mu.Lock()
			defer jt.f.mu.Unlock()
			jt.f.found = false
		}, at, "false "},
		"another agent": {wakeupRow(t, "set") + background, func(jt *jobsTest) {
			jt.f.mu.Lock()
			defer jt.f.mu.Unlock()
			jt.f.session.Agent = "codex"
		}, at, "false "},
		"a pane without an agent": {wakeupRow(t, "set"), func(jt *jobsTest) {
			jt.f.mu.Lock()
			defer jt.f.mu.Unlock()
			jt.f.snap.Groups[0].Tabs[0].Panes[0].Agent = nil
		}, at, "false "},
		"its folder cannot be read": {wakeupRow(t, "set"), func(jt *jobsTest) {
			jt.f.mu.Lock()
			defer jt.f.mu.Unlock()
			jt.f.session.ClaudeDir = filepath.Join(jt.dir, "none")
		}, at, "false "},
	} {
		t.Run(name, func(t *testing.T) {
			jt := newJobsTest(t)
			if err := os.WriteFile(jt.path, []byte(jobsTranscript+c.rows), 0o600); err != nil {
				t.Fatal(err)
			}
			if c.op != nil {
				c.op(jt)
			}
			wantPending(t, jt.agent, c.now, c.want)
		})
	}
}

func TestPendingWorkRoute(t *testing.T) {
	jt := newJobsTest(t)
	background := scheduledRow("2026-12-13T01:00:01Z", `{"backgroundTaskId":"bsh1"}`)
	if err := os.WriteFile(jt.path, []byte(jobsTranscript+background), 0o600); err != nil {
		t.Fatal(err)
	}
	for _, as := range []string{"socket", "full"} {
		if code, out := jt.do(as, http.MethodGet, pendingWorkRoute, nil); code != http.StatusOK || out["pending"] != true || out["reason"] != pendingBackground || len(out) != 2 {
			t.Errorf("%s = %d %v", as, code, out)
		}
	}
	if code, out := jt.do("view", http.MethodGet, pendingWorkRoute, nil); code != http.StatusForbidden || out["code"] != "view_only" {
		t.Errorf("view = %d %v", code, out)
	}
	if code, _ := jt.do("full", http.MethodPost, pendingWorkRoute, map[string]any{}); code != http.StatusMethodNotAllowed {
		t.Errorf("POST = %d", code)
	}
	cross := httptest.NewRequest(http.MethodGet, pendingWorkRoute, nil)
	cross.Header.Set("Sec-Fetch-Site", "cross-site")
	if rec := serve(jt.mux, cross); rec.Code != http.StatusForbidden {
		t.Errorf("another site = %d", rec.Code)
	}
	rec := serve(jt.mux, httptest.NewRequest(http.MethodGet, pendingWorkRoute, nil))
	if rec.Header().Get("Cache-Control") != "no-store" {
		t.Errorf("Cache-Control %q", rec.Header().Get("Cache-Control"))
	}
	// Three fields at most, none of them a name.
	var fields map[string]json.RawMessage
	if err := json.Unmarshal(rec.Body.Bytes(), &fields); err != nil {
		t.Fatal(err)
	}
	for k := range fields {
		if k != "pending" && k != "reason" && k != "until" {
			t.Errorf("field %q", k)
		}
	}
	for _, name := range []string{"w1", "src", "bsh1", testSessionID} {
		if strings.Contains(rec.Body.String(), name) {
			t.Errorf("the answer names %q: %s", name, rec.Body)
		}
	}
}

// brokenMux cannot read its panes.
type brokenMux struct{ *fakeWriter }

func (brokenMux) Snapshot(context.Context) (Snapshot, error) {
	return Snapshot{}, errors.New("secret detail")
}

func TestPendingWorkUnreadable(t *testing.T) {
	jt := newJobsTest(t)
	jt.agent.m = brokenMux{jt.f}
	code, out := jt.do("full", http.MethodGet, pendingWorkRoute, nil)
	if code != http.StatusInternalServerError || strings.Contains(fmt.Sprint(out), "secret") {
		t.Errorf("= %d %v", code, out)
	}
}

// The bridge refuses the route, and a machine's is never asked for one.
func TestPendingWorkOnThisMachineOnly(t *testing.T) {
	if machineRouteRe.MatchString(strings.TrimPrefix(pendingWorkRoute, "/api/mux/")) {
		t.Error("forwarded to a machine")
	}
	for _, origin := range []string{"password", "socket"} {
		if !machineForbidden(pendingWorkRoute, authInfo{Kind: authMachine, Role: roleFull, OriginAuth: origin}) {
			t.Errorf("answered over the bridge for %s", origin)
		}
	}
}
