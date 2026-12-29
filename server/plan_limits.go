package main

import (
	"crypto/hmac"
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"io/fs"
	"log"
	"os"
	"path/filepath"
	"runtime"
	"slices"
	"sync"
	"time"
)

// Plan limits: the rate limit windows of the Claude Code and Codex accounts
// of this machine, in the overview's accounts (agent_overview.go). Two
// sources, neither of which calls a provider or reads a login:
//
//   - a Claude config dir whose status line reported within planFreshFor
//     (statusline.go, cli_statusline.go) shows that report;
//   - Codex keeps the limits its transcripts record.
//
// The directories are the server's own, never a client's: the default ones
// (CLAUDE_CONFIG_DIR and CODEX_HOME as start saved them, else ~/.claude and
// ~/.codex), and the ones the panes' agents run with, kept in a registry
// (at most planRegistryMax, for planRegistryKeep). A process in a pane can
// name any directory, so the status line (and the Claude hook) goes into
// one of those only once a signed-in browser named it.

const (
	planFreshFor     = 30 * time.Minute // the PWA's USAGE_STALE_MS
	planRegistryMax  = 16
	planRegistryKeep = 24 * time.Hour
)

// planOK is the state of an account a status line reported.
const planOK = "ok"

// planLegacyConsentFile is the consent to read the agents' logins that a
// Termote before the usage APIs were dropped kept: removed once at start.
const planLegacyConsentFile = "consent.json"

// planDir is one agent's config directory: a Claude config dir or a
// CODEX_HOME. isDefault: the default one.
type planDir struct {
	agent     string // claude | codex
	path      string
	isDefault bool
}

// id names the directory inside this server (never sent).
func (d planDir) id() string { return d.agent + "\x00" + d.path }

// key names its account to clients.
func (d planDir) key() string {
	if d.agent == "codex" {
		return accountKey(d.path)
	}
	return claudeAccountKey(d.path)
}

// claudeAccountKey names a Claude config dir's account without its path, as
// accountKey does a CODEX_HOME; the prefix keeps the two apart.
func claudeAccountKey(dir string) string {
	h := hmac.New(sha256.New, agentCursorKey)
	h.Write([]byte("claude-dir\x00" + filepath.Clean(dir)))
	return hex.EncodeToString(h.Sum(nil))[:12]
}

// canonicalDir is dir with its symlinks resolved, else cleaned: two names of
// one Claude config dir make one account.
func canonicalDir(dir string) string {
	if r, err := filepath.EvalSymlinks(dir); err == nil {
		return r
	}
	return filepath.Clean(dir)
}

// planSeen is a directory a pane's agent runs with.
type planSeen struct {
	dir planDir
	at  time.Time
}

// statuslineReading is what a Claude config dir's status line last
// reported.
type statuslineReading struct {
	windows []usageWindow
	at      time.Time
}

type planLimits struct {
	// stateDir holds statusline.json.
	stateDir      string
	home          string
	claudeDefault string
	codexDefault  string
	goos          string
	now           func() time.Time
	// statusline installs and removes the wrapper (statusline.go); nil
	// where the status line cannot report (the container).
	statusline *statuslineInstaller

	mu       sync.Mutex
	registry map[string]planSeen
	reports  map[string]statuslineReading // by canonical Claude dir
}

// newPlanLimits keeps the plan limits of the default directories
// claudeDefault and codexDefault ("" gives ~/.claude, ~/.codex).
func newPlanLimits(stateDir, home, claudeDefault, codexDefault string) *planLimits {
	if claudeDefault == "" {
		claudeDefault = filepath.Join(home, ".claude")
	}
	if codexDefault == "" {
		codexDefault = filepath.Join(home, ".codex")
	}
	return &planLimits{
		stateDir: stateDir, home: home, claudeDefault: claudeDefault, codexDefault: codexDefault,
		goos: runtime.GOOS, now: time.Now,
		registry: map[string]planSeen{},
		reports:  map[string]statuslineReading{},
	}
}

// defaultDirs are the default Claude config dir and CODEX_HOME.
func (p *planLimits) defaultDirs() []planDir {
	return []planDir{
		{agent: "claude", path: canonicalDir(p.claudeDefault), isDefault: true},
		{agent: "codex", path: filepath.Clean(p.codexDefault), isDefault: true},
	}
}

// isDefault reports whether d names a default directory.
func (p *planLimits) isDefault(agent, path string) bool {
	for _, d := range p.defaultDirs() {
		if d.agent == agent && d.path == path {
			return true
		}
	}
	return false
}

