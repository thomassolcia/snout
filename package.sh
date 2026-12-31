#!/bin/sh
# Builds the Linux packages: a .deb, and a .tar.gz for systems without apt.
# sh package.sh [folder with the built programs] [where to put the packages]
set -eu
cd "$(dirname "$0")"

programs=${1:-}
if [ -z "$programs" ]; then
    # Without this the programs carry the path of the libraries, with the name of whoever builds.
    CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=~" cargo build --release --bin snout --bin snout-service --bin snout-cli
    programs=${CARGO_TARGET_DIR:-target}/release
    if grep -lF "$HOME/" "$programs/snout" "$programs/snout-service" "$programs/snout-cli"; then
        echo "These programs carry the path of your home folder." >&2
        exit 1
    fi
fi
out=${2:-$programs}
app=io.github.thomassolcia.Snout
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml)
arch=$(dpkg --print-architecture)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
# The permissions inside the package cannot depend on who builds it.
umask 022

tree=$work/snout
put() { install -D -m "$1" "$2" "$tree/usr/$3"; }
put 755 "$programs/snout" bin/snout
put 755 "$programs/snout-cli" bin/snout-cli
put 755 "$programs/snout-service" lib/snout/snout-service
put 644 assets/linux/snout.service lib/systemd/system/snout.service
put 644 "assets/linux/$app.desktop" "share/applications/$app.desktop"
put 644 "assets/linux/$app.policy" "share/polkit-1/actions/$app.policy"
put 644 assets/snout.svg "share/icons/hicolor/scalable/apps/$app.svg"
put 644 assets/snout.png "share/icons/hicolor/512x512/apps/$app.png"
put 644 assets/copyright share/doc/snout/copyright

mkdir -p "$out"
out=$(cd "$out" && pwd)
folder=snout-$version-linux-$(uname -m)
mkdir "$work/$folder"
cp -r "$tree/usr" "$work/$folder/usr"
install -m 755 assets/linux/install.sh "$work/$folder/install.sh"
install -m 644 LICENSE "$work/$folder/LICENSE"
tar -C "$work" --owner=0 --group=0 --sort=name -czf "$out/$folder.tar.gz" "$folder"

# dpkg-shlibdeps looks at the libraries each program asks for and says which packages and versions it needs. It only works with the folders laid out like those of a Debian package.
mkdir "$tree/DEBIAN" "$work/debian"
printf 'Source: snout\n\nPackage: snout\nArchitecture: any\n' > "$work/debian/control"
needs=$(cd "$work" && dpkg-shlibdeps -O snout/usr/bin/snout snout/usr/bin/snout-cli snout/usr/lib/snout/snout-service)
needs=${needs#shlibs:Depends=}

install -m 755 assets/linux/deb/postinst assets/linux/deb/prerm assets/linux/deb/postrm "$tree/DEBIAN"
(cd "$tree" && find usr -type f -exec md5sum {} + | LC_ALL=C sort -k 2) > "$tree/DEBIAN/md5sums"
cat > "$tree/DEBIAN/control" <<END
Package: snout
Version: $version
Architecture: $arch
Maintainer: Thomas Solcia <thomassolcia.contato@gmail.com>
Installed-Size: $(du -sk "$tree/usr" | cut -f 1)
Depends: $needs
Recommends: bubblewrap, curl | wget, pkexec | policykit-1, poppler-utils, xdg-utils
Section: utils
Priority: optional
Homepage: https://github.com/thomassolcia/snout
Description: instant file search with a compact index
 Snout looks through every disk of the computer and refreshes the list at each
 letter you type. A small service keeps the index up to date, so there is
 nothing to wait for when the window opens.
 .
 Bubblewrap is what lets it open files made by others safely, poppler-utils
 reads the text inside PDFs, xdg-utils opens the files in their programs, and
 pkexec asks for the password when someone changes the disks in the search.
END
dpkg-deb --root-owner-group -Zxz --build "$tree" "$out/snout_${version}_$arch.deb" >/dev/null
ls -l "$out/snout_${version}_$arch.deb" "$out/$folder.tar.gz" | awk '{ printf "%s  %d KB\n", $NF, $5 / 1024 }'
