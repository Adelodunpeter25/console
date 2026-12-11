// Per-run token usage recorded in the global DB and aggregated for the
// usage page. Tokens and cache stats only; no pricing.
package usagestats

import (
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

// group aggregates the window by a SQL key expression, largest first.
func (s *Service) group(expr string, from int64, limit int, order string) ([]Bucket, error) {
	rows, err := s.manager.Global().Query(`
		SELECT `+expr+` AS k, COUNT(*), SUM(turns), SUM(input), SUM(cache_read),
			SUM(cache_write), SUM(output), SUM(cold_misses), SUM(miss_turns)
		FROM usage_runs WHERE created_at >= ? GROUP BY k
		ORDER BY `+order+` LIMIT ?`, from, limit)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	out := []Bucket{}
	for rows.Next() {
		var b Bucket
		if err := rows.Scan(&b.Key, &b.Runs, &b.Turns, &b.Input, &b.CacheRead,
			&b.CacheWrite, &b.Output, &b.ColdMisses, &b.MissTurns); err != nil {
			return nil, err
		}
		finish(&b.Totals)
		out = append(out, b)
	}
	return out, rows.Err()
}

func (s *Service) Summary(days int) (Summary, error) {
	now := time.Now()
	from := now.AddDate(0, 0, -days).UnixMilli()
	sum := Summary{Days: days, From: from, To: now.UnixMilli()}
	const byTokens = "SUM(input + cache_read + cache_write) DESC"
	var err error
	if sum.Daily, err = s.group("strftime('%Y-%m-%d', created_at / 1000, 'unixepoch')", from, 1000, "k ASC"); err != nil {
		return sum, err
	}
	if sum.Models, err = s.group("provider || '/' || model", from, 100, byTokens); err != nil {
		return sum, err
	}
	if sum.Providers, err = s.group("provider", from, 100, byTokens); err != nil {
		return sum, err
	}
	if sum.Sessions, err = s.group("session_id", from, 10, byTokens); err != nil {
		return sum, err
	}
	for _, d := range sum.Daily {
		t := &sum.Totals
		t.Runs += d.Runs
		t.Turns += d.Turns
		t.Input += d.Input
		t.CacheRead += d.CacheRead
		t.CacheWrite += d.CacheWrite
		t.Output += d.Output
		t.ColdMisses += d.ColdMisses
		t.MissTurns += d.MissTurns
	}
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
