package loop

import (
	"context"
	"log/slog"
	"os"
	"strconv"
	"sync"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/stream"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

// CacheTTLProvider is implemented by providers whose prompt cache expires
// quickly enough that an idle conversation is worth keeping warm. It returns
// the cache lifetime for a request, or 0 when warming does not apply.
// Claude has its own exact-replay warmer and does not implement it.
type CacheTTLProvider interface {
	CacheTTL(req TurnRequest) time.Duration
}

// Cache warming, as in pi: shortly before the cached prefix would expire, the
// last request is replayed and cancelled as soon as the provider starts
// answering, which is after it has read (and so refreshed) the cached prompt.
// Warming stops after warmMaxIdle without a real request.
//
// Off by default because it sends requests while you are away. It is turned on
// in the apps' Experimental settings; until that is used, CACHE_WARMING=on
// decides. CACHE_WARMING_TTL=<seconds> overrides the provider's cache lifetime
// (used by the harness to test warming quickly).
var (
	warmMinPromptTokens = 20_000
	warmMaxTracked      = 32
	warmMaxIdle         = 30 * time.Minute
	warmTimeout         = 2 * time.Minute
)

type warmEntry struct {
	gen      int
	timer    *time.Timer
	lastReal time.Time
}

var (
	warmMu      sync.Mutex
	warmEntries = map[string]*warmEntry{}
)

// WarmingFeature is the name the choice is saved under.
const WarmingFeature = "cacheWarming"

// CacheWarmingEnabled reports whether chats of these providers are kept warm.
func CacheWarmingEnabled() bool {
	return utils.FeatureOr(utils.ConsoleStorageDir(), WarmingFeature, os.Getenv("CACHE_WARMING") == "on")
}

// SetCacheWarming turns warming on or off. Off also cancels every pending warm.
func SetCacheWarming(on bool) error {
	if err := utils.SetFeature(utils.ConsoleStorageDir(), WarmingFeature, on); err != nil {
		return err
	}
	if !on {
		warmMu.Lock()
		defer warmMu.Unlock()
		for id := range warmEntries {
			dropWarmLocked(id)
		}
	}
	return nil
}

func cancelCacheWarm(conversationID string) {
	warmMu.Lock()
	defer warmMu.Unlock()
	dropWarmLocked(conversationID)
}

func dropWarmLocked(id string) {
	if e, ok := warmEntries[id]; ok {
		e.gen++
		if e.timer != nil {
			e.timer.Stop()
		}
		delete(warmEntries, id)
	}
}

// scheduleCacheWarm arms a warm after a real turn finished.
func scheduleCacheWarm(provider Provider, req TurnRequest, usage *TurnUsage) {
	tp, ok := provider.(CacheTTLProvider)
	if !ok || !CacheWarmingEnabled() || req.ConversationID == "" || req.CacheRetention == CacheNone {
		return
	}
	if usage == nil || usage.PromptTokens() < warmMinPromptTokens {
		return
	}
	ttl := tp.CacheTTL(req)
	if secs, err := strconv.Atoi(os.Getenv("CACHE_WARMING_TTL")); err == nil && secs > 0 {
		ttl = time.Duration(secs) * time.Second
	}
	if ttl <= 10*time.Second {
		return
	}
	delay := min(ttl*9/10, ttl-10*time.Second)

	warmMu.Lock()
	defer warmMu.Unlock()
	e, ok := warmEntries[req.ConversationID]
	if !ok {
		if len(warmEntries) >= warmMaxTracked {
			oldest, oldestAt := "", time.Now()
			for id, w := range warmEntries {
				if w.lastReal.Before(oldestAt) {
					oldest, oldestAt = id, w.lastReal
				}
			}
			dropWarmLocked(oldest)
		}
		e = &warmEntry{}
		warmEntries[req.ConversationID] = e
	}
	e.gen++
	if e.timer != nil {
		e.timer.Stop()
	}
	e.lastReal = time.Now()
	gen := e.gen
	e.timer = time.AfterFunc(delay, func() { fireCacheWarm(provider, req, delay, gen) })
}

func fireCacheWarm(provider Provider, req TurnRequest, delay time.Duration, gen int) {
	id := req.ConversationID
	warmMu.Lock()
	e, ok := warmEntries[id]
	current := ok && e.gen == gen
	warmMu.Unlock()
	if !current {
		return
	}
	// features.json may have been changed outside SetCacheWarming.
	if !CacheWarmingEnabled() {
		warmMu.Lock()
		defer warmMu.Unlock()
		if e, ok := warmEntries[id]; ok && e.gen == gen {
			dropWarmLocked(id)
		}
		return
	}

	err := replayRequest(provider, req)

	warmMu.Lock()
	defer warmMu.Unlock()
	e, ok = warmEntries[id]
	if !ok || e.gen != gen {
		return
	}
	if err != nil {
		slog.Info("cache warm failed", "conversation", id, "error", err.Error())
		delete(warmEntries, id)
		return
	}
	slog.Info("cache warmed", "conversation", id)
	if time.Since(e.lastReal)+delay > warmMaxIdle {
		delete(warmEntries, id)
		return
	}
	e.timer = time.AfterFunc(delay, func() { fireCacheWarm(provider, req, delay, gen) })
}

// replayRequest sends req again and stops reading at the first sign of output.
func replayRequest(provider Provider, req TurnRequest) error {
	ctx, cancel := context.WithTimeout(context.Background(), warmTimeout)
	defer cancel()
	turn := stream.New[Event]()
	done := make(chan error, 1)
	go func() {
		defer crashreport.Recover()
		done <- provider.RunTurn(ctx, req, turn)
	}()
	for {
		event, err, ok := turn.Next()
		if !ok {
			if err != nil {
				cancel()
				<-done
				return err
			}
			return <-done
		}
		switch event.Kind {
		case EventText, EventThinking, EventToolCall, EventUsage:
			cancel()
			go func() {
				defer crashreport.Recover()
				for {
					if _, _, ok := turn.Next(); !ok {
						return
					}
				}
			}()
			<-done
			return nil
		case EventError:
			cancel()
			<-done
			return context.Canceled
		}
	}
}
