// Command recorder records screen shares for passthrough replay. It takes
// recordings the backend asks for in Redis (internal/control), at most
// RECORDER_MAX_SESSIONS at a time, holding a lease on each so that exactly
// one replica records a share; see the package README for the contract.
package main

import (
	"context"
	"errors"
	"fmt"
	"log/slog"
	"net"
	"net/http"
	"os"
	"os/signal"
	"sort"
	"strconv"
	"sync"
	"syscall"
	"time"

	"github.com/prometheus/client_golang/prometheus/promhttp"
	"github.com/redis/go-redis/v9"

	"github.com/semaphore-chat/semaphore-chat/recorder/internal/control"
	"github.com/semaphore-chat/semaphore-chat/recorder/internal/metrics"
	"github.com/semaphore-chat/semaphore-chat/recorder/internal/session"
)

// version is set at build time (-ldflags -X main.version=...).
var version = "dev"

const (
	leaseTTL     = 10 * time.Second
	renewEvery   = 3 * time.Second
	pollEvery    = 2 * time.Second
	heartbeatTTL = 15 * time.Second
	// A share that stopped on its own stays ended this long (see MarkEnded)
	endedKeep = time.Hour
	// Wait before retrying a recording that failed
	retryAfter = 10 * time.Second
	// Shutdown: time for running recordings to close their chunks
	shutdownWait = 20 * time.Second
)

type config struct {
	session     session.Config
	redis       *redis.Options
	id          string
	prefix      string
	maxSessions int
	httpAddr    string
	reportWait  time.Duration
	logLevel    slog.Level
}

func env(k, def string) string {
	if v := os.Getenv(k); v != "" {
		return v
	}
	return def
}

func loadConfig() (config, error) {
	var c config
	host, _ := os.Hostname()
	c.id = env("RECORDER_ID", host)
	c.prefix = env("RECORDER_KEY_PREFIX", "replay:rec:")
	var err error
	if c.maxSessions, err = strconv.Atoi(env("RECORDER_MAX_SESSIONS", "8")); err != nil || c.maxSessions < 1 {
		return c, fmt.Errorf("RECORDER_MAX_SESSIONS: want a positive number")
	}
	wait, err := strconv.ParseFloat(env("RECORDER_REPORT_WAIT_SECONDS", "15"), 64)
	if err != nil || wait <= 0 {
		return c, fmt.Errorf("RECORDER_REPORT_WAIT_SECONDS: want a positive number")
	}
	c.reportWait = time.Duration(wait * float64(time.Second))
	c.httpAddr = ":" + env("RECORDER_HTTP_PORT", "8090")
	if err := c.logLevel.UnmarshalText([]byte(env("LOG_LEVEL", "info"))); err != nil {
		return c, fmt.Errorf("LOG_LEVEL: %w", err)
	}

	c.session = session.Config{
		LiveKitURL: os.Getenv("LIVEKIT_URL"),
		APIKey:     os.Getenv("LIVEKIT_API_KEY"),
		APISecret:  os.Getenv("LIVEKIT_API_SECRET"),
		OutputPath: env("RECORDER_OUTPUT_PATH", "/recordings"),
		ReportWait: c.reportWait,
		TrackWait:  20 * time.Second,
	}
	if c.session.LiveKitURL == "" || c.session.APIKey == "" || c.session.APISecret == "" {
		return c, errors.New("LIVEKIT_URL, LIVEKIT_API_KEY and LIVEKIT_API_SECRET are required")
	}

	if url := os.Getenv("REDIS_URL"); url != "" {
		if c.redis, err = redis.ParseURL(url); err != nil {
			return c, fmt.Errorf("REDIS_URL: %w", err)
		}
	} else {
		db, _ := strconv.Atoi(env("REDIS_DB", "0"))
		c.redis = &redis.Options{
			Addr:     net.JoinHostPort(env("REDIS_HOST", "localhost"), env("REDIS_PORT", "6379")),
			Password: os.Getenv("REDIS_PASSWORD"),
			DB:       db,
		}
	}
	return c, nil
}

