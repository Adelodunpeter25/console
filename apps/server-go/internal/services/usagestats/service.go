// Per-run token usage recorded in the global DB and aggregated for the
// usage page. Tokens and cache stats only; no pricing.
package usagestats

import (
	"slices"
	"time"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/db"
)

type Run struct {
	SessionID  string
	Provider   string
	Model      string
	Turns      int
	Input      int
	CacheRead  int
	CacheWrite int
	Output     int
	ColdMisses int
	MissTurns  int
}

type Totals struct {
	Runs       int     `json:"runs"`
	Turns      int     `json:"turns"`
	Input      int64   `json:"input"`
	CacheRead  int64   `json:"cacheRead"`
	CacheWrite int64   `json:"cacheWrite"`
	Output     int64   `json:"output"`
	Processed  int64   `json:"processed"`
	HitRate    float64 `json:"hitRate"`
	ColdMisses int     `json:"coldMisses"`
	MissTurns  int     `json:"missTurns"`
}

type Bucket struct {
	Key string `json:"key"`
	Totals
	Share float64 `json:"share"`
}

type Summary struct {
	Days      int      `json:"days"`
	From      int64    `json:"from"`
	To        int64    `json:"to"`
	Totals    Totals   `json:"totals"`
	Daily     []Bucket `json:"daily"`
	Models    []Bucket `json:"models"`
	Providers []Bucket `json:"providers"`
	Sessions  []Bucket `json:"sessions"`
}

type Service struct{ manager *db.DB }

func NewService(manager *db.DB) *Service { return &Service{manager: manager} }

func (s *Service) Record(r Run) error {
	_, err := s.manager.Global().Exec(`
		INSERT INTO usage_runs (created_at, session_id, provider, model, turns, input,
			cache_read, cache_write, output, cold_misses, miss_turns)
		VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`,
		time.Now().UnixMilli(), r.SessionID, r.Provider, r.Model, r.Turns, r.Input,
		r.CacheRead, r.CacheWrite, r.Output, r.ColdMisses, r.MissTurns)
	return err
}

func finish(t *Totals) {
	t.Processed = t.Input + t.CacheRead + t.CacheWrite
	if t.Processed > 0 {
		t.HitRate = float64(t.CacheRead) / float64(t.Processed) * 100
	}
}

// PurgeBefore drops usage rows outside the largest window the stats API can
// show, so the table does not grow without bound.
func (s *Service) PurgeBefore(before int64) (int64, error) {
	res, err := s.manager.Global().Exec(`DELETE FROM usage_runs WHERE created_at < ?`, before)
	if err != nil {
		return 0, err
	}
	return res.RowsAffected()
}

func addBucket(m map[string]*Bucket, key string, run Totals) {
	b := m[key]
	if b == nil {
		b = &Bucket{Key: key}
		m[key] = b
	}
	b.Runs += run.Runs
	b.Turns += run.Turns
	b.Input += run.Input
	b.CacheRead += run.CacheRead
	b.CacheWrite += run.CacheWrite
	b.Output += run.Output
	b.ColdMisses += run.ColdMisses
	b.MissTurns += run.MissTurns
}

func bucketList(m map[string]*Bucket, less func(a, b Bucket) bool, limit int) []Bucket {
	out := make([]Bucket, 0, len(m))
	for _, b := range m {
		finish(&b.Totals)
		out = append(out, *b)
	}
	slices.SortFunc(out, func(a, b Bucket) int {
		switch {
		case less(a, b):
			return -1
		case less(b, a):
			return 1
		}
		return 0
	})
	if len(out) > limit {
		out = out[:limit]
	}
	return out
}

func (s *Service) Summary(days int) (Summary, error) {
	now := time.Now()
	from := now.AddDate(0, 0, -days).UnixMilli()
	sum := Summary{Days: days, From: from, To: now.UnixMilli()}
	// All four groupings come from one scan of the window; four SQL GROUP BY
	// queries used to read the same rows four times on a single connection.
	rows, err := s.manager.Global().Query(`
		SELECT created_at, provider, model, session_id, turns, input, cache_read,
			cache_write, output, cold_misses, miss_turns
		FROM usage_runs WHERE created_at >= ?`, from)
	if err != nil {
		return sum, err
	}
	defer rows.Close()

	daily := map[string]*Bucket{}
	models := map[string]*Bucket{}
	providers := map[string]*Bucket{}
	sessions := map[string]*Bucket{}
	for rows.Next() {
		var created int64
		var provider, model, sessionID string
		var run Totals
		run.Runs = 1
		if err := rows.Scan(&created, &provider, &model, &sessionID, &run.Turns, &run.Input,
			&run.CacheRead, &run.CacheWrite, &run.Output, &run.ColdMisses, &run.MissTurns); err != nil {
			return sum, err
		}
		addBucket(daily, time.UnixMilli(created).UTC().Format("2006-01-02"), run)
		addBucket(models, provider+"/"+model, run)
		addBucket(providers, provider, run)
		addBucket(sessions, sessionID, run)
		t := &sum.Totals
		t.Runs += run.Runs
		t.Turns += run.Turns
		t.Input += run.Input
		t.CacheRead += run.CacheRead
		t.CacheWrite += run.CacheWrite
		t.Output += run.Output
		t.ColdMisses += run.ColdMisses
		t.MissTurns += run.MissTurns
	}
	if err := rows.Err(); err != nil {
		return sum, err
	}

	sum.Daily = bucketList(daily, func(a, b Bucket) bool { return a.Key < b.Key }, 1000)
	byTokens := func(a, b Bucket) bool {
		if a.Processed != b.Processed {
			return a.Processed > b.Processed
		}
		return a.Key < b.Key
	}
	sum.Models = bucketList(models, byTokens, 100)
	sum.Providers = bucketList(providers, byTokens, 100)
	sum.Sessions = bucketList(sessions, byTokens, 10)
	finish(&sum.Totals)
	for _, list := range [][]Bucket{sum.Models, sum.Providers, sum.Sessions} {
		for i := range list {
			if sum.Totals.Processed > 0 {
				list[i].Share = float64(list[i].Processed) / float64(sum.Totals.Processed) * 100
			}
		}
	}
	return sum, nil
}
