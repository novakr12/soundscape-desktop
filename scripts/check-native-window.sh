#!/usr/bin/env bash
set -euo pipefail

binary="$(realpath "${1:-target/release/soundscape-native}")"
[ -x "$binary" ] || { echo "No native binary at $binary; build it with cargo build --release -p soundscape-native" >&2; exit 2; }

if [ -z "${SOUNDSCAPE_WINDOW_CHECK_DIR:-}" ]; then
    work="$(mktemp -d)"
    trap 'rm -rf "$work"' EXIT
    cat >"$work/bus.conf" <<'BUS'
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:tmpdir=/tmp</listen>
  <auth>EXTERNAL</auth>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
BUS
    status=0
    bwrap --dev-bind / / --proc /proc --tmpfs "/run/user/$(id -u)" --unshare-pid --die-with-parent \
        --setenv SOUNDSCAPE_WINDOW_CHECK_DIR "$work" \
        dbus-run-session --config-file="$work/bus.conf" -- "$0" "$binary" || status=$?
    exit "$status"
fi

work="$SOUNDSCAPE_WINDOW_CHECK_DIR"
export XDG_RUNTIME_DIR="/run/user/$(id -u)"
chmod 700 "$XDG_RUNTIME_DIR"
export XDG_CONFIG_HOME="$work/config" XDG_DATA_HOME="$work/data" XDG_CACHE_HOME="$work/cache"
export QT_LOGGING_RULES="kwin_scripting=true;js=true" QT_FORCE_STDERR_LOGGING=1
unset DISPLAY
socket=window-check
log="$work/kwin.log"
failures=0

kwin_wayland --virtual --no-lockscreen --socket "$socket" --width 1280 --height 800 >"$log" 2>&1 &
kwin=$!
app=""
cleanup() {
    [ -n "$app" ] && kill "$app" 2>/dev/null || true
    kill "$kwin" 2>/dev/null || true
    wait 2>/dev/null || true
}
trap cleanup EXIT

for _ in $(seq 100); do
    [ -S "$XDG_RUNTIME_DIR/$socket" ] && gdbus introspect --session --dest org.kde.KWin --object-path /Scripting >/dev/null 2>&1 && break
    sleep 0.1
done
[ -S "$XDG_RUNTIME_DIR/$socket" ] || { echo "KWin did not start:"; tail -20 "$log"; exit 1; }
export WAYLAND_DISPLAY="$socket"

run_kwin_script() {
    local name="check$RANDOM$RANDOM" file="$work/$1.js" id
    printf '%s\n' "$2" >"$file"
    id="$(gdbus call --session --dest org.kde.KWin --object-path /Scripting \
        --method org.kde.kwin.Scripting.loadScript "$file" "$name" | tr -dc '0-9')"
    gdbus call --session --dest org.kde.KWin --object-path "/Scripting/Script$id" \
        --method org.kde.kwin.Script.run >/dev/null
    gdbus call --session --dest org.kde.KWin --object-path /Scripting \
        --method org.kde.kwin.Scripting.unloadScript "$name" >/dev/null
}

ours='workspace.windowList().filter(w => /soundscape/i.test(w.resourceClass + " " + w.caption))'

window_count() {
    local marker="count$RANDOM$RANDOM"
    run_kwin_script count "print(\"$marker \" + $ours.length);"
    for _ in $(seq 20); do
        if grep -q "$marker" "$log"; then
            grep -o "$marker [0-9]*" "$log" | tail -1 | cut -d' ' -f2
            return
        fi
        sleep 0.05
    done
    echo "?"
}

wait_for_windows() {
    local want="$1"
    for _ in $(seq 100); do
        [ "$(window_count)" = "$want" ] && return 0
        sleep 0.2
    done
    return 1
}

check() {
    if "$@"; then echo "PASS $label"; else echo "FAIL $label"; failures=$((failures + 1)); fi
}

"$binary" >"$work/app.log" 2>&1 &
app=$!

label="the window opens"
check wait_for_windows 1

label="Mod+Q style close request closes the window"
run_kwin_script close "$ours.forEach(w => w.closeWindow());"
check wait_for_windows 0

label="the app keeps running in the tray after the window closes"
sleep 1
check kill -0 "$app"

label="launching again hands off and reopens the window"
timeout 20 "$binary" >"$work/second.log" 2>&1 || true
check wait_for_windows 1

label="only one app process is running"
check test "$(pgrep -f -c -- "^$binary")" = 1

if [ "$failures" -gt 0 ]; then
    echo "--- app log"; tail -20 "$work/app.log"
    exit 1
fi
echo "All window checks passed"
