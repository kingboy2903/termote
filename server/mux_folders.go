package main

import (
	"context"
	"errors"
	"io"
	"log"
	"net/http"
	"os"
	"path/filepath"
	"slices"
	"strings"
)

// The folder list (GET /api/mux/folders?path=..., caps.folders) is what a
// client's "start in" picker browses: the sub-folders of one folder by
// absolute path, by name only, so the user can walk from the session's
// folder to any other one and start a new tab there (POST /api/mux/tabs
// cwd). It names no file, reads no content and changes nothing.
//
// The folder is checked as a new tab's (resolveTabCwd: absolute or ~/...,
// an existing directory, symlinks resolved, neither form under the files
// deny list nor inside a .git dir). An entry is listed only when it passes
// the same checks: a denied folder (~/.ssh in ~'s list) and .git are left
// out, and a symlink is listed only when its target is a folder that passes
// them. Like the new tab's folder, this keeps a mistake out and is no
// security boundary: a full client can open a shell, and the shell can list
// any folder. A view-only client gets nothing (403 view_only), as it opens no
// tab.

const (
	// foldersMax entries are listed, the first by name; foldersScanMax
	// directory entries are read at most (files included), so a folder of a
	// million files answers in bounded time.
	foldersMax     = 2000
	foldersScanMax = 20000
)

var (
	errFolderPath         = &codedError{"invalid_path", "the folder must be an absolute path or ~/... on this host", http.StatusBadRequest}
	errFoldersUnsupported = &codedError{"unsupported", "folders cannot be listed on this server", http.StatusNotImplemented}
)

// folderEntry is one sub-folder. Hidden: its name starts with a dot.
type folderEntry struct {
	Name   string `json:"name"`
	Hidden bool   `json:"hidden,omitempty"`
}

// folderList is the answer: Path the folder listed (resolved, absolute),
// Parent the one above it ("" at a root), Home the server user's home,
// Roots where a walk up ends ("/" or the drive roots on Windows), Folders
// its sub-folders (the visible ones first, each part by name, any case) and
// Truncated when more were left out.
type folderList struct {
	Path      string        `json:"path"`
	Parent    string        `json:"parent"`
	Home      string        `json:"home"`
	Roots     []string      `json:"roots"`
	Folders   []folderEntry `json:"folders"`
	Truncated bool          `json:"truncated,omitempty"`
}

// folderListHandler serves GET /api/mux/folders.
func folderListHandler(agent *agentAPI) http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		if !requireMethod(w, r, http.MethodGet) || !requireWriteRole(w, r) {
			return
		}
		// A read naming folders: another site's page gets nothing
		// (writeGuard lets GETs by).
		if msg := crossSiteRejection(agent.allowed, r); msg != "" {
			jsonError(w, msg, http.StatusForbidden)
			return
		}
		w.Header().Set("Cache-Control", "no-store")
		if agent.files == nil {
			jsonErrorCode(w, errFoldersUnsupported.code, errFoldersUnsupported.msg, errFoldersUnsupported.status)
			return
		}
		ctx, cancel := context.WithTimeout(r.Context(), muxTimeout)
		defer cancel()
		list, err := listFolders(ctx, r.URL.Query().Get("path"), agent.files.deny)
		if err != nil {
			var ce *codedError
			if !errors.As(err, &ce) {
				log.Printf("folders: %v", err)
				ce = errCwdNotAllowed
			}
			if ce == errInvalidCwd {
				ce = errFolderPath
			}
			jsonErrorCode(w, ce.code, ce.msg, ce.status)
			return
		}
		jsonOK(w, list)
	}
}

// listFolders resolves p as a new tab's folder and lists its sub-folders,
// bounded by ctx (busy: a hung mount).
func listFolders(ctx context.Context, p string, deny []string) (folderList, error) {
	dir, err := resolveTabCwd(ctx, p, deny)
	if err != nil {
		return folderList{}, err
	}
	type result struct {
		list folderList
		err  error
	}
	done := make(chan result, 1)
	go func() {
		l, err := readFolders(dir, deny)
		done <- result{l, err}
	}()
	select {
	case r := <-done:
		return r.list, r.err
	case <-ctx.Done():
		return folderList{}, errCwdBusy
	}
}

// readFolders lists dir (resolved and checked) as folderList says.
func readFolders(dir string, deny []string) (folderList, error) {
	home, _ := os.UserHomeDir()
	l := folderList{Path: dir, Home: home, Roots: folderRoots(), Folders: []folderEntry{}}
	if up := filepath.Dir(dir); up != dir {
		l.Parent = up
	}
	f, err := os.Open(dir)
	if err != nil {
		return folderList{}, err
	}
	defer f.Close()
	scanned := 0
	for scanned < foldersScanMax {
		ents, err := f.ReadDir(256)
		scanned += len(ents)
		for _, e := range ents {
			if listableFolder(dir, e, deny) {
				l.Folders = append(l.Folders, folderEntry{Name: e.Name(), Hidden: strings.HasPrefix(e.Name(), ".")})
			}
		}
		if errors.Is(err, io.EOF) || len(ents) == 0 {
			break
		}
		if err != nil {
			return folderList{}, err
		}
	}
	if scanned >= foldersScanMax {
		l.Truncated = true
	}
	sortFolders(l.Folders)
	if len(l.Folders) > foldersMax {
		l.Folders, l.Truncated = l.Folders[:foldersMax], true
	}
	return l, nil
}

// listableFolder reports whether e, in dir, is a folder a new tab could
// start in: a directory (or a symlink to one) named other than .git, under
// no denied dir as given or resolved, and not resolving into a .git dir.
func listableFolder(dir string, e os.DirEntry, deny []string) bool {
	if strings.EqualFold(e.Name(), ".git") {
		return false
	}
	p := filepath.Join(dir, e.Name())
	real := p
	switch {
	case e.Type()&os.ModeSymlink != 0:
		r, err := filepath.EvalSymlinks(p)
		if err != nil {
			return false
		}
		info, err := os.Stat(r)
		if err != nil || !info.IsDir() || inGitDir(r) {
			return false
		}
		real = r
	case !e.IsDir():
		return false
	}
	for _, d := range deny {
		if underDir(d, p) || underDir(d, real) {
			return false
		}
	}
	return true
}

// sortFolders puts the visible folders first, then the hidden ones, each
// part by name in any case (then exactly, so the order is stable).
func sortFolders(fs []folderEntry) {
	slices.SortFunc(fs, func(a, b folderEntry) int {
		if a.Hidden != b.Hidden {
			if a.Hidden {
				return 1
			}
			return -1
		}
		if c := strings.Compare(strings.ToLower(a.Name), strings.ToLower(b.Name)); c != 0 {
			return c
		}
		return strings.Compare(a.Name, b.Name)
	})
}
