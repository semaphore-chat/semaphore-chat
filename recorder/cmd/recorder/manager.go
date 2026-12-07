package main

import (
	"context"
	"errors"
	"fmt"
	"log/slog"
	"sort"
	"sync"
	"time"

	"github.com/semaphore-chat/semaphore-chat/recorder/internal/control"
	"github.com/semaphore-chat/semaphore-chat/recorder/internal/metrics"
	"github.com/semaphore-chat/semaphore-chat/recorder/internal/session"
)

// controller is the part of control.Control the manager uses.
type controller interface {
	Wanted(ctx context.Context) (map[string]control.Spec, map[string]error, error)
	Changes(ctx context.Context) <-chan struct{}
	Claim(ctx context.Context, session string) (bool, error)
	Renew(ctx context.Context, session string) (bool, error)
	Release(ctx context.Context, session string) error
	MarkEnded(ctx context.Context, session string, keep time.Duration) error
	Forget(ctx context.Context, session string) error
	Publish(ctx context.Context, e control.Event) error
	Heartbeat(ctx context.Context, active, capacity int, ttl time.Duration) error
}

type timings struct {
	leaseTTL   time.Duration
	renewEvery time.Duration
	// A recording stops when its lease hasn't been renewed for this long,
	// well before the lease can expire in Redis and another recorder take it:
	// at worst it notices stopAfter+renewEvery+callTimeout after the last
	// renewal, and has the rest of leaseTTL to close its chunk.
	stopAfter      time.Duration
	callTimeout    time.Duration
	pollEvery      time.Duration
	heartbeatEvery time.Duration
	heartbeatTTL   time.Duration
	// A share that stopped on its own stays ended this long (see MarkEnded)
	endedKeep  time.Duration
	retryAfter time.Duration
	// Shutdown: time for running recordings to close their chunks
	shutdownWait time.Duration
}

var defaultTimings = timings{
	leaseTTL:       10 * time.Second,
	renewEvery:     2 * time.Second,
	stopAfter:      4 * time.Second,
	callTimeout:    time.Second,
	pollEvery:      2 * time.Second,
	heartbeatEvery: 5 * time.Second,
	heartbeatTTL:   15 * time.Second,
	endedKeep:      time.Hour,
	retryAfter:     10 * time.Second,
	shutdownWait:   20 * time.Second,
}

// runFunc records one session until its context is cancelled (the cause
// says why) or the share ends, and returns the reason.
type runFunc func(ctx context.Context, spec control.Spec) error

type runner struct {
	cancel context.CancelCauseFunc
	done   chan struct{}
	lastOK time.Time // last successful lease claim or renewal
}

type manager struct {
	ctl         controller
	maxSessions int
	t           timings
	log         *slog.Logger
	record      runFunc

	// Recordings run on this context, not the reconcile loop's: a signal
	// stops the loop, and shutdown then stops each recording with
	// session.ErrShutdown so that it is handed over, not reported failed
	base    context.Context
	stopAll context.CancelFunc

	mu        sync.Mutex
	closing   bool
	running   map[string]*runner
	retry     map[string]time.Time
	badLogged map[string]bool
	wake      chan struct{}
}

func newManager(ctl controller, maxSessions int, t timings, log *slog.Logger, record runFunc) *manager {
	base, stopAll := context.WithCancel(context.Background())
	return &manager{ctl: ctl, maxSessions: maxSessions, t: t, log: log, record: record,
		base: base, stopAll: stopAll, running: map[string]*runner{}, retry: map[string]time.Time{},
		badLogged: map[string]bool{}, wake: make(chan struct{}, 1)}
}

func (m *manager) call() (context.Context, context.CancelFunc) {
	return context.WithTimeout(context.Background(), m.t.callTimeout)
}

func (m *manager) poke() {
	select {
	case m.wake <- struct{}{}:
	default:
	}
}

// reconcile stops recordings the backend no longer wants and claims new ones.
func (m *manager) reconcile() {
	ctx, cancel := m.call()
	specs, bad, err := m.ctl.Wanted(ctx)
	cancel()
	if err != nil {
		m.log.Warn("reading wanted recordings", "err", err)
		return
	}
	m.mu.Lock()
	defer m.mu.Unlock()
	if m.closing {
		return
	}
	for id, err := range bad {
		if !m.badLogged[id] {
			m.badLogged[id] = true
			m.log.Error("ignoring an invalid recording request", "session", id, "err", err)
		}
	}
	for id, r := range m.running {
		if _, ok := specs[id]; !ok {
			r.cancel(session.ErrStopped)
		}
	}
	for id := range m.retry {
		if _, ok := specs[id]; !ok {
			delete(m.retry, id)
		}
	}
	ids := make([]string, 0, len(specs))
	for id := range specs {
		ids = append(ids, id)
	}
	sort.Strings(ids)
	for _, id := range ids {
		if len(m.running) >= m.maxSessions {
			return
		}
		if _, ok := m.running[id]; ok || time.Now().Before(m.retry[id]) {
			continue
		}
		ctx, cancel := m.call()
		ok, err := m.ctl.Claim(ctx, id)
		cancel()
		if err != nil {
			m.log.Warn("claiming a recording", "session", id, "err", err)
			return
		}
		if ok {
			m.start(specs[id])
		}
	}
}

