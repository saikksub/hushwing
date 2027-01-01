#!/bin/sh
# Installs Hushwing on macOS or Linux, for this user only. No admin password needed.
#   curl -fsSL https://raw.githubusercontent.com/saikksub/hushwing/HEAD/install.sh | sh
set -eu

fail() {
    echo "hushwing: $1" >&2
    exit 1
}

# Everything is in a function, so a half-finished download runs nothing.
main() {
    case "$(uname -s) $(uname -m)" in
        "Darwin arm64") target=aarch64-apple-darwin ;;
        "Darwin x86_64")
            target=x86_64-apple-darwin
            # An Intel shell on an Apple Silicon Mac still gets the faster version.
            [ "$(sysctl -n hw.optional.arm64 2>/dev/null || true)" = 1 ] && target=aarch64-apple-darwin
            ;;
        "Linux x86_64" | "Linux amd64") target=x86_64-unknown-linux-musl ;;
        "Linux aarch64" | "Linux arm64") target=aarch64-unknown-linux-musl ;;
        *) fail "there is no ready-made version for $(uname -s) $(uname -m)" ;;
    esac
    # HUSHWING_URL is for testing the installer against another folder of files.
    url=${HUSHWING_URL:-https://github.com/saikksub/hushwing/releases/latest/download}
    bin=$HOME/.local/bin
    share=$HOME/.local/share/hushwing
    file=hushwing-$target.tar.gz

    tmp=$(mktemp -d)
    trap 'rm -rf "$tmp"' EXIT
    echo "Downloading Hushwing for $target ..."
    curl -fL --progress-bar "$url/$file" -o "$tmp/$file" || fail "the download failed"
    curl -fsSL "$url/SHA256SUMS" -o "$tmp/SHA256SUMS" || fail "the checksum list could not be downloaded"

    want=$(awk -v f="$file" '$2 == f { print $1 }' "$tmp/SHA256SUMS")
    if command -v sha256sum >/dev/null; then
        got=$(sha256sum "$tmp/$file")
    else
        got=$(shasum -a 256 "$tmp/$file")
    fi
    [ -n "$want" ] && [ "${got%% *}" = "$want" ] || fail "the download is damaged, nothing was installed"

    mkdir "$tmp/new"
    tar -xzf "$tmp/$file" -C "$tmp/new"
    "$tmp/new/hushwing" --version >/dev/null || fail "this version does not run on your computer"
    mkdir -p "$bin" "$share"
    mv -f "$tmp/new/hushwing" "$bin/hushwing"
    cp "$tmp/new/LICENSE" "$tmp/new/THIRD-PARTY.txt" "$tmp/new/MODELS-LICENSE.txt" "$share/"

    skill=$HOME/.claude/skills/enhance-audio/SKILL.md
    if [ -e "$skill" ] && ! grep -q hushwing "$skill"; then
        echo "Kept your own enhance-audio skill. Hushwing's is in $share/SKILL.md"
        cp "$tmp/new/SKILL.md" "$share/"
    else
        mkdir -p "$(dirname "$skill")"
        cp "$tmp/new/SKILL.md" "$skill"
    fi

    echo "Installed $("$bin/hushwing" --version) in $bin"
    case ":$PATH:" in
        *":$bin:"*) ;;
        *) echo "To use it by name, add this line to your shell settings (~/.zshrc or ~/.bashrc):
  export PATH=\"\$HOME/.local/bin:\$PATH\"" ;;
    esac
    echo "Try: hushwing clean recording.m4a clean.wav
Or open Claude Code and say: enhance recording.m4a"
}

main
