#!/bin/sh
# patchelf as linuxdeploy calls it (it takes the program named in $PATCHELF) while cargo-packager makes an AppImage: the same program linuxdeploy
# would use, except that it never touches twinlex-gateway. linuxdeploy sets an rpath on every ELF file below usr/lib, and an executable
# compiled by Bun no longer starts after patchelf rewrote it (nor after strip). The gateway needs only glibc, so it needs no rpath.
for file; do :; done # the last argument
case "$1 $file" in
"--set-rpath "*/gateway/twinlex-gateway) exit 0 ;;
esac
bundled=$(dirname "$(readlink "/proc/$PPID/exe")")/patchelf # next to the linuxdeploy that called this script
if [ -x "$bundled" ]; then exec "$bundled" "$@"; fi
exec patchelf "$@"
