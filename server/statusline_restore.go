package main

import (
	"bytes"
	"encoding/json"
	"errors"
	"io/fs"
	"log"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"sync"
)

// The status line Termote no longer sets. A Termote before plan limits
// were removed could put `<stableExe> statusline` in Claude Code's
// statusLine, keeping what it replaced in a manifest,
// <stateDir>/plan-limits/statusline.json. That status line is put back:
// at each server start (best effort, logged) and by `termote uninstall`,
// only while settings.json still runs the very command that Termote wrote,
// so a status line the user changed since is never overwritten. Once every
// entry is gone, the manifest, the old consent file and the empty
// directory go too. Until then `termote statusline` stays a hidden
// pass-through (cli_statusline.go).

const (
	statuslineManifestFile = "statusline.json"
	// legacyStatuslineDir is the manifest's directory under the state dir.
	legacyStatuslineDir = "plan-limits"
	// planLegacyConsentFile: the consent to read the agents' logins an
	// older Termote kept beside the manifest.
	planLegacyConsentFile = "consent.json"
)

// statuslineEntry is one Claude config dir the wrapper was installed in.
type statuslineEntry struct {
	Dir string `json:"dir"`
	// StatusLine is the statusLine object it replaced, verbatim (null:
	// there was none).
	StatusLine       json.RawMessage `json:"statusLine"`
	InstalledCommand string          `json:"installedCommand"`
	InstalledAt      string          `json:"installedAt"`
}

type statuslineManifest struct {
	Entries []statuslineEntry `json:"entries"`
}

// loadStatuslineManifest reads the manifest in dir; none is empty.
func loadStatuslineManifest(dir string) statuslineManifest {
	var m statuslineManifest
	if b, err := readStateFile(filepath.Join(dir, statuslineManifestFile)); err == nil {
		json.Unmarshal(b, &m)
	}
	return m
}

func (m statuslineManifest) entry(dir string) (statuslineEntry, bool) {
	for _, e := range m.Entries {
		if e.Dir == dir {
			return e, true
		}
	}
	return statuslineEntry{}, false
}

// statuslineRestorer puts back the status lines of a manifest.
type statuslineRestorer struct {
	dir string // <stateDir>/plan-limits
	mu  sync.Mutex
}

func newStatuslineRestorer(dir string) *statuslineRestorer {
	return &statuslineRestorer{dir: dir}
}

