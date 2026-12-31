// Per-run token usage recorded in the global DB and aggregated for the
// usage page. Tokens and cache stats only; no pricing.
package usagestats

import (
	"database/sql"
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
	addTotals(&b.Totals, run)
}

func addTotals(t *Totals, run Totals) {
	t.Runs += run.Runs
	t.Turns += run.Turns
	t.Input += run.Input
	t.CacheRead += run.CacheRead
	t.CacheWrite += run.CacheWrite
	t.Output += run.Output
	t.ColdMisses += run.ColdMisses
	t.MissTurns += run.MissTurns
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

// Summary aggregates the last `days` calendar days, today included. Days are
// cut at midnight in the client's zone (offsetMinutes east of UTC) so a late
// evening run lands on the day the user remembers.
func (s *Service) Summary(days, offsetMinutes int) (Summary, error) {
	now := time.Now()
	zone := time.FixedZone("client", offsetMinutes*60)
	local := now.In(zone)
	firstDay := time.Date(local.Year(), local.Month(), local.Day()-(days-1), 0, 0, 0, 0, zone)
	from := firstDay.UnixMilli()
	sum := Summary{Days: days, From: from, To: now.UnixMilli()}
	const sums = `COUNT(*), SUM(turns), SUM(input), SUM(cache_read), SUM(cache_write),
		SUM(output), SUM(cold_misses), SUM(miss_turns)`
	scan := func(rows *sql.Rows, t *Totals, keys ...any) error {
		return rows.Scan(append(keys, &t.Runs, &t.Turns, &t.Input, &t.CacheRead,
			&t.CacheWrite, &t.Output, &t.ColdMisses, &t.MissTurns)...)
	}
	const dayMs = 24 * 60 * 60 * 1000
	rows, err := s.manager.Global().Query(`
		SELECT (created_at + ?) / ?, provider, model, `+sums+`
		FROM usage_runs WHERE created_at >= ? GROUP BY 1, 2, 3`,
		int64(offsetMinutes)*60_000, dayMs, from)
	if err != nil {
		return sum, err
	}
	defer rows.Close()

	daily := map[string]*Bucket{}
	models := map[string]*Bucket{}
	providers := map[string]*Bucket{}
	for rows.Next() {
		var day int64
		var provider, model string
		var group Totals
		if err := scan(rows, &group, &day, &provider, &model); err != nil {
			return sum, err
		}
		addBucket(daily, time.UnixMilli(day*dayMs).UTC().Format("2006-01-02"), group)
		addBucket(models, provider+"/"+model, group)
		addBucket(providers, provider, group)
		addTotals(&sum.Totals, group)
	}
	if err := rows.Err(); err != nil {
		return sum, err
	}
	// The global DB has a single connection, so free it for the next query.
	rows.Close()

	// Sessions are grouped apart: there can be thousands, and only the ten
	// largest are shown.
	// The + keeps SQLite on the index of the dates, not on that of the sessions.
	rows, err = s.manager.Global().Query(`
		SELECT session_id, `+sums+` FROM usage_runs WHERE created_at >= ? GROUP BY +session_id
		ORDER BY SUM(input) + SUM(cache_read) + SUM(cache_write) DESC, 1 LIMIT 10`, from)
	if err != nil {
		return sum, err
	}
	defer rows.Close()
	sum.Sessions = []Bucket{}
	for rows.Next() {
		var b Bucket
		if err := scan(rows, &b.Totals, &b.Key); err != nil {
			return sum, err
		}
		finish(&b.Totals)
		sum.Sessions = append(sum.Sessions, b)
	}
	if err := rows.Err(); err != nil {
		return sum, err
	}

	// Quiet days stay in the series as zeros so the chart spans the whole range.
	for i := 0; i < days; i++ {
		key := firstDay.AddDate(0, 0, i).Format("2006-01-02")
		if daily[key] == nil {
			daily[key] = &Bucket{Key: key}
		}
	}
	sum.Daily = bucketList(daily, func(a, b Bucket) bool { return a.Key < b.Key }, days)
	byTokens := func(a, b Bucket) bool {
		if a.Processed != b.Processed {
			return a.Processed > b.Processed
		}
		return a.Key < b.Key
	}
	sum.Models = bucketList(models, byTokens, 100)
	sum.Providers = bucketList(providers, byTokens, 100)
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
