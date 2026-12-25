package main

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
)

// Rows as Claude Code 2.1.352 writes them for a slash command, with neutral
// ids, paths and values.
const (
	cmdRowNameModel   = `{"parentUuid":null,"isSidechain":false,"type":"system","subtype":"local_command","content":"<command-name>/model</command-name>\n            <command-message>model</command-message>\n            <command-args></command-args>","level":"info","timestamp":"2026-01-02T03:04:05.000Z","uuid":"c0000000-0000-4000-8000-000000000001","isMeta":false,"cwd":"/work/demo","sessionId":"s0000000-0000-4000-8000-000000000000","version":"2.1.352"}`
	cmdRowOutModel    = `{"parentUuid":"c0000000-0000-4000-8000-000000000001","isSidechain":false,"type":"system","subtype":"local_command","content":"<local-command-stdout>Kept model as ` + "`Haiku`" + `</local-command-stdout>","level":"info","timestamp":"2026-01-02T03:04:05.001Z","uuid":"c0000000-0000-4000-8000-000000000002","isMeta":false,"commandRun":{"command":"model","args":""},"version":"2.1.352"}`
	cmdRowNameContext = `{"parentUuid":"c0000000-0000-4000-8000-000000000002","isSidechain":false,"type":"system","subtype":"local_command","content":"<command-name>/context</command-name>\n            <command-message>context</command-message>\n            <command-args></command-args>","level":"info","timestamp":"2026-01-02T03:05:00.000Z","uuid":"c0000000-0000-4000-8000-000000000003","isMeta":false}`
	cmdRowOutContext  = `{"parentUuid":"c0000000-0000-4000-8000-000000000003","isSidechain":false,"type":"system","subtype":"local_command","content":"<local-command-stdout> \u001b[1mContext usage\u001b[22m\n\u001b[38;5;244m⛁ \u001b[38;5;248m⛶ ⛶ \u001b[39m  \u001b[38;5;248m12.3k/200k tokens (6%)\u001b[39m\r\n\u0007tail</local-command-stdout>","level":"info","timestamp":"2026-01-02T03:05:00.004Z","uuid":"c0000000-0000-4000-8000-000000000004","isMeta":false,"commandRun":{"command":"context","args":""},"isDisplayOnly":true}`
	// The model's copy of /context: an isMeta user row, never shown
	cmdRowMetaContext = `{"parentUuid":"c0000000-0000-4000-8000-000000000004","isSidechain":false,"type":"user","message":{"role":"user","content":"## Context Usage\n\n**Tokens:** 12.3k / 200k"},"isMeta":true,"uuid":"c0000000-0000-4000-8000-000000000005","timestamp":"2026-01-02T03:05:00.000Z"}`
	// /agents: its command row still a user row, its output a system row
	cmdRowCaveat    = `{"parentUuid":"c0000000-0000-4000-8000-000000000005","isSidechain":false,"type":"user","message":{"role":"user","content":"<local-command-caveat>The command below was run directly in Claude Code.</local-command-caveat>"},"isMeta":true,"uuid":"c0000000-0000-4000-8000-000000000006","timestamp":"2026-01-02T03:06:00.000Z"}`
	cmdRowNameAgent = `{"parentUuid":"c0000000-0000-4000-8000-000000000006","isSidechain":false,"type":"user","message":{"role":"user","content":"<command-name>/agents</command-name>\n            <command-message>agents</command-message>\n            <command-args></command-args>"},"uuid":"c0000000-0000-4000-8000-000000000007","timestamp":"2026-01-02T03:06:00.000Z"}`
	cmdRowOutAgents = `{"parentUuid":"c0000000-0000-4000-8000-000000000007","isSidechain":false,"type":"system","subtype":"local_command","content":"<local-command-stdout>Edit the files directly:\n  • .claude/agents/</local-command-stdout>","level":"info","timestamp":"2026-01-02T03:06:00.001Z","uuid":"c0000000-0000-4000-8000-000000000008","isMeta":false,"commandRun":{"command":"agents","args":""}}`
	// /effort: both rows user rows, as every command was before 2.1.35x
	cmdRowNameEffort = `{"parentUuid":"c0000000-0000-4000-8000-000000000008","isSidechain":false,"type":"user","message":{"role":"user","content":"<command-name>/effort</command-name>\n            <command-message>effort</command-message>\n            <command-args>low</command-args>"},"uuid":"c0000000-0000-4000-8000-000000000009","timestamp":"2026-01-02T03:07:00.000Z"}`
	cmdRowOutEffort  = `{"parentUuid":"c0000000-0000-4000-8000-000000000009","isSidechain":false,"type":"user","message":{"role":"user","content":"<local-command-stdout>Set effort level to low</local-command-stdout>"},"uuid":"c0000000-0000-4000-8000-000000000010","timestamp":"2026-01-02T03:07:00.001Z"}`
	// /clear prints nothing: no entry
	cmdRowOutClear = `{"parentUuid":"c0000000-0000-4000-8000-000000000010","isSidechain":false,"type":"system","subtype":"local_command","content":"<local-command-stdout></local-command-stdout>","level":"info","timestamp":"2026-01-02T03:08:00.000Z","uuid":"c0000000-0000-4000-8000-000000000011","isMeta":false,"commandRun":{"command":"clear","args":""}}`
	// Other system rows are bookkeeping
	cmdRowUnknown = `{"parentUuid":"c0000000-0000-4000-8000-000000000011","isSidechain":false,"type":"system","subtype":"informational","content":"Unknown command: /nope","isMeta":false,"timestamp":"2026-01-02T03:09:00.000Z","uuid":"c0000000-0000-4000-8000-000000000012","level":"warning"}`
	cmdRowTurn    = `{"parentUuid":"c0000000-0000-4000-8000-000000000012","isSidechain":false,"type":"system","subtype":"turn_duration","durationMs":1000,"timestamp":"2026-01-02T03:09:01.000Z","uuid":"c0000000-0000-4000-8000-000000000013","isMeta":false}`
)

