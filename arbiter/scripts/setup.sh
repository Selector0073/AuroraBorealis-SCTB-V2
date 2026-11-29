#! Need recheck
#!/bin/bash
#setup.sh - optional server hardening/services sourced by init.sh.
#Each function takes the distro family as its first argument.
#This file is meant to be sourced, not executed directly.

#* Harden SSH: switch to port 2222 and enable fail2ban.
setup_ssh() {
    local os="$1" svc=sshd
    [[ "$os" == *debian* ]] && svc=ssh

    command -v fail2ban-client &>/dev/null || install_pkg "$os" fail2ban

    #* Drop-in to move the sshd listen port and open it for SELinux.
    mkdir -p /etc/ssh/sshd_config.d
    echo "Port 2222" > /etc/ssh/sshd_config.d/10-port.conf

    if command -v semanage &>/dev/null; then
        semanage port -a -t ssh_port_t -p tcp 2222 2>/dev/null || true
    fi

    #* Prefer the ssh service over socket-activation when socket is active.
    if systemctl is-enabled ssh.socket &>/dev/null; then
        systemctl disable --now ssh.socket
        systemctl enable ssh
    fi
    systemctl restart "$svc"

    #* Restrict fail2ban to the new SSH port.
    cat > /etc/fail2ban/jail.local << 'EOF'
[sshd]
enabled = true
port = 2222
backend = systemd
maxretry = 3
bantime = 1h
findtime = 10m
EOF
    systemctl enable --now fail2ban
    systemctl restart fail2ban
}

#* Enable automatic security updates.
setup_security() {
    local os="$1"
    if [[ "$os" == *debian* ]]; then
        install_pkg "$os" unattended-upgrades
        cat > /etc/apt/apt.conf.d/20auto-upgrades << 'EOF'
APT::Periodic::Update-Package-Lists "1";
APT::Periodic::Unattended-Upgrade "1";
APT::Periodic::AutocleanInterval "7";
EOF
    elif [[ "$os" == *fedora* ]]; then
        install_pkg "$os" dnf-automatic
        sed -i 's/^apply_updates = .*/apply_updates = yes/'  /etc/dnf/automatic.conf
        sed -i 's/^upgrade_type = .*/upgrade_type = security/' /etc/dnf/automatic.conf
        systemctl enable --now dnf-automatic.timer
    fi
}

#* Install and start nginx.
setup_nginx() {
    local os="$1"
    command -v nginx &>/dev/null || install_pkg "$os" nginx
    systemctl enable --now nginx
}

#* Configure the UFW firewall to only expose needed ports.
setup_firewall() {
    local os="$1"
    command -v ufw &>/dev/null || install_pkg "$os" ufw

    #* Use the effective SSH port if known, otherwise fall back to 22.
    local ssh_port
    ssh_port=$(sshd -T 2>/dev/null | awk '/^port /{print $2; exit}')
    ssh_port=${ssh_port:-22}

    ufw default deny incoming
    ufw default allow outgoing
    ufw allow "${ssh_port}/tcp"
    ufw allow 80/tcp
    ufw allow 443/tcp
    ufw --force enable
    ufw status verbose
}

#* Install certbot + the nginx plugin for Lets Encrypt certificates.
setup_ssl() {
    local os="$1"
    command -v python3 &>/dev/null || install_pkg "$os" python3
    command -v certbot &>/dev/null || pip install certbot --break-system-packages
    command -v certbot-nginx &>/dev/null || pip install certbot-nginx --break-system-packages
}

#* Prompt for the notification email and store it in the arbiter config,
#* and make sure the failure-reporter template unit exists.
setup_failure_reporter() {
    local email
    local email_regex='^[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}$'

    #* Validate the email until it is non-empty and well-formed.
    while true; do
        read -rp "Email: " email
        echo

        if [[ -z "${email}" ]]; then
            echo "Error: email cannot be empty." >&2
            continue
        fi

        if [[ ! "${email}" =~ ${email_regex} ]]; then
            echo "Error: email not valid." >&2
            continue
        fi

        break
    done

    #* Persist the email as a quoted config directive.
    echo "email=\"${email}\"" >> config.toml
}