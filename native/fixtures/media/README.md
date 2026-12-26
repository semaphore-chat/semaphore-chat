# Media fixtures

`call-tone.ogg` is the audio the demo participant publishes as its microphone in
`scripts/lk-stack.sh join-demo` (the Android voice device test): a 90-minute mono 48 kHz Opus
tone, 440 Hz sine, about 3.4 MB. The CLI unpublishes the track when the file ends, so the tone must
outlast the whole device-test run (over 30 minutes on CI for the full set, with the demo joined just before it). Regenerate it, from the repository root, with:

```bash
docker run --rm --user "$(id -u):$(id -g)" -v "$PWD/native/fixtures/media:/out" --entrypoint ffmpeg \
  linuxserver/ffmpeg:version-7.1-cli -hide_banner -y \
  -f lavfi -i "sine=frequency=440:sample_rate=48000:duration=5400" \
  -ac 1 -c:a libopus -b:a 4k -application voip /out/call-tone.ogg
```
