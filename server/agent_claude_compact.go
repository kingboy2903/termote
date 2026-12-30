package main

import (
	"encoding/json"
	"math"
	"path/filepath"
	"strconv"
	"strings"
)

// Claude Code (from 2.1.3xx) compacts a conversation when its context
// reaches the auto-compact window, which can be smaller than the model's,
// and its own context percentage (the status line's used_percentage) is
// measured against that window. The window is, highest first:
//
//   - CLAUDE_CODE_AUTO_COMPACT_WINDOW, from the `env` of its settings (they
//     override the process's own) or the process's environment: tokens,
//     "400k" or "1m"; below 100k reads as 100k, anything unparsable as unset;
//   - autoCompactWindow of its settings, per model (modelSettings.<model>,
//     where /autocompact saves it) or for every model, user, then project,
//     then local settings, a layer that sets the top-level key replacing
//     every per-model value of the layers below it; "auto" or no value
//     keeps the model's default;
//   - else a default Anthropic's server may choose ("auto"), which no file
//     on this machine records.
//
// Every window is capped at the model's. Managed (organization) settings
// are not read, nor a window Anthropic's server chose: the model's stands
// then.

const (
	// claudeCompactMin: Claude Code reads a smaller window as this.
	claudeCompactMin int64 = 100_000
	// claudeSettingsMax caps a settings file read for the window.
	claudeSettingsMax = 1 << 20
	// claudeTokensMax bounds a window read from the settings.
	claudeTokensMax int64 = 100_000_000
)

// claudeCompactEnvName is the variable that sets Claude Code's window.
const claudeCompactEnvName = "CLAUDE_CODE_AUTO_COMPACT_WINDOW"

// parseClaudeCompactEnv reads CLAUDE_CODE_AUTO_COMPACT_WINDOW as Claude Code
// does: a whole number of tokens, or a number followed by k or m; below the
// minimum reads as the minimum; 0 when unset or unusable.
func parseClaudeCompactEnv(v string) int64 {
	v = strings.TrimSpace(v)
	if v == "" {
		return 0
	}
	mult := 0.0
	switch strings.ToLower(v[len(v)-1:]) {
	case "k":
		mult = 1_000
	case "m":
		mult = 1_000_000
	}
	var n float64
	if mult == 0 {
		f, err := strconv.ParseFloat(v, 64)
		if err != nil {
			return 0
		}
		n = f
	} else {
		f, err := strconv.ParseFloat(strings.TrimSpace(v[:len(v)-1]), 64)
		if err != nil {
			return 0
		}
		n = f * mult
	}
	n = math.Round(n)
	if math.IsNaN(n) || n < 1 || n > float64(claudeTokensMax) {
		return 0
	}
	return max(int64(n), claudeCompactMin)
}

// claudeCompactValue is one autoCompactWindow of a settings file: set says
// the key holds a usable value, tokens 0 is "auto".
type claudeCompactValue struct {
	set    bool
	tokens int64
}

func parseClaudeCompactValue(raw json.RawMessage) claudeCompactValue {
	if len(raw) == 0 {
		return claudeCompactValue{}
	}
	var s string
	if json.Unmarshal(raw, &s) == nil {
		if s == "auto" {
			return claudeCompactValue{set: true}
		}
		return claudeCompactValue{}
	}
	var n float64
	if json.Unmarshal(raw, &n) != nil || n != math.Trunc(n) || n < float64(claudeCompactMin) || n > float64(claudeTokensMax) {
		return claudeCompactValue{}
	}
	return claudeCompactValue{set: true, tokens: int64(n)}
}

// claudeSettingsLayer is what one settings file says about the window.
type claudeSettingsLayer struct {
	env     string // its env's CLAUDE_CODE_AUTO_COMPACT_WINDOW, "" when unset
	top     claudeCompactValue
	byModel map[string]claudeCompactValue // keyed by claudeModelKey
}

