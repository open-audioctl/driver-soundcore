# Soundcore VR P10 Diagnostic Protocol Notes

This document summarizes the read-only transport behavior implemented by `open-audioctl-soundcore` for **Soundcore VR P10** (A3850 earbuds + Telink 2.4 GHz USB-C dongle).

## Discovery & Endpoint Binding

- **USB-C 2.4 GHz Dongle:** USB HID `VID 0x291a`, `PID 0x385d` (`Telink VR P10 Dongle`). Detection uses read-only sysfs metadata only; no `hidraw` write access or `udev` rule is required.
- **Bluetooth Classic (BR/EDR):** Advertised name/alias prefixes `"soundcore VR P10"` / `"Soundcore VR P10"`.
- **Multi-transport binding:** When discovery reports exactly one VR P10 Bluetooth endpoint and one physical `291a:385d` USB dongle, `probe_devices` binds them into a single logical `earbuds` device. Ambiguous combinations (multiple headsets or multiple dongles) are kept separate.

## Bluetooth ATT over BR/EDR (L2CAP PSM 31)

`open-audioctl-soundcore` implements a pure-Rust ATT diagnostic prober over `open_audioctl_transport::{AttConnector, AttChannel, Clock}` using L2CAP `SEQPACKET` PSM `31`.

### Read-Only Discovery Sequence (`enable_notify = false`, default)

Zero ATT Write Request (`0x12`) or Write Command (`0x52`) PDUs are transmitted.

1. **Primary Services (`0x10` Read By Group Type Request, UUID `0x2800`):** Walks handle range `0x0001..=0xFFFF` until ATT Error Response (`0x01`), timeout, or `0xFFFF`.
2. **Characteristics (`0x08` Read By Type Request, UUID `0x2803`):** Walks each discovered service handle range.
3. **Readable Values (`0x0A` Read Request):** Reads every characteristic whose properties bitmask includes `0x02` (Read), pacing requests with a 30 ms inter-read delay.
4. **Descriptors (`0x04` Find Information Request):** Probes handle gaps between each characteristic value handle and the next declaration (or service end).

### Explicit Notification Capture (`enable_notify = true`, confirm-gated)

Only executed when explicitly requested via the confirmation-gated `att_probe_notify` action with a permitted duration (`1000`, `3000`, or `5000` ms):

1. Sends **one** standard GATT ATT Write Request (`0x12`) to the documented Client Characteristic Configuration Descriptor (CCCD) handle `0x0020` with value `[0x01, 0x00]` (wire bytes: `12 20 00 01 00`).
2. Passively receives incoming ATT PDUs (such as Handle Value Notifications `0x1B`) until the listen window expires or times out.
3. Never sends vendor mode-control or firmware commands.

### Privacy & Safety Guarantees

- Every serialized `AttProbeReport` hardcodes `"address": "[redacted]"` and `"safe_to_write": false`. Real Bluetooth MAC addresses are never emitted in diagnostic JSON.
- ANC/Ambient mode control and firmware flashing are disabled and rejected with `READ_ONLY` until the vendor protocol and BESOTA flow are independently documented and verified.