func parseClaudeFixture(t *testing.T, rows ...string) []TranscriptEntry {
	t.Helper()
	in := strings.Join(rows, "\n") + "\n"
	entries, off := claudeJournal{}.Parse(strings.NewReader(in), 0)
	if off != int64(len(in)) {
		t.Fatalf("read to %d of %d", off, len(in))
	}
	return entries
}

func TestClaudeCommandOutputRows(t *testing.T) {
	entries := parseClaudeFixture(t, cmdRowNameModel, cmdRowOutModel, cmdRowNameContext, cmdRowOutContext, cmdRowMetaContext,
		cmdRowCaveat, cmdRowNameAgent, cmdRowOutAgents, cmdRowNameEffort, cmdRowOutEffort, cmdRowOutClear, cmdRowUnknown, cmdRowTurn)
	type want struct {
		id, role, text string
		cmd            *TranscriptCommand
	}
	wants := []want{
		{"c0000000-0000-4000-8000-000000000002", "note", "/model\nKept model as `Haiku`",
			&TranscriptCommand{Name: "/model", Output: "Kept model as `Haiku`"}},
		{"c0000000-0000-4000-8000-000000000004", "note", "/context\nContext usage\n⛁ ⛶ ⛶   12.3k/200k tokens (6%)\ntail",
			&TranscriptCommand{Name: "/context", Output: "Context usage\n⛁ ⛶ ⛶   12.3k/200k tokens (6%)\ntail"}},
		// The user row shows the command: the note holds the output alone
		{"c0000000-0000-4000-8000-000000000007", "user", "/agents", nil},
		{"c0000000-0000-4000-8000-000000000008", "note", "Edit the files directly:\n  • .claude/agents/",
			&TranscriptCommand{Name: "/agents", Output: "Edit the files directly:\n  • .claude/agents/"}},
		{"c0000000-0000-4000-8000-000000000009", "user", "/effort low", nil},
		{"c0000000-0000-4000-8000-000000000010", "note", "Set effort level to low",
			&TranscriptCommand{Name: "/effort", Args: "low", Output: "Set effort level to low"}},
	}
	if len(entries) != len(wants) {
		b, _ := json.Marshal(entries)
		t.Fatalf("%d entries, want %d: %s", len(entries), len(wants), b)
	}
	for i, w := range wants {
		e := entries[i]
		if e.ID != w.id || e.Role != w.role || len(e.Parts) != 1 || e.Parts[0].Text != w.text {
			t.Errorf("entry %d = %s %s %+v, want %s %s %q", i, e.ID, e.Role, e.Parts, w.id, w.role, w.text)
		}
		switch {
		case w.cmd == nil && e.Command != nil:
			t.Errorf("entry %d: command %+v, want none", i, e.Command)
		case w.cmd != nil && (e.Command == nil || *e.Command != *w.cmd):
			t.Errorf("entry %d: command %+v, want %+v", i, e.Command, w.cmd)
		}
		if e.TS == "" {
			t.Errorf("entry %d has no time", i)
		}
	}
	// The JSON a client reads
	b, _ := json.Marshal(entries[0])
	if got := string(b); !strings.Contains(got, `"command":{"name":"/model","output":"Kept model as `+"`Haiku`"+`"}`) {
		t.Errorf("json = %s", got)
	}
	if b, _ := json.Marshal(entries[2]); strings.Contains(string(b), `"command"`) {
		t.Errorf("a user entry carries a command: %s", b)
	}
}