type runner struct {
	cancel context.CancelCauseFunc
	done   chan struct{}
}

type manager struct {
	cfg config
	ctl *control.Control
	log *slog.Logger

	mu        sync.Mutex
	running   map[string]*runner
	retry     map[string]time.Time
	badLogged map[string]bool
	wake      chan struct{}
}

func (m *manager) poke() {
	select {
	case m.wake <- struct{}{}:
	default:
	}
}

// reconcile stops recordings the backend no longer wants and claims new ones.
func (m *manager) reconcile(ctx context.Context) {
	specs, bad, err := m.ctl.Wanted(ctx)
	if err != nil {
		m.log.Warn("reading wanted recordings", "err", err)
		return
	}
	m.mu.Lock()
	defer m.mu.Unlock()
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
		if len(m.running) >= m.cfg.maxSessions {
			return
		}
		if _, ok := m.running[id]; ok || time.Now().Before(m.retry[id]) {
			continue
		}
		ok, err := m.ctl.Claim(ctx, id)
		if err != nil {
			m.log.Warn("claiming a recording", "session", id, "err", err)
			return
		}
		if ok {
			m.start(ctx, specs[id])
		}
	}
}

func (m *manager) start(ctx context.Context, spec control.Spec) {
	rctx, cancel := context.WithCancelCause(ctx)
	r := &runner{cancel: cancel, done: make(chan struct{})}
	m.running[spec.SessionID] = r
	metrics.Sessions.Set(float64(len(m.running)))
	log := m.log.With("session", spec.SessionID)
	log.Info("recording", "room", spec.Room, "video", spec.VideoTrackSid, "audio", spec.AudioTrackSid)
	go func() {
		defer close(r.done)
		err := session.Run(rctx, m.cfg.session, m.ctl, spec)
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
		_ = m.ctl.Release(ctx, id)
		_ = m.ctl.Forget(ctx, id)
	case errors.Is(err, session.ErrUnpublished), errors.Is(err, session.ErrLeft):
		reason = err.Error()
		_ = m.ctl.Publish(ctx, control.Event{Type: control.EventEnded, SessionID: id, Reason: reason})
		_ = m.ctl.MarkEnded(ctx, id, endedKeep)
	case errors.Is(err, session.ErrShutdown):
		reason = "shutdown"
		_ = m.ctl.Release(ctx, id) // another replica takes over
	case errors.Is(err, session.ErrLeaseLost):
		reason = "lease lost"
	default:
		log.Error("recording failed", "err", err)
		_ = m.ctl.Publish(ctx, control.Event{Type: control.EventFailed, SessionID: id, Error: fmt.Sprint(err)})
		_ = m.ctl.Release(ctx, id)
	}
	metrics.Ended.WithLabelValues(reason).Inc()
	log.Info("recording ended", "reason", reason)
	m.mu.Lock()
	delete(m.running, id)
	if reason == "failed" {
		m.retry[id] = time.Now().Add(retryAfter)
	}
	metrics.Sessions.Set(float64(len(m.running)))
	m.mu.Unlock()
	m.poke()
}

// renew keeps the leases of running recordings; one that can't be renewed
// for a whole lease period is stopped, since another replica may have it.
func (m *manager) renew(ctx context.Context, failingSince map[string]time.Time) {
	m.mu.Lock()
	ids := make(map[string]*runner, len(m.running))
	for id, r := range m.running {
		ids[id] = r
	}
	m.mu.Unlock()
	for id, r := range ids {
		ok, err := m.ctl.Renew(ctx, id)
		switch {
		case err == nil && ok:
			delete(failingSince, id)
		case err == nil:
			r.cancel(session.ErrLeaseLost)
		default:
			if _, ok := failingSince[id]; !ok {
				failingSince[id] = time.Now()
			}
			if time.Since(failingSince[id]) > leaseTTL {
				r.cancel(session.ErrLeaseLost)
			}
		}
	}
}

