#!/bin/sh
# Build inside the project, even on a host with a noexec /tmp.
set -eu
cd "$(dirname "$0")"
umask 022
export TMPDIR="$PWD/target/tmp"
mkdir -p "$TMPDIR" dist
pkg=$(sed -n 's/^Package: //p' DEBIAN/control)
ver=$(sed -n 's/^Version: //p' DEBIAN/control)
grep -qx "version = \"$ver\"" Cargo.toml || {
    echo "DEBIAN/control has $ver, Cargo.toml differs" >&2
    exit 1
}
arch=$(sed -n 's/^Architecture: //p' DEBIAN/control)
target=aarch64-unknown-linux-musl
cargo build --offline --locked --release --target "$target"
tmp=$(mktemp -d "$TMPDIR/package.XXXXXXXX")
trap 'rm -rf "$tmp"' EXIT
base=$tmp/data/usr/share/APPLaunch
doc=$tmp/data/usr/share/doc/$pkg
install -Dm644 DEBIAN/control "$tmp/control/control"
install -Dm755 "${CARGO_TARGET_DIR:-target}/$target/release/$pkg" "$base/bin/$pkg"
install -Dm644 "$pkg.desktop" "$base/applications/$pkg.desktop"
install -Dm644 icon.png "$base/share/images/$pkg.png"
install -Dm644 LICENSE "$doc/copyright"

# Read the exact locked versions, including the SDK's bundled font and icon licences.
cargo metadata --offline --locked --format-version 1 > "$tmp/deps.json"
python3 - "$tmp/deps.json" "$doc" <<'PY'
import json, pathlib, sys
doc = pathlib.Path(sys.argv[2])
packages = {p["name"]: pathlib.Path(p["manifest_path"]).parent
            for p in json.loads(pathlib.Path(sys.argv[1]).read_text())["packages"]}
(doc / "gh0st-app-NOTICES.txt").write_bytes((packages["gh0st-app"] / "NOTICES.txt").read_bytes())
with (doc / "copyright").open("a") as out:
    for name in ("serde_json", "serde_core", "itoa", "memchr", "zmij", "zune-core", "zune-jpeg"):
        print("\n" + name, file=out)
        print((packages[name] / "LICENSE-MIT").read_text(), file=out)
PY

# Plain Debian 2.0 archive. No dpkg tools or maintainer scripts required.
deb="${pkg}_${ver}_${arch}.deb"
(
    cd "$tmp"
    printf '2.0\n' > debian-binary
    for part in control data; do
        tar --format=gnu --owner=0 --group=0 --numeric-owner -czf "$part.tar.gz" -C "$part" .
    done
    ar rcs "$deb" debian-binary control.tar.gz data.tar.gz
)
install -m644 "$tmp/$deb" "dist/$deb"
echo "dist/$deb"
