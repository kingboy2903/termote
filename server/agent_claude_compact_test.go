package main

import (
	"path/filepath"
	"testing"
)

func TestParseClaudeCompactEnv(t *testing.T) {
	for in, want := range map[string]int64{
		"400k":    400_000,
		" 400K ":  400_000,
		"1m":      1_000_000,
		"1.5m":    1_500_000,
		"250000":  250_000,
		"50000":   claudeCompactMin, // below the minimum reads as it
		"0":       0,
		"-5":      0,
		"abc":     0,
		"k":       0,
		"":        0,
		"1e12":    0,
		"300000x": 0,
	} {
		if got := parseClaudeCompactEnv(in); got != want {
			t.Errorf("parseClaudeCompactEnv(%q) = %d, want %d", in, got, want)
		}
	}
}

func TestClaudeModelKey(t *testing.T) {
	for in, want := range map[string]string{
		"claude-opus-5-5":                       "claude-opus-5-5",
		"claude-opus-5-5[1m]":                   "claude-opus-5-5",
		"Claude-Sonnet-4-5-20250929":            "claude-sonnet-4-5",
		"us.anthropic.claude-opus-4-1-20250805": "claude-opus-4-1",
		"claude-fable-5":                        "claude-fable-5",
		"opus":                                  "opus",
	} {
		if got := claudeModelKey(in); got != want {
			t.Errorf("claudeModelKey(%q) = %q, want %q", in, got, want)
		}
	}
}

func mustLayer(t *testing.T, js string) claudeSettingsLayer {
	t.Helper()
	l, ok := parseClaudeSettingsLayer([]byte(js))
	if !ok {
		t.Fatalf("parse %s", js)
	}
	return l
}

func TestClaudeCompactConfigured(t *testing.T) {
	// What /autocompact saves: the window of one model, in user settings.
	user := mustLayer(t, `{"modelSettings":{"claude-opus-5-5":{"autoCompactWindow":400000},"claude-sonnet-5-5":{"autoCompactWindow":"auto"}}}`)
	cases := []struct {
		name    string
		layers  []claudeSettingsLayer
		procEnv string
		model   string
		want    int64
	}{
		{"per model", []claudeSettingsLayer{user}, "", "claude-opus-5-5", 400_000},
		{"another spelling of the model", []claudeSettingsLayer{user}, "", "claude-opus-5-5[1m]", 400_000},
		{"auto for that model", []claudeSettingsLayer{user}, "", "claude-sonnet-5-5", 0},
		{"no setting for the model", []claudeSettingsLayer{user}, "", "claude-haiku-5-5", 0},
		{"a top-level key replaces the per-model values below it",
			[]claudeSettingsLayer{user, mustLayer(t, `{"autoCompactWindow":300000}`)}, "", "claude-opus-5-5", 300_000},
		{"a per-model value above a top-level one wins",
			[]claudeSettingsLayer{mustLayer(t, `{"autoCompactWindow":300000}`), user}, "", "claude-opus-5-5", 400_000},
		{"top-level auto above per-model values",
			[]claudeSettingsLayer{user, mustLayer(t, `{"autoCompactWindow":"auto"}`)}, "", "claude-opus-5-5", 0},
		{"a value below the minimum is no value",
			[]claudeSettingsLayer{user, mustLayer(t, `{"autoCompactWindow":5000}`)}, "", "claude-opus-5-5", 400_000},
		{"the process's environment over the settings", []claudeSettingsLayer{user}, "500k", "claude-opus-5-5", 500_000},
		{"the settings' env over the process's",
			[]claudeSettingsLayer{user, mustLayer(t, `{"env":{"CLAUDE_CODE_AUTO_COMPACT_WINDOW":"600k"}}`)}, "500k", "claude-opus-5-5", 600_000},
		{"an unusable variable is unset", []claudeSettingsLayer{user}, "lots", "claude-opus-5-5", 400_000},
		{"nothing", nil, "", "claude-opus-5-5", 0},
	}
	for _, c := range cases {
		if got := claudeCompactConfigured(c.layers, c.procEnv, c.model); got != c.want {
			t.Errorf("%s: got %d, want %d", c.name, got, c.want)
		}
	}
}

func TestClaudeCompactWindow(t *testing.T) {
	for _, tt := range []struct{ model, configured, want int64 }{
		{1_000_000, 0, 0},
		{1_000_000, 400_000, 400_000},
		{200_000, 400_000, 200_000},
	} {
		if got := claudeCompactWindow(tt.model, tt.configured); got != tt.want {
			t.Errorf("claudeCompactWindow(%d, %d) = %d, want %d", tt.model, tt.configured, got, tt.want)
		}
	}
}

func TestApplyClaudeCompact(t *testing.T) {
	home := t.TempDir()
	claudeDir := filepath.Join(home, ".claude")
	project := filepath.Join(home, "project")
	writeFile(t, filepath.Join(claudeDir, "settings.json"),
		`{"statusLine":{"type":"command","command":"x"},"modelSettings":{"claude-opus-5-5":{"autoCompactWindow":400000}}}`)
	id := "11111111-2222-3333-4444-555555555555"
	s := AgentSession{Agent: "claude", ID: id, ClaudeDir: claudeDir}
	newUsage := func() *overviewUsage {
		window, pct, exact := contextShare("claude", 290_000, "claude-opus-5-5", 0, 0)
		return &overviewUsage{ContextTokens: 290_000, Model: "claude-opus-5-5", ContextWindow: window, ContextPercent: &pct, Exact: exact}
	}

	u := newUsage()
	applyClaudeCompact(s, u, project)
	if u.ContextWindow != 400_000 || *u.ContextPercent != 72.5 || !u.Exact {
		t.Fatalf("user settings: %+v %v", u, *u.ContextPercent)
	}
	// Project local settings turn it back to auto for this project.
	writeFile(t, filepath.Join(project, ".claude", "settings.local.json"), `{"autoCompactWindow":"auto"}`)
	u = newUsage()
	applyClaudeCompact(s, u, project)
	if u.ContextWindow != 1_000_000 || *u.ContextPercent != 29 {
		t.Fatalf("auto: %+v", u)
	}
	// Another agent is left alone.
	u = newUsage()
	applyClaudeCompact(AgentSession{Agent: "codex", ID: id}, u, project)
	if u.ContextWindow != 1_000_000 {
		t.Fatalf("codex: %+v", u)
	}
}
