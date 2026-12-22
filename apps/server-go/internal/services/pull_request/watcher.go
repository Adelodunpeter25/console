package pullrequest

import (
	"context"
	"database/sql"
	"sync"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
)

// watchInterval is how often the watcher re-reads every PR linked to a
// session. Merges made outside this server (GitHub's UI, gh, other agents)
// change no server state, so polling is the only way the linked-session
// events behind the chat chips can fire. Each read rides the shared 30s
// cache, so the cost is at most one GitHub round trip per linked PR per
// interval.
const watchInterval = time.Minute

// prWatchKey identifies one linked PR.
type prWatchKey struct {
	owner, repo string
	number      uint32
}

// StartWatcher publishes session_pull_requests events when a linked PR's
// state changes behind the server's back. It runs an immediate pass and then
// one every watchInterval until the returned stop func is called. The first
// pass only records states: a restart must not replay every link as a change.
func (s *Service) StartWatcher() func() {
	stop := make(chan struct{})
	done := make(chan struct{})
	var once sync.Once

	go func() {
		defer crashreport.Recover()
		defer close(done)
		seen := map[prWatchKey]string{}
		s.watchOnce(seen, false)
		ticker := time.NewTicker(watchInterval)
		defer ticker.Stop()
		for {
			select {
			case <-stop:
				return
			case <-ticker.C:
				s.watchOnce(seen, true)
			}
		}
	}()

	return func() {
		once.Do(func() {
			close(stop)
			<-done
		})
	}
}

// watchOnce reads every distinct non-dismissed link and publishes for the PRs
// whose state moved since the last pass.
func (s *Service) watchOnce(seen map[prWatchKey]string, first bool) {
	if _, err := prToken(); err != nil {
		// Not connected to GitHub: nothing to watch.
		return
	}
	s.pollCIWatches()
	links, err := s.distinctLinks()
	if err != nil {
		return
	}
	hookCtx, hookCancel := context.WithTimeout(context.Background(), 30*time.Second)
	s.ensureHooksForLinks(hookCtx)
	hookCancel()
	// Forget states for links that went away, so the map tracks live PRs.
	live := make(map[prWatchKey]struct{}, len(links))
	for _, link := range links {
		live[link] = struct{}{}
	}
	for key := range seen {
		if _, ok := live[key]; !ok {
			delete(seen, key)
		}
	}
	if len(links) == 0 {
		return
	}
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()
	for _, link := range links {
		detail, err := s.Detail(ctx, link.owner, link.repo, link.number)
		if err != nil {
			continue
		}
		state := detail.Summary.State
		key := prWatchKey{link.owner, link.repo, link.number}
		prior, tracked := seen[key]
		seen[key] = state
		if first || !tracked || prior == state {
			continue
		}
		// Wake every session holding a chip for this PR. The refetch
		// lands on the detail just cached, so it reads the new state.
		s.publishLinkedSessions(link.owner, link.repo, link.number)
	}
}

// distinctLinks lists every PR any session still links, one row per PR.
func (s *Service) distinctLinks() ([]prWatchKey, error) {
	if s.database == nil {
		return nil, nil
	}
	rows, err := s.database.Global().Query(`
		SELECT DISTINCT repo_owner, repo_name, number
		FROM session_pull_requests
		WHERE source <> 'dismissed'`)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []prWatchKey
	for rows.Next() {
		var link prWatchKey
		if err := rows.Scan(&link.owner, &link.repo, &link.number); err != nil {
			if err == sql.ErrNoRows {
				continue
			}
			return nil, err
		}
		out = append(out, link)
	}
	return out, rows.Err()
}
