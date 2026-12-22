#!/usr/bin/env bash
# Provisions the WSL distribution dromos is built and tested in, so that its work stays out of
# any other distribution. Run once, as root, in a fresh Ubuntu 24.04 distribution:
#
#   wsl --install Ubuntu-24.04 --name dromos --location D:\WSL\dromos --no-launch
#   wsl -d dromos -u root -- bash /mnt/c/Projects/dromos/tools/wsl/setup.sh
#   wsl --terminate dromos
#
# It installs QEMU and the build tools, creates the user `dev` (in the group kvm, with sudo and no
# password: the distribution holds nothing but this project's tools), makes it the default
# user, and installs Rust for it. Running it again changes nothing that is already in place.
set -euo pipefail

user=dev

export DEBIAN_FRONTEND=noninteractive
apt-get update -q
apt-get install -y -q --no-install-recommends \
    ca-certificates curl git file binutils build-essential qemu-system-x86

getent group kvm >/dev/null || groupadd --system kvm
id "$user" >/dev/null 2>&1 || useradd --create-home --shell /bin/bash "$user"
usermod -aG kvm,sudo "$user"
echo "$user ALL=(ALL) NOPASSWD:ALL" > /etc/sudoers.d/90-dromos-dev
chmod 440 /etc/sudoers.d/90-dromos-dev

cat > /etc/wsl.conf <<EOF
[boot]
systemd=true

[user]
default=$user
EOF

# The toolchain itself is named by code/rust-toolchain.toml and fetched at the first build.
if [ ! -x "/home/$user/.cargo/bin/rustup" ]; then
    su - "$user" -c "curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain none"
fi

echo "dromos: the distribution is set up; restart it (wsl --terminate) for the user and groups to apply"
