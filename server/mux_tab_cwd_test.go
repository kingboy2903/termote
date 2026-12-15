package main

import (
	"context"
	"encoding/json"
	"fmt"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strings"
	"testing"
)

// tabDirFake is a fakeMux whose new tab can start in a folder (tabDirMux).
type tabDirFake struct{ fakeMux }

func (f *tabDirFake) NewTabIn(_ context.Context, group, name, dir string) (string, error) {
	f.calls = append(f.calls, "new "+group+"/"+name+" in "+dir)
	return "8", f.err
}

// tabCwdRequest posts a new tab whose folder is dir.
func tabCwdRequest(t *testing.T, dir string) *http.Request {
	t.Helper()
	b, _ := json.Marshal(map[string]string{"groupId": "main", "name": "dev", "cwd": dir})
	return apiRequest("POST", "/api/mux/tabs", string(b))
}

func TestNewTabInFolder(t *testing.T) {
	home := t.TempDir()
	t.Setenv("HOME", home)
	t.Setenv("USERPROFILE", home)
	base, _ := filepath.EvalSymlinks(t.TempDir())
	ok := filepath.Join(base, "proj")
	os.Mkdir(ok, 0o755)
	os.Mkdir(filepath.Join(base, "repo"), 0o755)
	os.MkdirAll(filepath.Join(base, "repo", ".git", "hooks"), 0o755)
	os.WriteFile(filepath.Join(base, "file"), []byte("x"), 0o600)
	os.Mkdir(filepath.Join(home, ".ssh"), 0o700)
	link := filepath.Join(base, "keys")
	symlinks := os.Symlink(filepath.Join(home, ".ssh"), link) == nil

	f := &tabDirFake{}
	h := newTestHandler(t, f)
	rec := serve(h, tabCwdRequest(t, ok+string(filepath.Separator)))
	if rec.Code != http.StatusOK || decodeBody(t, rec)["id"] != "8" {
		t.Fatalf("allowed folder: %d %s", rec.Code, rec.Body)
	}
	if want := "new main/dev in " + ok; len(f.calls) != 1 || f.calls[0] != want {
		t.Errorf("calls = %v, want [%s]", f.calls, want)
	}

	cases := []struct {
		name, dir string
		status    int
		code      string
	}{
		{"relative", "proj", 400, "invalid_cwd"},
		{"parent relative", "../proj", 400, "invalid_cwd"},
		{"missing", filepath.Join(base, "nope"), 400, "not_found"},
		{"a file", filepath.Join(base, "file"), 409, "not_directory"},
		{"git dir", filepath.Join(base, "repo", ".git"), 403, "not_allowed"},
		{"inside a git dir", filepath.Join(base, "repo", ".git", "hooks"), 403, "not_allowed"},
		{"ssh keys", filepath.Join(home, ".ssh"), 403, "not_allowed"},
	}
	if symlinks {
		cases = append(cases, struct {
			name, dir string
			status    int
			code      string
		}{"symlink to ssh keys", link, 403, "not_allowed"})
	}
	for _, c := range cases {
		t.Run(c.name, func(t *testing.T) {
			f.calls = nil
			rec := serve(h, tabCwdRequest(t, c.dir))
			var body struct{ Code, Error string }
			json.Unmarshal(rec.Body.Bytes(), &body)
			if rec.Code != c.status || body.Code != c.code {
				t.Errorf("%s: %d %s, want %d %s", c.dir, rec.Code, rec.Body, c.status, c.code)
			}
			if strings.Contains(body.Error, base) || strings.Contains(body.Error, home) {
				t.Errorf("the error names the path: %q", body.Error)
			}
			if len(f.calls) != 0 {
				t.Errorf("the backend was asked: %v", f.calls)
			}
		})
	}
}

func TestNewTabWithoutFolderUnchanged(t *testing.T) {
	f := &tabDirFake{}
	rec := serve(newTestHandler(t, f), apiRequest("POST", "/api/mux/tabs", `{"groupId":"main","name":"dev","cwd":"  "}`))
	if rec.Code != http.StatusOK || len(f.calls) != 1 || f.calls[0] != "new main/dev" {
		t.Errorf("no folder: %d %v, want NewTab", rec.Code, f.calls)
	}
}

func TestNewTabFolderUnsupported(t *testing.T) {
	f := &fakeMux{}
	rec := serve(newTestHandler(t, f), tabCwdRequest(t, t.TempDir()))
	var body struct{ Code string }
	json.Unmarshal(rec.Body.Bytes(), &body)
	if rec.Code != http.StatusNotImplemented || body.Code != "unsupported" || len(f.calls) != 0 {
		t.Errorf("a backend without folders: %d %s %v", rec.Code, rec.Body, f.calls)
	}
}

func TestCapsTabCwd(t *testing.T) {
	for _, c := range []struct {
		m    Mux
		want bool
	}{{&tabDirFake{}, true}, {&fakeMux{}, false}} {
		rec := serve(newTestHandler(t, c.m), apiRequest("GET", "/api/mux/snapshot", ""))
		var snap Snapshot
		json.Unmarshal(rec.Body.Bytes(), &snap)
		if snap.Caps.TabCwd != c.want {
			t.Errorf("%T: tabCwd = %v, want %v", c.m, snap.Caps.TabCwd, c.want)
		}
	}
}

