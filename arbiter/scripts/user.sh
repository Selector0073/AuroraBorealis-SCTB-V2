#! Need recheck
#!/usr/bin/env bash
#user.sh - create the "worker" system user that hosts user-facing services.
#Sourced by init.sh after the base OS setup; safe to run standalone as root.

set -euo pipefail

USER_NAME="worker"
PASSWORD_LENGTH=24

#* Validate the user name before touching the system.
if [[ ! "$USER_NAME" =~ ^[a-z_][a-z0-9_-]{0,31}$ ]]; then
    echo "Error: invalid user name '$USER_NAME'." >&2
    exit 1
fi

#* Leave early when the user already exists (idempotent re-runs).
if id "$USER_NAME" &>/dev/null; then
    echo "User '$USER_NAME' already exists, skipping creation."
    exit 0
fi

#* Generate a cryptographically random password of the requested length.
PASSWORD="$(LC_ALL=C tr -dc 'A-Za-z0-9!@#%^*_+=-' < /dev/urandom | head -c "$PASSWORD_LENGTH" || true)"

if [[ ${#PASSWORD} -ne $PASSWORD_LENGTH ]]; then
    echo "Error: failed to generate a password." >&2
    exit 1
fi

#* Create the account, home directory and set the password.
useradd --create-home --shell /bin/bash "$USER_NAME"
echo "${USER_NAME}:${PASSWORD}" | chpasswd

#* Print the new credentials once; the password is never stored on disk.
echo "User '$USER_NAME' created."
echo "  Name:   $USER_NAME"
echo "  Password: $PASSWORD"
echo "Save this password now - the script does not keep it anywhere."

unset PASSWORD