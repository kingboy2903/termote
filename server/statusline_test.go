package main

import (
	"bufio"
	"encoding/json"
	"errors"
	"os"
	"path/filepath"
	"runtime"
	"strings"
	"testing"
	"time"
)

const testWrapper = "'/opt/termote/current/bin/termote' statusline"

func newTestRestorer(t *testing.T) (*statuslineRestorer, string) {
	t.Helper()
	claude := filepath.Join(t.TempDir(), ".claude")
	if err := os.MkdirAll(claude, 0o700); err != nil {
		t.Fatal(err)
	}
	return newStatuslineRestorer(filepath.Join(t.TempDir(), legacyStatuslineDir)), canonicalDir(claude)
}

// installOldWrapper does what an older Termote did to turn the status line
// on: the manifest first, then the wrapper in settings.json (which keeps
// the first copy of it).
func installOldWrapper(t *testing.T, s *statuslineRestorer, dir string) {
	t.Helper()
	err := editClaudeSettingsKey(filepath.Join(dir, claudeSettingsFile), "statusLine", func(old json.RawMessage, exists bool) (json.RawMessage, bool, error) {
		orig := json.RawMessage("null")
		if exists {
			orig = append(json.RawMessage(nil), old...)
		}
		s.mu.Lock()
		err := s.saveManifest(statuslineManifest{Entries: []statuslineEntry{{Dir: dir, StatusLine: orig, InstalledCommand: testWrapper}}})
		s.mu.Unlock()
		v, _ := json.Marshal(map[string]string{"type": "command", "command": testWrapper})
		return v, true, err
	}, true)
	if err != nil {
		t.Fatal(err)
	}
	if !isStatuslineWrapper(statusLineCommand(json.RawMessage(mustMember(t, filepath.Join(dir, claudeSettingsFile), "statusLine")))) {
		t.Fatal("the wrapper was not written")
	}
}

func readTestFile(t *testing.T, path string) string {
	t.Helper()
	b, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	return string(b)
}

func mustMember(t *testing.T, path, key string) string {
	t.Helper()
	var v map[string]json.RawMessage
	if err := json.Unmarshal([]byte(readTestFile(t, path)), &v); err != nil {
		t.Fatal(err)
	}
	return string(v[key])
}

const userSettings = `{
  "model": "opus",
  "statusLine": {
    "type": "command",
    "command": "printf \"%s\\n\" \"$(jq -r .model.display_name)\"",
    "padding": 1
  },
  "permissions": {
    "allow": ["Bash(ls:*)"]
  },
  "zeta": true
}
`

func TestStatuslineRestore(t *testing.T) {
	s, dir := newTestRestorer(t)
	path := filepath.Join(dir, claudeSettingsFile)
	writeFile(t, path, userSettings)
	installOldWrapper(t, s, dir)
	if bak := readTestFile(t, path+settingsBackupSuffix); bak != userSettings {
		t.Fatal("backup is not the original")
	}
	o, err := s.uninstall(dir)
	if err != nil || o != statuslineRestored {
		t.Fatalf("= %v, %v", o, err)
	}
	got := readTestFile(t, path)
	var v, orig map[string]json.RawMessage
	json.Unmarshal([]byte(got), &v)
	json.Unmarshal([]byte(userSettings), &orig)
	if statusLineCommand(v["statusLine"]) != statusLineCommand(orig["statusLine"]) || !strings.Contains(got, `"padding": 1`) {
		t.Fatalf("restored %s", got)
	}
	// The other keys and their order stay.
	if i, j, k := strings.Index(got, `"model"`), strings.Index(got, `"permissions"`), strings.Index(got, `"zeta"`); !(i < j && j < k) {
		t.Fatalf("order changed:\n%s", got)
	}
	// The last entry gone: the manifest and its directory go too, and so
	// does the copy of settings.json.
	if _, err := os.Stat(s.dir); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("the manifest's dir stayed: %v", err)
	}
	if _, err := os.Stat(path + settingsBackupSuffix); !errors.Is(err, os.ErrNotExist) {
		t.Fatal("the copy of settings.json stayed")
	}
}

func TestStatuslineRestoreWithoutSettings(t *testing.T) {
	s, dir := newTestRestorer(t)
	installOldWrapper(t, s, dir)
	if _, err := s.uninstall(dir); err != nil {
		t.Fatal(err)
	}
	if got := strings.TrimSpace(readTestFile(t, filepath.Join(dir, claudeSettingsFile))); got != "{}" {
		t.Fatalf("after removing: %s", got)
	}
}

