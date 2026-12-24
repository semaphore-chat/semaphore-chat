/*
 * Copyright 2025 LiveKit, Inc.
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *     http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */

#include "livekit/webrtc.h"

#include <algorithm>
#include <atomic>
#include <iostream>
#include <memory>

#include "livekit/audio_track.h"
#include "livekit/media_stream_track.h"
#include "livekit/rtp_receiver.h"
#include "livekit/rtp_sender.h"
#include "livekit/video_track.h"
#include "rtc_base/logging.h"
#include "rtc_base/crypto_random.h"
#include "rtc_base/synchronization/mutex.h"

#ifdef WEBRTC_WIN
#include "rtc_base/win32.h"
#endif

namespace livekit_ffi {

static webrtc::Mutex g_mutex{};
// Can't be atomic, we're using a Mutex because we need to wait for the
// execution of the first init
static uint32_t g_release_counter(0);

RtcRuntime::RtcRuntime() {
  RTC_LOG(LS_VERBOSE) << "RtcRuntime()";

  {
    // Not the best way to do it...
    webrtc::MutexLock lock(&g_mutex);
    if (g_release_counter == 0) {
      RTC_CHECK(webrtc::InitializeSSL()) << "Failed to InitializeSSL()";

#ifdef WEBRTC_WIN
      WSADATA data;
      WSAStartup(MAKEWORD(1, 0), &data);
#endif
    }
    g_release_counter++;
  }

  network_thread_ = webrtc::Thread::CreateWithSocketServer();
  network_thread_->SetName("network_thread", &network_thread_);
  network_thread_->Start();
  worker_thread_ = webrtc::Thread::Create();
  worker_thread_->SetName("worker_thread", &worker_thread_);
  worker_thread_->Start();
  signaling_thread_ = webrtc::Thread::Create();
  signaling_thread_->SetName("signaling_thread", &signaling_thread_);
  signaling_thread_->Start();
}

RtcRuntime::~RtcRuntime() {
  RTC_LOG(LS_VERBOSE) << "~RtcRuntime()";

  worker_thread_->Stop();
  signaling_thread_->Stop();
  network_thread_->Stop();

  {
    webrtc::MutexLock lock(&g_mutex);
    g_release_counter--;
    if (g_release_counter == 0) {
      RTC_CHECK(webrtc::CleanupSSL()) << "Failed to CleanupSSL()";

#ifdef WEBRTC_WIN
      WSACleanup();
#endif
    }
  }
}

webrtc::Thread* RtcRuntime::network_thread() const {
  return network_thread_.get();
}

webrtc::Thread* RtcRuntime::worker_thread() const {
  return worker_thread_.get();
}

webrtc::Thread* RtcRuntime::signaling_thread() const {
  return signaling_thread_.get();
}

std::shared_ptr<MediaStreamTrack> RtcRuntime::get_or_create_media_stream_track(
    webrtc::scoped_refptr<webrtc::MediaStreamTrackInterface> rtc_track) {
  // Semaphore patch: a call's audio and screen capture stop in a fixed order when it ends.
  std::vector<std::shared_ptr<MediaStreamTrack>> held;
  webrtc::MutexLock lock(&mutex_);
  for (std::weak_ptr<MediaStreamTrack> weak_existing_track :
       media_stream_tracks_) {
    if (std::shared_ptr<MediaStreamTrack> existing_track =
            weak_existing_track.lock()) {
      if (existing_track->rtc_track() == rtc_track) {
        return existing_track;
      }
      held.push_back(std::move(existing_track));
    }
  }

  if (rtc_track->kind() == webrtc::MediaStreamTrackInterface::kVideoKind) {
    std::shared_ptr<VideoTrack> video_track =
        std::shared_ptr<VideoTrack>(new VideoTrack(
            shared_from_this(),
            webrtc::scoped_refptr<webrtc::VideoTrackInterface>(
                static_cast<webrtc::VideoTrackInterface*>(rtc_track.get()))));

    media_stream_tracks_.push_back(
        std::static_pointer_cast<MediaStreamTrack>(video_track));
    return video_track;
  } else {
    std::shared_ptr<AudioTrack> audio_track =
        std::shared_ptr<AudioTrack>(new AudioTrack(
            shared_from_this(),
            webrtc::scoped_refptr<webrtc::AudioTrackInterface>(
                static_cast<webrtc::AudioTrackInterface*>(rtc_track.get()))));

    media_stream_tracks_.push_back(
        std::static_pointer_cast<MediaStreamTrack>(audio_track));
    return audio_track;
  }
}

std::shared_ptr<AudioTrack> RtcRuntime::get_or_create_audio_track(
    webrtc::scoped_refptr<webrtc::AudioTrackInterface> track) {
  return std::static_pointer_cast<AudioTrack>(
      get_or_create_media_stream_track(track));
}

std::shared_ptr<VideoTrack> RtcRuntime::get_or_create_video_track(
    webrtc::scoped_refptr<webrtc::VideoTrackInterface> track) {
  return std::static_pointer_cast<VideoTrack>(
      get_or_create_media_stream_track(track));
}

LogSink::LogSink(
    rust::Fn<void(rust::String message, LoggingSeverity severity)> fnc)
    : fnc_(fnc) {
  // m150 replaced the old "release builds don't log" default with LoggingConfig,
  // which defaults to log_to_stderr=true / debug_severity=LS_INFO and installs
  // itself on the first log call. That writes straight to stderr, bypassing this
  // sink and therefore the Rust log facade, so nothing downstream can filter it.
  // Route everything through the sink only.
  webrtc::LogMessage::SetLogToStderr(false);
  webrtc::LogMessage::LogToDebug(webrtc::LoggingSeverity::LS_NONE);

  webrtc::LogMessage::AddLogToStream(this, webrtc::LoggingSeverity::LS_VERBOSE);
}

LogSink::~LogSink() {
  webrtc::LogMessage::RemoveLogToStream(this);
}

void LogSink::OnLogMessage(const std::string& message,
                           webrtc::LoggingSeverity severity) {
  fnc_(rust::String::lossy(message), static_cast<LoggingSeverity>(severity));
}

std::unique_ptr<LogSink> new_log_sink(
    rust::Fn<void(rust::String, LoggingSeverity)> fnc) {
  return std::make_unique<LogSink>(fnc);
}

rust::String create_random_uuid() {
  return webrtc::CreateRandomUuid();
}

// Semaphore patch: the H.264 level helpers (include/livekit/h264_level.h).
namespace {

struct H264LevelLimit {
  uint32_t level_idc;
  uint32_t max_fs;      // MaxFS, macroblocks.
  uint32_t max_mbps;    // MaxMBPS, macroblocks per second.
  uint32_t max_br_kbps; // MaxBR for Baseline/Main/Extended, 1000 bits/s.
};

// ITU-T H.264 Table A-1, the Constrained Baseline columns of MaxBR, in level
// order. Level 1b is left out: the level an encoder writes is never that low.
constexpr H264LevelLimit kH264LevelLimits[] = {
    {10, 99, 1485, 64},        {11, 396, 3000, 192},
    {12, 396, 6000, 384},      {13, 396, 11880, 768},
    {20, 396, 11880, 2000},    {21, 792, 19800, 4000},
    {22, 1620, 30000, 4000},   {30, 1620, 40500, 10000},
    {31, 3600, 108000, 14000}, {32, 5120, 216000, 20000},
    {40, 8192, 245760, 20000}, {41, 8192, 245760, 50000},
    {42, 8192, 522240, 50000}, {50, 22080, 589824, 135000},
    {51, 36864, 983040, 240000}, {52, 36864, 2073600, 240000},
    {60, 139264, 4177920, 240000}, {61, 139264, 8355840, 480000},
    {62, 139264, 16711680, 800000},
};

constexpr uint32_t kH264MaxLevelIdc = 62;

}  // namespace

uint32_t h264_level_idc(webrtc::H264Level level) {
  if (level == webrtc::H264Level::kLevel1_b) {
    return 9;
  }
  return static_cast<uint32_t>(level);
}

uint32_t h264_required_level_idc(uint32_t width,
                                 uint32_t height,
                                 uint32_t fps,
                                 uint32_t bitrate_bps) {
  const uint64_t frame_mbs =
      static_cast<uint64_t>((width + 15) / 16) * ((height + 15) / 16);
  const uint64_t mbps = frame_mbs * fps;
  const uint64_t kbps = (static_cast<uint64_t>(bitrate_bps) + 999) / 1000;
  for (const H264LevelLimit& limit : kH264LevelLimits) {
    if (frame_mbs <= limit.max_fs && mbps <= limit.max_mbps &&
        kbps <= limit.max_br_kbps) {
      return limit.level_idc;
    }
  }
  return kH264MaxLevelIdc;
}

uint32_t h264_encoder_level_idc(uint32_t negotiated_level_idc,
                                uint32_t width,
                                uint32_t height,
                                uint32_t fps,
                                uint32_t bitrate_bps,
                                uint32_t max_level_idc) {
  const uint32_t required =
      h264_required_level_idc(width, height, fps, bitrate_bps);
  uint32_t level = std::max(negotiated_level_idc, required);
  level = std::min(level, max_level_idc == 0 ? kH264MaxLevelIdc : max_level_idc);
  if (level > kH264MaxLevelIdc) {
    level = kH264MaxLevelIdc;
  }
  if (negotiated_level_idc != 0 && level > negotiated_level_idc) {
    EncoderDiagnostic("encoder H264: level raised from " +
                      h264_level_name(negotiated_level_idc) + " to " +
                      h264_level_name(level) + " for " +
                      std::to_string(width) + "x" + std::to_string(height) +
                      "@" + std::to_string(fps));
  }
  return level;
}

std::string h264_level_name(uint32_t level_idc) {
  if (level_idc == 0) {
    return "unknown";
  }
  if (level_idc == 9) {
    return "1b";
  }
  return std::to_string(level_idc / 10) + "." +
         std::to_string(level_idc % 10);
}

}  // namespace livekit_ffi
