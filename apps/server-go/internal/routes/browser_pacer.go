package routes

import "time"

const (
	minFramesUnseen = 2
	maxFramesUnseen = 12
	// frameQueueDelay is how much longer than its best a frame may take to be
	// seen before the connection counts as backed up.
	frameQueueDelay = 60 * time.Millisecond
)

// framePacer keeps frames from piling up in the connection, where they would
// delay everything behind them. It allows a few unseen frames, more on a link
// that is far away but fast. A viewer that never acknowledges any is an older
// app and gets every frame.
type framePacer struct {
	unseen []time.Time
	acks   bool
	limit  int
	best   time.Duration
}

func newFramePacer() *framePacer { return &framePacer{limit: minFramesUnseen} }

func (p *framePacer) full() bool { return p.acks && len(p.unseen) >= p.limit }

func (p *framePacer) sent(now time.Time) {
	p.unseen = append(p.unseen, now)
	// An older app acknowledges nothing, so its list must not grow.
	if !p.acks && len(p.unseen) > 4*maxFramesUnseen {
		p.unseen = p.unseen[1:]
	}
}

func (p *framePacer) seen(n int64, now time.Time) {
	for ; n > 0 && len(p.unseen) > 0; n-- {
		p.acks = true
		took := now.Sub(p.unseen[0])
		wasFull := p.full()
		p.unseen = p.unseen[1:]
		if p.best == 0 || took < p.best {
			p.best = took
		}
		if took > p.best+frameQueueDelay {
			p.limit = max(p.limit-1, minFramesUnseen)
		} else if wasFull {
			p.limit = min(p.limit+1, maxFramesUnseen)
		}
	}
}
