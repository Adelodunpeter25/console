package pullrequest

import (
	"context"
	"database/sql"
	"log/slog"
	"slices"
	"sync"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/crashreport"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/providers/github"
)

// watchInterval is how often the watcher re-reads every PR linked to a
// session. Merges made outside this server (GitHub's UI, gh, other agents)
// change no server state, so polling is the only way the linked-session
// events behind the chat chips can fire. Only open PRs are read every time, and
// github.PRStatesMax of them share one request.
const watchInterval = time.Minute

// watchIdleInterval is how often a PR that is closed, or that GitHub does not
// show us, is read again. A merged one never changes back.
const watchIdleInterval = 10 * time.Minute

// prWatchKey identifies one linked PR.
type prWatchKey struct {
	owner, repo string
	number      uint32
}

type prWatchState struct {
	state string
	at    time.Time
}

func (w prWatchState) due() bool {
	switch w.state {
	case "merged":
		return false
	case "open":
		return true
	}
	return time.Since(w.at) >= watchIdleInterval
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
		seen := map[prWatchKey]prWatchState{}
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
func (s *Service) watchOnce(seen map[prWatchKey]prWatchState, first bool) {
	token, err := prToken()
	if err != nil {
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
	due := links[:0]
	for _, link := range links {
		if known, ok := seen[link]; !ok || known.due() {
			due = append(due, link)
		}
	}
	// Least recently read first, so a pass that runs out of time or hits an
	// error does not leave the same PRs unread every time.
	slices.SortStableFunc(due, func(a, b prWatchKey) int { return seen[a].at.Compare(seen[b].at) })
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()
	for batch := range slices.Chunk(due, github.PRStatesMax) {
		refs := make([]github.PRRef, len(batch))
		for i, link := range batch {
			refs[i] = github.PRRef{Owner: link.owner, Repo: link.repo, Number: link.number}
		}
		states, err := github.FetchPRStates(ctx, token, refs)
		if err != nil {
			slog.Debug("read linked pull request states", "error", err)
			return
		}
		for i, link := range batch {
			prior, tracked := seen[link]
			state := states[i]
			if state == "" {
				// Briefly unreadable; keep the known state to compare against.
				state = prior.state
			}
			seen[link] = prWatchState{state: state, at: time.Now()}
			if first || !tracked || prior.state == "" || prior.state == state {
				continue
			}
			// Wake every session holding a chip for this PR; the refetch must
			// not land on a detail cached before the change.
			s.invalidate(link.owner, link.repo)
			s.publishLinkedSessions(link.owner, link.repo, link.number)
		}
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
