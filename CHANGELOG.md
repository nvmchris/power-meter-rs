# Changelog

All notable changes to this project are documented here.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/)
and the project uses [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Changed

- Rewritten in Rust as a single binary with the dashboard built in. Settings,
  API and the SQLite database are unchanged, so existing history carries over.
  `scripts/install-service.sh` builds the binary and points the service at it.

### Added

- Sampling of CPU and GPU power sensors with energy accumulated per minute in SQLite.
- Dashboard with live watts, kWh and cost for today and in total, a 24-hour chart and daily totals.
- Optional script to make the RAPL energy counters readable without root.
- `scripts/install-service.sh` to run the meter continuously as a systemd user service.
- A second instance waits for the port instead of crashing, so energy is never counted twice.

### Changed

- The background service listens on all interfaces so the phone can open it via project-hub.
