#!/bin/bash
# Opens the window on a screen that exists only in memory, uses it the way a person would and shows what it cost.
# Needs the Snout service running, and sway, wtype, grim and dbus-daemon. Usage: measure-window.sh <folder of the programs> [folder for the screenshots]
P=${1:?folder of the programs}; PICTURES=$2
export XDG_RUNTIME_DIR=$(mktemp -d) LANG=${LANG:-en_US.UTF-8} SNOUT_FRAME=1
# The settings go to the folder that disappears at the end, not to those of whoever is measuring.
export XDG_CONFIG_HOME=$XDG_RUNTIME_DIR/config WAYLAND_DISPLAY=wayland-1 DBUS_SESSION_BUS_ADDRESS=unix:path=$XDG_RUNTIME_DIR/bus
trap 'kill $(jobs -p) 2>/dev/null; wait 2>/dev/null; rm -rf "$XDG_RUNTIME_DIR"' EXIT
dbus-daemon --session --address="$DBUS_SESSION_BUS_ADDRESS" --nofork 2>/dev/null &
printf 'xwayland disable\noutput HEADLESS-1 resolution 1280x800 position 0 0 bg #55585c solid_color\ndefault_border none\nfor_window [app_id=".*"] floating enable\n' > "$XDG_RUNTIME_DIR/sway.conf"
WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1 sway -c "$XDG_RUNTIME_DIR/sway.conf" 2>/dev/null &
until [ -S "$XDG_RUNTIME_DIR/wayland-1" ]; do sleep 0.1; done; sleep 0.5
mkfifo "$XDG_RUNTIME_DIR/mouse"; "$P/examples/mouse" <>"$XDG_RUNTIME_DIR/mouse" >/dev/null & sleep 0.4

TIMES=$XDG_RUNTIME_DIR/times
open() { SNOUT_TIMING=$(date +%s%N) "$P/snout" 2>"$TIMES" & pid=$!; sleep "$1"; }
close() { kill "$pid"; wait "$pid" 2>/dev/null; }
mouse() { echo "$*" > "$XDG_RUNTIME_DIR/mouse"; sleep 0.15; }
write() { LC_ALL=C.UTF-8 wtype -s 250 -d 70 "$1"; sleep 0.3; }
picture() { [ -z "$PICTURES" ] || grim "$PICTURES/$1.png"; }
median() { sed -n "s/^$1 \([0-9.]*\) ms/\1/p" | sort -n | awk '{v[NR]=$1} END{printf "%s", NR ? v[int((NR+1)/2)] : "-"}'; }
# The processor time of the whole process, in milliseconds. The system counts in steps of 10.
processor() { awk '{print ($14 + $15) * 10}' "/proc/$pid/stat"; }
# The time of each thread, in nanoseconds, for what is too small for the count above.
threads() { cat /proc/$pid/task/*/schedstat | awk '{s += $1} END{printf "%.0f", s}'; }
memory() { awk '/^(Pss|Pss_Anon|Pss_Shmem):/{v[$1]=$2/1024} END{printf "own %5.1f, drawing %4.1f, total %5.1f MB\n", v["Pss_Anon:"], v["Pss_Shmem:"], v["Pss:"]}' "/proc/$pid/smaps_rollup"; }

opened=$(for _ in 1 2 3 4 5 6; do open 0.6; close; cat "$TIMES"; done | tail -n +2 | median opened)
open 2; echo "opened in $opened ms"; echo "open:         $(memory)"
before=$(processor)
# The whole list, dragging the bar to the middle and coming back with the wheel.
mouse move 1184 235; mouse press; for y in 300 380 450; do mouse move 1184 $y; done; mouse release
mouse move 600 500; mouse wheel 40; sleep 0.7; picture middle
write "foto praia"; mouse click 520 176; mouse click 985 208; mouse move 600 500; mouse wheel 20; sleep 0.4; picture use
echo "used:         $(memory)"
echo "from key to drawing: $(median key < "$TIMES") ms; processor in this use: $(($(processor) - before)) ms"
mouse click 268 88; mouse move 300 180; sleep 0.5; picture menu; echo "with menus:   $(memory)"; wtype -k Escape -k Escape
# The caret blinks for a few seconds and stops. Only then is the window really still.
sleep 13; before=$(threads); sleep 10
echo "still, 10 s:  $(threads | awk -v a="$before" '{printf "%.1f", ($1 - a) / 1e6}') ms of processor, $(memory)"