func (m *manager) run(ctx context.Context) {
	changes := m.ctl.Changes(ctx)
	poll := time.NewTicker(pollEvery)
	renew := time.NewTicker(renewEvery)
	beat := time.NewTicker(5 * time.Second)
	defer poll.Stop()
	defer renew.Stop()
	defer beat.Stop()
	failing := map[string]time.Time{}
	m.heartbeat(ctx)
	m.reconcile(ctx)
	for {
		select {
		case <-ctx.Done():
			return
		case <-changes:
			m.reconcile(ctx)
		case <-m.wake:
			m.reconcile(ctx)
		case <-poll.C:
			m.reconcile(ctx)
		case <-renew.C:
			m.renew(ctx, failing)
		case <-beat.C:
			m.heartbeat(ctx)
		}
	}
}

func (m *manager) heartbeat(ctx context.Context) {
	m.mu.Lock()
	n := len(m.running)
	m.mu.Unlock()
	if err := m.ctl.Heartbeat(ctx, n, m.cfg.maxSessions, heartbeatTTL); err != nil {
		m.log.Warn("heartbeat", "err", err)
	}
}

// shutdown stops every recording (their leases are released for another
// replica) and waits for their last chunks.
func (m *manager) shutdown() {
	m.mu.Lock()
	var waits []chan struct{}
	for _, r := range m.running {
		r.cancel(session.ErrShutdown)
		waits = append(waits, r.done)
	}
	m.mu.Unlock()
	deadline := time.After(shutdownWait)
	for _, w := range waits {
		select {
		case <-w:
		case <-deadline:
			m.log.Warn("shutdown: recordings still closing")
			return
		}
	}
}

func main() {
	cfg, err := loadConfig()
	log := slog.New(slog.NewJSONHandler(os.Stdout, &slog.HandlerOptions{Level: cfg.logLevel}))
	if err != nil {
		log.Error("configuration", "err", err)
		os.Exit(2)
	}
	cfg.session.Log = log
	rdb := redis.NewClient(cfg.redis)
	defer func() { _ = rdb.Close() }()
	ctl := control.New(rdb, cfg.prefix, cfg.id, leaseTTL)
	metrics.Capacity.Set(float64(cfg.maxSessions))

	mux := http.NewServeMux()
	mux.HandleFunc("/healthz", func(w http.ResponseWriter, _ *http.Request) { w.WriteHeader(http.StatusOK) })
	mux.HandleFunc("/readyz", func(w http.ResponseWriter, r *http.Request) {
		ctx, cancel := context.WithTimeout(r.Context(), 2*time.Second)
		defer cancel()
		if err := ctl.Ping(ctx); err != nil {
			http.Error(w, "redis: "+err.Error(), http.StatusServiceUnavailable)
			return
		}
		w.WriteHeader(http.StatusOK)
	})
	mux.Handle("/metrics", promhttp.Handler())
	srv := &http.Server{Addr: cfg.httpAddr, Handler: mux, ReadHeaderTimeout: 5 * time.Second}
	go func() {
		if err := srv.ListenAndServe(); err != nil && !errors.Is(err, http.ErrServerClosed) {
			log.Error("http", "err", err)
			os.Exit(1)
		}
	}()

	ctx, stop := signal.NotifyContext(context.Background(), syscall.SIGINT, syscall.SIGTERM)
	defer stop()
	// Recordings outlive ctx (cancelled on a signal) so they can be stopped
	// in order by shutdown
	m := &manager{cfg: cfg, ctl: ctl, log: log, running: map[string]*runner{}, retry: map[string]time.Time{},
		badLogged: map[string]bool{}, wake: make(chan struct{}, 1)}
	log.Info("recorder starting", "version", version, "id", cfg.id, "max_sessions", cfg.maxSessions, "output", cfg.session.OutputPath)
	go m.run(ctx)
	<-ctx.Done()
	log.Info("shutting down")
	m.shutdown()
	shutCtx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
	defer cancel()
	_ = srv.Shutdown(shutCtx)
}