func TestInGitDir(t *testing.T) {
	for p, want := range map[string]bool{
		"/r/.git": true, "/r/.git/hooks": true, `C:\r\.GIT\x`: true, "/r/.github": false,
		"/r/a.git": false, "/r/x": false, "~/.git": true,
	} {
		if got := inGitDir(p); got != want {
			t.Errorf("inGitDir(%q) = %v, want %v", p, got, want)
		}
	}
}

func TestHerdrNewTabIn(t *testing.T) {
	f := newFakeHerdr(t)
	m := newTestHerdrMux(t, f)
	if _, err := m.NewTabIn(context.Background(), "wR", "notes", "/w/a b"); err != nil {
		t.Fatal(err)
	}
	if p := f.lastParams(t, "tab.create"); p["cwd"] != "/w/a b" || p["label"] != "notes" || p["focus"] != false {
		t.Errorf("tab.create params = %v", p)
	}
	if _, err := m.NewTab(context.Background(), "wR", "x"); err != nil {
		t.Fatal(err)
	}
	if p := f.lastParams(t, "tab.create"); p["cwd"] != nil {
		t.Errorf("NewTab sent a cwd: %v", p)
	}
}

func TestZellijNewTabIn(t *testing.T) {
	log := useFakeZellij(t, map[string]string{
		"list-tabs":    "0\n" + `[{"tab_id":0,"position":0}]`,
		"list-tabs.3":  "0\n" + `[{"tab_id":0,"position":0},{"tab_id":5,"position":1}]`,
		"list-clients": fakeZellijClient,
		"new-tab":      "0\n5\n",
		"list-panes":   "0\n" + `[{"id":0,"is_plugin":false,"tab_id":0},{"id":3,"is_plugin":false,"tab_id":5}]`,
	})
	m := newTestZellijMux()
	id, err := m.NewTabIn(t.Context(), zellijGroupID("main"), "dev", "/r/a b")
	if err != nil || id != zellijTabID("main", 5) {
		t.Fatalf("NewTabIn = %q %v", id, err)
	}
	if !strings.Contains(log(), "--name=dev --cwd=/r/a b") {
		t.Errorf("argv:\n%s", log())
	}
}

func TestHcNewTabIn(t *testing.T) {
	s := newHcSim(t)
	ctx := ctx5s(t)
	if _, err := s.m.NewTabIn(ctx, "sp1", "", "/w/x"); err != nil {
		t.Fatal(err)
	}
	if _, err := s.m.NewTab(ctx, "sp1", ""); err != nil {
		t.Fatal(err)
	}
	runs := s.runCalls()
	if len(runs) != 2 || runs[0]["cwd"] != "/w/x" || runs[1]["cwd"] == "/w/x" {
		t.Errorf("runs = %v; the first in /w/x, the second in the space's folder", runs)
	}
}

func TestPsmuxNewTabInRefusesHash(t *testing.T) {
	orig := tmuxIsPsmux
	tmuxIsPsmux = true
	t.Cleanup(func() { tmuxIsPsmux = orig })
	if _, err := (tmuxMux{}).NewTabIn(context.Background(), "main", "x", `C:\a#b`); err != errInvalidCwd {
		t.Errorf("psmux with '#' = %v, want invalid_cwd", err)
	}
}

// A real tmux on a private socket: a new tab starts in a folder whose name
// holds a format, read back as the pane's path, and NewTab still opens one.
func TestTmuxNewTabInReal(t *testing.T) {
	if _, err := exec.LookPath("tmux"); err != nil || runtime.GOOS != "linux" {
		t.Skip("needs tmux on Linux")
	}
	if _, err := exec.LookPath("bash"); err != nil {
		t.Skip("needs bash")
	}
	origSocket, origSession := tmuxSocket, tmuxSession
	tmuxSocket = filepath.Join(shortTempDir(t), "tmux.sock")
	tmuxSession = fmt.Sprintf("termote-tabcwd-%d", os.Getpid())
	t.Cleanup(func() {
		tmuxCmd(context.Background(), "kill-server").Run()
		tmuxSocket, tmuxSession = origSocket, origSession
	})
	ctx := context.Background()
	if err := tmuxCmd(ctx, "-f", "/dev/null", "new-session", "-d", "-s", tmuxSession, "bash --norc --noprofile").Run(); err != nil {
		t.Fatal(err)
	}
	base, _ := filepath.EvalSymlinks(t.TempDir())
	dir := filepath.Join(base, "a #{pane_id} #(touch x) dir")
	os.Mkdir(dir, 0o755)
	tm := tmuxMux{}
	id, err := tm.NewTabIn(ctx, tmuxSession, "dev", dir)
	if err != nil {
		t.Fatal(err)
	}
	// Read once the shell runs: before, the pane's process is tmux's fork.
	waitUntil(t, "the pane's path", func() bool {
		out, err := tmuxCmd(ctx, "display-message", "-p", "-t", tmuxSession+":"+id, "#{pane_current_path}").Output()
		return err == nil && strings.TrimSpace(string(out)) == dir
	})
	if _, err := os.Stat(filepath.Join(base, "x")); err == nil {
		t.Error("tmux ran the #() in the folder's name")
	}
	if _, err := tm.NewTab(ctx, tmuxSession, "plain"); err != nil {
		t.Errorf("NewTab: %v", err)
	}
}
