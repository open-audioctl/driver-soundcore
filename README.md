<p align="center">
  <img src="docs/assets/logo.svg" alt="open-audioctl/driver-soundcore" width="640">
</p>

[![CI](https://github.com/open-audioctl/driver-soundcore/actions/workflows/ci.yml/badge.svg)](https://github.com/open-audioctl/driver-soundcore/actions/workflows/ci.yml)
[![License: MITNC-1.1](https://img.shields.io/badge/License-MITNC--1.1-blue.svg)](LICENSE)
[![Contract](https://img.shields.io/badge/Contract-v1.0-0ea5e9.svg)](https://github.com/open-audioctl/contract)
[![MSRV](https://img.shields.io/badge/MSRV-1.100.1-orange.svg)](rust-toolchain.toml)

`open-audioctl` driver for Soundcore audio devices, with a portable diagnostics library in `protocol/`.

## Quick Start

### Arch Linux (AUR)

```bash
yay -S open-audioctl-driver-soundcore
```

This pulls in `open-audioctl` automatically, installs the driver binary and `/usr/share/open-audioctl/drivers/soundcore.toml`, and makes it available to `open-audioctld` immediately.

### Ubuntu / Debian (`.deb`)

Download the `.deb` package for Ubuntu 24.04+ / Debian 13+ from [GitHub Releases](https://github.com/open-audioctl/driver-soundcore/releases/latest) (requires `open-audioctl`):

```bash
curl -fLO https://github.com/open-audioctl/daemon/releases/download/v1.1.2/open-audioctl_1.1.2-1_amd64.deb
curl -fLO https://github.com/open-audioctl/driver-soundcore/releases/download/v1.1.2/open-audioctl-driver-soundcore_1.1.2-1_amd64.deb
sudo apt install ./open-audioctl_1.1.2-1_amd64.deb ./open-audioctl-driver-soundcore_1.1.2-1_amd64.deb
```

### Building from source

From this repository, with sibling `contract/` and `driver-common/` repositories, configure the local SDK and build on Linux. Install the development packages for D-Bus, libudev, and OpenSSL, plus `pkg-config`.

```bash
../contract/scripts/export-sdk.sh --dev-config .
cargo build --locked --workspace
```

With the driver installed and the device connected, use the session daemon through `open-audioctl`.

```bash
open-audioctl refresh --json
open-audioctl list --json
open-audioctl show DEVICE_ID --json
open-audioctl section DEVICE_ID diagnostics --json
```

Replace `DEVICE_ID` with the ID from `list`.

## Supported Models & Current Scope

| Model | Discovery | Features |
|---|---|---|
| Soundcore VR P10 (`vr-p10`) | USB dongle `291a:385d` and Bluetooth `soundcore VR P10` | Dongle and interface status, Bluetooth Classic diagnostics, and notification capture with confirmation |

The driver is read-only by default. Mode switching and firmware updates are unavailable. USB dongle detection requires no additional udev rule.

## Optional Local Artwork

Save a PNG up to 2 MiB at `~/.local/share/open-audioctl/assets/soundcore/vr-p10.png`. Use `XDG_DATA_HOME` in place of `~/.local/share` if set. The widget uses the standard headphones icon by default.

## Verification

After the Quick Start setup, run the workspace verification commands.

```bash
cargo fmt --all -- --check
cargo test --locked --workspace --all-features
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo tree -p open-audioctl-soundcore -e normal
```

Inspect declared models offline (no hardware access):

```bash
cargo run --locked --bin open-audioctl-driver-soundcore -- models --json
```

## License

This project is licensed under MITNC-1.1 (`LicenseRef-MITNC-1.1`). See [LICENSE](LICENSE).
