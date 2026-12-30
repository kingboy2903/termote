package main

import (
	"bytes"
	"encoding/json"
	"errors"
	"io"
	"io/fs"
	"net/http"
	"os"
	"path/filepath"
	"strings"
)

// Claude Code's settings.json, as Termote edits it for the questions hook
// (claude_hook_install.go) and once edited it for the status line Termote no
// longer has (statusline_restore.go): one top-level key changes, the other
// keys and their order stay, a symlinked settings.json has its target
// written, a write that raced another is retried, and the first file
// Termote ever changed is kept beside it as settings.json.termote-bak.

const (
	settingsBackupSuffix  = ".termote-bak"
	claudeSettingsFile    = "settings.json"
	claudeSettingsMaxSize = 1 << 20
	settingsWriteTries    = 3
)

// The codes are the ones the status line's settings editor answered with,
// which the PWA maps; the hook's routes give their own (hookCodedError).
var (
	errSettingsUnreadable = &codedError{"plan_limits_statusline_settings_unreadable",
		"Claude Code's settings.json could not be read", http.StatusConflict}
	errSettingsBusy = &codedError{"plan_limits_statusline_busy",
		"settings.json kept changing while it was written", http.StatusConflict}
)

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

// editClaudeSettingsKey changes one top-level key of a settings.json: change
// gets its value (exists false: none) and gives the new one, nil with
// write true to remove it, or write false to leave the file alone. The file
// written is the symlink's target, through a temporary file in its
// directory renamed over it with its mode kept, after checking it did not
// change since it was read (else it is read again, settingsWriteTries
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
	for range settingsWriteTries {
		before, fi, err := readSettings(target)
		if err != nil && !(errors.Is(err, fs.ErrNotExist) && create) {
			if errors.Is(err, fs.ErrNotExist) {
				return err
			}
			return errSettingsUnreadable
		}
		var members []jsonMember
		if before != nil {
			if members, err = parseObjectMembers(before); err != nil {
				return errSettingsUnreadable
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
	return errSettingsBusy
}

// readSettings reads a settings.json (nil, nil info, ErrNotExist: none).
func readSettings(path string) ([]byte, fs.FileInfo, error) {
	b, fi, err := readSmallFile(path, claudeSettingsMaxSize)
	if errors.Is(err, errSmallFileUnreadable) {
		return nil, nil, errSettingsUnreadable
	}
	return b, fi, err
}

// removeSettingsBackup deletes the copy backupSettings kept beside
// settings.json's target.
func removeSettingsBackup(path string) {
	if target, err := filepath.EvalSymlinks(path); err == nil {
		path = target
	}
	if fi, err := os.Lstat(path + settingsBackupSuffix); err == nil && fi.Mode().IsRegular() {
		os.Remove(path + settingsBackupSuffix)
	}
}

// backupSettings keeps the first settings.json Termote ever changed as
// settings.json.termote-bak (created once, never used to restore).
func backupSettings(target string, data []byte, mode fs.FileMode) {
	f, err := os.OpenFile(target+settingsBackupSuffix, os.O_WRONLY|os.O_CREATE|os.O_EXCL, mode)
	if err != nil {
		return
	}
	f.Write(data)
	f.Close()
}

// isUNCOrDevice reports a Windows UNC or device path (\\server\share,
// \\?\, \\.\), never read: opening one can reach the network.
func isUNCOrDevice(p string) bool {
	return strings.HasPrefix(p, `\\`) || strings.HasPrefix(p, "//")
}
