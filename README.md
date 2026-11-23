# power-meter-rs

The Rust version of [power-meter](https://github.com/nvmchris/power-meter), which stays
as the Node.js fallback. One small binary with the dashboard built in.


Counts how much electricity this computer uses and shows it on a local dashboard:
live watts, kWh and cost for today and in total, a 24-hour chart and a per-day table.

Owner: nvmchris

## How it measures

| Part            | Source                                                                   |
| --------------- | ------------------------------------------------------------------------ |
| CPU             | RAPL energy counter, else the AMD SoC power sensor, else a load estimate |
| Graphics card   | `amdgpu` hwmon sensor (`power1_average`)                                 |
| Everything else | fixed `BASE_WATTS` (mainboard, RAM, drives, fans), no sensor exists      |
| Power supply    | total divided by `PSU_EFFICIENCY`                                        |

The result is a good estimate of the power drawn from the wall, not an exact reading
(monitors and other devices are not included). For exact numbers, measure once with a
plug-in meter and adjust `BASE_WATTS` so the dashboard matches.

Energy is only counted while the server is running (see "Always on" below). Gaps (off, suspended) are skipped.

RAPL is root-only by default. Optional, to enable it for normal users:

```bash
sudo scripts/enable-rapl.sh
```

## Install

Needs Linux and a Rust toolchain (`rustup` or your distribution's `rust` package).
SQLite is compiled in, nothing else to install.

```bash
cargo build --release
```

## Run

```bash
./target/release/power-meter
```

Then open <http://127.0.0.1:8104>. Settings are environment variables, see
[.env.example](.env.example). Data is stored in `data/power.db`.

### Always on

To count all the time, install it as a systemd user service (starts automatically,
restarts on failure; settings can go into a `.env` file in the project root):

```bash
scripts/install-service.sh
```

The service listens on all interfaces, so you can open it from your phone through
project-hub (Tailscale/LAN). Put `HOST=127.0.0.1` into `.env` to keep it local-only.

Remove it again with `systemctl --user disable --now power-meter`.

It is listed in project-hub as view-only (`"viewOnly": true`): the hub only opens it and
cannot start or stop it. If you start it by hand while the service is up, the second
instance just waits for the port, so energy is never counted twice.

## Test

```bash
cargo test
cargo clippy --all-targets
```

## Switching from the Node.js version

The database format is the same, so the history carries over. Copy `data/power.db`
(and `.env`, if you have one) from the `power-meter` folder into this one, stop the
old service, then run `scripts/install-service.sh` here. It replaces the
`power-meter` systemd unit with one that runs this binary.
