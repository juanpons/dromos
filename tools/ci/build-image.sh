#!/usr/bin/env bash
# Builds the image of `dromos-ci`, the WSL distribution on Pc that runs dromos' CI (#13), as a
# file for `wsl --import`. Run as root in the distribution `dromos`:
#
#   tools/ci/build-image.sh <gitea's certificate> <gitea's address> <image to write, .tar.gz>
#
# Why an image, and not a set-up after the first boot as tools/wsl/setup.sh does: all WSL
# distributions of a machine run on one kernel and share one devtmpfs, so one /dev. On Pc, drome's
# CI keeps a stand-in there, /dev/kvm with the numbers of /dev/null. Ubuntu's boot, and the
# install scripts of some packages, set the group and mode of nodes in /dev, and would change
# drome's. So:
#
# - everything is installed here, in a chroot whose /dev is a tmpfs of its own, without /sys;
# - the services that make or change nodes in /dev are masked, udev's among them;
# - the group kvm has the number it has in drome's distribution (KVM_GID);
# - nothing updates packages once the distribution runs: to update it, build it again.
#
# The runner gets KVM by a node of its own, kept outside /dev, which its service alone sees as
# /dev/kvm (gitea-runner.service).
set -euo pipefail

cert="$(realpath "$1")"
address="$2"
image="$(realpath -m "$3")"
here="$(cd "$(dirname "$0")" && pwd)"

KVM_GID=993
UBUNTU=https://releases.ubuntu.com/24.04.5/ubuntu-24.04.5-wsl-amd64.wsl
# As WSL's own list gives it (microsoft/WSL, distributions/DistributionInfo.json).
UBUNTU_SHA256=bb415d824822c4b878125729af451a5d18fb13d1cf5cbed9a7393ad64ac6039e
RUSTUP=https://static.rust-lang.org/rustup/archive/1.29.1/x86_64-unknown-linux-gnu
RUNNER_VERSION=3.5.0
RUNNER=gitea-runner-$RUNNER_VERSION-linux-amd64
RUNNER_URL=https://gitea.com/gitea/runner/releases/download/v$RUNNER_VERSION

# Mounts made from here on are this script's own, and go when it ends.
if [ -z "${DROMOS_CI_UNSHARED:-}" ]; then
    DROMOS_CI_UNSHARED=1 exec unshare --mount --propagation private "$0" "$@"
fi

work="$(mktemp -d /var/tmp/dromos-ci.XXXXXX)"
root="$work/root"
mkdir "$root"
cleanup() {
    umount "$root/proc" "$root/dev" 2>/dev/null || true
    # Never past a mount that is still there.
    rm -rf --one-file-system "$work"
}
trap cleanup EXIT

echo "== Ubuntu's image, the runner and rustup, each checked against its digest"
curl -fsSL -o "$work/ubuntu.wsl" "$UBUNTU"
echo "$UBUNTU_SHA256  $work/ubuntu.wsl" | sha256sum -c -
curl -fsSL -o "$work/$RUNNER.xz" "$RUNNER_URL/$RUNNER.xz"
curl -fsSL -o "$work/$RUNNER.xz.sha256" "$RUNNER_URL/$RUNNER.xz.sha256"
(cd "$work" && sha256sum -c "$RUNNER.xz.sha256")
curl -fsSL -o "$work/rustup-init" "$RUSTUP/rustup-init"
curl -fsSL -o "$work/rustup-init.sha256" "$RUSTUP/rustup-init.sha256"
(cd "$work" && sed 's# \*\./#  #' rustup-init.sha256 | sha256sum -c -)

tar --numeric-owner --xattrs -xpf "$work/ubuntu.wsl" -C "$root"

echo "== a /dev of the chroot's own"
mount -t proc proc "$root/proc"
mount -t tmpfs -o mode=755 tmpfs "$root/dev"
for node in null:3 zero:5 full:7 random:8 urandom:9; do
    mknod -m 666 "$root/dev/${node%:*}" c 1 "${node#*:}"
done
ln -s /proc/self/fd "$root/dev/fd"
mkdir "$root/dev/shm"

echo "== what would change nodes in /dev, or update packages, is off"
# qemu-kvm.service comes with QEMU, and in a container, as which WSL counts, it runs chown and
# chmod on /dev/kvm at every boot. The kernel's KVM needs no module loaded by it. The consoles
# are shared too: a login prompt on tty1 here made the one of drome's distribution restart.
for unit in systemd-udevd.service systemd-udevd-control.socket systemd-udevd-kernel.socket \
    systemd-udev-trigger.service systemd-udev-settle.service kmod-static-nodes.service \
    systemd-tmpfiles-setup-dev.service systemd-tmpfiles-setup-dev-early.service \
    apt-daily.timer apt-daily-upgrade.timer apt-daily.service apt-daily-upgrade.service \
    unattended-upgrades.service snapd.service snapd.socket snapd.seeded.service \
    systemd-timesyncd.service wsl-pro.service qemu-kvm.service \
    getty.target getty@tty1.service console-getty.service \
    console-setup.service keyboard-setup.service setvtrgb.service; do
    ln -sf /dev/null "$root/etc/systemd/system/$unit"
