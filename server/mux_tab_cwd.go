package main

import (
	"context"
	"net/http"
	"path/filepath"
	"slices"
	"strings"
)

// tabDirMux is a backend whose new tab can start in a folder the client
// names (POST /api/mux/tabs cwd, caps.tabCwd). NewTabIn is NewTab, the tab's
// shell started in dir (absolute, already checked by resolveTabCwd); an
// empty dir is NewTab's own choice.
type tabDirMux interface {
	NewTabIn(ctx context.Context, groupID, name, dir string) (string, error)
}

// errTabCwdUnsupported: the backend opens no tab in a folder of the client's.
var errTabCwdUnsupported = &codedError{"unsupported", "a new tab cannot start in another folder on this backend", http.StatusNotImplemented}

// resolveTabCwd checks the folder a new tab starts in as a new group's is
// (resolveGroupCwd: absolute or ~/..., an existing directory, symlinks
// resolved, not under the files deny list, bounded by ctx) and refuses one
// inside a git dir (.git) too, as given or resolved: a shell started there
// is a mistake. As for a group or a split, this keeps mistakes out and is no
// security boundary: the shell that opens can cd anywhere.
func resolveTabCwd(ctx context.Context, cwd string, deny []string) (string, error) {
	dir, err := resolveGroupCwd(ctx, cwd, deny)
	if err != nil {
		return "", err
	}
	if inGitDir(filepath.Clean(trimCwdInput(cwd))) || inGitDir(dir) {
		return "", errCwdNotAllowed
	}
	return dir, nil
}

// inGitDir reports whether a path element of p is ".git" (any case: macOS
// and Windows file systems fold it).
func inGitDir(p string) bool {
	return slices.ContainsFunc(strings.FieldsFunc(p, func(r rune) bool { return r == '/' || r == '\\' }),
		func(e string) bool { return strings.EqualFold(e, ".git") })
}
