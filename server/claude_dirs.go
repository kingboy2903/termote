package main

import (
	"crypto/hmac"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"log"
	"net/http"
	"os"
	"path/filepath"
	"slices"
	"sync"
	"time"
)

// The Claude config dirs Termote may edit a settings.json in, for the
// Claude Code questions hook (claude_hook_routes.go): the default one
// (CLAUDE_CONFIG_DIR as start saved it, else ~/.claude) and the ones the
// panes' agents run with, kept in a registry (at most claudeDirsMax, for
// claudeDirsKeep). The directories are the server's own, never a client's:
// a process in a pane can name any directory, so the hook goes into one of
// those only once a signed-in browser named it.

const (
	claudeDirsMax  = 16
	claudeDirsKeep = 24 * time.Hour
	// claudeSettingsBody bounds a request that turns the hook on or off.
	claudeSettingsBody = 4 << 10
)

// errSettingsTooLarge: a request body over its limit (the code the plan
// limits routes answered with, which the PWA maps).
var errSettingsTooLarge = &codedError{"plan_limits_too_large", "the request body is too large", http.StatusRequestEntityTooLarge}

// claudeDirKey names a Claude config dir to clients without its path.
func claudeDirKey(dir string) string {
	h := hmac.New(sha256.New, agentCursorKey)
	h.Write([]byte("claude-dir\x00" + filepath.Clean(dir)))
	return hex.EncodeToString(h.Sum(nil))[:12]
}

// canonicalDir is dir with its symlinks resolved, else cleaned: two names of
// one Claude config dir make one.
func canonicalDir(dir string) string {
	if r, err := filepath.EvalSymlinks(dir); err == nil {
		return r
	}
	return filepath.Clean(dir)
}

type claudeDirs struct {
	claudeDefault string
	// codexDefault: the default CODEX_HOME (agentAPI.codexEnv).
	codexDefault string
	now          func() time.Time

	mu       sync.Mutex
	registry map[string]time.Time // canonical dir: last seen
}

// newClaudeDirs keeps the dirs besides the defaults claudeDefault and
// codexDefault ("" gives ~/.claude, ~/.codex).
func newClaudeDirs(home, claudeDefault, codexDefault string) *claudeDirs {
	if claudeDefault == "" {
		claudeDefault = filepath.Join(home, ".claude")
	}
	if codexDefault == "" {
		codexDefault = filepath.Join(home, ".codex")
	}
	return &claudeDirs{claudeDefault: claudeDefault, codexDefault: codexDefault, now: time.Now,
		registry: map[string]time.Time{}}
}

// newServeClaudeDirs builds a server's, from the dirs start saved.
func newServeClaudeDirs(cfg serveConfig) *claudeDirs {
	home, _ := os.UserHomeDir()
	return newClaudeDirs(home, cfg.ClaudeConfigDir, cfg.CodexHome)
}

// seen records the config dir a pane's Claude Code runs with.
func (p *claudeDirs) seen(path string) {
	if p == nil || path == "" || !filepath.IsAbs(path) || isUNCOrDevice(path) {
		return
	}
	path = canonicalDir(path)
	if path == p.claudeDefaultDir() {
		return
	}
	p.mu.Lock()
	defer p.mu.Unlock()
	now := p.now()
	p.prune(now)
	if _, ok := p.registry[path]; !ok && len(p.registry) >= claudeDirsMax {
		oldest := ""
		for dir, at := range p.registry {
			if oldest == "" || at.Before(p.registry[oldest]) {
				oldest = dir
			}
		}
		delete(p.registry, oldest)
	}
	p.registry[path] = now
}

func (p *claudeDirs) prune(now time.Time) {
	for dir, at := range p.registry {
		if now.Sub(at) >= claudeDirsKeep {
			delete(p.registry, dir)
		}
	}
}

// claudePaneDirs are the Claude config dirs the panes run with, besides
// the default one, by path.
func (p *claudeDirs) claudePaneDirs() []string {
	if p == nil {
		return nil
	}
	p.mu.Lock()
	defer p.mu.Unlock()
	p.prune(p.now())
	out := make([]string, 0, len(p.registry))
	for dir := range p.registry {
		out = append(out, dir)
	}
	slices.Sort(out)
	return out
}

// claudeDefaultDir is the default Claude config dir ("" without one).
func (p *claudeDirs) claudeDefaultDir() string {
	if p == nil {
		return ""
	}
	return canonicalDir(p.claudeDefault)
}

// absEnv is an environment variable naming an absolute path, else "".
func absEnv(key string) string {
	if v := os.Getenv(key); filepath.IsAbs(v) {
		return filepath.Clean(v)
	}
	return ""
}

// claudeDirView is a Claude config dir as a client sees it: its path only
// for one claudeDirsMaySee lets see it.
type claudeDirView struct {
	Key   string `json:"key"`
	Agent string `json:"agent"`
	Name  string `json:"name,omitempty"`
}

// claudeDirsToggle turns a settings.json change on or off: dirs names the
// panes' dirs (by key) a browser confirms.
type claudeDirsToggle struct {
	Enabled *bool    `json:"enabled"`
	Dirs    []string `json:"dirs"`
}

// claudeDirResult is what turning it on or off did in one dir.
type claudeDirResult struct {
	Key     string `json:"key"`
	Name    string `json:"name,omitempty"`
	Outcome string `json:"outcome"`
}

// claudeSettingsMayChange: the client may turn the Claude hook on: a full
// browser signed in here (a password session or a paired device), or
// through another Termote one signed in there (canGrant). Changing Claude's
// settings.json is the user's say in the PWA, never an agent's: the CLI over
// the local socket or Basic auth, which any process of the user's can reach,
// and a server without sign-in never turn it on. Turning it off is any full
// client's (requireWriteRole).
func claudeSettingsMayChange(r *http.Request) bool { return canGrant(r) }

// claudeDirsMaySee: the client sees the config dirs' paths: a full one here
// (the CLI included, whose user can read the same files), and through
// another Termote a browser signed in there.
func claudeDirsMaySee(r *http.Request) bool {
	if isViewOnly(r) {
		return false
	}
	a, _ := authFrom(r.Context())
	return (a.Kind != authMachine && !isBridge(r.Context())) || signedInBrowserOrigin(a.OriginAuth)
}

// decodeLimitedBody reads a JSON body of at most limit bytes into v.
func decodeLimitedBody(w http.ResponseWriter, r *http.Request, v any, limit int64) bool {
	r.Body = http.MaxBytesReader(w, r.Body, limit)
	if err := json.NewDecoder(r.Body).Decode(v); err != nil {
		if errors.As(err, new(*http.MaxBytesError)) {
			writeCoded(w, errSettingsTooLarge)
		} else {
			jsonError(w, "invalid JSON body", http.StatusBadRequest)
		}
		return false
	}
	return true
}

// writeSettingsError answers err: its code when it has one, else a generic
// error with the details logged only.
func writeSettingsError(w http.ResponseWriter, err error) {
	var ce *codedError
	if errors.As(err, &ce) {
		writeCoded(w, ce)
		return
	}
	log.Printf("claude settings: %v", err)
	jsonErrorCode(w, "plan_limits_failed", "Claude Code's settings could not be changed", http.StatusInternalServerError)
}

// settingsErrorCode is err's code, for one directory's outcome.
func settingsErrorCode(err error) string {
	var ce *codedError
	if errors.As(err, &ce) {
		return ce.code
	}
	log.Printf("claude settings: %v", err)
	return "plan_limits_failed"
}
