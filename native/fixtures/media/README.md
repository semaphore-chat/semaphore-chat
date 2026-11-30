# Media fixtures

`call-tone.ogg` is the audio the demo participant publishes as its microphone in
`scripts/lk-stack.sh join-demo` (the Android voice device test): a 5-minute mono 48 kHz Opus
tone, 440 Hz sine, about 6 kb/s and 210 KB. Regenerate it, from the repository root, with:

```bash
docker run --rm --user "$(id -u):$(id -g)" -v "$PWD/native/fixtures/media:/out" --entrypoint ffmpeg \
  linuxserver/ffmpeg:version-7.1-cli -hide_banner -y \
  -f lavfi -i "sine=frequency=440:sample_rate=48000:duration=300" \
  -ac 1 -c:a libopus -b:a 6k -application voip /out/call-tone.ogg
```
