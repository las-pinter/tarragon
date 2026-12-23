#!/bin/sh
# Install the latest Tarragon for one user on Linux x86_64, without root:
#
#   curl -fsSL https://raw.githubusercontent.com/las-pinter/tarragon/main/install.sh | sh
#
# On a terminal, the first install asks for the folder of a portable copy, to
# copy its tags, canvases, and settings. The folder can also be named:
#
#   curl -fsSL https://raw.githubusercontent.com/las-pinter/tarragon/main/install.sh | sh -s -- --import FOLDER
#
# The script downloads the portable zip and its SHA-256 file from the GitHub
# release, checks one against the other, and runs `tarragon install`.

set -eu

fail() {
    echo "install.sh: $*" >&2
    exit 1
}

has() {
    command -v "$1" >/dev/null 2>&1
}

# Download $1 to the file $2.
fetch() {
    if has curl; then
        curl --proto "=$scheme" -fsSL --retry 2 -o "$2" "$1"
    else
        # wget cannot refuse a redirect from HTTPS to plain HTTP, so curl is
        # the first choice.
        wget -q -O "$2" "$1"
    fi || fail "cannot download $1"
}

# Unpack the zip $1 into the folder $2 with the first tool that is here.
unpack() {
    if has unzip; then
        unzip -q "$1" -d "$2"
    elif has bsdtar; then
        bsdtar -xf "$1" -C "$2"
    elif has python3; then
        python3 -I -m zipfile -e "$1" "$2"
    else
        fail "install unzip, bsdtar, or python3 first"
    fi || fail "cannot unpack $1"
}

# Ask on the terminal for a portable copy and put its folder in $portable. The
# script itself comes through stdin, so the answer comes from /dev/tty. Without
# a terminal, or with data from before, there is nothing to ask.
ask_portable() {
    portable=
    case "${XDG_DATA_HOME:-}" in
    /*) data=$XDG_DATA_HOME/tarragon ;;
    *) data=$HOME/.local/share/tarragon ;;
    esac
    [ -z "$(ls -A "$data" 2>/dev/null)" ] || return 0
    (: </dev/tty) 2>/dev/null || return 0
    echo "Do you have a portable copy of Tarragon? Its tags, canvases, and settings"
    echo "can be copied. Close it first. The portable copy does not change."
    while :; do
        printf 'Folder of the portable copy (Enter for none): '
        IFS= read -r portable </dev/tty || portable=
        # The shell expands no ~ in an answer.
        case "$portable" in
        "") return 0 ;;
        "~") portable=$HOME ;;
        \~/*) portable=$HOME/${portable#"~/"} ;;
        esac
        [ ! -f "$portable/data/tarragon.db" ] || return 0
        echo "$portable has no data/tarragon.db."
    done
}

# A half downloaded script must not run half of this, so all of it is a
# function that the last line calls.
main() {
    [ "$(uname -sm)" = "Linux x86_64" ] ||
        fail "Tarragon has an installer for Linux x86_64 only"
    has curl || has wget || fail "install curl or wget first"
    has sha256sum || fail "install sha256sum (coreutils) first"

    scheme=https
    latest=https://api.github.com/repos/las-pinter/tarragon/releases/latest
    download=https://github.com/las-pinter/tarragon/releases/download
    # A test hook, for a server on this computer only.
    case "${TARRAGON_UPDATE_URL:-}" in
    http://127.0.0.1:*[!0-9]* | "") ;;
    http://127.0.0.1:*)
        scheme=http
        latest=$TARRAGON_UPDATE_URL/releases/latest
        download=$TARRAGON_UPDATE_URL/releases/download
        ;;
    esac

    if [ $# -eq 0 ]; then
        ask_portable
        [ -z "$portable" ] || set -- --import "$portable"
    fi

    work=$(mktemp -d)
    trap 'rm -rf "$work"' EXIT
    trap 'exit 1' HUP INT TERM

    fetch "$latest" "$work/latest.json"
    version=$(sed -n 's/.*"tag_name": *"v\([0-9][0-9.]*\)".*/\1/p' "$work/latest.json" | head -n 1)
    [ -n "$version" ] || fail "the download server named no version"

    name=tarragon-$version-linux-x86_64-portable
    echo "Downloading Tarragon $version..."
    fetch "$download/v$version/$name.zip" "$work/$name.zip"
    fetch "$download/v$version/$name.zip.sha256" "$work/$name.zip.sha256"
    # The line must name this zip, else sha256sum could check another file.
    grep -q "^[0-9a-f]\{64\} [ *]$name\.zip\$" "$work/$name.zip.sha256" ||
        fail "the checksum file is not valid"
    (cd "$work" && sha256sum -c "$name.zip.sha256" >/dev/null 2>&1) ||
        fail "the download is damaged: its checksum is wrong"

    mkdir "$work/files"
    unpack "$work/$name.zip" "$work/files"
    program=$work/files/$name/tarragon
    # python3 does not restore the executable bit.
    chmod +x "$program" || fail "the download holds no program"
    [ "$("$program" --version)" = "tarragon $version" ] ||
        fail "Tarragon $version does not start on this system"
    # An older program would take "install" for the name of a folder.
    case "$("$program" --help)" in
    *"tarragon install"*) ;;
    *) fail "Tarragon $version has no installer yet; wait for the next version" ;;
    esac
    "$program" install "$@"
}

main "$@"