// seen records the directory a pane's agent runs with (agent claude: its
// config dir; codex: its CODEX_HOME).
func (p *planLimits) seen(agent, path string) {
	if p == nil || path == "" || !filepath.IsAbs(path) || isUNCOrDevice(path) {
		return
	}
	if agent == "claude" {
		path = canonicalDir(path)
	} else {
		path = filepath.Clean(path)
	}
	if p.isDefault(agent, path) {
		return
	}
	d := planDir{agent: agent, path: path}
	p.mu.Lock()
	defer p.mu.Unlock()
	now := p.now()
	p.pruneRegistry(now)
	if _, ok := p.registry[d.id()]; !ok && len(p.registry) >= planRegistryMax {
		oldest := ""
		for id, s := range p.registry {
			if oldest == "" || s.at.Before(p.registry[oldest].at) {
				oldest = id
			}
		}
		delete(p.registry, oldest)
	}
	p.registry[d.id()] = planSeen{dir: d, at: now}
}

func (p *planLimits) pruneRegistry(now time.Time) {
	for id, s := range p.registry {
		if now.Sub(s.at) >= planRegistryKeep {
			delete(p.registry, id)
		}
	}
}

// sortedRegistry is the registry by path, for a stable order (p.mu held).
func (p *planLimits) sortedRegistry() []planSeen {
	p.pruneRegistry(p.now())
	out := make([]planSeen, 0, len(p.registry))
	for _, s := range p.registry {
		out = append(out, s)
	}
	slices.SortFunc(out, func(a, b planSeen) int {
		if a.dir.id() < b.dir.id() {
			return -1
		}
		if a.dir.id() > b.dir.id() {
			return 1
		}
		return 0
	})
	return out
}

// accountsFor merges the status line's fresh reports into the accounts the
// transcripts gave (Codex only): a Claude account comes from its status
// line alone.
func (p *planLimits) accountsFor(transcript []overviewAccount) []overviewAccount {
	out := slices.Clone(transcript)
	for i := range out {
		out[i].Source = "transcript"
	}
	if p == nil {
		return out
	}
	at := map[string]int{}
	for i, a := range out {
		at[a.Key] = i
	}
	p.mu.Lock()
	defer p.mu.Unlock()
	now := p.now()
	paths := make([]string, 0, len(p.reports))
	for path, r := range p.reports {
		if now.Sub(r.at) < planFreshFor {
			paths = append(paths, path)
		}
	}
	slices.Sort(paths)
	for _, path := range paths {
		r := p.reports[path]
		a := overviewAccount{Key: claudeAccountKey(path), Agent: "claude", Windows: r.windows,
			UpdatedAt: r.at.UTC().Format(activityTimeFormat), State: planOK, Source: "statusline"}
		if i, ok := at[a.Key]; ok {
			out[i] = a
			continue
		}
		at[a.Key] = len(out)
		out = append(out, a)
	}
	return out
}

// report keeps what a Claude config dir's status line reported. Only a
// directory the status line was installed in counts; ok is false otherwise.
func (p *planLimits) report(dir string, windows []usageWindow) bool {
	if p == nil || p.statusline == nil || !filepath.IsAbs(dir) {
		return false
	}
	path := canonicalDir(dir)
	if !p.statusline.installedIn(path) {
		return false
	}
	p.mu.Lock()
	defer p.mu.Unlock()
	p.reports[path] = statuslineReading{windows: windows, at: p.now()}
	return true
}

// lastReport is when any status line last reported ("" for never; p.mu
// held).
func (p *planLimits) lastReport() string {
	var last time.Time
	for _, r := range p.reports {
		if r.at.After(last) {
			last = r.at
		}
	}
	if last.IsZero() {
		return ""
	}
	return last.UTC().Format(activityTimeFormat)
}

// newServePlanLimits builds the plan limits of a server: the status line can
// report only to a native one (it has the local socket).
func newServePlanLimits(cfg serveConfig) *planLimits {
	home, _ := os.UserHomeDir()
	p := newPlanLimits(cfg.PlanLimitsDir, home, cfg.ClaudeConfigDir, cfg.CodexHome)
	if cfg.PlanLimitsDir != "" {
		removeLegacyPlanConsent(cfg.PlanLimitsDir)
	}
	if cfg.LocalSocketDir != "" && cfg.PlanLimitsDir != "" {
		p.statusline = newStatuslineInstaller(cfg.PlanLimitsDir, cfg.StatuslineExe, cfg.StatuslineInstall)
	}
	return p
}

// removeLegacyPlanConsent removes, best effort, the consent file an older
// Termote kept in dir: nothing reads it any more.
func removeLegacyPlanConsent(dir string) {
	err := os.Remove(filepath.Join(dir, planLegacyConsentFile))
	if err != nil && !errors.Is(err, fs.ErrNotExist) {
		log.Printf("plan limits: could not remove the old consent file: %v", err)
	}
}

// absEnv is an environment variable naming an absolute path, else "".
func absEnv(key string) string {
	if v := os.Getenv(key); filepath.IsAbs(v) {
		return filepath.Clean(v)
	}
	return ""
}
