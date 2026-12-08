// Copyright 2025 LiveKit, Inc.
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

//! Semaphore patch: what the encoder factory and each encoder recorded since
//! the last call. See `webrtc-sys/include/livekit/diagnostics.h`.

/// The diagnostics recorded since the last call, one line each (the oldest are
/// dropped past a few hundred). Thread-safe; draining empties the ring.
pub fn take_encoder_diagnostics() -> Vec<String> {
    webrtc_sys::webrtc::ffi::take_encoder_diagnostics().into_iter().collect()
}
