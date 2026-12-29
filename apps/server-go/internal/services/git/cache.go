// Bounded TTL caches with per-key coalescing for the read-only git paths the
// Changes surface polls: a commit log, one commit's file list, one commit's
// patch, and the working-tree diff.
//
// Two distinct savings, and they are not interchangeable:
//
//   - Coalescing collapses identical concurrent calls, so N panes opening the
//     same commit spawn one git process instead of N.
//   - Reuse skips the process entirely. For a commit object that is free —
//     a SHA names immutable data. For the working tree it is only safe while
//     the repo provably has not changed, so that entry is keyed on a stamp.
package git

import (
	"sync"
	"time"
)

const (
	// commitLogTTL bounds a stale history entry. The log is keyed on a stamp of
	// the refs, so a new commit invalidates it immediately; this only backstops
	// the shapes a stamp cannot see.
	commitLogTTL = 2 * time.Second
	// commitObjectTTL is long on purpose: a commit SHA names immutable data,
	// so its log entry, file list, and patch never need revalidating.
	commitObjectTTL = 10 * time.Minute
	// worktreeDiffTTL covers the window where a file is edited and its stat
	// lands in the same coarse filesystem timestamp tick as the previous read.
	worktreeDiffTTL = 500 * time.Millisecond

	commitLogMaxEntries    = 32
	commitObjectMaxEntries = 256

	// diffCacheMaxBytes bounds the patches kept in memory; one over
	// diffCacheMaxEntryBytes is read again rather than kept.
	diffCacheMaxBytes      = 16 << 20
	diffCacheMaxEntryBytes = 4 << 20
)

// valueCache is a bounded TTL map with per-key coalescing: concurrent callers
// asking for the same missing key wait on the first one's result instead of
// repeating the work.
type valueCache[V any] struct {
	mu       sync.Mutex
	entries  map[string]cacheEntry[V]
	inflight map[string]*cacheCall[V]
	max      int
	// cost and maxCost bound the total size of the values when cost is set.
	cost    func(V) int
	maxCost int
	total   int
}

type cacheEntry[V any] struct {
	value V
	at    time.Time
	stamp string
}

type cacheCall[V any] struct {
	done  chan struct{}
	value V
	err   error
}

func newValueCache[V any](max int) *valueCache[V] {
	return &valueCache[V]{
		entries:  make(map[string]cacheEntry[V]),
		inflight: make(map[string]*cacheCall[V]),
		max:      max,
	}
}

// newDiffCache is a value cache for patches, bounded by size as well as count.
func newDiffCache() *valueCache[string] {
	c := newValueCache[string](commitObjectMaxEntries)
	c.cost = func(diff string) int { return len(diff) }
	c.maxCost = diffCacheMaxBytes
	return c
}

// getOrFill returns the cached value for key when it is fresh and its stamp
// still matches, and otherwise runs fill once for every caller waiting on it.
//
// A failed fill is returned to every waiter but never stored: caching an error
// would keep a broken repo broken long after the cause was fixed.
func (c *valueCache[V]) getOrFill(
	key, stamp string,
	ttl time.Duration,
	fill func() (V, error),
) (V, error) {
	c.mu.Lock()
	if entry, ok := c.entries[key]; ok && entry.stamp == stamp && time.Since(entry.at) < ttl {
		c.mu.Unlock()
		return entry.value, nil
	}
	if call, ok := c.inflight[key]; ok {
		c.mu.Unlock()
		<-call.done
		return call.value, call.err
	}
	call := &cacheCall[V]{done: make(chan struct{})}
	c.inflight[key] = call
	c.mu.Unlock()

	call.value, call.err = fill()

	c.mu.Lock()
	delete(c.inflight, key)
	if call.err == nil {
		c.put(key, stamp, call.value)
	}
	c.mu.Unlock()
	close(call.done)
	return call.value, call.err
}

func (c *valueCache[V]) put(key, stamp string, value V) {
	c.drop(key)
	size := 0
	if c.cost != nil {
		if size = c.cost(value); size > diffCacheMaxEntryBytes {
			return
		}
	}
	for len(c.entries) >= c.max || (c.cost != nil && c.total+size > c.maxCost && len(c.entries) > 0) {
		var oldest string
		var at time.Time
		for k, entry := range c.entries {
			if at.IsZero() || entry.at.Before(at) {
				oldest, at = k, entry.at
			}
		}
		c.drop(oldest)
	}
	c.entries[key] = cacheEntry[V]{value: value, at: time.Now(), stamp: stamp}
	c.total += size
}

func (c *valueCache[V]) drop(key string) {
	entry, ok := c.entries[key]
	if !ok {
		return
	}
	if c.cost != nil {
		c.total -= c.cost(entry.value)
	}
	delete(c.entries, key)
}