func TestStatuslineChangedByTheUserIsKept(t *testing.T) {
	s, dir := newTestRestorer(t)
	path := filepath.Join(dir, claudeSettingsFile)
	writeFile(t, path, userSettings)
	installOldWrapper(t, s, dir)
	mine := `{"statusLine":{"type":"command","command":"my-new-line"}}`
	writeFile(t, path, mine)
	o, err := s.uninstall(dir)
	if err != nil || o != statuslineChanged {
		t.Fatalf("= %v, %v", o, err)
	}
	if readTestFile(t, path) != mine {
		t.Fatal("the user's status line was overwritten")
	}
	if len(loadStatuslineManifest(s.dir).Entries) != 0 {
		t.Fatal("the manifest still lists the dir")
	}
}

func TestStatuslineRestoreSymlinkedSettings(t *testing.T) {
	s, dir := newTestRestorer(t)
	target := filepath.Join(t.TempDir(), "claude-settings.json")
	writeFile(t, target, userSettings)
	link := filepath.Join(dir, claudeSettingsFile)
	if err := os.Symlink(target, link); err != nil {
		t.Skip(err)
	}
	installOldWrapper(t, s, dir)
	if _, err := s.uninstall(dir); err != nil {
		t.Fatal(err)
	}
	if fi, err := os.Lstat(link); err != nil || fi.Mode()&os.ModeSymlink == 0 {
		t.Fatal("the symlink was replaced")
	}
	if isStatuslineWrapper(statusLineCommand(json.RawMessage(mustMember(t, target, "statusLine")))) {
		t.Fatal("the target still runs the wrapper")
	}
}

// The server's start puts the status line back, and removes an old
// consent file and the directory once nothing is left.
func TestRestoreLegacyStatuslinesAtStart(t *testing.T) {
	s, dir := newTestRestorer(t)
	path := filepath.Join(dir, claudeSettingsFile)
	orig := `{"statusLine":{"type":"command","command":"a > b && c"}}`
	writeFile(t, path, orig)
	installOldWrapper(t, s, dir)
	if strings.Contains(readTestFile(t, filepath.Join(s.dir, statuslineManifestFile)), `\u0026`) {
		t.Fatal("the manifest escaped the user's command")
	}
	writeFile(t, filepath.Join(s.dir, planLegacyConsentFile), "{}")
	restoreLegacyStatuslines(s.dir)
	if !strings.Contains(readTestFile(t, path), `"a > b && c"`) {
		t.Fatalf("restored %s", readTestFile(t, path))
	}
	if _, err := os.Stat(s.dir); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("the dir stayed: %v", err)
	}
	// Nothing to put back: an old consent file alone goes.
	writeFile(t, filepath.Join(s.dir, planLegacyConsentFile), "{}")
	restoreLegacyStatuslines(s.dir)
	if _, err := os.Stat(s.dir); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("the consent's dir stayed: %v", err)
	}
	restoreLegacyStatuslines("")
	restoreLegacyStatuslines(filepath.Join(t.TempDir(), "none"))
}

func TestUninstallRestoresStatusline(t *testing.T) {
	tc := newTestCLI(t, "linux")
	claude := filepath.Join(tc.home, ".claude")
	writeFile(t, filepath.Join(claude, claudeSettingsFile), userSettings)
	s := newStatuslineRestorer(filepath.Join(tc.stateDir(), legacyStatuslineDir))
	installOldWrapper(t, s, canonicalDir(claude))
	tc.restoreStatuslines()
	if c := statusLineCommand(json.RawMessage(mustMember(t, filepath.Join(claude, claudeSettingsFile), "statusLine"))); isStatuslineWrapper(c) {
		t.Fatal("uninstall left the wrapper")
	}
	if !strings.Contains(tc.stdout.String(), "Put back Claude Code's status line") {
		t.Fatalf("stdout = %s", tc.stdout.String())
	}
}

func TestClaudeSettingsRetriesARacingWrite(t *testing.T) {
	_, dir := newTestRestorer(t)
	path := filepath.Join(dir, "settings.json")
	writeFile(t, path, `{"a":1}`)
	tries := 0
	err := editClaudeSettingsKey(path, "statusLine", func(old json.RawMessage, exists bool) (json.RawMessage, bool, error) {
		tries++
		if tries == 1 {
			// Claude Code writes in between.
			future := time.Now().Add(time.Hour)
			writeFile(t, path, `{"a":2}`)
			os.Chtimes(path, future, future)
		}
		return json.RawMessage(`{"command":"x"}`), true, nil
	}, false)
	if err != nil || tries != 2 {
		t.Fatalf("= %v after %d tries", err, tries)
	}
	if !strings.Contains(readTestFile(t, path), `"a": 2`) {
		t.Fatalf("the racing write was lost: %s", readTestFile(t, path))
	}
	err = editClaudeSettingsKey(path, "statusLine", func(json.RawMessage, bool) (json.RawMessage, bool, error) {
		future := time.Now().Add(time.Duration(tries) * time.Hour)
		tries++
		writeFile(t, path, `{"a":3}`)
		os.Chtimes(path, future, future)
		return json.RawMessage(`{"command":"x"}`), true, nil
	}, false)
	if !errors.Is(err, errSettingsBusy) {
		t.Fatalf("always racing = %v", err)
	}
}

