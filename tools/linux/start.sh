#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$(readlink -f "$0")")"

NODE=26.14.0
NODE_SHA=a7fa9204c3f21869de0e3e6658ad8fbd119ade99de373d5791c3b72a7f34341c
DATA=bb4991a608977650e59c647961dcf39d7ea98599
DATA_SHA=8aca4801b6860e3dd3cf951720836c485eb7f26c82f7e0b81378c16abc968f3c
FIVEM=8cbec36a01aedf659430869cddaee6ac1c949d08
DICTIONARY_SHA=e3d8f77b3e90bb475910b74feaa6315db4a39b2bb13adfd4585c632d4c0dfdd6
CFX=https://cfx-downloads.akamaized.net/prod/01a260ac-fe1f-7b71-a7ee-e9c40db03859/fx.tar.xz
CFX_SHA=414f3163d8da1598bddc6073747ac82bcf4909ad0aef8a6567f45bbffbe2c499

fail() {
    echo "FXServer: $1" >&2
    exit 1
}

verify() {
    echo "$2  $1" | sha256sum --check --status || fail "$3 has the wrong checksum. Delete it and start again."
}

fetch() {
    echo "Downloading $3"
    curl -fL --retry 3 --progress-bar -o "$2" "$1" || fail "Cannot download $3. Check the internet connection."
}

setup() {
    local stage
    stage=$(mktemp -d ./.setup.XXXXXX)
    trap 'rm -rf "$stage"' EXIT

    if [ ! -e node ]; then
        fetch "https://nodejs.org/dist/v$NODE/node-v$NODE-linux-x64.tar.gz" "$stage/node.tar.gz" "Node.js"
        verify "$stage/node.tar.gz" "$NODE_SHA" "The Node.js download"
        tar -xzf "$stage/node.tar.gz" -C "$stage" "node-v$NODE-linux-x64/bin/node"
        mv "$stage/node-v$NODE-linux-x64/bin/node" node
    fi

    if [ ! -e resources/base-resources.txt ]; then
        fetch "https://codeload.github.com/citizenfx/cfx-server-data/tar.gz/$DATA" "$stage/data.tar.gz" "the base resources"
        verify "$stage/data.tar.gz" "$DATA_SHA" "The base resources download"
        tar -xzf "$stage/data.tar.gz" -C "$stage"
        for name in "[managers]/mapmanager" "[managers]/spawnmanager" "[system]/baseevents"; do
            [ -e "resources/$name" ] && continue
            mkdir -p "resources/$(dirname "$name")"
            mv "$stage/cfx-server-data-$DATA/resources/$name" "resources/$name"
        done
        echo "$DATA" > resources/base-resources.txt
    fi

    if [ ! -e onesync-dictionary.bin ]; then
        fetch "https://raw.githubusercontent.com/citizenfx/fivem/$FIVEM/code/shared/state/dict_five_20210329.h" "$stage/dictionary.h" "the OneSync dictionary"
        printf "$(grep -o '0x[0-9a-fA-F][0-9a-fA-F]' "$stage/dictionary.h" | sed 's/^0x/\\x/' | tr -d '\n')" > "$stage/dictionary.bin"
        verify "$stage/dictionary.bin" "$DICTIONARY_SHA" "The OneSync dictionary"
        mv "$stage/dictionary.bin" onesync-dictionary.bin
    fi

    rm -rf "$stage"
    trap - EXIT
}

choose_mode() {
    local answer=1
    if [ -t 0 ]; then
        echo "Who can join this server?"
        echo "  1) Local: only this computer, for development"
        echo "  2) Online: players from the internet, needs sv_licenseKey in server.cfg"
        read -rp "Choose 1 or 2 [1]: " answer || answer=1
    fi
    case "${answer:-1}" in
        1) echo local > network-mode.txt ;;
        2) echo online > network-mode.txt ;;
        *) fail "Choose 1 or 2." ;;
    esac
}

runtime() {
    [ -e cfx/ld-musl-x86_64.so.1 ] && return
    local stage
    stage=$(mktemp -d ./.setup.XXXXXX)
    trap 'rm -rf "$stage"' EXIT
    fetch "$CFX" "$stage/fx.tar.xz" "the Cfx runtime"
    verify "$stage/fx.tar.xz" "$CFX_SHA" "The Cfx runtime download"
    tar -xJf "$stage/fx.tar.xz" -C "$stage" alpine/opt/cfx-server alpine/lib alpine/usr/lib
    mv "$stage/alpine/lib" "$stage/alpine/opt/cfx-server/lib"
    mv "$stage/alpine/usr/lib" "$stage/alpine/opt/cfx-server/usr-lib"
    mv "$stage/alpine/opt/cfx-server" cfx
    rm -rf "$stage"
    trap - EXIT
    echo "C# resources and Online mode can run now."
}

setup
case "${1-}" in
    --setup) exit 0 ;;
    --cfx | --csharp) runtime; exit 0 ;;
    --network-setup) rm -f network-mode.txt; choose_mode; shift ;;
esac
[ -e network-mode.txt ] || choose_mode
if [ $# -eq 0 ]; then
    set -- +exec server.cfg
fi
if [[ "$(cat network-mode.txt)" == online* && "$1" != --* ]]; then
    runtime
    set -- --cfx-escrow "$@"
fi
exec ./fxserver-rust "$@"
