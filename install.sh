#!/bin/sh
# TubeSonar installer for macOS and Linux. Downloads one file, checks it, and sets up your MCP clients.
set -eu
base=https://github.com/ToxinNozaki/tubesonar-mcp/releases/latest/download
dir="$HOME/.tubesonar/bin"

case "$(uname -s)" in
  Darwin) file=tubesonar-macos-universal ;;
  Linux)
    case "$(uname -m)" in
      x86_64) file=tubesonar-linux-x64 ;;
      aarch64 | arm64) file=tubesonar-linux-arm64 ;;
      *) echo "No build for $(uname -m). Try: cargo install --git https://github.com/ToxinNozaki/tubesonar-mcp" && exit 1 ;;
    esac ;;
  *) echo "Use install.ps1 on Windows." && exit 1 ;;
esac

mkdir -p "$dir"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
echo "Downloading TubeSonar..."
curl -fsSL "$base/$file" -o "$tmp/$file" || {
  echo "No download for this system yet. Try: cargo install --git https://github.com/ToxinNozaki/tubesonar-mcp && tubesonar setup"
  exit 1
}
curl -fsSL "$base/SHA256SUMS" -o "$tmp/sums"
cd "$tmp"
grep " $file\$" sums > one || { echo "No checksum found. Nothing was installed." && exit 1; }
if command -v sha256sum > /dev/null; then sha256sum -c one > /dev/null; else shasum -a 256 -c one > /dev/null; fi
chmod +x "$file"
mv "$file" "$dir/tubesonar"
# Piped from curl, so the key prompt has to read from the terminal instead.
if (: < /dev/tty) 2> /dev/null; then "$dir/tubesonar" setup < /dev/tty; else "$dir/tubesonar" setup; fi
echo
echo "Installed to $dir/tubesonar"
