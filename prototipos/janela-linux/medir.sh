#!/bin/bash
# Abre os protótipos numa tela que só existe na memória, usa cada um do mesmo jeito e mostra quanto gastou.
# Precisa do serviço do Snout no ar e de sway, wtype, grim e dbus-daemon. Uso: medir.sh <pasta dos programas> [pasta das fotos]
P=${1:?pasta dos programas}; FOTOS=$2
# Com o cairo o GTK desenha pelo processador, que é o caminho dele que gasta menos memória.
export XDG_RUNTIME_DIR=$(mktemp -d) LANG=pt_BR.UTF-8 SNOUT_MOLDURA=1 GSK_RENDERER=${GSK_RENDERER:-cairo}
export WAYLAND_DISPLAY=wayland-1 DBUS_SESSION_BUS_ADDRESS=unix:path=$XDG_RUNTIME_DIR/bus
trap 'kill $(jobs -p) 2>/dev/null; wait 2>/dev/null; rm -rf "$XDG_RUNTIME_DIR"' EXIT
dbus-daemon --session --address="$DBUS_SESSION_BUS_ADDRESS" --nofork 2>/dev/null &
printf 'output HEADLESS-1 resolution 1280x800 position 0 0 bg #55585c solid_color\ndefault_border none\nfor_window [app_id=".*"] floating enable\n' > "$XDG_RUNTIME_DIR/sway.conf"
WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1 sway -c "$XDG_RUNTIME_DIR/sway.conf" 2>/dev/null &
until [ -S "$XDG_RUNTIME_DIR/wayland-1" ]; do sleep 0.1; done; sleep 0.5
mkfifo "$XDG_RUNTIME_DIR/rato"; "$P/rato" <>"$XDG_RUNTIME_DIR/rato" >/dev/null & sleep 0.4

ERRO=$XDG_RUNTIME_DIR/erro
abre() { SNOUT_MEDE=$(date +%s%N) "$P/$1" 2>"$ERRO" & pid=$!; sleep "$2"; }
fecha() { kill "$pid"; wait "$pid" 2>/dev/null; }
rato() { echo "$*" > "$XDG_RUNTIME_DIR/rato"; sleep 0.15; }
escreve() { LC_ALL=C.UTF-8 wtype -s 250 -d 70 "$1"; sleep 0.3; }
meio() { sed -n "s/^$1 \([0-9.]*\) ms/\1/p" | sort -n | awk '{v[NR]=$1} END{printf "%s", NR ? v[int((NR+1)/2)] : "-"}'; }
# O tempo de processador do processo inteiro, em milésimos, com as threads que já acabaram. O sistema conta de 10 em 10.
processador() { awk '{print ($14 + $15) * 10}' "/proc/$1/stat"; }
# O de cada thread, em nanossegundos, para o que é pequeno demais para a conta de cima.
threads() { for t in /proc/$1/task/*; do echo "${t##*/} $(cut -d' ' -f1 "$t/schedstat")"; done; }
memoria() { awk '/^(Pss|Pss_Anon|Pss_Shmem|Private_Dirty|Private_Clean):/{v[$1]=$2/1024} END{printf "própria %5.1f, desenho %4.1f, total %5.1f", v["Pss_Anon:"], v["Pss_Shmem:"], v["Pss:"]}' "/proc/$pid/smaps_rollup"; }

for nome in proprio gtk vazia; do
    unset SNOUT_VAZIA; programa=$nome; linha=170; titulo=202
    [ $nome = gtk ] && { linha=164; titulo=197; }
    [ $nome = vazia ] && { export SNOUT_VAZIA=1; programa=gtk; }
    abriu=$(for _ in 1 2 3 4 5 6; do abre $programa 0.6; fecha 2>/dev/null; tail -n +1 "$ERRO"; done | tail -n 5 | meio abriu)
    abre $programa 2; echo "$nome: abriu em $abriu ms"; echo "  aberta:  $(memoria) MB"
    [ $nome = vazia ] && { fecha; continue; }
    antes=$(processador $pid)
    # A lista inteira, arrastando a barra até o meio e voltando pela roda.
    rato vai 1184 235; rato aperta; for y in 300 380 450; do rato vai 1184 $y; done; rato solta
    rato vai 600 500; rato roda 40; sleep 0.7
    [ -n "$FOTOS" ] && grim "$FOTOS/$nome-meio.png"
    escreve "foto praia"; rato clica 460 $linha; rato clica 985 $titulo; rato vai 600 500; rato roda 20; sleep 0.4
    echo "  usada:   $(memoria) MB"
    echo "  da tecla ao desenho: $(meio tecla < "$ERRO") ms; processador neste uso: $(($(processador $pid) - antes)) ms"
    [ -n "$FOTOS" ] && grim "$FOTOS/$nome-uso.png"
    fecha
done
unset SNOUT_VAZIA; juntos=()
for nome in proprio gtk; do abre $nome 0.3; juntos+=("$pid"); done
# O cursor dos dois pisca por uns segundos e para. Só então eles estão parados de verdade.
sleep 13; for pid in "${juntos[@]}"; do threads $pid > "$XDG_RUNTIME_DIR/$pid"; done; sleep 15
for pid in "${juntos[@]}"; do
    gasto=$(threads $pid | awk 'NR == FNR {v[$1] = $2; next} {s += $2 - v[$1]} END {printf "%.1f", s / 1e6}' "$XDG_RUNTIME_DIR/$pid" -)
    echo "parada 15 s, $(cat /proc/$pid/comm): $gasto ms de processador"
done
kill "${juntos[@]}"
