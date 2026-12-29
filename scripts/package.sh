#!/usr/bin/env bash
# Build dist/<name>.tar.gz with its SHA-256; unpack it and run ./install.sh --no-build.
set -euo pipefail
project_root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
cd "$project_root"
tag=${1:?Usage: scripts/package.sh vX.Y.Z}
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)
[[ $tag == "v$version" ]] || { echo "Tag $tag does not match Cargo.toml version $version" >&2; exit 1; }
cargo build --release --locked
name="vertuhai-$tag-$(uname -m)-linux"
stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT
install -Dm755 target/release/vertuhai "$stage/$name/target/release/vertuhai"
install -Dm644 scripts/cargo-build.sh "$stage/$name/scripts/cargo-build.sh"
install -m755 install.sh "$stage/$name/install.sh"
cp -R assets flow LICENSE NOTICE README.md README.ru.md CHANGELOG.md "$stage/$name/"
mkdir "$stage/$name/docs"
cp -R docs/images docs/guide.md docs/guide.ru.md "$stage/$name/docs/"
mkdir -p dist
tar -czf "dist/$name.tar.gz" -C "$stage" "$name"
(cd dist && sha256sum "$name.tar.gz" > "$name.tar.gz.sha256")
echo "dist/$name.tar.gz"