func parseClaudeSettingsLayer(b []byte) (claudeSettingsLayer, bool) {
	var f struct {
		Env               map[string]any  `json:"env"`
		AutoCompactWindow json.RawMessage `json:"autoCompactWindow"`
		ModelSettings     map[string]struct {
			AutoCompactWindow json.RawMessage `json:"autoCompactWindow"`
		} `json:"modelSettings"`
	}
	if json.Unmarshal(b, &f) != nil {
		return claudeSettingsLayer{}, false
	}
	l := claudeSettingsLayer{top: parseClaudeCompactValue(f.AutoCompactWindow), byModel: map[string]claudeCompactValue{}}
	switch v := f.Env[claudeCompactEnvName].(type) {
	case string:
		l.env = v
	case float64:
		l.env = strconv.FormatFloat(v, 'f', -1, 64)
	}
	// A key already in Claude Code's own spelling wins over another
	// spelling of the same model.
	for k, m := range f.ModelSettings {
		v := parseClaudeCompactValue(m.AutoCompactWindow)
		if !v.set {
			continue
		}
		key := claudeModelKey(k)
		if _, seen := l.byModel[key]; !seen || k == key {
			l.byModel[key] = v
		}
	}
	return l, true
}

// claudeModelKey is a model id as modelSettings keys it: the family and
// version (claude-opus-5-5), without a [1m], a date or a provider's
// spelling; an id it cannot read, lowercased.
func claudeModelKey(model string) string {
	m := strings.TrimSuffix(strings.ToLower(strings.TrimSpace(model)), "[1m]")
	g := claudeModelRe.FindStringSubmatch(m)
	if g == nil {
		return m
	}
	key := "claude-" + g[1] + "-" + g[2]
	if g[3] != "" {
		key += "-" + g[3]
	}
	return key
}

// claudeCompactConfigured is the window the settings and the environment
// give model, from the layers lowest first (user, project, local) and the
// process's CLAUDE_CODE_AUTO_COMPACT_WINDOW; 0 when they set none.
func claudeCompactConfigured(layers []claudeSettingsLayer, procEnv, model string) int64 {
	env := procEnv
	for _, l := range layers {
		if strings.TrimSpace(l.env) != "" {
			env = l.env
		}
	}
	if w := parseClaudeCompactEnv(env); w > 0 {
		return w
	}
	var def claudeCompactValue
	byModel := map[string]claudeCompactValue{}
	for _, l := range layers {
		if l.top.set {
			def, byModel = l.top, map[string]claudeCompactValue{}
		}
		for k, v := range l.byModel {
			byModel[k] = v
		}
	}
	if v, ok := byModel[claudeModelKey(model)]; ok {
		return v.tokens
	}
	return def.tokens
}

// claudeSettingsLayers reads the settings files of a Claude Code session,
// lowest first: <claudeDir>/settings.json, then <cwd>/.claude/settings.json
// and settings.local.json. A missing or unreadable file is skipped; only
// absolute paths are read.
func claudeSettingsLayers(claudeDir, cwd string) []claudeSettingsLayer {
	var paths []string
	if filepath.IsAbs(claudeDir) {
		paths = append(paths, filepath.Join(claudeDir, "settings.json"))
	}
	if filepath.IsAbs(cwd) {
		paths = append(paths, filepath.Join(cwd, ".claude", "settings.json"), filepath.Join(cwd, ".claude", "settings.local.json"))
	}
	var layers []claudeSettingsLayer
	for _, p := range paths {
		b, err := readSmallRegular(p, claudeSettingsMax)
		if err != nil {
			continue
		}
		if l, ok := parseClaudeSettingsLayer(b); ok {
			layers = append(layers, l)
		}
	}
	return layers
}

// claudeCompactWindow is the window a Claude session compacts at, given the
// model's window and what its settings and environment set (0: none),
// capped at the model's. 0: the model's window stands.
func claudeCompactWindow(modelWindow, configured int64) int64 {
	if configured > 0 {
		return min(configured, modelWindow)
	}
	return 0
}

// applyClaudeCompact measures a Claude pane's context against the window
// its session compacts at, when that is below the model's window. cwd is
// the session's working directory, from its transcript.
func applyClaudeCompact(s AgentSession, u *overviewUsage, cwd string) {
	if s.Agent != "claude" || u == nil || u.ContextWindow <= 0 {
		return
	}
	configured := claudeCompactConfigured(claudeSettingsLayers(s.ClaudeDir, cwd), s.ClaudeCompactEnv, u.Model)
	w := claudeCompactWindow(u.ContextWindow, configured)
	if w <= 0 || w >= u.ContextWindow {
		return
	}
	pct := sharePercent(u.ContextTokens, w)
	u.ContextWindow, u.ContextPercent, u.Exact = w, &pct, true
}
