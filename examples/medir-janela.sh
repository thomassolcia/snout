#!/bin/bash
# Abre a janela numa tela que só existe na memória, usa como uma pessoa usaria e mostra quanto gastou.
# Precisa do serviço do Snout no ar e de sway, wtype, grim e dbus-daemon. Uso: medir-janela.sh <pasta dos programas> [pasta das fotos]
P=${1:?pasta dos programas}; FOTOS=$2
export XDG_RUNTIME_DIR=$(mktemp -d) LANG=pt_BR.UTF-8 SNOUT_MOLDURA=1
# As configurações vão para a pasta que some no fim, e não para as de quem está medindo.
export XDG_CONFIG_HOME=$XDG_RUNTIME_DIR/config WAYLAND_DISPLAY=wayland-1 DBUS_SESSION_BUS_ADDRESS=unix:path=$XDG_RUNTIME_DIR/bus
trap 'kill $(jobs -p) 2>/dev/null; wait 2>/dev/null; rm -rf "$XDG_RUNTIME_DIR"' EXIT
dbus-daemon --session --address="$DBUS_SESSION_BUS_ADDRESS" --nofork 2>/dev/null &
printf 'xwayland disable\noutput HEADLESS-1 resolution 1280x800 position 0 0 bg #55585c solid_color\ndefault_border none\nfor_window [app_id=".*"] floating enable\n' > "$XDG_RUNTIME_DIR/sway.conf"
WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1 sway -c "$XDG_RUNTIME_DIR/sway.conf" 2>/dev/null &
until [ -S "$XDG_RUNTIME_DIR/wayland-1" ]; do sleep 0.1; done; sleep 0.5
mkfifo "$XDG_RUNTIME_DIR/rato"; "$P/examples/rato" <>"$XDG_RUNTIME_DIR/rato" >/dev/null & sleep 0.4

ERRO=$XDG_RUNTIME_DIR/erro
abre() { SNOUT_MEDE=$(date +%s%N) "$P/snout" 2>"$ERRO" & pid=$!; sleep "$1"; }
fecha() { kill "$pid"; wait "$pid" 2>/dev/null; }
rato() { echo "$*" > "$XDG_RUNTIME_DIR/rato"; sleep 0.15; }
escreve() { LC_ALL=C.UTF-8 wtype -s 250 -d 70 "$1"; sleep 0.3; }
foto() { [ -z "$FOTOS" ] || grim "$FOTOS/$1.png"; }
meio() { sed -n "s/^$1 \([0-9.]*\) ms/\1/p" | sort -n | awk '{v[NR]=$1} END{printf "%s", NR ? v[int((NR+1)/2)] : "-"}'; }
# O tempo de processador do processo inteiro, em milésimos. O sistema conta de 10 em 10.
processador() { awk '{print ($14 + $15) * 10}' "/proc/$pid/stat"; }
# O de cada thread, em nanossegundos, para o que é pequeno demais para a conta de cima.
threads() { cat /proc/$pid/task/*/schedstat | awk '{s += $1} END{printf "%.0f", s}'; }
memoria() { awk '/^(Pss|Pss_Anon|Pss_Shmem):/{v[$1]=$2/1024} END{printf "própria %5.1f, desenho %4.1f, total %5.1f MB\n", v["Pss_Anon:"], v["Pss_Shmem:"], v["Pss:"]}' "/proc/$pid/smaps_rollup"; }

abriu=$(for _ in 1 2 3 4 5 6; do abre 0.6; fecha; cat "$ERRO"; done | tail -n +2 | meio abriu)
abre 2; echo "abriu em $abriu ms"; echo "aberta:       $(memoria)"
antes=$(processador)
# A lista inteira, arrastando a barra até o meio e voltando pela roda.
rato vai 1184 235; rato aperta; for y in 300 380 450; do rato vai 1184 $y; done; rato solta
rato vai 600 500; rato roda 40; sleep 0.7; foto meio
escreve "foto praia"; rato clica 520 176; rato clica 985 208; rato vai 600 500; rato roda 20; sleep 0.4; foto uso
echo "usada:        $(memoria)"
echo "da tecla ao desenho: $(meio tecla < "$ERRO") ms; processador neste uso: $(($(processador) - antes)) ms"
rato clica 268 88; rato vai 300 180; sleep 0.5; foto menu; echo "com menus:    $(memoria)"; wtype -k Escape -k Escape
# O cursor pisca por uns segundos e para. Só então ela está parada de verdade.
sleep 13; antes=$(threads); sleep 10
echo "parada 10 s:  $(threads | awk -v a="$antes" '{printf "%.1f", ($1 - a) / 1e6}') ms de processador, $(memoria)"
fecha
