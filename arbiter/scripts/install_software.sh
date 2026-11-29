#! Need recheck
#!/bin/bash
#install_software.sh - package + OS update helpers sourced by init.sh
#This file is meant to be sourced, not executed directly.

#* Update the OS package index and upgrade all packages.
#* Takes the distro family as $1 (a string matching "*debian*"/"*ubuntu*" or "*fedora*").
os_setup() {
    local os="$1"
    case "$os" in
        *debian*|*ubuntu*)
            apt-get update -y
            DEBIAN_FRONTEND=noninteractive apt-get upgrade -y
            ;;
        *fedora*)
            dnf upgrade -y
            ;;
    esac
}

#* Install one or more system packages.
#* Takes the distro family as $1 and the package list as the remaining args.
install_pkg() {
    local os="$1"; shift
    case "$os" in
        *debian*|*ubuntu*)
            DEBIAN_FRONTEND=noninteractive apt-get install -y "$@"
            ;;
        *fedora*)
            dnf install -y "$@"
            ;;
    esac
}