// isStatuslineWrapper reports whether a statusLine command runs Termote's
// old hook (any install's): its argv ends in `Termote… statusline`.
func isStatuslineWrapper(cmd string) bool {
	cmd = strings.TrimSpace(cmd)
	prog, ok := strings.CutSuffix(cmd, " statusline")
	if !ok {
		return false
	}
	prog = strings.TrimSpace(prog)
	if len(prog) >= 2 && (prog[0] == '\'' || prog[0] == '"') && prog[len(prog)-1] == prog[0] {
		prog = prog[1 : len(prog)-1]
	}
	prog = strings.ReplaceAll(prog, `'\''`, "'")
	base := prog
	if i := strings.LastIndexAny(base, `/\`); i >= 0 {
		base = base[i+1:]
	}
	return strings.HasPrefix(strings.ToLower(base), "termote")
}

// installedDirs are the dirs the manifest lists.
func (s *statuslineRestorer) installedDirs() []string {
	s.mu.Lock()
	defer s.mu.Unlock()
	var out []string
	for _, e := range loadStatuslineManifest(s.dir).Entries {
		out = append(out, e.Dir)
	}
	return out
}

// saveManifest writes m (s.mu held); with no entry left, it removes the
// manifest, the old consent file and the directory once empty.
func (s *statuslineRestorer) saveManifest(m statuslineManifest) error {
	if len(m.Entries) == 0 {
		return s.removeAll()
	}
	if err := os.MkdirAll(s.dir, 0o700); err != nil {
		return err
	}
	var buf bytes.Buffer
	enc := json.NewEncoder(&buf)
	// The user's command stays as written: no \u0026 for &.
	enc.SetEscapeHTML(false)
	enc.SetIndent("", "  ")
	if err := enc.Encode(m); err != nil {
		return err
	}
	return writeStateFile("status line", s.dir, "statusline", filepath.Join(s.dir, statuslineManifestFile), buf.Bytes(), true)
}

// removeAll removes the manifest, the old consent file and the directory
// when nothing else is left in it.
func (s *statuslineRestorer) removeAll() error {
	for _, name := range []string{statuslineManifestFile, planLegacyConsentFile} {
		if err := os.Remove(filepath.Join(s.dir, name)); err != nil && !errors.Is(err, fs.ErrNotExist) {
			return err
		}
	}
	if err := os.Remove(s.dir); err != nil && !errors.Is(err, fs.ErrNotExist) {
		// Not empty (a file this code never wrote): it stays.
		log.Printf("status line: kept %s: %v", s.dir, err)
	}
	return nil
}

// statuslineOutcome is what putting one dir's status line back did.
type statuslineOutcome string

const (
	statuslineRestored statuslineOutcome = "restored"
	// statuslineChanged: the user changed the status line since; nothing
	// was written.
	statuslineChanged statuslineOutcome = "changed"
	// statuslineMissing: the dir or its settings.json is gone.
	statuslineMissing statuslineOutcome = "missing"
)

// uninstall puts back what the wrapper replaced in dir, and forgets dir.
func (s *statuslineRestorer) uninstall(dir string) (statuslineOutcome, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	m := loadStatuslineManifest(s.dir)
	e, ok := m.entry(dir)
	if !ok {
		return statuslineMissing, nil
	}
	outcome := statuslineRestored
	path := filepath.Join(dir, claudeSettingsFile)
	err := editClaudeSettingsKey(path, "statusLine", func(old json.RawMessage, exists bool) (json.RawMessage, bool, error) {
		if !exists || statusLineCommand(old) != e.InstalledCommand {
			outcome = statuslineChanged
			return nil, false, nil
		}
		if string(e.StatusLine) == "null" || len(e.StatusLine) == 0 {
			return nil, true, nil
		}
		return e.StatusLine, true, nil
	}, false)
	switch {
	case errors.Is(err, fs.ErrNotExist):
		outcome, err = statuslineMissing, nil
	case err != nil:
		return "", err
	}
	m.Entries = slices.DeleteFunc(m.Entries, func(x statuslineEntry) bool { return x.Dir == dir })
	if err := s.saveManifest(m); err != nil {
		return "", err
	}
	if outcome == statuslineRestored && !claudeHookLists(filepath.Join(filepath.Dir(s.dir), "claude-hook"), dir) {
		// settings.json may hold secrets (env, apiKeyHelper), and its
		// target may sit in a dotfiles repo: the copy goes with the last
		// of Termote's changes (the wrapper, or the questions hook).
		removeSettingsBackup(path)
	}
	return outcome, nil
}

// uninstallAll puts back the status line of every dir of the manifest.
func (s *statuslineRestorer) uninstallAll() map[string]statuslineOutcome {
	out := map[string]statuslineOutcome{}
	for _, dir := range s.installedDirs() {
		o, err := s.uninstall(dir)
		if err != nil {
			o = statuslineOutcome("failed")
		}
		out[dir] = o
	}
	return out
}

// statusLineCommand is the command of a statusLine object ("" for none).
func statusLineCommand(raw json.RawMessage) string {
	var v struct {
		Command string `json:"command"`
	}
	if json.Unmarshal(raw, &v) != nil {
		return ""
	}
	return v.Command
}

// restoreLegacyStatuslines is the server start's restore (dir: the
// manifest's directory, "" for none): best effort, logged.
func restoreLegacyStatuslines(dir string) {
	if dir == "" || !isDir(dir) {
		return
	}
	s := newStatuslineRestorer(dir)
	if len(loadStatuslineManifest(dir).Entries) == 0 {
		s.mu.Lock()
		err := s.removeAll()
		s.mu.Unlock()
		if err != nil {
			log.Printf("status line: could not remove the old plan limits files: %v", err)
		}
		return
	}
	for d, o := range s.uninstallAll() {
		switch o {
		case statuslineRestored:
			log.Printf("status line: put back Claude Code's status line in %s", d)
		case statuslineChanged:
			log.Printf("status line: left Claude Code's status line in %s alone: it was changed after Termote's was set", d)
		case statuslineMissing:
		default:
			log.Printf("status line: could not put back Claude Code's status line in %s", d)
		}
	}
}

// restoreStatuslines puts back, for uninstall, the status line of every
// Claude config dir the wrapper was installed in, and says what it did.
func (c *cli) restoreStatuslines() {
	dir := filepath.Join(c.stateDir(), legacyStatuslineDir)
	if len(loadStatuslineManifest(dir).Entries) == 0 {
		return
	}
	for d, o := range newStatuslineRestorer(dir).uninstallAll() {
		switch o {
		case statuslineRestored:
			c.infof("Put back Claude Code's status line in %s", d)
		case statuslineChanged:
			c.infof("Left Claude Code's status line in %s alone: it was changed after Termote's was set", d)
		case statuslineMissing:
		default:
			c.warnf("Could not put back Claude Code's status line in %s (a copy of settings.json is kept beside it, or beside its symlink's target, as %s)", d, claudeSettingsFile+settingsBackupSuffix)
		}
	}
}
