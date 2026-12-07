# Cisco's OpenH264 binary licence

`BINARY_LICENSE.txt` is Cisco's licence for its OpenH264 binary, copied byte for byte from
<https://www.openh264.org/BINARY_LICENSE.txt> (v1.0, SHA-256
`bd9f363c5ea11ef723d0304cddacb5273c43c0e1194097c7a045d05273635418`). Do not edit it.

The app downloads Cisco's binary at runtime (`crates/semaphore-app/src/openh264.rs`). Condition 4
of the licence requires its text where licensing information is presented to the end user, so
every desktop package's `THIRD-PARTY-LICENCES.txt` reproduces this file
(`scripts/package-linux.sh`, and `.github/workflows/native-package.yml` for Windows). Condition 3
(the credit where the user controls the binary) is shown under the Settings > Voice & video
switch, and in About while it is on.
