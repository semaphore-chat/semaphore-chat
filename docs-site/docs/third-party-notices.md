# Third-party notices

Semaphore Chat is [AGPL-3.0-only](license.md). The libraries, fonts and icons it includes keep their own licenses.
The native apps carry their notices with them:

| Download | Where the notices are |
|---|---|
| Linux .deb and .rpm | `/usr/share/doc/semaphore-chat-native/` (`LICENSE.md`, `THIRD-PARTY-LICENCES.txt`) |
| Linux AppImage | The same folder inside the AppImage |
| Windows installer | `THIRD-PARTY-LICENCES.txt` in the program folder, by default `%LOCALAPPDATA%\Programs\Semaphore` |
| Windows portable zip | `LICENSE.md` and `THIRD-PARTY-LICENCES.txt` in the zip |
| Android | In the app's settings, **Third-party licenses** |

## ZXing (Android)

The Android app reads sign-in QR codes with [ZXing](https://github.com/zxing/zxing) core, under the
[Apache License 2.0](https://www.apache.org/licenses/LICENSE-2.0).

## FFmpeg (LGPL)

The Windows and Linux apps statically include libwebrtc, in the prebuilt form published by
[LiveKit](https://github.com/livekit/rust-sdks). It contains parts of [FFmpeg](https://ffmpeg.org), which are licensed
under the [LGPL-2.1-or-later](https://www.gnu.org/licenses/old-licenses/lgpl-2.1.html). Sources:
[WebRTC](https://webrtc.googlesource.com/src) and [FFmpeg](https://ffmpeg.org/download.html). The app's own source
and build scripts are in the [repository](https://github.com/semaphore-chat/semaphore-chat/tree/main/native).

The server's container image installs FFmpeg from its Linux distribution's packages.

## OpenH264

OpenH264 Video Codec provided by Cisco Systems, Inc. It is not part of any download: the desktop app fetches it from
Cisco on computers that need it, and you can turn that off (see [Privacy](privacy.md)). Cisco's license for that
binary is at <https://www.openh264.org/BINARY_LICENSE.txt>.
