package main

import (
	"encoding/json"
	"os"
	"path/filepath"
	"testing"
	"time"
)

// planFixture is a planLimits over a temp home.
type planFixture struct {
	p    *planLimits
	home string
}

func newPlanFixture(t *testing.T) *planFixture {
	t.Helper()
	home := t.TempDir()
	if err := os.MkdirAll(filepath.Join(home, ".claude"), 0o700); err != nil {
		t.Fatal(err)
	}
	f := &planFixture{home: home}
	f.p = newPlanLimits(t.TempDir(), home, "", "")
	f.p.goos = "linux"
	return f
}

// withStatusline gives f a status line installer that writes no managed
// settings.
func (f *planFixture) withStatusline() *statuslineInstaller {
	f.p.statusline = newStatuslineInstaller(filepath.Join(f.p.stateDir, "pl"), "/opt/termote/bin/termote", "release")
	f.p.statusline.managed = nil
	return f.p.statusline
}

func accountOf(accs []overviewAccount, agent string) (overviewAccount, bool) {
	for _, a := range accs {
		if a.Agent == agent {
			return a, true
		}
	}
	return overviewAccount{}, false
}

// Without a status line report there is no Claude account; Codex keeps its
// transcripts' limits.
func TestPlanLimitsWithoutReportsKeepsTranscripts(t *testing.T) {
	f := newPlanFixture(t)
	f.p.seen("claude", filepath.Join(f.home, "other-claude"))
	if accs := f.p.accountsFor(nil); len(accs) != 0 {
		t.Fatalf("accounts = %+v, want none", accs)
	}
	key := accountKey(filepath.Join(f.home, ".codex"))
	transcript := []overviewAccount{{Key: key, Agent: "codex", Plan: "pro", UpdatedAt: "2026-11-29T00:00:00.000Z",
		Windows: []usageWindow{{UsedPercent: 9, WindowMinutes: 300}}}}
	accs := f.p.accountsFor(transcript)
	if x, _ := accountOf(accs, "codex"); len(accs) != 1 || x.Source != "transcript" || x.Windows[0].UsedPercent != 9 {
		t.Fatalf("codex = %+v", accs)
	}
	if transcript[0].Source != "" {
		t.Fatal("the transcript's accounts were changed in place")
	}
	var nilPlan *planLimits
	if accs := nilPlan.accountsFor(transcript); len(accs) != 1 || accs[0].Source != "transcript" {
		t.Fatalf("without plan limits = %+v", accs)
	}
}

// A report counts only from a dir the wrapper was installed in, and shows
// the account until it is planFreshFor old.
func TestPlanLimitsStatuslineReport(t *testing.T) {
	f := newPlanFixture(t)
	dir := canonicalDir(filepath.Join(f.home, ".claude"))
	if f.p.report(dir, []usageWindow{{UsedPercent: 1, WindowMinutes: 300, Kind: "session"}}) {
		t.Fatal("a report was kept without a status line")
	}
	s := f.withStatusline()
	s.saveManifest(statuslineManifest{Entries: []statuslineEntry{{Dir: dir, StatusLine: json.RawMessage("null")}}})
	if !f.p.report(dir, []usageWindow{{UsedPercent: 21, WindowMinutes: 300, Kind: "session"}}) {
		t.Fatal("report refused")
	}
	if f.p.report(filepath.Join(f.home, "elsewhere"), nil) || f.p.report("relative", nil) {
		t.Fatal("a report of a dir without the wrapper was kept")
	}
	c, ok := accountOf(f.p.accountsFor(nil), "claude")
	if !ok || c.Source != "statusline" || c.State != "ok" || c.Key != claudeAccountKey(dir) || c.Windows[0].UsedPercent != 21 {
		t.Fatalf("account = %+v", c)
	}
	if v := f.p.view(true); v.Statusline.LastAt == "" {
		t.Fatal("no lastAt after a report")
	}
	clock := time.Now().Add(planFreshFor + time.Minute)
	f.p.now = func() time.Time { return clock }
	if accs := f.p.accountsFor(nil); len(accs) != 0 {
		t.Fatalf("a stale report still shows: %+v", accs)
	}
}

func TestPlanLimitsRegistryBounded(t *testing.T) {
	f := newPlanFixture(t)
	f.withStatusline()
	for i := range planRegistryMax + 4 {
		f.p.seen("claude", filepath.Join(f.home, "claude-"+string(rune('a'+i))))
	}
	f.p.seen("claude", filepath.Join(f.home, ".claude")) // the default: not kept
	f.p.seen("claude", "relative/dir")
	if n := len(f.p.registry); n != planRegistryMax {
		t.Fatalf("registry holds %d", n)
	}
	if v := f.p.view(true); len(v.Statusline.PendingDirs) != planRegistryMax {
		t.Fatalf("pending dirs: %d", len(v.Statusline.PendingDirs))
	}
	clock := time.Now().Add(planRegistryKeep + time.Minute)
	f.p.now = func() time.Time { return clock }
	if v := f.p.view(true); len(v.Statusline.PendingDirs) != 0 {
		t.Fatalf("expired dirs still pending: %d", len(v.Statusline.PendingDirs))
	}
}

func TestClaudeAccountKeyIsApartFromCodex(t *testing.T) {
	if claudeAccountKey("/x") == accountKey("/x") {
		t.Fatal("a Claude dir and a CODEX_HOME of the same path share a key")
	}
}

func TestClaudeWindowsOf(t *testing.T) {
	now := time.Date(2026, 11, 29, 8, 0, 0, 0, time.UTC)
	var sl struct {
		RateLimits claudeUsageJSON `json:"rate_limits"`
	}
	b, _ := os.ReadFile("testdata/plan_limits/claude_statusline.json")
	if err := json.Unmarshal(b, &sl); err != nil {
		t.Fatal(err)
	}
	w := claudeWindowsOf(sl.RateLimits, now)
	if len(w) != 3 || w[1].ResetsAt != "" || w[2].Model != "Fable" || w[0].UsedPercent != 21 {
		t.Fatalf("status line = %+v", w)
	}
	// An older status line: five_hour with used_percentage, epoch reset.
	var old claudeUsageJSON
	json.Unmarshal([]byte(`{"five_hour":{"used_percentage":150,"resets_at":1795003200},"seven_day_opus":{"used_percentage":30,"resets_at":"2026-11-30T12:00:00Z"}}`), &old)
	w = claudeWindowsOf(old, now)
	if len(w) != 2 || w[0].UsedPercent != 100 || w[0].ResetsAt == "" || w[1].Model != "Opus" || w[1].ResetsAt != "2026-11-30T12:00:00Z" {
		t.Fatalf("old status line = %+v", w)
	}
}

// A consent file an older Termote kept is removed when the server starts;
// none there is no error.
func TestServeRemovesTheOldConsent(t *testing.T) {
	dir := filepath.Join(t.TempDir(), "plan-limits")
	writeFile(t, filepath.Join(dir, planLegacyConsentFile), `{"enabled":true}`)
	newServePlanLimits(serveConfig{PlanLimitsDir: dir})
	if _, err := os.Stat(filepath.Join(dir, planLegacyConsentFile)); !os.IsNotExist(err) {
		t.Fatalf("consent.json left: %v", err)
	}
	newServePlanLimits(serveConfig{PlanLimitsDir: dir})
}
