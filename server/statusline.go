package main

import (
	"bytes"
	"encoding/json"
	"errors"
	"io"
	"io/fs"
	"math"
	"net/http"
	"os"
	"path/filepath"
	"runtime"
	"slices"
	"strings"
	"sync"
	"time"
)

// Claude Code's status line as a source of plan limits: Claude Code pipes
// a JSON with rate_limits to its statusLine.command on every refresh. The
// PWA installs `<stableExe> statusline` there (cli_statusline.go), which runs
// the user's own command unchanged and reports the limits over the local
// socket. What it replaced is kept in a manifest,
// <stateDir>/plan-limits/statusline.json (writeStateFile), written before
// settings.json is touched; removing it, from the PWA or `Termote
// uninstall`, puts the original back only while settings.json still runs
// the wrapper this install wrote, so a status line the user changed since is
// never overwritten. Only the statusLine key of settings.json changes: the
// other keys and their order stay, a symlinked settings.json has its target
// written, and a write that raced another is retried.

const (
	statuslineManifestFile = "statusline.json"
	statuslineBackupSuffix = ".termote-bak"
	claudeSettingsFile     = "settings.json"
	claudeSettingsMaxSize  = 1 << 20
	statuslineWriteTries   = 3
)

var (
	errStatuslineNativeOnly = &codedError{"plan_limits_statusline_native_only",
		"the status line can report only to a native server", http.StatusConflict}
	errStatuslineUnreadable = &codedError{"plan_limits_statusline_settings_unreadable",
		"Claude Code's settings.json could not be read", http.StatusConflict}
	errStatuslineManaged = &codedError{"plan_limits_statusline_managed",
		"the status line is set by an administrator's policy", http.StatusConflict}
	errStatuslineBusy = &codedError{"plan_limits_statusline_busy",
		"settings.json kept changing while it was written", http.StatusConflict}
	errStatuslineUnstable = &codedError{"plan_limits_statusline_unstable_install",
		"this Termote is not installed where an update keeps it", http.StatusConflict}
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

// statuslineInstaller installs and removes the wrapper.
type statuslineInstaller struct {
	dir  string // <stateDir>/plan-limits
	exe  string // the stable executable (stableExe)
	kind string // installKind
	goos string
	now  func() time.Time
	// managed are the files of an administrator's policy for Claude Code.
	managed []string
	mu      sync.Mutex
}

func newStatuslineInstaller(dir, exe, kind string) *statuslineInstaller {
	return &statuslineInstaller{dir: dir, exe: exe, kind: kind, goos: runtime.GOOS, now: time.Now,
		managed: claudeManagedSettings(runtime.GOOS)}
}

// claudeManagedSettings are where Claude Code reads an administrator's
// settings, which outrank the user's.
func claudeManagedSettings(goos string) []string {
	switch goos {
	case "darwin":
		return []string{"/Library/Application Support/ClaudeCode/managed-settings.json"}
	case "windows":
		return []string{`C:\Program Files\ClaudeCode\managed-settings.json`, `C:\ProgramData\ClaudeCode\managed-settings.json`}
	}
	return []string{"/etc/claude-code/managed-settings.json"}
}

// command is what statusLine.command runs: the stable executable, quoted for
// the shell Claude Code runs it with.
func (s *statuslineInstaller) command() string {
	if s.goos == "windows" {
		return `"` + s.exe + `" statusline`
	}
	return "'" + strings.ReplaceAll(s.exe, "'", `'\''`) + "' statusline"
}

// isStatuslineWrapper reports whether a statusLine command runs Termote's
// hook (any install's): its argv ends in `Termote… statusline`.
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

// installedIn reports whether the manifest lists the (canonical) dir.
func (s *statuslineInstaller) installedIn(dir string) bool {
	s.mu.Lock()
	defer s.mu.Unlock()
	_, ok := loadStatuslineManifest(s.dir).entry(dir)
	return ok
}

// installedDirs are the dirs the manifest lists.
func (s *statuslineInstaller) installedDirs() []string {
	s.mu.Lock()
	defer s.mu.Unlock()
	var out []string
	for _, e := range loadStatuslineManifest(s.dir).Entries {
		out = append(out, e.Dir)
	}
	return out
}

// saveManifest writes m (s.mu held).
func (s *statuslineInstaller) saveManifest(m statuslineManifest) error {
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
	b := buf.Bytes()
	return writeStateFile("plan limits", s.dir, "statusline", filepath.Join(s.dir, statuslineManifestFile), b, true)
}

// install puts the wrapper in dir's settings.json (dir canonical).
func (s *statuslineInstaller) install(dir string) error {
	if !settingsMayRunExe(s.kind) {
		return errStatuslineUnstable
	}
	if s.managedStatusLine() {
		return errStatuslineManaged
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	cmd := s.command()
	return editClaudeSettings(filepath.Join(dir, claudeSettingsFile), func(old json.RawMessage, exists bool) (json.RawMessage, bool, error) {
		m := loadStatuslineManifest(s.dir)
		if c := statusLineCommand(old); isStatuslineWrapper(c) {
			if _, ok := m.entry(dir); !ok {
				// Installed before the manifest was lost: what it
				// replaced is unknown, so removing it leaves none.
				m.Entries = append(m.Entries, statuslineEntry{Dir: dir, StatusLine: json.RawMessage("null"),
					InstalledCommand: c, InstalledAt: s.now().UTC().Format(time.RFC3339)})
				if err := s.saveManifest(m); err != nil {
					return nil, false, err
				}
			}
			return nil, false, nil
		}
		orig := json.RawMessage("null")
		if exists {
			orig = slices.Clone(old)
		}
		m.Entries = slices.DeleteFunc(m.Entries, func(e statuslineEntry) bool { return e.Dir == dir })
		m.Entries = append(m.Entries, statuslineEntry{Dir: dir, StatusLine: orig, InstalledCommand: cmd,
			InstalledAt: s.now().UTC().Format(time.RFC3339)})
		// The manifest first: a crash after it still lets the original
		// come back.
		if err := s.saveManifest(m); err != nil {
			return nil, false, err
		}
		v := map[string]any{}
		if exists {
			json.Unmarshal(old, &v)
		}
		if v == nil {
			v = map[string]any{}
		}
		v["type"], v["command"] = "command", cmd
		var buf bytes.Buffer
		enc := json.NewEncoder(&buf)
		enc.SetEscapeHTML(false)
		err := enc.Encode(v)
		return bytes.TrimSpace(buf.Bytes()), true, err
	}, true)
}

// statuslineOutcome is what removing the wrapper from one dir did.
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
func (s *statuslineInstaller) uninstall(dir string) (statuslineOutcome, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	m := loadStatuslineManifest(s.dir)
	e, ok := m.entry(dir)
	if !ok {
		return statuslineMissing, nil
	}
	outcome := statuslineRestored
	path := filepath.Join(dir, claudeSettingsFile)
	err := editClaudeSettings(path, func(old json.RawMessage, exists bool) (json.RawMessage, bool, error) {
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

// uninstallAll removes the wrapper from every dir of the manifest.
func (s *statuslineInstaller) uninstallAll() map[string]statuslineOutcome {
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

// managedStatusLine reports whether an administrator's policy sets the
// status line.
func (s *statuslineInstaller) managedStatusLine() bool {
	for _, p := range s.managed {
		b, err := readSmallRegular(p, claudeSettingsMaxSize)
		if err != nil {
			continue
		}
		var v map[string]json.RawMessage
		if json.Unmarshal(b, &v) == nil {
			if _, ok := v["statusLine"]; ok {
				return true
			}
		}
	}
	return false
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

// jsonMember is one top-level key of a JSON object, its value verbatim.
type jsonMember struct {
	key string
	raw json.RawMessage
}

// parseObjectMembers splits a JSON object into its members, in order.
func parseObjectMembers(b []byte) ([]jsonMember, error) {
	dec := json.NewDecoder(bytes.NewReader(b))
	t, err := dec.Token()
	if err != nil || t != json.Delim('{') {
		return nil, errors.New("not a JSON object")
	}
	var out []jsonMember
	for dec.More() {
		t, err := dec.Token()
		if err != nil {
			return nil, err
		}
		k, ok := t.(string)
		if !ok {
			return nil, errors.New("bad key")
		}
		var raw json.RawMessage
		if err := dec.Decode(&raw); err != nil {
			return nil, err
		}
		out = append(out, jsonMember{k, raw})
	}
	if t, err := dec.Token(); err != nil || t != json.Delim('}') {
		return nil, errors.New("unterminated object")
	}
	if _, err := dec.Token(); err != io.EOF {
		return nil, errors.New("data after the object")
	}
	return out, nil
}

// settingsIndent is the indent a settings.json uses (two spaces when it
// tells none).
func settingsIndent(b []byte) string {
	for _, line := range bytes.Split(b, []byte("\n"))[1:] {
		trimmed := bytes.TrimLeft(line, " \t")
		if len(trimmed) > 0 && len(trimmed) < len(line) {
			return string(line[:len(line)-len(trimmed)])
		}
	}
	return "  "
}

// formatObjectMembers writes members back as one object, each on its own
// line.
func formatObjectMembers(ms []jsonMember, indent string) ([]byte, error) {
	var b bytes.Buffer
	if len(ms) == 0 {
		return []byte("{}\n"), nil
	}
	b.WriteString("{\n")
	for i, m := range ms {
		var k bytes.Buffer
		enc := json.NewEncoder(&k)
		enc.SetEscapeHTML(false)
		if err := enc.Encode(m.key); err != nil {
			return nil, err
		}
		b.WriteString(indent)
		b.Write(bytes.TrimRight(k.Bytes(), "\n"))
		b.WriteString(": ")
		b.Write(m.raw)
		if i < len(ms)-1 {
			b.WriteByte(',')
		}
		b.WriteByte('\n')
	}
	b.WriteString("}\n")
	return b.Bytes(), nil
}

// indentValue re-indents a compact value for one level of indent.
func indentValue(raw json.RawMessage, indent string) json.RawMessage {
	var b bytes.Buffer
	if json.Indent(&b, raw, indent, indent) != nil {
		return raw
	}
	return b.Bytes()
}

// editClaudeSettings changes the statusLine key of a settings.json
// (editClaudeSettingsKey).
func editClaudeSettings(path string, change func(old json.RawMessage, exists bool) (json.RawMessage, bool, error), create bool) error {
	return editClaudeSettingsKey(path, "statusLine", change, create)
}

// editClaudeSettingsKey changes one top-level key of a settings.json: change
// gets its value (exists false: none) and gives the new one, nil with
// write true to remove it, or write false to leave the file alone. The file
// written is the symlink's target, through a temporary file in its
// directory renamed over it with its mode kept, after checking it did not
// change since it was read (else it is read again, statuslineWriteTries
// times). create makes a settings.json where there is none.
func editClaudeSettingsKey(path, key string, change func(old json.RawMessage, exists bool) (json.RawMessage, bool, error), create bool) error {
	target, err := filepath.EvalSymlinks(path)
	switch {
	case errors.Is(err, fs.ErrNotExist) && create:
		if _, derr := os.Stat(filepath.Dir(path)); derr != nil {
			return derr
		}
		target = path
	case err != nil:
		return err
	}
	for range statuslineWriteTries {
		before, fi, err := readSettings(target)
		if err != nil && !(errors.Is(err, fs.ErrNotExist) && create) {
			if errors.Is(err, fs.ErrNotExist) {
				return err
			}
			return errStatuslineUnreadable
		}
		var members []jsonMember
		if before != nil {
			if members, err = parseObjectMembers(before); err != nil {
				return errStatuslineUnreadable
			}
		}
		var old json.RawMessage
		exists := false
		for _, m := range members {
			if m.key == key {
				old, exists = m.raw, true
			}
		}
		val, write, err := change(old, exists)
		if err != nil {
			return err
		}
		if !write {
			return nil
		}
		indent := settingsIndent(before)
		next := members[:0:0]
		placed := false
		for _, m := range members {
			if m.key != key {
				next = append(next, m)
				continue
			}
			if val != nil && !placed {
				next = append(next, jsonMember{m.key, indentValue(val, indent)})
				placed = true
			}
		}
		if val != nil && !placed {
			next = append(next, jsonMember{key, indentValue(val, indent)})
		}
		out, err := formatObjectMembers(next, indent)
		if err != nil {
			return err
		}
		mode := fs.FileMode(0o600)
		if fi != nil {
			mode = fi.Mode().Perm()
			backupSettings(target, before, mode)
		}
		ok, err := replaceIfUnchanged(target, before, fi, out, mode, claudeSettingsMaxSize)
		if err != nil {
			return err
		}
		if ok {
			return nil
		}
	}
	return errStatuslineBusy
}

// readSettings reads a settings.json (nil, nil info, ErrNotExist: none).
func readSettings(path string) ([]byte, fs.FileInfo, error) {
	b, fi, err := readSmallFile(path, claudeSettingsMaxSize)
	if errors.Is(err, errSmallFileUnreadable) {
		return nil, nil, errStatuslineUnreadable
	}
	return b, fi, err
}

// backupSettings keeps the first settings.json Termote ever changed as
// settings.json.termote-bak (created once, never used to restore).
// removeSettingsBackup deletes the copy backupSettings kept beside
// settings.json's target.
func removeSettingsBackup(path string) {
	if target, err := filepath.EvalSymlinks(path); err == nil {
		path = target
	}
	if fi, err := os.Lstat(path + statuslineBackupSuffix); err == nil && fi.Mode().IsRegular() {
		os.Remove(path + statuslineBackupSuffix)
	}
}

func backupSettings(target string, data []byte, mode fs.FileMode) {
	f, err := os.OpenFile(target+statuslineBackupSuffix, os.O_WRONLY|os.O_CREATE|os.O_EXCL, mode)
	if err != nil {
		return
	}
	f.Write(data)
	f.Close()
}

// restoreStatuslines puts back, for uninstall, the status line of every
// Claude config dir the wrapper was installed in, and says what it did.
func (c *cli) restoreStatuslines() {
	dir := filepath.Join(c.stateDir(), "plan-limits")
	if len(loadStatuslineManifest(dir).Entries) == 0 {
		return
	}
	s := newStatuslineInstaller(dir, c.stableExe(), c.installKind())
	for d, o := range s.uninstallAll() {
		switch o {
		case statuslineRestored:
			c.infof("Put back Claude Code's status line in %s", d)
		case statuslineChanged:
			c.infof("Left Claude Code's status line in %s alone: it was changed after Termote's was set", d)
		case statuslineMissing:
		default:
			c.warnf("Could not put back Claude Code's status line in %s (a copy of settings.json is kept beside it, or beside its symlink's target, as %s)", d, claudeSettingsFile+statuslineBackupSuffix)
		}
	}
}

// claudeLimitRow is one row of the status line's rate limits:
// kind is session, weekly_all or weekly_scoped (classified on it, never on a
// label), percent 0-100, resets_at ISO 8601 or null.
type claudeLimitRow struct {
	Kind     string          `json:"kind"`
	Percent  *float64        `json:"percent"`
	ResetsAt json.RawMessage `json:"resets_at"`
	Scope    *struct {
		Model *struct {
			DisplayName string `json:"display_name"`
		} `json:"model"`
	} `json:"scope"`
}

// claudeLegacyWindow is a five_hour/seven_day* window: used_percentage from
// an older status line (utilization, the same share, is read too).
type claudeLegacyWindow struct {
	Utilization    *float64        `json:"utilization"`
	UsedPercentage *float64        `json:"used_percentage"`
	ResetsAt       json.RawMessage `json:"resets_at"`
}

type claudeUsageJSON struct {
	Limits         []claudeLimitRow    `json:"limits"`
	FiveHour       *claudeLegacyWindow `json:"five_hour"`
	SevenDay       *claudeLegacyWindow `json:"seven_day"`
	SevenDayOpus   *claudeLegacyWindow `json:"seven_day_opus"`
	SevenDaySonnet *claudeLegacyWindow `json:"seven_day_sonnet"`
}

// claudeWindowsOf reads a status line's rate_limits: limits[] when it has
// any, else the five_hour/seven_day keys. Unknown keys and rows are skipped.
func claudeWindowsOf(u claudeUsageJSON, now time.Time) []usageWindow {
	out := []usageWindow{}
	for _, r := range u.Limits {
		if r.Percent == nil {
			continue
		}
		w := usageWindow{UsedPercent: clampPercent(*r.Percent), ResetsAt: claudeResetsAt(r.ResetsAt, now)}
		switch r.Kind {
		case "session":
			w.Kind, w.WindowMinutes = "session", 300
		case "weekly_all":
			w.Kind, w.WindowMinutes = "weekly", 7*24*60
		case "weekly_scoped":
			if r.Scope == nil || r.Scope.Model == nil || r.Scope.Model.DisplayName == "" {
				continue
			}
			w.Kind, w.WindowMinutes, w.Model = "weekly", 7*24*60, cutRunes(r.Scope.Model.DisplayName, 40)
		default:
			continue
		}
		out = append(out, w)
	}
	if len(out) > 0 {
		return out
	}
	for _, l := range []struct {
		w       *claudeLegacyWindow
		kind    string
		minutes int
		model   string
	}{
		{u.FiveHour, "session", 300, ""},
		{u.SevenDay, "weekly", 7 * 24 * 60, ""},
		{u.SevenDayOpus, "weekly", 7 * 24 * 60, "Opus"},
		{u.SevenDaySonnet, "weekly", 7 * 24 * 60, "Sonnet"},
	} {
		if l.w == nil {
			continue
		}
		pct := l.w.Utilization
		if pct == nil {
			pct = l.w.UsedPercentage
		}
		if pct == nil {
			continue
		}
		out = append(out, usageWindow{UsedPercent: clampPercent(*pct), WindowMinutes: l.minutes, Kind: l.kind,
			Model: l.model, ResetsAt: claudeResetsAt(l.w.ResetsAt, now)})
	}
	return out
}

// claudeResetsAt reads a reset time: an ISO 8601 string or epoch seconds,
// "" when null, unreadable or not within a year.
func claudeResetsAt(raw json.RawMessage, now time.Time) string {
	if len(raw) == 0 || string(raw) == "null" {
		return ""
	}
	var t time.Time
	var s string
	var n float64
	switch {
	case json.Unmarshal(raw, &s) == nil:
		parsed, err := time.Parse(time.RFC3339Nano, s)
		if err != nil {
			return ""
		}
		t = parsed
	case json.Unmarshal(raw, &n) == nil:
		if n <= 0 || n > 1e11 {
			return ""
		}
		t = time.Unix(int64(n), 0)
	default:
		return ""
	}
	if t.After(now.Add(366 * 24 * time.Hour)) {
		return ""
	}
	return t.UTC().Format(time.RFC3339)
}

// clampPercent keeps a share within 0-100, one decimal.
func clampPercent(v float64) float64 {
	if math.IsNaN(v) || v < 0 {
		return 0
	}
	return min(math.Round(v*10)/10, 100)
}

// isUNCOrDevice reports a Windows UNC or device path (\\server\share,
// \\?\, \\.\), never read: opening one can reach the network.
func isUNCOrDevice(p string) bool {
	return strings.HasPrefix(p, `\\`) || strings.HasPrefix(p, "//")
}
