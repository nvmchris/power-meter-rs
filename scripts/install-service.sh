#!/usr/bin/env sh
# Install power-meter as a systemd user service so it counts all the time
# (starts at boot when lingering is enabled: loginctl enable-linger "$USER").
set -eu

PROJECT_DIR=$(cd "$(dirname "$0")/.." && pwd)
BIN="$PROJECT_DIR/target/release/power-meter"
UNIT_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"

(cd "$PROJECT_DIR" && cargo build --release)

mkdir -p "$UNIT_DIR"
cat > "$UNIT_DIR/power-meter.service" <<EOF
[Unit]
Description=Power Meter (counts the computer's electricity use)

[Service]
WorkingDirectory=$PROJECT_DIR
# Reachable from the phone over Tailscale/LAN, like apps project-hub launches.
# Set HOST=127.0.0.1 in .env to keep it local-only.
Environment=HOST=0.0.0.0
EnvironmentFile=-$PROJECT_DIR/.env
ExecStart=$BIN
Restart=on-failure

[Install]
WantedBy=default.target
EOF

systemctl --user daemon-reload
systemctl --user enable power-meter.service
systemctl --user restart power-meter.service # also picks up a changed unit
systemctl --user is-active power-meter.service