func TestIsStatuslineWrapper(t *testing.T) {
	for cmd, want := range map[string]bool{
		"'/home/u/.local/share/termote/current/bin/termote' statusline":         true,
		`"C:\Users\u\AppData\Local\termote\current\bin\termote.exe" statusline`: true,
		"/opt/homebrew/opt/termote/bin/termote statusline":                      true,
		"termote-dev statusline":          true,
		"my-statusline":                   false,
		"/usr/bin/other statusline":       false,
		"'/x/termote' statusline --extra": false,
	} {
		if got := isStatuslineWrapper(cmd); got != want {
			t.Errorf("%q = %v", cmd, got)
		}
	}
}

func TestStatuslineHook(t *testing.T) {
	if runtime.GOOS == "windows" {
		t.Skip("runs the user's command with /bin/sh")
	}
	tc := newTestCLI(t, runtime.GOOS)
	claude := filepath.Join(tc.home, ".claude")
	os.MkdirAll(claude, 0o700)
	dir := canonicalDir(claude)
	s := newStatuslineRestorer(filepath.Join(tc.stateDir(), legacyStatuslineDir))
	s.mu.Lock()
	s.saveManifest(statuslineManifest{Entries: []statuslineEntry{{Dir: dir,
		StatusLine: json.RawMessage(`{"type":"command","command":"read l; echo \"mine:$l:$TERMOTE_STATUSLINE\"; exit 3"}`)}}})
	s.mu.Unlock()
	tc.in = bufio.NewReader(strings.NewReader("hello\n"))
	err := tc.cmdStatusline(nil)
	var ee *exitError
	if !errors.As(err, &ee) || ee.code != 3 {
		t.Fatalf("exit = %v", err)
	}
	if got := tc.stdout.String(); got != "mine:hello:1\n" {
		t.Fatalf("stdout = %q", got)
	}
	// Run by itself (a status line pointing back at Termote): an empty line.
	tc.stdout.Reset()
	tc.env[statuslineEnvGuard] = "1"
	if err := tc.cmdStatusline(nil); err != nil || tc.stdout.String() != "\n" {
		t.Fatalf("guarded = %v %q", err, tc.stdout.String())
	}
}

func TestStatuslineShell(t *testing.T) {
	none := func(string) string { return "" }
	noGit := func(string) (string, error) { return "", errors.New("no") }
	exists := func(p string) bool { return strings.HasSuffix(p, "bash.exe") }
	if n, a := statuslineShell("linux", none, noGit, exists); n != "/bin/sh" || a[0] != "-c" {
		t.Fatal(n, a)
	}
	git := func(string) (string, error) { return `C:\Program Files\Git\cmd\git.exe`, nil }
	if n, _ := statuslineShell("windows", none, git, exists); !strings.HasSuffix(n, `bin\bash.exe`) && !strings.HasSuffix(n, "bin/bash.exe") {
		t.Fatal(n)
	}
	env := func(k string) string {
		if k == "CLAUDE_CODE_GIT_BASH_PATH" {
			return `D:\Git\bin\bash.exe`
		}
		return ""
	}
	if n, _ := statuslineShell("windows", env, git, exists); n != `D:\Git\bin\bash.exe` {
		t.Fatal(n)
	}
	if n, _ := statuslineShell("windows", none, noGit, func(string) bool { return false }); n != "cmd.exe" {
		t.Fatal(n)
	}
}

func TestLightSavedPort(t *testing.T) {
	tc := newTestCLI(t, "linux")
	if p := tc.lightSavedPort(); p != tc.defaultPort() {
		t.Fatalf("no config = %d", p)
	}
	writeFile(t, tc.configFile(), "# x\nTERMOTE_SAVED_PASS=\"enc\"\nTERMOTE_PORT=\"7799\"\n")
	if p := tc.lightSavedPort(); p != 7799 {
		t.Fatalf("= %d", p)
	}
	tw := newTestCLI(t, "windows")
	writeFile(t, tw.configFile(), "\xef\xbb\xbf{\"Port\": 7811, \"EncryptedPass\": \"x\"}")
	if p := tw.lightSavedPort(); p != 7811 {
		t.Fatalf("windows = %d", p)
	}
}

// helperStatuslineHook is `termote statusline` with the real process
// environment (HOME, XDG_*, CLAUDE_CONFIG_DIR set by the test).
func helperStatuslineHook() {
	c := &cli{
		out:    os.Stdout,
		errOut: os.Stderr,
		in:     bufio.NewReader(os.Stdin),
		home:   os.Getenv("HOME"),
		goos:   runtime.GOOS,
		getenv: os.Getenv,
	}
	if err := c.cmdStatusline(nil); err != nil {
		os.Exit(1)
	}
}
