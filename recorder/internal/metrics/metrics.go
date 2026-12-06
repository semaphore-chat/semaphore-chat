// Package metrics holds the recorder's Prometheus metrics.
package metrics

import (
	"github.com/prometheus/client_golang/prometheus"
	"github.com/prometheus/client_golang/prometheus/promauto"
)

var (
	Sessions = promauto.NewGauge(prometheus.GaugeOpts{
		Name: "recorder_sessions_active", Help: "Recordings running on this recorder.",
	})
	Capacity = promauto.NewGauge(prometheus.GaugeOpts{
		Name: "recorder_sessions_capacity", Help: "Recordings this recorder takes at most.",
	})
	Chunks = promauto.NewCounter(prometheus.CounterOpts{
		Name: "recorder_chunks_total", Help: "Chunks written.",
	})
	Ended = promauto.NewCounterVec(prometheus.CounterOpts{
		Name: "recorder_sessions_ended_total", Help: "Recordings that stopped, by reason.",
	}, []string{"reason"})
	KeyframeRequests = promauto.NewCounterVec(prometheus.CounterOpts{
		Name: "recorder_keyframe_requests_total", Help: "PLIs sent, by reason.",
	}, []string{"reason"})
	LostPackets = promauto.NewCounterVec(prometheus.CounterOpts{
		Name: "recorder_lost_packets_total", Help: "RTP packets given up on, by kind.",
	}, []string{"kind"})
	DroppedFrames = promauto.NewCounter(prometheus.CounterOpts{
		Name: "recorder_dropped_frames_total", Help: "Video frames not written (truncated, or after a loss until a keyframe).",
	})
	LayerGapFrames = promauto.NewCounter(prometheus.CounterOpts{
		Name: "recorder_layer_gap_frames_total", Help: "H.264 video frames not written because they were of a lower simulcast layer.",
	})
	SilentAudioFrames = promauto.NewCounter(prometheus.CounterOpts{
		Name: "recorder_silent_audio_frames_total", Help: "Silent AAC frames written where a chunk had no audio.",
	})
	AACEncoderStarts = promauto.NewCounter(prometheus.CounterOpts{
		Name: "recorder_aac_encoder_starts_total", Help: "AAC encoder processes started (one per H.264 share, more after a failure).",
	})
	AACEncoderFailures = promauto.NewCounter(prometheus.CounterOpts{
		Name: "recorder_aac_encoder_failures_total", Help: "AAC encoder processes that exited or could not start while needed.",
	})
	ArrivalSync = promauto.NewCounter(prometheus.CounterOpts{
		Name: "recorder_arrival_sync_total", Help: "Recordings mapped by arrival time because a sender report never came.",
	})
	FirstReport = promauto.NewHistogramVec(prometheus.HistogramOpts{
		Name: "recorder_first_sender_report_seconds", Help: "Time from subscribing to a track's first sender report.",
		Buckets: []float64{0.5, 1, 2, 3, 5, 8, 12, 15, 20},
	}, []string{"kind"})
	ReportDrift = promauto.NewHistogramVec(prometheus.HistogramOpts{
		Name: "recorder_sender_report_drift_seconds", Help: "Absolute disagreement of a sender report with the track's anchored clock.",
		Buckets: []float64{0.0005, 0.001, 0.002, 0.005, 0.01, 0.02, 0.05, 0.1},
	}, []string{"kind"})
	WriteErrors = promauto.NewCounter(prometheus.CounterOpts{
		Name: "recorder_write_errors_total", Help: "Recordings stopped by a write error.",
	})
)
