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
	"strconv"
	"syscall"
	"time"

	"github.com/prometheus/client_golang/prometheus/promhttp"
	"github.com/redis/go-redis/v9"

	"github.com/semaphore-chat/semaphore-chat/recorder/internal/aac"
	"github.com/semaphore-chat/semaphore-chat/recorder/internal/control"
	"github.com/semaphore-chat/semaphore-chat/recorder/internal/metrics"
	"github.com/semaphore-chat/semaphore-chat/recorder/internal/session"
)

// version is set at build time (-ldflags -X main.version=...).
var version = "dev"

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
		FFmpeg:     env("RECORDER_FFMPEG", "/ffmpeg"),
	}
	if c.session.H264, err = strconv.ParseBool(env("RECORDER_H264", "false")); err != nil {
		return c, fmt.Errorf("RECORDER_H264: want true or false")
	}
	keyEvery, err := strconv.ParseFloat(env("RECORDER_KEYFRAME_SECONDS", "10"), 64)
	if err != nil || keyEvery < 0 {
		return c, fmt.Errorf("RECORDER_KEYFRAME_SECONDS: want a number of seconds (0: off)")
	}
	c.session.KeyframeEvery = time.Duration(keyEvery * float64(time.Second))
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

func main() {
	cfg, err := loadConfig()
	log := slog.New(slog.NewJSONHandler(os.Stdout, &slog.HandlerOptions{Level: cfg.logLevel}))
	if err != nil {
		log.Error("configuration", "err", err)
		os.Exit(2)
	}
	cfg.session.Log = log
	// VP8 shares don't need it: say so, but keep running
	if !cfg.session.H264 {
		log.Info("H.264 recording is off (RECORDER_H264): H.264 shares fail as unsupported")
	} else if err := aac.Check(context.Background(), cfg.session.FFmpeg); err != nil {
		log.Warn("no AAC encoder: H.264 shares will record without audio", "err", err)
	}
	rdb := redis.NewClient(cfg.redis)
	defer func() { _ = rdb.Close() }()
	ctl := control.New(rdb, cfg.prefix, cfg.id, defaultTimings.leaseTTL)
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
	m := newManager(ctl, cfg.maxSessions, defaultTimings, log, func(ctx context.Context, spec control.Spec) error {
		return session.Run(ctx, cfg.session, ctl, spec)
	})
	log.Info("recorder starting", "version", version, "id", cfg.id, "max_sessions", cfg.maxSessions, "output", cfg.session.OutputPath)
	// The signal stops the reconcile loop only; recordings run on the
	// manager's own context and are stopped by shutdown, with ErrShutdown
	go m.run(ctx)
	<-ctx.Done()
	log.Info("shutting down")
	m.shutdown()
	shutCtx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
	defer cancel()
	_ = srv.Shutdown(shutCtx)
}