// Rows that are not a command's output, or that hold one in a shape not
// trusted, give no entry or no name.
func TestClaudeCommandOutputNegatives(t *testing.T) {
	out := func(extra, content string) string {
		return `{"type":"system","subtype":"local_command","uuid":"d0000000-0000-4000-8000-000000000001","timestamp":"2026-01-02T03:04:05.000Z",` + extra + `"content":` + content + `}`
	}
	for name, row := range map[string]string{
		"meta":            out(`"isMeta":true,"commandRun":{"command":"model"},`, `"<local-command-stdout>x</local-command-stdout>"`),
		"sidechain":       out(`"isSidechain":true,"commandRun":{"command":"model"},`, `"<local-command-stdout>x</local-command-stdout>"`),
		"name row":        cmdRowNameModel,
		"plain text":      out(`"commandRun":{"command":"model"},`, `"Kept model"`),
		"tag in prose":    out(`"commandRun":{"command":"model"},`, `"see <local-command-stdout>x</local-command-stdout>"`),
		"blank output":    out(`"commandRun":{"command":"model"},`, `"<local-command-stdout> \n\u001b[1m\u001b[22m </local-command-stdout>"`),
		"content blocks":  out(`"commandRun":{"command":"model"},`, `[{"type":"text","text":"<local-command-stdout>x</local-command-stdout>"}]`),
		"other subtype":   strings.Replace(out(``, `"<local-command-stdout>x</local-command-stdout>"`), "local_command", "informational", 1),
		"no uuid":         strings.Replace(out(``, `"<local-command-stdout>x</local-command-stdout>"`), `"uuid":"d0000000-0000-4000-8000-000000000001",`, "", 1),
		"assistant typed": `{"type":"assistant","subtype":"local_command","uuid":"d1","message":{"content":[]}}`,
	} {
		if entries := parseClaudeFixture(t, row); len(entries) != 0 {
			t.Errorf("%s: %+v", name, entries)
		}
	}
	// A subagent's own file keeps its sidechain rows
	in := out(`"isSidechain":true,"commandRun":{"command":"model"},`, `"<local-command-stdout>x</local-command-stdout>"`) + "\n"
	rows, _ := parseClaudeRows(strings.NewReader(in), 0, true)
	if entries := (claudeJournal{}).Entries(rows); len(entries) != 1 {
		t.Errorf("subagent file: %+v", entries)
	}
	// A name that is not a command name is left out, the output kept
	for _, bad := range []string{`"x y"`, `"<b>"`, `"a\nb"`, `""`, `"` + strings.Repeat("a", 65) + `"`, `"-x"`} {
		e := parseClaudeFixture(t, out(`"commandRun":{"command":`+bad+`,"args":"1"},`, `"<local-command-stdout>ok</local-command-stdout>"`))
		if len(e) != 1 || e[0].Command == nil || e[0].Command.Name != "" || e[0].Parts[0].Text != "ok" {
			t.Errorf("name %s: %+v", bad, e)
		}
	}
	for _, good := range []string{`"plugin:cmd"`, `"/review"`, `"a.b_c-d"`} {
		e := parseClaudeFixture(t, out(`"commandRun":{"command":`+good+`},`, `"<local-command-stdout>ok</local-command-stdout>"`))
		if len(e) != 1 || e[0].Command == nil || !strings.HasPrefix(e[0].Command.Name, "/") || strings.HasPrefix(e[0].Command.Name, "//") {
			t.Errorf("name %s: %+v", good, e)
		}
	}
	// stderr comes after stdout; XML escapes undone, HTML kept as text
	e := parseClaudeFixture(t, out(`"commandRun":{"command":"x","args":"a\u001b[31m\u0007b"},`,
		`"<local-command-stdout>&lt;script&gt;alert(1)&lt;/script&gt;</local-command-stdout><local-command-stderr>boom‮</local-command-stderr>"`))
	if len(e) != 1 || e[0].Command.Output != "<script>alert(1)</script>\nboom‮" || e[0].Command.Args != "ab" {
		t.Errorf("escapes: %+v", e)
	}
}

