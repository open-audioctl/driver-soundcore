# Development & Verification

## Building from Source

From this repository, with sibling `contract/` and `driver-common/` repositories, configure the local SDK and build on Linux. Install the development packages for D-Bus, libudev, and OpenSSL, plus `pkg-config`.

```bash
../contract/scripts/export-sdk.sh --dev-config .
cargo build --locked --workspace
```

With the driver installed and the device connected, use the session daemon through `open-audioctl`:

```bash
open-audioctl refresh --json
open-audioctl list --json
open-audioctl show DEVICE_ID --json
open-audioctl section DEVICE_ID diagnostics --json
```

Replace `DEVICE_ID` with the ID from `list`.

## Optional Local Artwork

Save a PNG up to 2 MiB at `~/.local/share/open-audioctl/assets/soundcore/vr-p10.png`. Use `XDG_DATA_HOME` in place of `~/.local/share` if set. The widget uses the standard headphones icon by default.

## Verification

After the source setup, run the workspace verification commands:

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
