package main

import (
	"strings"
	"testing"
)

func screenRows(s string) []screenLine {
	var out []screenLine
	for _, row := range strings.Split(s, "\n") {
		out = append(out, screenLine{text: row})
	}
	return out
}

func TestClaudeWriting(t *testing.T) {
	cases := map[string]struct{ screen, want string }{
		"a reply being written": {
			"❯ Fix the test\n\n● I'll read the failing test first, then the\n  helper it calls.\n\n  Two things stand out:\n  - the mock\n\n✻ Pondering… (5s · ↓ 120 tokens)\n",
			"I'll read the failing test first, then the\nhelper it calls.\n\nTwo things stand out:\n- the mock",
		},
		"the older marker": {
			"⏺ Looking at it now\n\n· Working… (2s)",
			"Looking at it now",
		},
		"with the effort row and a todo under the line": {
			"● Almost done\n\n✶ Brewing… (9s · thinking)\n  ⎿  ☐ Write the docs\n                                   ◐ medium",
			"Almost done",
		},
		"a tool call":            {"● Bash(go test ./...)\n  ⎿  Running…\n\n✻ Working… (3s)", ""},
		"a tool call, no result": {"● Read(server/main.go)\n\n✻ Working… (3s)", ""},
		"folded calls":           {"● Read 2 files (ctrl+o to expand)\n\n✻ Working… (3s)", ""},
		"a described command":    {"● Waiting 30 seconds · 5s\n  ⎿  $ sleep 30 (5s)\n\n· Architecting… (9s)", ""},
		"the reader's message":   {"● Done before\n\n❯ Now do this\n\n✻ Working… (1s)", ""},
		"no working line":        {"● The answer\n\n✻ Sautéed for 4s · done 4:34 AM", ""},
		"nothing":                {"", ""},
		"control characters":     {"● a\x07b\x1b\n  c\n\n✻ Working… (1s)", "ab\nc"},
	}
	for name, tc := range cases {
		if got := claudeWriting(screenRows(tc.screen)); got != tc.want {
			t.Errorf("%s: got %q, want %q", name, got, tc.want)
		}
	}
}

func TestClaudeWritingKeepsTheEnd(t *testing.T) {
	long := "● " + strings.Repeat("é", claudeWritingMaxBytes) + "\n  the end\n\n✻ Working… (1s)"
	got := claudeWriting(screenRows(long))
	if !strings.HasPrefix(got, "…") || !strings.HasSuffix(got, "the end") || len(got) > claudeWritingMaxBytes+len("…") {
		t.Errorf("clipped: %d bytes, %q…", len(got), got[:12])
	}
}
