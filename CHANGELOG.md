# Changelog

This project follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/)
and uses [Semantic Versioning](https://semver.org/).

## [1.2.0] - 2027-01-01

### Changed
- Recognize the short VR P10 name, with exact model boundaries. Ignore user aliases and other generations.

## [1.1.2] - 2026-12-31

### Fixed
- `Cargo.lock` SDK patch entries for `--locked` CI and `.deb` release builds.

## [1.1.1] - 2026-12-31

### Fixed
- Release version metadata (`Cargo.toml`, `PKGBUILD`, `CHANGELOG.md`).

## [1.1.0] - 2026-12-31

### Added
- 15-language embedded localization catalogs (`en`, `ru`, `zh-CN`, `zh-TW`, `ja`, `ko`, `ar`, `es`, `fr`, `de`, `pt`, `it`, `tr`, `pl`, `uk`).

## [1.0.0] - 2026-12-31

### Added

- VR P10 dongle status and read-only ATT discovery.
- Confirmation-gated notification capture. Mode switching and firmware updates are unavailable.
