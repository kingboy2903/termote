package main

import (
	"bytes"
	"errors"
	"fmt"
	"io"
	"os"
	"os/exec"
	"path/filepath"
)

// `termote statusline` is what an older Termote put in Claude Code's
// statusLine to report plan limits, which Termote no longer has. It stays,
// hidden, until the server's start or `termote uninstall` puts the user's own
// status line back (statusline_restore.go): it only runs that status line
// (from the manifest, for this process's CLAUDE_CONFIG_DIR, else ~/.claude)
// with the same stdin, printing its stdout and exiting with its status, and
// reports nothing. The user's command runs with TERMOTE_STATUSLINE=1; a hook
// that finds it set prints an empty line, so a status line pointing back at
// Termote cannot recurse.

const (
	statuslineStdinMax = 256 << 10
	statuslineEnvGuard = "TERMOTE_STATUSLINE"
)

func (c *cli) cmdStatusline(args []string) error {
	if len(args) > 0 {
		return usageError("usage: termote statusline (only an older Termote's Claude Code status line runs it)")
	}
	if c.getenv(statuslineEnvGuard) == "1" {
		fmt.Fprintln(c.out)
		return nil
	}
	stdin, _ := io.ReadAll(io.LimitReader(c.in, statuslineStdinMax))
	dir := c.getenv("CLAUDE_CONFIG_DIR")
	if dir == "" || !filepath.IsAbs(dir) {
		dir = filepath.Join(c.home, ".claude")
	}
	dir = canonicalDir(dir)
	e, _ := loadStatuslineManifest(filepath.Join(c.stateDir(), legacyStatuslineDir)).entry(dir)
	code := 0
	if old := statusLineCommand(e.StatusLine); old != "" && !isStatuslineWrapper(old) {
		code = c.runUserStatusline(old, stdin)
	} else {
		fmt.Fprintln(c.out)
	}
	if code != 0 {
		return &exitError{code: code}
	}
	return nil
}

// runUserStatusline runs the user's own status line command with stdin,
// through the shell Claude Code runs it with, and gives its exit status.
// The command and what it started end when it returns or when the hook
// ends, killed included (startStatuslineCmd).
func (c *cli) runUserStatusline(command string, stdin []byte) int {
	name, args := statuslineShell(c.goos, c.getenv, exec.LookPath, fileExists)
	cmd := exec.Command(name, append(args, command)...)
	rawStatuslineCmdLine(cmd, name, command)
	cmd.Stdin = bytes.NewReader(stdin)
	cmd.Stdout, cmd.Stderr = c.out, c.errOut
	cmd.Env = append(os.Environ(), statuslineEnvGuard+"=1")
	end, err := startStatuslineCmd(cmd)
	if err == nil {
		err = cmd.Wait()
		end()
	}
	var ee *exec.ExitError
	switch {
	case err == nil:
		return 0
	case errors.As(err, &ee):
		return ee.ExitCode()
	}
	return 1
}

// statuslineShell is the shell a status line command runs in: sh -c on
// Unix; on Windows the Git Bash Claude Code requires
// (CLAUDE_CODE_GIT_BASH_PATH, else the one beside git), cmd.exe without one.
func statuslineShell(goos string, getenv func(string) string, lookPath func(string) (string, error), exists func(string) bool) (string, []string) {
	if goos != "windows" {
		return "/bin/sh", []string{"-c"}
	}
	if p := getenv("CLAUDE_CODE_GIT_BASH_PATH"); p != "" && exists(p) {
		return p, []string{"-c"}
	}
	if git, err := lookPath("git"); err == nil {
		// <Git>\cmd\git.exe or <Git>\bin\git.exe: bash is <Git>\bin\bash.exe.
		if p := filepath.Join(filepath.Dir(filepath.Dir(git)), "bin", "bash.exe"); exists(p) {
			return p, []string{"-c"}
		}
	}
	return "cmd.exe", []string{"/d", "/s", "/c"}
}
