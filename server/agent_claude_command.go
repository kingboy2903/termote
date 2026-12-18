package main

import (
	"encoding/json"
	"regexp"
	"strings"
	"unicode"
)

// A slash command Claude Code runs itself (/context, /model, /agents,
// /compact, ...) records what it printed in the transcript. Up to 2.1.34x
// both the command and its output were user rows; from 2.1.35x most are
// system rows of subtype local_command, which the transcript reader used to
// leave out:
//
//	{"type":"system","subtype":"local_command","content":"<command-name>/model</command-name>\n<command-message>model</command-message>\n<command-args></command-args>"}
//	{"type":"system","subtype":"local_command","commandRun":{"command":"model","args":""},"content":"<local-command-stdout>Kept model as …</local-command-stdout>"}
//
// The command row may also still be a user row (/agents), and some commands
// keep both rows as user rows (/compact, /effort, /clear). Either way the
// output becomes a note entry carrying a TranscriptCommand, so a client
// shows the output whole instead of reading it off the screen. A note is
// never a user message: it leaves the turn, endsWithQuestion, the overview
// and a view-only client's transcript (viewTranscript drops every note) as
// they were.

const (
	// claudeMaxCommandOutput: the most of one command's output sent, in
	// bytes; past it the output is cut and marked clipped
	claudeMaxCommandOutput = 16 * 1024
	// claudeMaxCommandArgs: the most of the arguments typed after it
	claudeMaxCommandArgs = 1024
)

// TranscriptCommand is the slash command a note entry is the output of.
// Name is the command with its slash ("/context"), empty when the
// transcript does not name it next to the output; Args what was typed after
// it; Output what it printed, as plain text (no ANSI codes or other control
// characters but line breaks and tabs), at most claudeMaxCommandOutput
// bytes, Clipped when cut. The entry's own text part says the same for
// clients that do not know this field.
type TranscriptCommand struct {
	Name    string `json:"name,omitempty"`
	Args    string `json:"args,omitempty"`
	Output  string `json:"output"`
	Clipped bool   `json:"clipped,omitempty"`
}

// claudeCommandRun is a local_command row's record of the command it is
// the output of.
type claudeCommandRun struct {
	Command string `json:"command"`
	Args    string `json:"args"`
}

// commandNameRe is a command name as Claude Code records it: a built-in, a
// skill or a plugin's command (plugin:name), without its slash.
var commandNameRe = regexp.MustCompile(`^[A-Za-z0-9][A-Za-z0-9:._-]{0,63}$`)

// newTranscriptCommand cleans what the transcript recorded for one
// command: a name that is not one is left out, the arguments and output
// lose their ANSI codes and control characters and are cut.
func newTranscriptCommand(name, args, output string) *TranscriptCommand {
	c := &TranscriptCommand{}
	if n := strings.TrimPrefix(strings.TrimSpace(name), "/"); commandNameRe.MatchString(n) {
		c.Name = "/" + n
	}
	c.Args, _ = clampText(strings.TrimSpace(stripControl(stripANSI(args))), claudeMaxCommandArgs)
	c.Output, c.Clipped = clampText(commandText(output), claudeMaxCommandOutput)
	return c
}

// commandText is a command's output as plain text: ANSI codes and control
// characters dropped but for line breaks and tabs, CRLF read as LF.
func commandText(s string) string {
	s = strings.ReplaceAll(stripANSI(s), "\r\n", "\n")
	return strings.TrimSpace(strings.Map(func(r rune) rune {
		if r != '\n' && r != '\t' && unicode.IsControl(r) {
			return -1
		}
		return r
	}, s))
}

// commandLabel is the command as typed, "/name args", or "" without a name.
func (c *TranscriptCommand) commandLabel() string {
	if c.Name == "" {
		return ""
	}
	return strings.TrimSpace(c.Name + " " + c.Args)
}

// commandNotePart is the text part a client without TranscriptCommand
// shows: the command as typed first when labelled (no user entry before it
// shows it), then its output, a cut one ending in a line with "…".
func commandNotePart(c *TranscriptCommand, labelled bool) TranscriptPart {
	text := c.Output
	if l := c.commandLabel(); labelled && l != "" {
		text = l + "\n" + text
	}
	if c.Clipped {
		text += "\n…"
	}
	return TranscriptPart{Kind: "text", Text: text, Clipped: c.Clipped, note: true}
}

// isCommandOutputEnvelope: t (trimmed at its start) is a command's output.
func isCommandOutputEnvelope(t string) bool {
	tag := claudeEnvelope(t)
	return tag == "local-command-stdout" || tag == "local-command-stderr"
}

// parseClaudeCommandRow reads a system row: only a local_command row
// holding a command's output gives an entry, a note with its
// TranscriptCommand (the row naming the command, which the output row
// names too, gives none, nor does an empty output). Any other system row
// is bookkeeping (turn_duration, compact_boundary, informational, ...).
func parseClaudeCommandRow(row claudeRow, line []byte, off int64, sidechain bool) (TranscriptEntry, bool) {
	if row.Subtype != "local_command" || row.IsMeta || (row.IsSidechain && !sidechain) {
		return TranscriptEntry{}, false
	}
	// Its content is a string, read only for this row: other rows' top
	// level content (a request's blocks) is skipped by claudeRow
	var c0 struct {
		Content string `json:"content"`
	}
	if json.Unmarshal(line, &c0) != nil {
		return TranscriptEntry{}, false
	}
	t := strings.TrimLeft(c0.Content, " \t\r\n")
	if !isCommandOutputEnvelope(t) {
		return TranscriptEntry{}, false
	}
	var name, args string
	if row.CommandRun != nil {
		name, args = row.CommandRun.Command, row.CommandRun.Args
	}
	c := newTranscriptCommand(name, args, joinOutputs(t, "local-command-stdout", "local-command-stderr"))
	if c.Output == "" {
		return TranscriptEntry{}, false
	}
	e := TranscriptEntry{ID: row.UUID, TS: row.Timestamp, Role: "note", off: off, parent: row.ParentUUID, Command: c}
	if e.ID == "" {
		return TranscriptEntry{}, false
	}
	e.Parts = []TranscriptPart{commandNotePart(c, true)}
	return e, true
}

// linkCommandOutput completes a command's output note from the command
// entry right before it, the user row it follows (its parent): the name and
// arguments when the output row has none, and the note's text loses the
// command line that entry already shows.
func linkCommandOutput(prev *TranscriptEntry, e *TranscriptEntry) {
	if e.Command == nil || !prev.command || prev.ID == "" || prev.ID != e.parent {
		return
	}
	if e.Command.Name == "" {
		n := newTranscriptCommand(prev.cmdName, prev.cmdArgs, "")
		e.Command.Name, e.Command.Args = n.Name, n.Args
	}
	e.Parts = []TranscriptPart{commandNotePart(e.Command, false)}
}