// Output past claudeMaxCommandOutput is cut on a rune, marked clipped, and
// its text part ends in "…"; arguments are cut too.
func TestClaudeCommandOutputBounded(t *testing.T) {
	long := strings.Repeat("é", claudeMaxCommandOutput) // two bytes each
	row := `{"type":"system","subtype":"local_command","uuid":"d2","timestamp":"t","commandRun":{"command":"status","args":"` +
		strings.Repeat("a", 3*claudeMaxCommandArgs) + `"},"content":"<local-command-stdout>` + long + `</local-command-stdout>"}`
	e := parseClaudeFixture(t, row)
	if len(e) != 1 {
		t.Fatalf("%d entries", len(e))
	}
	c := e[0].Command
	if !c.Clipped || len(c.Output) > claudeMaxCommandOutput || !strings.HasPrefix(long, c.Output) || len(c.Args) != claudeMaxCommandArgs {
		t.Errorf("output %d bytes clipped=%v, args %d", len(c.Output), c.Clipped, len(c.Args))
	}
	p := e[0].Parts[0]
	if !p.Clipped || !strings.HasSuffix(p.Text, "\n…") || len(p.Text) > claudeMaxCommandOutput+claudeMaxCommandArgs+32 {
		t.Errorf("part %d bytes clipped=%v", len(p.Text), p.Clipped)
	}
	// A line too long to hold whole is still read, from its clipped strings
	huge := `{"type":"system","subtype":"local_command","uuid":"d3","timestamp":"t","commandRun":{"command":"status"},"content":"<local-command-stdout>` +
		strings.Repeat("x", agentMaxLine+10) + `</local-command-stdout>"}`
	if e := parseClaudeFixture(t, huge); len(e) != 1 || e[0].Command == nil || !e[0].Command.Clipped {
		t.Errorf("huge line: %d entries", len(e))
	}
}

// A command's output is a note: the turn, the question at its end and a
// view-only client's transcript stay as they were.
func TestClaudeCommandOutputKeepsTurnAndView(t *testing.T) {
	user := `{"type":"user","uuid":"u1","timestamp":"2026-01-02T03:00:00.000Z","message":{"role":"user","content":"Plan it"}}`
	asked := `{"type":"assistant","uuid":"a1","timestamp":"2026-01-02T03:01:00.000Z","message":{"role":"assistant","model":"m","content":[{"type":"text","text":"Which one do you want?"}]}}`
	entries := parseClaudeFixture(t, user, asked, cmdRowNameModel, cmdRowOutModel, cmdRowNameContext, cmdRowOutContext, cmdRowMetaContext)
	if len(entries) != 4 {
		t.Fatalf("%d entries", len(entries))
	}
	if !endsWithQuestion(entries) {
		t.Error("a command's output ended the question")
	}
	if turn := lastTurn(entries); len(turn) != 4 || turn[0].ID != "u1" {
		t.Errorf("last turn = %d entries from %s", len(turn), turn[0].ID)
	}
	view := viewTranscript(transcriptResponse{Entries: entries})
	for _, e := range view.Entries {
		if e.Role == "note" || e.Command != nil {
			t.Errorf("view-only client gets %+v", e)
		}
	}
	if len(view.Entries) != 2 {
		t.Errorf("view: %d entries", len(view.Entries))
	}
}

// The snapshot says so to a full client only.
func TestSnapshotCapsCommandOutput(t *testing.T) {
	m := &viewMux{fakeMux: &fakeMux{snap: oneTabSnapshot(), caps: &Caps{AgentChat: true}}}
	h, _ := newRoleHandler(t, m, false)
	read := func(req *http.Request) bool {
		rec := httptest.NewRecorder()
		h.ServeHTTP(rec, req)
		var snap Snapshot
		if rec.Code != http.StatusOK || json.Unmarshal(rec.Body.Bytes(), &snap) != nil {
			t.Fatalf("snapshot = %d %s", rec.Code, rec.Body)
		}
		return snap.Caps.CommandOutput
	}
	if !read(fullRequest("/api/mux/snapshot")) {
		t.Error("full client: commandOutput false")
	}
	if read(viewRequest("GET", "/api/mux/snapshot", "")) {
		t.Error("view-only client: commandOutput true")
	}
	m2 := &viewMux{fakeMux: &fakeMux{snap: oneTabSnapshot(), caps: &Caps{}}}
	h2, _ := newRoleHandler(t, m2, false)
	rec := httptest.NewRecorder()
	h2.ServeHTTP(rec, fullRequest("/api/mux/snapshot"))
	if strings.Contains(rec.Body.String(), "commandOutput") {
		t.Error("no agent chat: commandOutput set")
	}
}
