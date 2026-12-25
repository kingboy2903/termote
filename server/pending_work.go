package main

import (
	"cmp"
	"context"
	"net/http"
	"time"
)

// Work that goes on by itself while no agent works (GET
// /api/mux/pending-work): what the desktop app asks before it lets this
// computer sleep, so the wait for a wakeup an agent set, or a command it left
// running in the background, does not put it to sleep. The server only says
// what is about to run; the app decides whether, and how long at most, it
// holds. Reasons:
//
//   - wakeup: a Claude Code session set a wakeup (agent_wakeup.go);
//   - background: a Claude Code session still has a background command.
//
// (Upstream also answers job and check, from its Automation dispatcher and
// job checks; this server has neither, so it never does. The desktop app
// knows those names all the same.)
//
// Nothing that waits for the user counts: a pane whose agent is blocked on a
// dialog goes on with nothing. The panes are read as snapshot?peek=1 reads
// them, and the answer names no pane, workspace or session.

const pendingWorkRoute = "/api/mux/pending-work"

const (
	pendingWakeup     = "wakeup"
	pendingBackground = "background"
)

// pendingWork is the answer. Until is the latest time known of a wakeup, nil
// when there is none. Reason is one without a time of its own when there is
// one, else the one Until is of.
type pendingWork struct {
	Pending bool       `json:"pending"`
	Reason  string     `json:"reason,omitempty"`
	Until   *time.Time `json:"until,omitempty"`
}

// pendingFound gathers the reasons found at now: open is the first without a
// time of its own, timed the one that lasts longest, until.
type pendingFound struct {
	now         time.Time
	open, timed string
	until       time.Time
}

func (p *pendingFound) add(reason string) { p.open = cmp.Or(p.open, reason) }

func (p *pendingFound) addUntil(reason string, until time.Time) {
	if until.After(p.now) && until.After(p.until) {
		p.timed, p.until = reason, until
	}
}

func (p *pendingFound) work() pendingWork {
	w := pendingWork{Reason: cmp.Or(p.open, p.timed)}
	w.Pending = w.Reason != ""
	if p.timed != "" {
		until := p.until.UTC()
		w.Until = &until
	}
	return w
}

// pendingWork is what goes on by itself at now, with the panes as snap shows
// them.
func (a *agentAPI) pendingWork(snap Snapshot, now time.Time) pendingWork {
	p := &pendingFound{now: now}
	a.pendingSessions(p, snap)
	return p.work()
}

// pendingSessions adds what the Claude Code sessions in snap's panes go on
// with. One whose dialog waits for the user goes on with nothing.
func (a *agentAPI) pendingSessions(p *pendingFound, snap Snapshot) {
	for _, sp := range snapshotPanes(snap) {
		if sp.pane.Agent == nil || sp.pane.Agent.Status == "blocked" {
			continue
		}
		// The session of a process that runs: one that ended has none.
		s, err := a.session(sp.pane.ID)
		if err != nil || s.Agent != "claude" {
			continue
		}
		wakeup, background := a.subagentState.waiting(s.ID+"\x00"+s.ClaudeDir, s)
		if !wakeup.IsZero() {
			p.addUntil(pendingWakeup, wakeup.Add(wakeupGrace))
		}
		if background {
			p.add(pendingBackground)
		}
	}
}

func (a *agentAPI) handlePendingWork(w http.ResponseWriter, r *http.Request) {
	if !requireMethod(w, r, http.MethodGet) {
		return
	}
	if msg := crossSiteRejection(a.allowed, r); msg != "" {
		jsonError(w, msg, http.StatusForbidden)
		return
	}
	if !requireWriteRole(w, r) {
		return
	}
	w.Header().Set("Cache-Control", "no-store")
	// Shared by who asks at once, and not bound to one of them.
	res, err := a.pending.do("", func() (pendingWork, error) {
		snap, err := a.finishSnapshot(context.WithoutCancel(r.Context()))
		if err != nil {
			return pendingWork{}, err
		}
		return a.pendingWork(snap, time.Now()), nil
	})
	if err != nil {
		muxError(w, a.m, "pending work", err)
		return
	}
	jsonOK(w, res)
}
