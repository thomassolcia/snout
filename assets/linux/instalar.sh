#!/bin/sh
# Põe o Snout num Linux que não usa pacotes .deb.
#   sudo sh instalar.sh           instala, ou atualiza o que já está instalado
#   sudo sh instalar.sh remover   tira o programa e o índice
# Com DESTDIR o programa vai para uma pasta à parte, e o serviço não é ligado.
set -eu
cd "$(dirname "$0")"
root=${DESTDIR:-}
stop() {
    echo "$1" >&2
    exit 1
}

[ -n "$root" ] || [ "$(id -u)" = 0 ] || stop "Rode com sudo: o serviço precisa ser instalado pelo administrador."
if [ -z "$root" ] && dpkg -s snout >/dev/null 2>&1; then
    stop "O Snout já está instalado pelo pacote .deb. Use o apt para atualizar ou remover."
fi
has_systemd() { [ -z "$root" ] && [ -d /run/systemd/system ]; }

case ${1:-instalar} in
instalar)
    for program in usr/bin/snout usr/bin/snout-cli usr/lib/snout/snout-service; do
        lacks=$(LC_ALL=C ldd "$program" 2>&1 | grep "not found" || true)
        [ -z "$lacks" ] || stop "Falta uma biblioteca para $program:
$lacks"
    done
    # O arquivo de um programa aberto não pode ser reescrito, mas pode ser trocado por outro. O install faz isso.
    find usr -type f | while read -r file; do
        mode=644
        [ ! -x "$file" ] || mode=755
        install -D -m "$mode" "$file" "$root/$file"
    done
    # Quem mostra os ícones só procura os novos quando a data desta pasta muda.
    touch "$root/usr/share/icons/hicolor"
    if has_systemd; then
        systemctl daemon-reload
        systemctl enable --quiet snout
        systemctl restart snout
    fi
    echo "O Snout está instalado."
    ;;
remover)
    if has_systemd; then
        systemctl disable --quiet --now snout 2>/dev/null || true
    fi
    find usr -type f | while read -r file; do
        rm -f "$root/$file"
    done
    rm -rf "$root/var/lib/snout"
    rmdir "$root/usr/lib/snout" "$root/usr/share/doc/snout" 2>/dev/null || true
    if has_systemd; then
        systemctl daemon-reload
    fi
    echo "O Snout foi removido."
    ;;
*) stop "Use: sudo sh instalar.sh [remover]" ;;
esac
