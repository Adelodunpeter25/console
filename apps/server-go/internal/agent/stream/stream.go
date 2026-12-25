// Generic queue-based event stream: events are always enqueued so a
// slow consumer never skips frames; Close(err) terminates with a terminal
// value extracted by the caller from the final event.
package stream

import "sync"

// keepCapacity is the largest queue array kept once it has been read.
const keepCapacity = 1024

type Stream[T any] struct {
	mu       sync.Mutex
	events   []T
	waiters  []chan struct{}
	done     bool
	failed   error
	idx      int
	closedCh chan struct{}
}

func New[T any]() *Stream[T] {
	return &Stream[T]{closedCh: make(chan struct{})}
}

// Push appends an event and wakes consumers.
func (s *Stream[T]) Push(event T) {
	s.mu.Lock()
	if s.done {
		s.mu.Unlock()
		return
	}
	s.events = append(s.events, event)
	for _, w := range s.waiters {
		close(w)
	}
	s.waiters = nil
	s.mu.Unlock()
}

// Fail terminates the stream with an error, waking blocked consumers so
// Next returns (zero, err, false).
func (s *Stream[T]) Fail(err error) {
	s.mu.Lock()
	if s.done {
		s.mu.Unlock()
		return
	}
	s.done = true
	s.failed = err
	for _, w := range s.waiters {
		close(w)
	}
	s.waiters = nil
	close(s.closedCh)
	s.mu.Unlock()
}

// Complete terminates the stream normally, waking blocked consumers so
// Next returns (zero, nil, false) once drained.
func (s *Stream[T]) Complete() {
	s.mu.Lock()
	if !s.done {
		s.done = true
		for _, w := range s.waiters {
			close(w)
		}
		s.waiters = nil
		close(s.closedCh)
	}
	s.mu.Unlock()
}

// releaseLocked drops the event just handed out. A run can emit hundreds of
// thousands, so the queue keeps only those still waiting to be read.
func (s *Stream[T]) releaseLocked() {
	var zero T
	s.events[s.idx] = zero
	s.idx++
	switch {
	case s.idx == len(s.events):
		s.events, s.idx = s.events[:0], 0
		if cap(s.events) > keepCapacity {
			s.events = nil
		}
	case s.idx >= keepCapacity && s.idx*2 >= len(s.events):
		// Copied, not shifted in place, so the larger array is freed too.
		s.events, s.idx = append([]T(nil), s.events[s.idx:]...), 0
	}
}

// Next returns the next event; ok=false when the stream is drained or
// failed. err is non-nil only when Fail was called.
func (s *Stream[T]) Next() (event T, err error, ok bool) {
	for {
		s.mu.Lock()
		if s.idx < len(s.events) {
			event = s.events[s.idx]
			s.releaseLocked()
			s.mu.Unlock()
			return event, nil, true
		}
		if s.done {
			err = s.failed
			s.mu.Unlock()
			return event, err, false
		}
		waiter := make(chan struct{})
		s.waiters = append(s.waiters, waiter)
		s.mu.Unlock()

		<-waiter
	}
}
