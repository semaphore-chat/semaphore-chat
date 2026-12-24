package main

import (
	"testing"
	"time"
)

func TestKeyframeSeconds(t *testing.T) {
	t.Setenv("LIVEKIT_URL", "ws://livekit:7880")
	t.Setenv("LIVEKIT_API_KEY", "key")
	t.Setenv("LIVEKIT_API_SECRET", "secret")
	for value, want := range map[string]time.Duration{"": 4 * time.Second, "10": 10 * time.Second, "0": 0} {
		t.Setenv("RECORDER_KEYFRAME_SECONDS", value)
		c, err := loadConfig()
		if err != nil {
			t.Fatalf("%q: %v", value, err)
		}
		if c.session.KeyframeEvery != want {
			t.Errorf("%q: every %v, want %v", value, c.session.KeyframeEvery, want)
		}
	}
	t.Setenv("RECORDER_KEYFRAME_SECONDS", "-1")
	if _, err := loadConfig(); err == nil {
		t.Error("a negative interval was accepted")
	}
}
