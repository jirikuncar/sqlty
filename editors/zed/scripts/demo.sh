#!/usr/bin/env bash
set -euo pipefail

here=$(cd "$(dirname "$0")/.." && pwd)
gif=$here/../../docs/assets/zed-demo.gif
zed=${ZED:-zed-editor}
display=:${DEMO_DISPLAY:-77}
tmp=$(mktemp -d)
project=$tmp/project
data=$tmp/data
trap 'kill $(jobs -p) 2>/dev/null; rm -rf "$tmp"' EXIT

cargo build --quiet --release --target wasm32-wasip2 --manifest-path "$here/Cargo.toml"
cp "$here/target/wasm32-wasip2/release/sqlty_zed.wasm" "$here/extension.wasm"
mkdir -p "$project" "$data/extensions/installed" "$data/config"
ln -s "$here" "$data/extensions/installed/sqlty"

cat >"$data/config/settings.json" <<EOF
{
  "proxy": "${HTTPS_PROXY:-}",
  "auto_update": false,
  "auto_install_extensions": { "sql": true },
  "telemetry": { "diagnostics": false, "metrics": false },
  "session": { "trust_all_worktrees": true },
  "restore_on_startup": "none",
  "disable_ai": true,
  "format_on_save": "off",
  "show_edit_predictions": false,
  "theme": "One Dark",
  "buffer_font_size": 14,
  "ui_font_size": 14,
  "cursor_blink": false,
  "semantic_tokens": "combined",
  "project_panel": { "dock": "right", "default_width": 0 },
  "collaboration_panel": { "button": false },
  "outline_panel": { "button": false },
  "toolbar": { "breadcrumbs": false, "quick_actions": false },
  "gutter": { "folds": false, "code_actions": false },
  "inlay_hints": { "enabled": false },
  "completions": { "words": "disabled" },
  "hover_popover_delay": 300,
  "languages": { "Python": { "language_servers": ["sqlty"] } }
}
EOF
echo '[{"context": "Workspace", "bindings": {"ctrl-s": "workspace::SaveAll"}}]' >"$data/config/keymap.json"

printf '[tool.sqlty]\nschema = "schema.sql"\n' >"$project/pyproject.toml"
printf 'CREATE TABLE users (\n    id INTEGER PRIMARY KEY,\n    name TEXT NOT NULL,\n    email TEXT NOT NULL\n);\n' >"$project/schema.sql"
printf 'from sqlty import SQL\n\nall_users = SQL[tuple[int, str]]("""--sql\nSELECT id, name FROM users ORDER BY name\n""")\n' >"$project/users.py"

Xvfb "$display" -ac -screen 0 3200x920x24 >/dev/null 2>&1 &
sleep 2
export DISPLAY=$display GPUI_X11_SCALE_FACTOR=2 ZED_ALLOW_EMULATED_GPU=1
(cd "$project" && exec "$zed" --user-data-dir "$data" "$project" >"$tmp/zed.log" 2>&1) &
sleep "${DEMO_STARTUP:-20}"

k() { xdotool key "$@"; }
t() { xdotool type --delay "${2:-110}" "$1"; }
park() { xdotool mousemove 1400 800; }
open_file() { k ctrl+p; sleep 1; xdotool type --delay 50 "$1"; sleep 1.5; k Return; sleep 2; }
palette_run() { k ctrl+shift+p; sleep 0.8; xdotool type --delay 20 "$1"; sleep 1; k Return; sleep 1; }
hover_fix() {
  xdotool mousemove "$1" "$2"; sleep 0.4; xdotool mousemove $(($1 + 6)) "$2"; sleep 2.6
  xdotool click 1; park; sleep 0.4
  k ctrl+period; sleep 1.6; k Return; sleep 1.5; k ctrl+s; sleep 1.5
}

for window in $(xdotool search --class zed); do xdotool windowmove "$window" 0 0 windowsize "$window" 3200 920 2>/dev/null || true; done
open_file users.py
k ctrl+k Right; sleep 1
open_file schema.sql
palette_run "pane: close other items"
palette_run "workspace: activate pane left"
park; sleep 4

ffmpeg -loglevel error -y -f x11grab -framerate 15 -video_size 3200x920 -i "$display" -c:v libx264 -preset ultrafast -pix_fmt yuv444p "$tmp/demo.mp4" &
recorder=$!
sleep 1

k ctrl+g; sleep 0.3; xdotool type "4:16"; k Return; sleep 1.5
t ", em" 140; sleep 1.2; k Return; sleep 3
hover_fix 520 240
xdotool mousemove 2600 286 click 1; park; k End; sleep 0.6
k ctrl+shift+Left; sleep 0.25; k ctrl+shift+Left; sleep 0.6
k BackSpace BackSpace; sleep 0.8; k ctrl+s; sleep 3
xdotool mousemove 1200 600 click 1; park; sleep 0.3
hover_fix 520 240
k ctrl+End; sleep 0.8
t 'ids = SQL[tuple[str]]("--sql\nSELECT id FROM users u WHERE u.' 60; sleep 2.5; k Return; sleep 0.4
t ' = %(email)s")' 70; sleep 3
k Home; sleep 0.3
hover_fix 370 378
sleep 2

kill -INT "$recorder"; wait "$recorder" || true
palette="split[a][b];[a]palettegen=stats_mode=diff:max_colors=128[p];[b][p]paletteuse=dither=none:diff_mode=rectangle"
ffmpeg -loglevel error -y -ss 1 -i "$tmp/demo.mp4" -vf "crop=3200:852:0:68,mpdecimate=hi=200:lo=100:frac=0,$palette" -fps_mode vfr "$tmp/raw.gif"
gifsicle -O3 "$tmp/raw.gif" -o "$gif"
echo "wrote $gif"
