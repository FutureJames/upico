## μPico

<img width="500" src="docs/upico.jpg" />

### What is it?

uPico is a [RP2040](https://www.raspberrypi.com/products/rp2040/) powered expansion card designed to enhance the capabilities of [Clockwork's uConsole](https://www.clockworkpi.com/uconsole).

⚠️ Only R-01, CM4 and CM5 cores are supported by control application.
Work in progress for A04/A06 core modules.

Second project name is `atto`, cause 10<sup>−6</sup> * 10<sup>-12</sup> = 10<sup>-18</sup> 🤓

### Features

* Internal Speakers Support
* Type-C (USB 2.0) port with programmable power switch and overcurrent protection
* 3.3V and 5V external power out with programmable switch and overcurrent protection
* RP2040 with extenal double-double PMOD compatible connector
* RP2040 controllable LED

## Resources

- [Features and command reference](docs/functionality.md)
- [Schematics](docs/upico.pdf)
- [PCB Viewer](https://kicanvas.org/?github=https%3A%2F%2Fgithub.com%2Fdotcypress%2Fupico%2Fblob%2Fmain%2Fpcb%2Fupico.kicad_pcb)
- [Interactive BOM](https://htmlpreview.github.io/?https://github.com/dotcypress/upico/blob/main/docs/ibom.html)

<a href="https://www.tindie.com/stores/quadbit"><img src="https://d2ss6ovg47m0r5.cloudfront.net/badges/tindie-mediums.png" alt="I sell on Tindie" width="150" height="78"></a>

### Control app installation

1. Download latest build from [Releases page](https://github.com/dotcypress/upico/releases)
2. Extract installer: `mkdir dist && tar -xzf upico_%version%.%core%.tar.gz -C dist`
3. Install: `cd dist && sudo ./install.sh`
4. Cleanup: `cd .. && rm -rf dist`
5. Print help: `upico help`

### uConsole CM5 installation

The CM5 build controls the uPico through the Linux GPIO character device on the RP1 chip (`pinctrl-rp1`). It does **not** need WiringPi, which isn't available on current Raspberry Pi OS. You need a 64-bit Raspberry Pi OS / Debian (Bookworm or Trixie) image for the uConsole CM5, with the `clockworkpi-uconsole-cm5` overlay enabled.

#### Install from a release

```sh
wget https://github.com/FutureJames/upico/releases/download/v0.3.2/upico_v0.3.2.cm5.tar.gz
mkdir dist && tar -xzf upico_v0.3.2.cm5.tar.gz -C dist
cd dist && sudo ./install.sh && sudo systemctl restart upico
cd .. && rm -rf dist upico_v0.3.2.cm5.tar.gz
```

`install.sh` installs `upico` to `/usr/local/bin`, enables the `upico` systemd service and adds the udev rule for the extender. When upgrading, the `systemctl restart` makes the running service load the new binary.

#### Build on the uConsole

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
. "$HOME/.cargo/env"
git clone https://github.com/FutureJames/upico.git && cd upico
cargo build --release --no-default-features --features cm5
sudo install -m 755 target/release/upico /usr/local/bin/upico
sudo cp upico.service /etc/systemd/system/
sudo systemctl daemon-reload && sudo systemctl enable upico && sudo systemctl restart upico
echo 'SUBSYSTEM=="usb",ATTRS{idVendor}=="1209",ATTRS{idProduct}=="bc07",MODE="0660",GROUP="plugdev"' | sudo tee /etc/udev/rules.d/50-upico-permissions.rules
sudo udevadm control --reload-rules
```

#### Check that it works

```sh
systemctl is-active upico   # active
upico power status          # AUX / VDD / USB: ON
upico reset                 # the Pico drops off USB and comes back
```

To use `upico gpio get/set/led`, flash the GPIO extender firmware with `upico gpio install`. This replaces whatever firmware is on the Pico. Your user needs to be in the `plugdev` group to talk to the extender without `sudo`.

#### Troubleshooting

* **`GPIO error: No such file or directory`** in `journalctl -u upico`: a WiringPi build (`cm4`, `cm4-bookworm`) is installed. Install the `cm5` package instead. `file /usr/local/bin/upico` should report `ARM aarch64`.
* **Check the control lines:** `gpioinfo -c gpiochip0 | grep upico` should list 8 lines (GPIO 6, 7, 16, 20, 21, 25, 26 and 27) while the service runs.
* **`Service error: Permission denied` when running `upico service` by hand:** a root-owned `/tmp/upico.sock` is left over from the systemd service. Stop the service, then `sudo rm /tmp/upico.sock`.
* **The Pico drive doesn't mount:** run `upico boot` and check `lsblk` for the `RPI-RP2` disk. If nothing mounts it automatically, use `-m` (and `-d /dev/sdX1` if it isn't `/dev/sda1`) with `upico install`.

### Building control app from sources

1. Install rustup by following the instructions at https://rustup.rs
2. Clone this repo: `git clone git@github.com:dotcypress/upico.git && cd upico`
3. Build: `cargo build --release`
   * CM5: `cargo build --release --no-default-features --features cm5` (uses the Linux GPIO character device on the RP1 `pinctrl-rp1` chip; no WiringPi needed)
   * CM4 without WiringPi (current Raspberry Pi OS): `cargo build --release --no-default-features --features cm4-gpiod` (uses the Linux GPIO character device on the `pinctrl-bcm2711` chip)
   * The `cm4` and `cm4-bookworm` builds still need the deprecated WiringPi `gpio` utility.
4. Install app: `sudo cp target/release/upico /usr/local/bin/`
5. Install service: `sudo cp upico.service /etc/systemd/system/`
6. Enable service: `sudo systemctl enable upico`
7. Start service: `sudo systemctl start upico`
8. Setup uPico extender USB device: `echo 'SUBSYSTEM=="usb",ATTRS{idVendor}=="1209",ATTRS{idProduct}=="bc07",MODE="0660",GROUP="plugdev"' > /etc/udev/rules.d/50-upico-permissions.rules`
9. Reload udev: `udevadm control --reload-rules`
10. Print help: `upico help`

### Flash firmware

1. `wget https://rptl.io/pico-blink`
2. `upico install pico-blink` or `upico install -m pico-blink` if automount is disabled for hot-plug devices. Over SSH, `-m` needs a polkit rule; see [mounting over SSH](docs/functionality.md#mounting-over-ssh).

See other examples: https://github.com/raspberrypi/pico-examples

### Inspect or erase the Pico with picotool

[picotool](https://github.com/raspberrypi/picotool) is Raspberry Pi's command-line tool for RP2040 chips in bootloader mode. Use it to see what's on the Pico, erase it, or flash it without mounting the drive. It isn't needed for normal uPico use.

#### Install

On Debian / Raspberry Pi OS (Trixie ships picotool 2.1.1):

```sh
sudo apt install picotool
```

The package installs a udev rule (`/usr/lib/udev/rules.d/99-picotool.rules`) for USB access. If a command reports that it can't access the device, run it with `sudo`.

Other options:
* **Prebuilt binaries:** the [pico-sdk-tools releases](https://github.com/raspberrypi/pico-sdk-tools/releases).
* **Build from source:** the [picotool repo](https://github.com/raspberrypi/picotool). This needs CMake, the Pico SDK and `libusb-1.0-0-dev`.

#### Basic commands

picotool works on a Pico in bootloader mode, so run `upico boot` first. (`picotool reboot -f -u` can only force firmware that includes Pico SDK USB stdio into the bootloader. The GPIO extender firmware doesn't include it.)

| Command | What it does |
|---|---|
| `picotool info -a` | Show everything about the Pico and the program in its flash (name, version, pins, flash size) |
| `picotool erase` | Erase the entire flash. The Pico stays in bootloader mode afterwards. |
| `picotool load firmware.uf2` | Write a UF2, ELF or BIN file to flash (add `-v` to verify) |
| `picotool load -x firmware.uf2` | Write the file, then run it |
| `picotool save firmware.uf2` | Back up the current program from flash to a file (`-a` saves the whole flash) |
| `picotool verify firmware.uf2` | Check that flash matches a file |
| `picotool reboot` | Leave bootloader mode and run the program in flash |
| `picotool reboot -u` | Reboot into bootloader mode |
| `picotool help <command>` | Show help for any command |

Example: back up the current firmware, erase the flash, then restore the GPIO extender:

```sh
upico boot
picotool save -a pico-backup.uf2
picotool erase
upico gpio install
```

Without picotool, you can erase the flash with Raspberry Pi's `flash_nuke.uf2`:

```sh
wget https://datasheets.raspberrypi.com/soft/flash_nuke.uf2
upico install flash_nuke.uf2
```

### Build your own Pico firmware with the Pico SDK

You can build firmware for the uPico's RP2040 on the uConsole itself with Raspberry Pi's [Pico SDK](https://github.com/raspberrypi/pico-sdk), then flash it with `upico install`. These steps were tested on a uConsole CM5 (Debian Trixie) with Pico SDK 2.3.1.

#### Install the toolchain

```sh
sudo apt install git cmake ninja-build python3 build-essential \
  gcc-arm-none-eabi libnewlib-arm-none-eabi libstdc++-arm-none-eabi-newlib
```

#### Get the SDK and examples

```sh
mkdir -p ~/pico && cd ~/pico
git clone https://github.com/raspberrypi/pico-sdk.git
git -C pico-sdk submodule update --init
git clone https://github.com/raspberrypi/pico-examples.git
```

Add these to `~/.bashrc`, then open a new shell (or `source ~/.bashrc`):

```sh
export PICO_SDK_PATH=$HOME/pico/pico-sdk
export PICOTOOL_FETCH_FROM_GIT_PATH=$HOME/pico/picotool
```

#### Build an example

The first time, pass `-DPICOTOOL_FORCE_FETCH_FROM_GIT=ON`:

```sh
cd ~/pico/pico-examples
cmake -B build -G Ninja -DPICO_BOARD=pico -DPICOTOOL_FORCE_FETCH_FROM_GIT=ON
ninja -C build blink
```

* **Why the extra flag:** the SDK post-processes every build with picotool and needs a matching version. SDK 2.3.x needs picotool 2.3.0 or later, but Debian Trixie's `picotool` package is 2.1.1. The flag makes the SDK download and build its own picotool into `~/pico/picotool`, which takes a few extra minutes once. Later projects find that copy through `PICOTOOL_FETCH_FROM_GIT_PATH`, so plain `cmake -B build -G Ninja -DPICO_BOARD=pico` is enough from then on. Your system `picotool` isn't changed.
* **Use the flag, not an environment variable.** Setting `PICOTOOL_FORCE_FETCH_FROM_GIT` with `export` has no effect in SDK 2.3.1, because the SDK checks it as `ENV{…}` instead of `$ENV{…}`.
* **If you see `Incompatible picotool installation found`,** delete the `build` folder and configure again with the flag. The failed attempt is cached in `build`.
* **`-DPICO_BOARD=pico`** suits the uPico: like the standard Pico, its LED is on GPIO25.

#### Flash it

```sh
upico install build/blink/blink.uf2
```

The uPico LED should start blinking. To go back to the GPIO extender, run `upico gpio install`.

To start your own project, copy `pico-examples/blink` (or any example) as a template. Your `CMakeLists.txt` needs `include(pico_sdk_import.cmake)` and `pico_sdk_init()` before your targets, and `pico_add_extra_outputs(<target>)` to produce the `.uf2`. See [Getting started with Raspberry Pi Pico](https://rptl.io/pico-get-started) for details.

### High level design diagram

<img width="500" src="docs/upico_hld.png" />

### GPIO Header Pinout
```
╔══════╦══════╗
║ AUX  ║ AUX  ║
╠══════╬══════╣
║ VDD  ║ VDD  ║
║ GND  ║ GND  ║
║ IO3  ║ IO7  ║
║ IO2  ║ IO6  ║
║ IO1  ║ IO5  ║
║ IO0  ║ IO4  ║
╠══════╬══════╣
║ IO27 ║ IO29 ║
║ IO26 ║ IO28 ║
║ IO18 ║ IO19 ║
╠══════╬══════╣
║ VDD  ║ VDD  ║
║ GND  ║ GND  ║
║ IO11 ║ IO15 ║
║ IO10 ║ IO14 ║
║ IO9  ║ IO13 ║
║ IO8  ║ IO12 ║
╚══════╩══════╝
```

## Errata

### CM4 core & uPico PCB rev:0x02

* Overcurrent reporting feature isn't supported.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or
  http://www.apache.org/licenses/LICENSE-2.0)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or http://opensource.org/licenses/MIT)

at your option.

### Contribution

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in the work by you, as defined in the Apache-2.0 license, shall be
dual licensed as above, without any additional terms or conditions.
