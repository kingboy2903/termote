package main

import (
	"context"
	"log"
	"net/http"
	"strconv"
	"sync"
	"time"
)

// errTooManyTabs refuses a new tab (or a group, which comes with one) once
// the server's tab limit (start --max-tabs) is reached.
var errTooManyTabs = &codedError{"too_many_tabs", "the server's tab limit is reached: close a tab first", http.StatusConflict}

// tabLimitHold is how long a count made here outranks a smaller snapshot:
// a backend's snapshot (Herdr's cache) can lag a tab just made.
const tabLimitHold = 5 * time.Second

// tabCap caps the tabs of every group together, so a full machine is not
// asked for more terminals than it can run (Herdr crashes past what memory
// allows). It counts only what this server makes: tabs made in the
// backend's own UI or CLI are counted, never refused.
type tabCap struct {
	mu   sync.Mutex
	max  int // 0: no limit
	last int // the count after the last make
	at   time.Time
	now  func() time.Time
}

// tabLimit is the server's (serve sets it from the saved config)
var tabLimit = &tabCap{}

func (c *tabCap) set(max int) {
	c.mu.Lock()
	defer c.mu.Unlock()
	c.max, c.last, c.at = max, 0, time.Time{}
}

// make runs create, which adds adding tabs, unless the tabs of m would then
// be more than the limit. One at a time: two requests at the limit's edge
// both counted before either made its tab would both pass. A count that
// fails lets create run (no backend running is no tab at all).
func (c *tabCap) make(ctx context.Context, m Mux, adding int, create func() error) error {
	c.mu.Lock()
	if c.max <= 0 {
		c.mu.Unlock()
		return create()
	}
	defer c.mu.Unlock()
	n, err := countTabs(ctx, m)
	if err != nil {
		log.Printf("tab limit: count tabs: %v", err)
		return create()
	}
	now := time.Now
	if c.now != nil {
		now = c.now
	}
	if t := now(); t.Sub(c.at) < tabLimitHold && c.last > n {
		n = c.last
	}
	if n+adding > c.max {
		return errTooManyTabs
	}
	if err := create(); err != nil {
		return err
	}
	c.last, c.at = n+adding, now()
	return nil
}

// countTabs is the number of tabs of every group of m, read without side
// effects
func countTabs(ctx context.Context, m Mux) (int, error) {
	snap, err := peekSnapshot(ctx, m)
	if err != nil {
		return 0, err
	}
	n := 0
	for _, g := range snap.Groups {
		n += len(g.Tabs)
	}
	return n, nil
}

// maxTabsLimit is the most --max-tabs takes
const maxTabsLimit = 10000

// envMaxTabs is TERMOTE_MAX_TABS (a server run without a saved config): no
// limit when unset or not a count start would take.
func envMaxTabs(v string) int {
	n, err := strconv.Atoi(v)
	if err != nil || n < 0 || n > maxTabsLimit {
		return 0
	}
	return n
}
