<!-- keylab-linux:start -->
## Linux

Download `KeyLab-{{TAG}}-linux-x64.tar.gz`. It's built for x86-64 and needs glibc 2.35 or newer: Ubuntu 22.04, Debian 12, Fedora 36, or anything more recent.

### 1. Install the libraries KeyLab needs

Most desktop installs already have these. Running the command does no harm if they're there.

| Distro | Command |
| --- | --- |
| Ubuntu, Debian, Mint, Pop!_OS | `sudo apt install libxkbcommon-x11-0 libvulkan1 mesa-vulkan-drivers libudev1` |
| Fedora | `sudo dnf install libxkbcommon-x11 vulkan-loader mesa-vulkan-drivers systemd-libs` |
| Arch, Manjaro, EndeavourOS | `sudo pacman -S --needed libxkbcommon-x11 vulkan-icd-loader systemd-libs`, plus the Vulkan driver for your GPU: `vulkan-radeon` (AMD), `vulkan-intel` (Intel) or `nvidia-utils` (NVIDIA) |

KeyLab draws with Vulkan and falls back to OpenGL when no Vulkan driver is installed. With the NVIDIA proprietary driver, its Vulkan support is already included.

### 2. Allow KeyLab to talk to your keyboard

Linux only lets root open a keyboard's configuration channel until a udev rule allows it. The archive includes one. It's the same rule VIA recommends, and it gives the person logged in at the computer access to USB HID devices.

```sh
tar -xzf KeyLab-{{TAG}}-linux-x64.tar.gz
cd KeyLab-{{TAG}}-linux-x64
sudo cp 70-keylab.rules /etc/udev/rules.d/
sudo udevadm control --reload-rules
sudo udevadm trigger
```

Then **unplug the keyboard and plug it back in**. You only need to do this once.

The rule relies on systemd-logind (or elogind) to grant access to the logged-in user, which almost every desktop distro uses. If KeyLab still lists no keyboards, run `ls -l /dev/hidraw*` and check that your user can read and write the device.

### 3. Run KeyLab

```sh
./keylab
```

Don't run it with `sudo`. It works on X11 and Wayland desktops; on Wayland it may run through XWayland. To keep it around, copy `keylab` to `~/.local/bin`.

Check the download against `SHA256SUMS.txt` with `sha256sum -c SHA256SUMS.txt --ignore-missing`.
<!-- keylab-linux:end -->
