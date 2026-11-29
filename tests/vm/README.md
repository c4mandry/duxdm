# VM validation (Wayland + X11 on a real VT)

How to prove duxdm launches both session types — the full flow a human
would see. All of it is scripted against QEMU; each step below is what
`tests/vm_*.cmd` + `tests/cons.py` / `qmp_type.py` / `qmp_screendump.py`
do, and the scenario files are checked in.

## Setup

1. Download the Debian 13 cloud image and extract ITS kernel/initrd (the
   `-cloud` kernel flavor has no graphics drivers — use `linux-image-amd64`):
   ```sh
   curl -fSL -o /var/tmp/debian13-cloud.qcow2 \
     https://cloud.debian.org/images/cloud/trixie/latest/debian-13-genericcloud-amd64.qcow2
   sudo modprobe nbd max_part=8
   sudo qemu-nbd --connect=/dev/nbd0 --format=qcow2 /var/tmp/debian13-cloud.qcow2
   sudo mount -o ro /dev/nbd0p1 /mnt/cloudroot
   # ... boot once, install linux-image-amd64 in the guest, re-extract ...
   sudo cp /mnt/cloudroot/boot/vmlinuz-6.12.*-amd64 /var/tmp/duxdm-vm/vmlinuz
   sudo cp /mnt/cloudroot/boot/initrd.img-6.12.*-amd64 /var/tmp/duxdm-vm/initrd.img
   ```
2. Overlay disk + cloud-init seed (sets user `duxdmtest` / `duxdmtest123`,
   passwordless sudo).
3. Boot:
   ```sh
   qemu-system-x86_64 -enable-kvm -m 2048 -smp 2 \
     -drive file=overlay.qcow2,if=virtio -drive file=seed.iso,if=virtio,format=raw,readonly=on \
     -kernel vmlinuz -initrd initrd.img \
     -append "root=/dev/vda1 console=ttyS0,115200n8 console=tty0 net.ifnames=0" \
     -vga virtio -display none \
     -serial unix:serial.sock,server=on,wait=off \
     -qmp unix:qmp.sock,server=on,wait=off \
     -netdev user,id=n0,hostfwd=tcp::2222-:22 -device virtio-net-pci,netdev=n0 \
     -daemonize -pidfile qemu.pid
   ```
4. In the guest: `curl -fsSL https://webnotes.work/duxdm-repo/install.sh | sudo sh`,
   `sudo apt-get install -y weston xterm xserver-xorg-core xserver-xorg-input-libinput`.

## Scenarios (all verified on duxdm 0.1.7)

| # | action | expected |
|---|--------|----------|
| 1 | boot, `systemctl start duxdm` | login screen on tty1 only; tty2-6 gettys untouched |
| 2 | login, pick Wayland demo | weston desktop + terminal on the VT (`qmp_screendump` shows it) |
| 3 | `loginctl show-session` | `Seat=seat0 VTNr=1 Class=user Type=wayland` |
| 4 | exit the terminal | back at the login screen |
| 5 | login, pick X11 demo | root Xorg (`vt1 -auth ...`) + user xterm; typing works |
| 6 | `systemctl restart duxdm` during a session | session is taken down, **no orphan processes** |
| 7 | `q` at the login prompt | console handed to agetty (`login:` keeps working) |
| 8 | Ctrl+Alt+F2 | tty2 getty alive; Ctrl+Alt+F1 returns to tty1 |

## Gotchas learned here

- The Debian **-cloud kernel has no DRM/virtio-gpu** - `no drm device found`.
  Install `linux-image-amd64` and re-extract vmlinuz/initrd.
- `weston 14` dropped `--width/--height`.
- The session child must `setpgid` + `TIOCSPGRP` itself into the foreground,
  with `SIGTTOU` ignored around the ioctl - otherwise the child stops on
  SIGTTOU. The worker must ignore SIGTTOU when reclaiming the pgroup.
- `xserver-xorg-input-libinput` is required for keyboard input in X.
- Serial socket output is consumed by whoever reads it first - kick the
  getty with `raw \x0d` before `expect login:`.
- `sudo duxdm --version` on an old binary starts a REAL duxdm on that tty
  (the flag must be parsed before anything else - it is, since 0.1.7).