// start runs a claimed recording; m.mu is held.
func (m *manager) start(spec control.Spec) {
	rctx, cancel := context.WithCancelCause(m.base)
	r := &runner{cancel: cancel, done: make(chan struct{}), lastOK: time.Now()}
	m.running[spec.SessionID] = r
	metrics.Sessions.Set(float64(len(m.running)))
	log := m.log.With("session", spec.SessionID)
	log.Info("recording", "room", spec.Room, "video", spec.VideoTrackSid, "audio", spec.AudioTrackSid)
	go func() {
		defer close(r.done)
		err := m.record(rctx, spec)
		m.finish(spec, err, log)
	}()
}

// finish handles a recording's end: events, the lease, and retries.
func (m *manager) finish(spec control.Spec, err error, log *slog.Logger) {
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	id := spec.SessionID
	reason := "failed"
	switch {
	case errors.Is(err, session.ErrStopped):
		reason = "stopped"
		_ = m.ctl.Publish(ctx, control.Event{Type: control.EventEnded, SessionID: id, Reason: reason})
		_ = m.ctl.Forget(ctx, id)
		_ = m.ctl.Release(ctx, id)
	case errors.Is(err, session.ErrUnpublished), errors.Is(err, session.ErrLeft):
		reason = err.Error()
		_ = m.ctl.Publish(ctx, control.Event{Type: control.EventEnded, SessionID: id, Reason: reason})
		_ = m.ctl.MarkEnded(ctx, id, m.t.endedKeep)
	case errors.Is(err, session.ErrShutdown):
		reason = "shutdown"
		_ = m.ctl.Release(ctx, id) // another replica takes over
	case errors.Is(err, session.ErrLeaseLost):
		reason = "lease lost" // not ours to report or release
	default:
		log.Error("recording failed", "err", err)
		ev := control.Event{Type: control.EventFailed, SessionID: id, Error: fmt.Sprint(err)}
		switch {
		case errors.Is(err, session.ErrUnsupportedCodec):
			ev.Code = "unsupported_codec"
		case errors.Is(err, session.ErrCodecChanged):
			ev.Code = "codec_changed"
		}
		_ = m.ctl.Publish(ctx, ev)
		_ = m.ctl.Release(ctx, id)
	}
	metrics.Ended.WithLabelValues(reason).Inc()
	log.Info("recording ended", "reason", reason)
	m.mu.Lock()
	delete(m.running, id)
	if reason == "failed" {
		m.retry[id] = time.Now().Add(m.t.retryAfter)
	}
	metrics.Sessions.Set(float64(len(m.running)))
	m.mu.Unlock()
	m.poke()
}

// renew keeps the leases of running recordings. A recording whose lease is
// someone else's stops at once; one whose lease can't be renewed stops
// stopAfter after its last renewal, before the lease can expire.
func (m *manager) renew() {
	m.mu.Lock()
	runners := make(map[string]*runner, len(m.running))
	for id, r := range m.running {
		runners[id] = r
	}
	m.mu.Unlock()
	for id, r := range runners {
		ctx, cancel := m.call()
		ok, err := m.ctl.Renew(ctx, id)
		cancel()
		now := time.Now()
		m.mu.Lock()
		switch {
		case err == nil && ok:
			r.lastOK = now
		case err == nil:
			r.cancel(session.ErrLeaseLost)
		case now.Sub(r.lastOK) > m.t.stopAfter:
			m.log.Warn("lease not renewed in time: stopping", "session", id, "err", err)
			r.cancel(session.ErrLeaseLost)
		default:
			m.log.Warn("renewing a lease", "session", id, "err", err)
		}
		m.mu.Unlock()
	}
}

func (m *manager) run(ctx context.Context) {
	changes := m.ctl.Changes(ctx)
	poll := time.NewTicker(m.t.pollEvery)
	renew := time.NewTicker(m.t.renewEvery)
	beat := time.NewTicker(m.t.heartbeatEvery)
	defer poll.Stop()
	defer renew.Stop()
	defer beat.Stop()
	m.heartbeat()
	m.reconcile()
	for {
		select {
		case <-ctx.Done():
			return
		case <-changes:
			m.reconcile()
		case <-m.wake:
			m.reconcile()
		case <-poll.C:
			m.reconcile()
		case <-renew.C:
			m.renew()
		case <-beat.C:
			m.heartbeat()
		}
	}
}

func (m *manager) heartbeat() {
	m.mu.Lock()
	n := len(m.running)
	m.mu.Unlock()
	ctx, cancel := m.call()
	defer cancel()
	if err := m.ctl.Heartbeat(ctx, n, m.maxSessions, m.t.heartbeatTTL); err != nil {
		m.log.Warn("heartbeat", "err", err)
	}
}

// shutdown stops every recording with ErrShutdown (their leases are
// released for another replica) and waits for their last chunks.
func (m *manager) shutdown() {
	m.mu.Lock()
	m.closing = true
	var waits []chan struct{}
	for _, r := range m.running {
		r.cancel(session.ErrShutdown)
		waits = append(waits, r.done)
	}
	m.mu.Unlock()
	defer m.stopAll()
	deadline := time.After(m.t.shutdownWait)
	for _, w := range waits {
		select {
		case <-w:
		case <-deadline:
			m.log.Warn("shutdown: recordings still closing")
			return
		}
	}
}
