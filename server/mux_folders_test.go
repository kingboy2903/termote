package main

import (
	"encoding/json"
	"fmt"
	"net/http"
	"net/url"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"testing"
)

// foldersGet asks for the folders of p.
func foldersGet(h http.Handler, p string) (int, folderList, string) {
	rec := serve(h, apiRequest("GET", "/api/mux/folders?path="+url.QueryEscape(p), ""))
	var l folderList
	var e struct{ Code, Error string }
	json.Unmarshal(rec.Body.Bytes(), &l)
	json.Unmarshal(rec.Body.Bytes(), &e)
	return rec.Code, l, e.Code + " " + e.Error
}

func folderNames(l folderList) []string {
	var out []string
	for _, f := range l.Folders {
		out = append(out, f.Name)
	}
	return out
}

func TestFoldersList(t *testing.T) {
	home, _ := filepath.EvalSymlinks(t.TempDir())
	t.Setenv("HOME", home)
	t.Setenv("USERPROFILE", home)
	for _, d := range []string{"proj", "Beta", "alpha", ".config", ".ssh", ".gnupg", "repo/.git/hooks", "repo/src"} {
		os.MkdirAll(filepath.Join(home, d), 0o755)
	}
	os.WriteFile(filepath.Join(home, "notes.txt"), []byte("x"), 0o600)
	symlinks := os.Symlink(filepath.Join(home, "proj"), filepath.Join(home, "proj-link")) == nil &&
		os.Symlink(filepath.Join(home, ".ssh"), filepath.Join(home, "keys")) == nil &&
		os.Symlink(filepath.Join(home, "notes.txt"), filepath.Join(home, "file-link")) == nil
	h := newTestHandler(t, &fakeMux{})

	code, l, msg := foldersGet(h, "~")
	if code != http.StatusOK {
		t.Fatalf("~: %d %s", code, msg)
	}
	want := []string{"alpha", "Beta", "proj", "repo", ".config"}
	if symlinks {
		want = []string{"alpha", "Beta", "proj", "proj-link", "repo", ".config"}
	}
	if got := folderNames(l); !slices.Equal(got, want) {
		t.Errorf("folders of ~ = %v, want %v (no file, no .ssh/.gnupg, no link to them, hidden last)", got, want)
	}
	if l.Path != home || l.Home != home || l.Parent != filepath.Dir(home) || len(l.Roots) == 0 {
		t.Errorf("path %q home %q parent %q roots %v", l.Path, l.Home, l.Parent, l.Roots)
	}
	if !l.Folders[len(l.Folders)-1].Hidden || l.Folders[0].Hidden {
		t.Errorf("hidden flags: %+v", l.Folders)
	}

	// .git is neither listed nor listable.
	if _, l, _ := foldersGet(h, filepath.Join(home, "repo")); !slices.Equal(folderNames(l), []string{"src"}) {
		t.Errorf("folders of repo = %v, want [src]", folderNames(l))
	}

	// A root has no parent.
	root := "/"
	if len(l.Roots) > 0 {
		root = l.Roots[0]
	}
	if code, l, msg := foldersGet(h, root); code != http.StatusOK || l.Parent != "" {
		t.Errorf("root %s: %d %s parent %q", root, code, msg, l.Parent)
	}

	cases := []struct {
		name, path string
		status     int
		code       string
	}{
		{"relative", "proj", 400, "invalid_path"},
		{"missing", filepath.Join(home, "nope"), 400, "not_found"},
		{"a file", filepath.Join(home, "notes.txt"), 409, "not_directory"},
		{"ssh keys", filepath.Join(home, ".ssh"), 403, "not_allowed"},
		{"git dir", filepath.Join(home, "repo", ".git"), 403, "not_allowed"},
		{"inside a git dir", filepath.Join(home, "repo", ".git", "hooks"), 403, "not_allowed"},
	}
	if symlinks {
		cases = append(cases, struct {
			name, path string
			status     int
			code       string
		}{"symlink to ssh keys", filepath.Join(home, "keys"), 403, "not_allowed"})
	}
	for _, c := range cases {
		code, _, msg := foldersGet(h, c.path)
		if code != c.status || !strings.HasPrefix(msg, c.code+" ") {
			t.Errorf("%s: %d %s, want %d %s", c.name, code, msg, c.status, c.code)
		}
		if strings.Contains(msg, home) {
			t.Errorf("%s: the error names the path: %q", c.name, msg)
		}
	}
	if symlinks {
		if code, l, msg := foldersGet(h, filepath.Join(home, "proj-link")); code != http.StatusOK || l.Path != filepath.Join(home, "proj") {
			t.Errorf("symlink to a folder: %d %s path %q", code, msg, l.Path)
		}
	}
}

func TestFoldersTruncated(t *testing.T) {
	dir, _ := filepath.EvalSymlinks(t.TempDir())
	for i := range foldersMax + 5 {
		os.Mkdir(filepath.Join(dir, fmt.Sprintf("d%05d", i)), 0o755)
	}
	l, err := readFolders(dir, nil)
	if err != nil || len(l.Folders) != foldersMax || !l.Truncated || l.Folders[0].Name != "d00000" {
		t.Errorf("%d folders, truncated %v, first %q, err %v", len(l.Folders), l.Truncated, l.Folders[0].Name, err)
	}
}

func TestFoldersRefusedToViewOnlyAndOtherSites(t *testing.T) {
	h, _ := newRoleHandler(t, &fakeMux{}, false)
	rec := serve(h, viewRequest("GET", "/api/mux/folders?path=~", ""))
	assertViewOnly(t, "view-only folders", rec)

	full := newTestHandler(t, &fakeMux{})
	for _, set := range []func(*http.Request){
		func(r *http.Request) { r.Header.Set("Sec-Fetch-Site", "cross-site") },
		func(r *http.Request) { r.Header.Set("Origin", "https://evil.example") },
	} {
		req := apiRequest("GET", "/api/mux/folders?path=~", "")
		set(req)
		if rec := serve(full, req); rec.Code != http.StatusForbidden {
			t.Errorf("another site's read: %d %s", rec.Code, rec.Body)
		}
	}
	if rec := serve(full, apiRequest("POST", "/api/mux/folders?path=~", "{}")); rec.Code != http.StatusMethodNotAllowed {
		t.Errorf("POST: %d", rec.Code)
	}
	if rec := serve(full, apiRequest("GET", "/api/mux/folders?path=~", "")); rec.Header().Get("Cache-Control") != "no-store" {
		t.Errorf("Cache-Control = %q", rec.Header().Get("Cache-Control"))
	}
}

func TestCapsFolders(t *testing.T) {
	rec := serve(newTestHandler(t, &fakeMux{}), apiRequest("GET", "/api/mux/snapshot", ""))
	var snap Snapshot
	json.Unmarshal(rec.Body.Bytes(), &snap)
	if !snap.Caps.Folders {
		t.Error("caps.folders off for a full client")
	}
	h, _ := newRoleHandler(t, &fakeMux{}, false)
	rec = serve(h, viewRequest("GET", "/api/mux/snapshot", ""))
	snap = Snapshot{}
	json.Unmarshal(rec.Body.Bytes(), &snap)
	if snap.Caps.Folders {
		t.Error("caps.folders on for a view-only client")
	}
}
