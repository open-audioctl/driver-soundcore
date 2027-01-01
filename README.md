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
curl -fLO https://github.com/open-audioctl/daemon/releases/download/v1.2.0/open-audioctl_1.2.0-1_amd64.deb
curl -fLO https://github.com/open-audioctl/driver-soundcore/releases/download/v1.2.0/open-audioctl-driver-soundcore_1.2.0-1_amd64.deb
sudo apt install ./open-audioctl_1.2.0-1_amd64.deb ./open-audioctl-driver-soundcore_1.2.0-1_amd64.deb
```

## Supported Models & Current Scope

| Model | Discovery | Features |
|---|---|---|
| Soundcore VR P10 (`vr-p10`) | USB dongle `291a:385d` and Bluetooth `soundcore VR P10` | Dongle and interface status, Bluetooth Classic diagnostics, and notification capture with confirmation |

The driver is read-only by default. Mode switching and firmware updates are unavailable. USB dongle detection requires no additional udev rule.

## Documentation

- [Development & Verification](docs/development.md) — building from source, custom local artwork, and verification commands.

## License

This project is licensed under MITNC-1.1 (`LicenseRef-MITNC-1.1`). See [LICENSE](LICENSE).