done
mkdir -p "$root/etc/systemd/system-generators"
ln -sf /dev/null "$root/etc/systemd/system-generators/systemd-getty-generator"
mkdir -p "$root/etc/tmpfiles.d"
ln -sf /dev/null "$root/etc/tmpfiles.d/static-nodes-permissions.conf"
mkdir -p "$root/etc/cloud"
touch "$root/etc/cloud/cloud-init.disabled"
# Ubuntu's first-start questions.
rm -f "$root/etc/wsl-distribution.conf"

echo "== the group kvm, before any package makes it"
holder="$(awk -F: -v gid="$KVM_GID" '$3 == gid { print $1 }' "$root/etc/group")"
if [ -n "$holder" ] && [ "$holder" != kvm ]; then
    echo "the group $holder already has the number $KVM_GID" >&2
    exit 1
fi
if grep -q '^kvm:' "$root/etc/group"; then
    chroot "$root" groupmod -g "$KVM_GID" kvm
else
    chroot "$root" groupadd --system -g "$KVM_GID" kvm
fi

echo "== packages"
mv "$root/etc/resolv.conf" "$work/resolv.conf" 2>/dev/null || true
cat /etc/resolv.conf > "$root/etc/resolv.conf"
printf '#!/bin/sh\nexit 101\n' > "$root/usr/sbin/policy-rc.d"
chmod 755 "$root/usr/sbin/policy-rc.d"
chroot "$root" env DEBIAN_FRONTEND=noninteractive PATH=/usr/sbin:/usr/bin:/sbin:/bin sh -ec '
    apt-get update -q
    apt-get install -y -q --no-install-recommends \
        ca-certificates curl git file binutils build-essential perl xz-utils nodejs \
        python3 python3-behave qemu-system-x86
    apt-get clean'

echo "== the user, the runner and Rust"
chroot "$root" useradd --create-home --shell /bin/bash --groups kvm runner
xz -d "$work/$RUNNER.xz"
install -m 0755 "$work/$RUNNER" "$root/usr/local/bin/gitea-runner"
install -m 0755 "$work/rustup-init" "$root/tmp/rustup-init"
install -d -m 0755 "$root/tmp/toolchain"
cp "$here/../../code/rust-toolchain.toml" "$root/tmp/toolchain/"
chroot "$root" su - runner -c '
    set -e
    /tmp/rustup-init -y --profile minimal --default-toolchain stable --target x86_64-unknown-none
    cd /tmp/toolchain && ~/.cargo/bin/cargo --version'
rm -rf "$root/tmp/rustup-init" "$root/tmp/toolchain"

install -d -o "$(chroot "$root" id -u runner)" -g "$(chroot "$root" id -g runner)" "$root/home/runner/runner"
install -m 0644 "$here/config.yaml" "$root/home/runner/runner/config.yaml"
install -m 0755 "$here/register.sh" "$root/usr/local/bin/dromos-ci-register"
install -m 0644 "$here/gitea-runner.service" "$root/etc/systemd/system/gitea-runner.service"
chroot "$root" systemctl enable gitea-runner

echo "== KVM's node, outside /dev (10:232, as the kernel gives in /proc/misc)"
install -d -m 0755 "$root/var/lib/dromos-ci"
mknod -m 0660 "$root/var/lib/dromos-ci/kvm" c 10 232
chown "0:$KVM_GID" "$root/var/lib/dromos-ci/kvm"

echo "== Gitea, and cut off from Windows"
install -m 0644 "$cert" "$root/usr/local/share/ca-certificates/gitea.crt"
chroot "$root" update-ca-certificates
install -m 0644 "$here/wsl.conf" "$root/etc/wsl.conf"
printf '127.0.0.1 localhost\n127.0.1.1 dromos-ci\n%s desktop\n' "$address" > "$root/etc/hosts"

rm -f "$root/usr/sbin/policy-rc.d" "$root/etc/resolv.conf"
if [ -e "$work/resolv.conf" ] || [ -L "$work/resolv.conf" ]; then
    mv "$work/resolv.conf" "$root/etc/resolv.conf"
fi
umount "$root/proc" "$root/dev"

echo "== the image"
tar --numeric-owner --xattrs -C "$root" -czf "$image" .
sha256sum "$image"
