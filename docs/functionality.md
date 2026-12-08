# μPico: features and commands

This document covers everything in the repository: the hardware features, the `upico` control app and each of its commands, the background service, the GPIO extender firmware, the platform builds, and the build/release pipeline. It is based on the source code at v0.3.2.

- [Overview](#overview)
- [Hardware features](#hardware-features)
- [How the pieces fit together](#how-the-pieces-fit-together)
- [Command reference](#command-reference)
- [upico and picotool](#upico-and-picotool)
- [The upico service](#the-upico-service)
- [GPIO extender firmware](#gpio-extender-firmware)
- [Platform builds and control pins](#platform-builds-and-control-pins)
- [uConsole expansion slot](#uconsole-expansion-slot)
- [Expansion header pinout](#expansion-header-pinout)
- [Installation files](#installation-files)
- [Building, CI and releases](#building-ci-and-releases)
- [Repository layout](#repository-layout)
- [Behaviour notes and quirks](#behaviour-notes-and-quirks)

---

## Overview

uPico is an RP2040-based expansion card for the [ClockworkPi uConsole](https://www.clockworkpi.com/uconsole). It plugs into the uConsole's expansion slot and adds:

- a Raspberry Pi RP2040 microcontroller (the "Pico") whose pins come out on a PMOD-compatible connector
- switchable power outputs, each with overcurrent protection
- a USB-C port
- a camera connector
- connectors for the uConsole's built-in speakers

The repository contains three pieces of software and the hardware design:

| Part | Location | Runs on | Purpose |
|---|---|---|---|
| `upico` control app | `src/` | uConsole (Linux) | CLI and background service: power switching, Pico reset/bootloader, firmware install, GPIO access |
| GPIO extender firmware | `extender/` | RP2040 | Turns the Pico into a USB GPIO and ADC device that the `upico gpio` commands talk to |
| Prebuilt extender image | `src/resources/extender.uf2` | — | Embedded in the `upico` binary and flashed by `upico gpio install` |
| Hardware | `pcb/`, `docs/` | — | KiCad schematic and PCB, schematic PDF, interactive BOM, 3D-printable cover |

---

## Hardware features

### What the board does

| Part | What it does |
|---|---|
| **RP2040 microcontroller** | The main feature: a full Pico you can program with any firmware (Pico SDK, MicroPython, Rust, Arduino). It connects to the uConsole as its own USB device, separate from the USB-C port. |
| **32-pin expansion header** | Brings 22 RP2040 pins out to a PMOD-compatible connector: GPIO0–15, 18, 19 and 26–29. Those give you digital I/O, 4 analog inputs (ADC), UART, I2C, SPI, PWM and PIO, which is the RP2040's programmable I/O block for custom protocols such as WS2812 LEDs or extra serial ports. |
| **Switchable header power** | 3.3 V (`vdd`, which also powers the RP2040) and 5 V (`aux`) on the header, each current-limited and reporting overcurrent. Turning `vdd` off powers the Pico down completely. |
| **Pico control from Linux** | The uConsole can reset the RP2040 (`upico reset`), put it in its bootloader (`upico boot`), and flash it (`upico install`) without you touching a button. |
| **GPIO extender firmware** | Optional. With it, the header pins work as GPIO and analog inputs for the uConsole, from the command line (`upico gpio get/set`) without writing any firmware. |
| **USB-C port** | Extra host port on the uConsole's USB hub, with switchable, current-limited 5 V and ESD protection. The RP2040 isn't connected to it. |
| **Camera connector** | Passes the uConsole's 4-lane camera interface (CAM1) through to a 22-pin ribbon connector, with camera enable and LED lines. The camera's I2C needs resistors soldered on first, and it's unconfirmed whether the camera path works on a CM5. See [uConsole expansion slot](#uconsole-expansion-slot). |
| **Speaker connectors** | Pass the uConsole's speaker outputs through, so the built-in speakers keep working with the uPico installed. |
| **LED** | On RP2040 GPIO25, like a standard Pico (`upico gpio led` with the extender firmware). |

The uPico's main job is the RP2040 and its header. It gives the uConsole real-time I/O that Linux on the CM4 or CM5 handles poorly, such as precise timing, analog inputs and custom protocols, and the uConsole can program and power-control it. The USB-C port is an add-on.

### How each feature is controlled

These are taken from `docs/upico.d2` (the design diagram) and the readme.

| Feature | How it's controlled | Details |
|---|---|---|
| **RP2040 (Pico)** | `upico reset`, `upico boot`, `upico install` | Connected to the uConsole over USB. Its RUN (reset) and BOOT (BOOTSEL) lines are wired to host GPIOs. |
| **Pico / 3.3 V power switch (VDD)** | `upico power … vdd` | Powers the RP2040 **and** the 3.3 V (`VDD`) pins on the expansion header. Turning VDD off powers the Pico down. |
| **5 V power switch (AUX)** | `upico power … aux` | Switches the 5 V `AUX` pins on the expansion header. Not available on the A06 build. |
| **USB-C power switch (USB)** | `upico power … usb` | Switches power to the USB-C (USB 2.0) port. The port's data lines go to the uConsole's USB. |
| **Overcurrent flags (OCP)** | `upico power status` | Each of the three switches reports overcurrent on a host GPIO (active low). Only some builds read them; see [platform builds](#platform-builds-and-control-pins). |
| **Expansion header** | `upico gpio …` (with extender firmware) | 32-pin double-double PMOD-compatible connector. It carries RP2040 IO0–IO15, IO18, IO19 and IO26–IO29, plus 3.3 V, 5 V and GND. Run `upico pinout` to see it. |
| **LED** | `upico gpio led` (with extender firmware) | On RP2040 GPIO25. |
| **Internal speakers** | none | Passive hardware feature. It has no software control in this repository. |

---

## How the pieces fit together

```
          user
           │  upico <command>
           ▼
┌─────────────────────┐   MessagePack over          ┌───────────────────────┐
│  upico CLI          │   /tmp/upico.sock           │  upico service        │
│  (any user)         │ ──────────────────────────► │  (systemd, root)      │
│                     │   reset / boot / power      │  holds host GPIO lines│
└─────────┬───────────┘                             └──────────┬────────────┘
          │ USB vendor control transfers                       │ host GPIO
          │ (gpio get/set/led)                                 │ RUN, BOOT, *_EN, *_OCP
          ▼                                                    ▼
┌─────────────────────┐   USB                       ┌───────────────────────┐
│ RP2040 running the  │ ◄─────────────────────────► │  uPico board          │
│ GPIO extender fw    │                             │  power switches, LED, │
│ (1209:bc07)         │                             │  PMOD header          │
└─────────────────────┘                             └───────────────────────┘
```

There are two separate control paths:

1. **Power and Pico control go through the service.** The commands `reset`, `boot`, `install`, `gpio install` and `power …` send a request over a Unix socket to the long-running `upico service`. The service owns the host GPIO lines (RUN, BOOT, the three enable lines and the three OCP lines). Because of this, normal users can control power without root.
2. **GPIO and LED go straight to the Pico over USB.** The commands `gpio get`, `gpio set` and `gpio led` talk directly to the RP2040 with USB vendor control requests. This needs the GPIO extender firmware on the Pico, and USB access through the `plugdev` udev rule. The service isn't involved.

---

## Command reference

General usage:

```
upico <COMMAND>
upico --help | -h
upico --version | -V
```

| Command | Needs the service | Needs the extender firmware | Summary |
|---|---|---|---|
| [`reset`](#upico-reset) | ✔ | | Reset the Pico |
| [`boot`](#upico-boot) | ✔ | | Reset into the USB bootloader, optionally mount it |
| [`install`](#upico-install) | ✔ | | Flash a UF2 firmware file |
| [`power on/off/cycle`](#upico-power) | ✔ | | Switch the VDD, USB or AUX power line |
| [`power status`](#upico-power-status) | ✔ | | Show power and overcurrent state |
| [`gpio get`](#upico-gpio-get) | | ✔ | Read pin modes, levels and ADC values |
| [`gpio set`](#upico-gpio-set) | | ✔ | Set pin modes and levels |
| [`gpio led`](#upico-gpio-led) | | ✔ | Turn the board LED on or off |
| [`gpio install`](#upico-gpio-install) | ✔ | | Flash the bundled extender firmware |
| [`pinout`](#upico-pinout) | | | Print the header pinout |
| [`generate`](#upico-generate) | | | Print shell completions |
| `service` (hidden) | — | | Run the background service; see [The upico service](#the-upico-service) |

### `upico reset`

Resets the Pico, which then restarts with whatever firmware is in its flash.

```
upico reset
```

What the service does (`Gpio::reset_pico(false)`):

1. Turns VDD off. This powers down both the Pico and the 3.3 V header pins.
2. Holds RUN low and leaves BOOT released (high).
3. Waits 200 ms.
4. Turns VDD back on and releases RUN.

The Pico drops off USB and re-enumerates about 0.4 s later.

### `upico boot`

Resets the Pico into the RP2040 ROM USB bootloader. The Pico then appears as the `RPI-RP2` mass-storage drive (USB `2e8a:0003`).

```
upico boot [-m] [-d <PICO_DEV>]
```

| Option | Default | Meaning |
|---|---|---|
| `-m` | off | Also mount the drive with `udisksctl mount -b <PICO_DEV>` |
| `-d <PICO_DEV>` | `/dev/sda1` | Block device to mount when `-m` is given |

This runs the same sequence as `reset`, except BOOT is held low during the reset and released 100 ms after RUN goes high (`Gpio::reset_pico(true)`).

With `-m`, the CLI waits up to about 10 s for `<PICO_DEV>` to appear, then tries `udisksctl mount` up to 50 times, 100 ms apart. If the drive is already mounted, it uses that mount point. If polkit refuses the mount, it stops at once; see [mounting over SSH](#mounting-over-ssh). Otherwise, if no attempt succeeds, it prints `Failed to mount Pico drive:` with `udisksctl`'s last error.

### `upico install`

Flashes a UF2 firmware file to the Pico through the bootloader drive.

```
upico install [-p <PICO_PATH>] [-m] [-d <PICO_DEV>] <FIRMWARE>
```

| Argument / option | Default | Meaning |
|---|---|---|
| `<FIRMWARE>` | required | Path to a `.uf2` file |
| `-p <PICO_PATH>` | `/media/$USER/RPI-RP2` | Where the drive is mounted. `$USER` defaults to `pi` if it isn't set. |
| `-m` | off | Mount the drive yourself with `udisksctl` instead of waiting for auto-mount |
| `-d <PICO_DEV>` | `/dev/sda1` | Block device to mount when `-m` is given |

Steps:

1. Reads `<FIRMWARE>` and checks that it's a UF2 file: a whole number of 512-byte blocks, each with the UF2 magic numbers. A bad file is rejected here, before the Pico is reset.
2. Asks the service to enter the bootloader, as `boot` does.
3. Waits up to 10 s for the bootloader drive, which it identifies by its `INFO_UF2.TXT` file. Without `-m`, it looks at `<PICO_PATH>`, which relies on desktop auto-mount. With `-m`, it mounts `<PICO_DEV>` and uses the mount point that `udisksctl` reports.
4. Writes the file to `<mount>/fw.uf2` in 4 KiB chunks, syncing each one to the drive, so the progress shown reflects data actually sent to the Pico. The RP2040 bootloader writes each block to flash as it arrives.
5. Waits up to 10 s for the drive to disappear, which means the Pico has rebooted into the new firmware, then prints a summary.

On a terminal, a status line on stderr shows each stage. Each message replaces the previous one:

```
Resetting the Pico into its bootloader...
Waiting for the RPI-RP2 drive at /media/james/RPI-RP2...
Flashing [################..............]  54%  12/22 KiB
Waiting for the Pico to restart...
```

The progress bar stays on screen when it reaches 100%, and the result is printed under it:

```
Flashing [##############################] 100%  22/22 KiB
Firmware installed: 22 KiB in 1.5s (4.7s including reset)
```

The first time is the copy and restart. The second covers the whole command. When the output isn't a terminal (scripts, logs), only the final line is printed.

Most of the wait before the bar is the Pico appearing as a drive, not `upico` itself. These are typical timings on a uConsole CM5:

| Stage | Time | Cause |
|---|---|---|
| Reset into bootloader | ~0.3 s | The service's reset sequence (VDD off 200 ms, BOOT held 100 ms) |
| USB and disk appear | ~1.3 s | The bootloader enumerates in ~0.4 s, then the kernel's `usb-storage` driver waits `delay_use` (1 s by default) before scanning the disk |
| Auto-mount | ~1.6 s | The desktop auto-mounter mounts `/dev/sda1` at `/media/$USER/RPI-RP2` |

"Firmware installed" is printed when the bootloader drive disappears, which happens when the Pico restarts. Firmware with a USB interface, such as the GPIO extender, reappears on USB about 0.4 s later.

Example:

```sh
wget https://rptl.io/pico-blink
upico install pico-blink          # with auto-mount
upico install -m pico-blink       # if auto-mount is disabled
```

#### Mounting over SSH

The default `-p` path needs the desktop to mount the drive, and it doesn't do that for an SSH login. KDE Plasma also doesn't auto-mount by default. `-m` mounts with `udisksctl`, but polkit only lets the user at the uConsole's own screen do that without a password. Over SSH, `-m` fails with `Not allowed to mount /dev/sda1`.

Fix it in one of three ways:

- **Run the command on the uConsole itself**, in a terminal on its screen, with `-m`.
- **Let `plugdev` mount from any session.** Add this polkit rule once; `-m` then works over SSH:

  ```sh
  sudo tee /etc/polkit-1/rules.d/50-plugdev-mount.rules >/dev/null <<'RULE'
  polkit.addRule(function(action, subject) {
      if ((action.id == "org.freedesktop.udisks2.filesystem-mount" ||
           action.id == "org.freedesktop.udisks2.filesystem-mount-other-seat") &&
          subject.isInGroup("plugdev")) {
          return polkit.Result.YES;
      }
  });
  RULE
  ```

- **Mount it by hand** and pass the mount point:

  ```sh
  upico boot
  sudo mkdir -p /mnt/pico
  sudo mount -o uid=$(id -u),gid=$(id -g) /dev/sda1 /mnt/pico
  upico install -p /mnt/pico pico-blink
  ```

### `upico power`

Switches one power line.

```
upico power on    <LINE>
upico power off   <LINE>
upico power cycle <LINE>
```

| `<LINE>` | Controls |
|---|---|
| `vdd` | RP2040 power and the 3.3 V header pins |
| `usb` | USB-C port power |
| `aux` | 5 V header pins. Only on builds with an AUX switch, which is every build except `a06`. |

Line names are case-insensitive. `cycle` turns the line off, waits 100 ms, then turns it back on.

The enable pins are active low: the service drives a pin **low** to turn its line **on**. When the service starts, it turns all lines on.

### `upico power status`

Prints the state of each power line. It also shows `[OCP]` when that line's overcurrent flag is active.

```
$ upico power status
AUX:  ON
VDD:  ON
USB:  ON
```

On builds without overcurrent reporting (`cm4`, `a06`), this command is hidden from `--help`. It still runs, but the overcurrent column is never shown. The `AUX` row only appears on builds with an AUX switch.

### `upico gpio get`

Reads the RP2040 header pins through the extender firmware.

```
upico gpio get [PIN]
```

With no `PIN`, it prints all 16 digital pins (mode and level), then the 4 ADC channels:

```
GPIO0   Input   0
…
GPIO15  Input   0
GPIO26  Analog  66
GPIO27  Analog  68
GPIO28  Analog  68
GPIO29  Analog  66
```

With a `PIN`:

| `PIN` | Prints |
|---|---|
| `0`–`15` | `0` or `1`: the pin level |
| `26`–`29` | The raw ADC reading for that pin (RP2040 12-bit ADC, 0–4095) |
| anything else | `Invalid GPIO number` |

### `upico gpio set`

Sets the mode and level of one or more header pins (0–15).

```
upico gpio set <PIN=VALUE>[,<PIN=VALUE>…]
```

| `VALUE` | Effect |
|---|---|
| `1` | Output, driven high |
| `0` | Output, driven low |
| `i` | Input (high impedance) |

Example: `upico gpio set 0=1,3=0,7=i`

It reads the current state first, changes only the pins you list, then writes the whole state back, so other pins keep their settings. A pin number of 16 or more gives `Invalid GPIO number`. An unrecognised `VALUE` is silently ignored.

### `upico gpio led`

Turns the board LED (RP2040 GPIO25) on or off.

```
upico gpio led on
upico gpio led off
```

Any other value gives `Invalid LED mode`.

### `upico gpio install`

Flashes the GPIO extender firmware that is embedded in the `upico` binary (`src/resources/extender.uf2`). It takes the same options as `install`, without the firmware argument:

```
upico gpio install [-p <PICO_PATH>] [-m] [-d <PICO_DEV>]
```

It uses the same checks, progress display and reboot confirmation as `install`. This replaces whatever firmware is on the Pico. After it reboots, the Pico appears on USB as `1209:bc07 uPico GPIO Extender`.

If you run a `gpio get/set/led` command and the extender isn't found, the CLI prints:

```
Pico extender not found.
Command for flashing extender firmware: "upico gpio install".
```

### `upico pinout`

Prints the expansion header pinout as a coloured ANSI diagram.

```
upico pinout       # pin names only
upico pinout -f    # with physical pin numbers and alternate functions (UART/I2C/SPI/ADC)
```

### `upico generate`

Prints a shell completion script to standard output. It doesn't touch the hardware or the service. The script comes from the app's own command definitions (via `clap_complete`), so it always matches the build you run. For example, the `a06` build doesn't offer `aux`.

```
upico generate <bash|elvish|fish|powershell|zsh>
```

**Install it as a file.** To install system-wide, `sudo tee` is needed, because a plain `>` redirect is opened by your unprivileged shell:

```sh
upico generate bash | sudo tee /usr/share/bash-completion/completions/upico > /dev/null
```

For your user only, no sudo is needed: `upico generate bash > ~/.local/share/bash-completion/completions/upico`.

**Or generate it each time a shell starts.** This installs nothing and always matches the installed binary:

| Shell | Add this line | To this file |
|---|---|---|
| bash | `source <(upico generate bash)` | `~/.bashrc` |
| zsh | `source <(upico generate zsh)` | `~/.zshrc`, **after** `compinit` |
| fish | `upico generate fish \| source` | `~/.config/fish/config.fish` |
| elvish | `eval (upico generate elvish \| slurp)` | `~/.config/elvish/rc.elv` |
| PowerShell | `upico generate powershell \| Out-String \| Invoke-Expression` | the file named by `$PROFILE` |

- **zsh:** the generated script registers itself with `compdef`, which only exists once the completion system is loaded. So put the line after `autoload -Uz compinit && compinit`.
- **bash:** `source <(…)` needs bash 4 or later.
- **Shared shell config:** guard the line so machines without `upico` don't print an error. For bash/zsh, use `command -v upico >/dev/null && source <(upico generate bash)`. For fish, use `command -q upico; and upico generate fish | source`.
- Each new shell runs `upico` once, which takes a few milliseconds. It doesn't contact the service, so it works even when the service isn't running.

### Error messages

Errors are printed to stderr, and the command exits with status 1.

| Message | Cause |
|---|---|
| `Service error: …` | Couldn't reach or start the service, for example `Connection refused` or `No such file or directory` when it isn't running |
| `GPIO error: …` | The service couldn't open its host GPIO lines at startup |
| `IO error: …` | File copy or socket write failed, for example writing `fw.uf2` |
| `Failed to mount Pico drive: …` | `-m` given and `udisksctl mount` never succeeded. The reason is `udisksctl`'s last error, or `udisksctl not found` when udisks2 isn't installed. |
| `Not allowed to mount …` | `-m` given, but polkit refused the mount, usually because the command ran over SSH. See [mounting over SSH](#mounting-over-ssh). |
| `Not a valid UF2 firmware file: …` | `install` was given a file that isn't UF2, for example an ELF or BIN. Convert it with `picotool uf2 convert`. |
| `Pico bootloader drive not found at …` | The `RPI-RP2` drive didn't appear at `<PICO_PATH>` within 10 s. Use `-m`, or `-p` with the right mount point. |
| `Firmware was copied, but the Pico did not restart.` | The bootloader didn't reboot within 10 s of the copy, usually because the UF2 is for another chip (for example RP2350). The Pico stays in bootloader mode; run `upico reset` to return to the previous firmware. |
| `Invalid power line name` / `Invalid GPIO number` / `Invalid LED mode` | Bad argument. (`Invalid ADC channel` is defined in the code but never used.) |
| `Parse error: …` | A pin number in `gpio set` isn't a number |
| `Pico extender not found…` | `gpio` command used without the extender firmware running |
| `USB error: …` | Other USB failure talking to the extender, for example `Access denied` without the udev rule or `plugdev` membership |
| `Protocol error: …` / `Decode error: …` | Bad reply from the service, or `udisksctl` output that isn't valid UTF-8 |

---

## upico and picotool

[picotool](https://github.com/raspberrypi/picotool) is Raspberry Pi's command-line tool for RP2040 chips in bootloader mode. See the readme for installing it. Most of what `upico` does is control the **uPico board**, which picotool can't do. The two only overlap on flashing firmware.

**Only `upico` can do these:**

| Capability | Why picotool can't |
|---|---|
| **Power switching:** `power on/off/cycle` for VDD (Pico + 3.3 V header), USB-C port and AUX 5 V | These are switches on the uPico board, controlled by the uConsole's own GPIO pins. picotool only talks to the RP2040 over USB. |
| **Overcurrent status:** `power status` | Read from the board's protection chips through the uConsole's GPIO pins |
| **Hardware reset and bootloader entry:** `reset`, `boot` | `upico` drives the RUN and BOOT pins directly, so it works whatever the Pico is running, even crashed or non-USB firmware like blink. picotool's `reboot -f` only works if the running firmware includes Pico SDK USB stdio. |
| **GPIO, ADC and LED from Linux:** `gpio get/set/led` (with the extender firmware) | picotool doesn't talk to running firmware. This lets the uConsole use the Pico as a GPIO expander. |
| **Non-root access:** through the `upico` service | Normal users can control power and reset without sudo, using the service's socket |
| **Pinout diagrams and shell completions:** `pinout`, `generate` | Board-specific conveniences |

**Only picotool can do these:**

- `info`: inspect the firmware on the Pico or in a file
- `save`: back up the flash
- `erase`: wipe all or part of the flash
- `verify`: check the flash against a file
- `load` of ELF/BIN files and specific address ranges
- `uf2 convert`, `config`
- the RP2350-only features (OTP, partitions, signing)

picotool also flashes directly over USB without the `RPI-RP2` drive, which skips most of the roughly 3-second mount wait (see [`upico install`](#upico-install)).

**Where they overlap, flashing:** `upico install` copies a UF2 to the bootloader drive, and `picotool load` writes it directly. Both show progress.

**Using them together:** `upico` gets the Pico into bootloader mode reliably through the hardware pins, and picotool works on it from there:

```sh
upico boot
picotool load -v -x firmware.uf2
```

That sequence works even when the Pico's current firmware has no USB connection. picotool can't reach the Pico in that state on its own.

---

## The upico service

`upico service` is a hidden subcommand. It's run by `upico.service` under systemd (`ExecStart=/usr/local/bin/upico service`, `WantedBy=multi-user.target`).

**Startup** (`Service::start`):

1. If `/tmp/upico.sock` exists but nothing is listening on it, the service deletes it.
2. It binds the Unix socket `/tmp/upico.sock` and sets mode `0766`, so any local user can send requests.
3. It opens the host GPIO lines (`Gpio::try_new`):
   - outputs: RUN = high, BOOT = high, USB_EN = low (on), VDD_EN = low (on), AUX_EN = low (on, if there is an AUX switch)
   - inputs: AUX/VDD/USB OCP, on builds with overcurrent reporting
4. It handles one connection at a time, forever.

**Protocol.** Each connection carries one MessagePack-encoded (`rmp-serde`) request and gets one response back. Both fit in a 64-byte buffer. The client waits 300 ms after sending, then reads the reply.

| Request | Action | Response |
|---|---|---|
| `Reset` | `reset_pico(false)` | `Done` |
| `EnterBootloader` | `reset_pico(true)` | `Done` |
| `PowerOn(line)` / `PowerOff(line)` | Drive the enable pin low / high | `Done` |
| `PowerCycle(line)` | Off, wait 100 ms, on | `Done` |
| `PowerStatus` | Read the enable and OCP pins | `PowerReport { aux, vdd, usb }`, each `{ on, ocp }` |
| (GPIO failure) | — | `ServiceError` |

`PowerLine` is one of `Aux`, `Vdd` or `Usb`.

**GPIO backends** (`src/gpio.rs`), chosen at build time:

| Backend | Builds | How it works |
|---|---|---|
| Character device (`cdev` feature) | `cm5`, `cm4-gpiod` | Uses the `gpiocdev` crate to find the gpiochip by label (`pinctrl-rp1` or `pinctrl-bcm2711`) and request all lines with consumer `upico`. The lines stay held while the service runs; `gpioinfo` shows them as `consumer="upico"`. No external tools are needed. |
| WiringPi shell-out | `cm4`, `cm4-bookworm`, `r01`, `a06` | Runs `gpio mode <pin> out/in`, `gpio write <pin> 0/1` and `gpio read <pin>` for every operation. Needs a `gpio` utility on `PATH`. |

---

## GPIO extender firmware

Source: `extender/` (Rust, RTIC 1, `rp2040-hal` 0.9). Target `thumbv6m-none-eabi`.

**USB identity**

| Field | Value |
|---|---|
| VID:PID | `1209:bc07` (pid.codes) |
| Manufacturer / product | `vitaly.codes` / `uPico GPIO Extender` |
| Interface | One vendor-specific interface (class `0xff`) with no endpoints. Everything goes over control transfers on endpoint 0. |

**How the pins are driven.** GPIO0–15 are given to PIO0 state machine 0. That state machine runs a one-instruction loop, `out exec, 32`, which executes whatever instruction words the CPU pushes into its TX FIFO. To use the pins, the firmware pushes PIO instructions followed by their data:

| Operation | Words pushed into the FIFO |
|---|---|
| Write levels | `0x6000` (`out pins, 32`), then the 32-bit level mask |
| Write directions | `0x6080` (`out pindirs, 32`), then the 32-bit direction mask |
| Read levels | `0x4000` (`in pins, 32`). The result comes back through the RX FIFO (autopush). |

The firmware keeps the direction mask in RAM, so after a reset or power-up every pin starts as an input. The ADC reads GPIO26–29 (channels 0–3), and the LED is GPIO25.

**Vendor control requests** (request type Vendor, recipient Device):

| Direction | `bRequest` | `wValue` | Data | Meaning |
|---|---|---|---|---|
| OUT | `0x00` | 0 | 8 bytes: `levels: u32 LE`, `dirs: u32 LE` | Set levels, then directions (bit *n* = GPIO*n*; direction 1 = output) |
| OUT | `0x01` | 0 or 1 | none | LED off / on |
| IN | `0x00` | 0 | 8 bytes: `levels: u32 LE`, `dirs: u32 LE` | Read pin levels and the current direction mask |
| IN | `0x01` | 0 | 8 bytes: 4 × `u16 LE` | Raw ADC readings for GPIO26, 27, 28, 29 |

The host side of this protocol is in `src/extender.rs`, using `rusb` with a 100 ms timeout.

**Compared with the host's own GPIO.** The extender doesn't pass signals through to the host. Every read or write is a USB request from a program on the host to the RP2040, which then drives or reads its own pins:

```
upico gpio set 3=1        (a program on the uConsole)
  └─ libusb (rusb): USB control transfer to device 1209:bc07
       └─ USB hub port 4 → RP2040 extender firmware
            └─ PIO state machine drives GPIO3 high
```

To Linux, the extender is only a USB device with a vendor-specific interface. On a CM4 or CM5 the native pins have a Linux gpiochip (`pinctrl-bcm2711` or `pinctrl-rp1`), which the `upico` service itself uses for RUN, BOOT and the power switches. The extender's pins don't get one:

| | Host GPIO (CM4/CM5) | Extender pins |
|---|---|---|
| Linux gpiochip (`gpiodetect`, `gpioget`, `gpioset`, libgpiod) | Yes | **No** |
| gpiozero, RPi.GPIO, `pinctrl`, device tree overlays | Yes | **No** |
| How you use them | Any GPIO library | Only `upico gpio …`, or your own program sending the same USB requests |
| Edge interrupts (wait for a pin to change) | Yes | **No**: you have to poll |
| Speed | Microseconds per change | One USB round trip per command, roughly a millisecond or more |
| Hardware I2C/SPI/UART/PWM on those pins for Linux | Yes | **No**: digital in/out and 4 ADC readings only |
| Pin directions after a Pico reset | Kept by the kernel | Lost: all pins start as inputs |

So the extender suits slow, simple jobs: switching a relay, reading a button now and then, or sampling an analog sensor. It isn't a drop-in for native Raspberry Pi GPIO, and code written for gpiozero or libgpiod won't find these pins.

There are two other ways to use the RP2040:

1. **Your own firmware for the job:** for example, firmware that speaks a serial protocol over USB, or that handles a sensor directly and sends finished results. This is usually the best use of the RP2040, because it does the timing-critical work itself.
2. **Firmware that copies an I/O adapter Linux already supports.** Linux has a driver (`dln2`) for an adapter type that provides a real gpiochip plus I2C and SPI buses, and there are community RP2040 firmwares that copy that adapter, such as notro's `pico-usb-io-board`. With one of them, the RP2040's pins would show up in `gpiodetect` and work with libgpiod and Linux I2C/SPI drivers. This hasn't been tried on the uPico, and you'd need to check that your kernel includes the `dln2` driver.

**Building the firmware.** `extender/.cargo/config.toml` sets the target, the linker scripts and `probe-run --chip RP2040` as the runner. You can switch the runner to `elf2uf2-rs -d` to flash over USB instead. The prebuilt `src/resources/extender.uf2` is what gets embedded in `upico`, and CI doesn't rebuild it.

---

## Platform builds and control pins

Each uConsole core module wires the uPico control lines to different host GPIOs. Choose the build with a Cargo feature, using `--no-default-features --features <core>`. The default is `cm4`. Pin numbers below are passed to the backend as-is: BCM offsets for the `cdev` backend, and whatever numbering that platform's `gpio` tool uses for the shell-out backend.

| Build | Backend | AUX switch | OCP | RUN | BOOT | VDD_EN | USB_EN | AUX_EN | AUX_OCP | VDD_OCP | USB_OCP |
|---|---|---|---|---|---|---|---|---|---|---|---|
| `cm5` | cdev, `pinctrl-rp1` | ✔ | ✔ | 6 | 27 | 26 | 21 | 16 | 7 | 25 | 20 |
| `cm4-gpiod` | cdev, `pinctrl-bcm2711` | ✔ | ✔ | 6 | 27 | 26 | 21 | 16 | 7 | 25 | 20 |
| `cm4` | `gpio` | ✔ | ✘ | 6 | 27 | 26 | 21 | 16 | 29* | 25 | 20 |
| `cm4-bookworm` | `gpio` (WiringPi numbers) | ✔ | ✔ | 22 | 2 | 25 | 29 | 27 | 11 | 6 | 28 |
| `r01` | `gpio` | ✔ | ✔ | 38 | 37 | 36 | 31 | 40 | 39 | 35 | 30 |
| `a06` | `gpio` | ✘ | ✘ | 42* | 37 | 36 | 31 | 40 | 36 | 35 | 30 |
| `a04` | — | | | | | | | | | | |

\* marked `TODO: fix pcb routing` in `src/config.rs`.

- `cm4-bookworm` uses WiringPi numbers for the same physical pins as `cm4`/`cm4-gpiod`. For example, WiringPi 22 is BCM 6.
- `a04` is a placeholder full of `todo!()` and doesn't compile.
- Per the readme's errata, overcurrent reporting isn't supported on a CM4 with uPico PCB rev 0x02.
- The `cm4` build's AUX_OCP pin (29) doesn't match ClockworkPi's CM4 adapter schematic, which routes that line to BCM 7. The `cm4-gpiod` and `cm5` builds use 7. See [uConsole expansion slot](#uconsole-expansion-slot).

---

## uConsole expansion slot

The uPico plugs into the uConsole mainboard's expansion slot, the same slot the 4G module uses. This section traces each slot pin from the uPico, through the mainboard, to the compute module. It explains where the pin numbers in [Platform builds and control pins](#platform-builds-and-control-pins) come from.

### The path

```
uPico edge connector (J1)
  └─ mainboard expansion slot (J4, a mini PCIe socket with ClockworkPi's own pinout)
       ├─ USB lines ─────── mainboard USB 2.0 hub (U501), ports 3 and 4
       ├─ speaker lines ─── mainboard speaker amplifiers
       └─ GPIO28–GPIO45 and CAM1 ── mainboard SO-DIMM socket ── core board
                                     (A04, A06, R01, or the CM4 adapter that also holds a CM5)
```

The slot's `GPIO28`–`GPIO45` names are the mainboard's own net names, not any processor's GPIO numbers. Each core board connects those nets to its own chip, so every platform needs its own pin table. The `r01` table uses the slot numbers as they are. On the CM4 adapter, the lines go to BCM GPIOs on the module's connector.

### Slot pinout

The middle columns are the uConsole side: what the mainboard provides at each pin, whatever card is plugged in. Names in code font there are the net names on the mainboard schematic's slot connector (J4), so you can check them against ClockworkPi's PDF. The outer **uPico signal** columns give the uPico's net on each pin, from `pcb/upico.kicad_pcb`. The [next table](#gpio-lines-on-a-cm4-or-cm5) explains what each GPIO line does.

| uPico signal | uConsole signal | Pin | | Pin | uConsole signal | uPico signal |
| --- | --- | --- | --- | --- | --- | --- |
| `SPK_LP` | Speaker L+ (`SPK_LP`) | 1 | | 2 | 5 V (`SYS_5V`) | `+5V` |
| `SPK_LN` | Speaker L− (`SPK_LN`) | 3 | | 4 | 5 V (`SYS_5V`) | `+5V` |
| `GND` | Ground (`GND`) | 5 | | 6 | 5 V (`SYS_5V`) | `+5V` |
| `USB_DP` | USB D+, hub port 3 (`DP3`) | 7 | | 8 | 5 V (`SYS_5V`) | `+5V` |
| `USB_DN` | USB D−, hub port 3 (`DM3`) | 9 | | 10 | 5 V (`SYS_5V`) | `+5V` |
| `GND` | Ground (`GND`) | 11 | | 12 | Ground (`GND`) | `GND` |
| `PICO_USB_DP` | USB D+, hub port 4 (`DP4`) | 13 | | 14 | Speaker R+ (`SPK_RP`) | `SPK_RP` |
| `PICO_USB_DN` | USB D−, hub port 4 (`DM4`) | 15 | | 16 | Speaker R− (`SPK_RN`) | `SPK_RN` |
| `+3.3V` | 3.3 V (`3V3`) | 17 | | 18 | `GPIO28` | `I2C_SDA` via R6 (not fitted) |
| `+3.3V` | 3.3 V (`3V3`) | 19 | | 20 | `GPIO29` | `I2C_SCL` via R7 (not fitted) |
| `GND` | Ground (`GND`) | 21 | | 22 | `GPIO30` | `VBUS_FLT` |
| `CAM_DP3` | Camera lane 3+ (`CAM1_DP3`) | 23 | | 24 | `GPIO31` | `VBUS_EN` |
| `CAM_DN3` | Camera lane 3− (`CAM1_DN3`) | 25 | | 26 | `GPIO32` | _not connected_ |
| `GND` | Ground (`GND`) | 27 | | 28 | `GPIO33` | _not connected_ |
| `CAM_DP2` | Camera lane 2+ (`CAM1_DP2`) | 29 | | 30 | `GPIO34` | _not connected_ |
| `CAM_DN2` | Camera lane 2− (`CAM1_DN2`) | 31 | | 32 | `GPIO35` | `VDD_FLT` |
| `GND` | Ground (`GND`) | 33 | | 34 | `GPIO36` | `VDD_EN` |
| `CAM_CP` | Camera clock+ (`CAM1_CP`) | 35 | | 36 | `GPIO37` | `PICO_BOOT` |
| `CAM_CN` | Camera clock− (`CAM1_CN`) | 37 | | 38 | `GPIO38` | `PICO_RUN` |
| `GND` | Ground (`GND`) | 39 | | 40 | `GPIO39` | `EXT_5V_FLT` |
| `CAM_DP1` | Camera lane 1+ (`CAM1_DP1`) | 41 | | 42 | `GPIO40` | `EXT_5V_EN` |
| `CAM_DN1` | Camera lane 1− (`CAM1_DN1`) | 43 | | 44 | `GPIO41` | _not connected_ |
| `GND` | Ground (`GND`) | 45 | | 46 | `GPIO42` | `CAM_EN` |
| `CAM_DP0` | Camera lane 0+ (`CAM1_DP0`) | 47 | | 48 | `GPIO43` | `CAM_LED` |
| `CAM_DN0` | Camera lane 0− (`CAM1_DN0`) | 49 | | 50 | `GPIO44` | `I2C_SDA` via R8 (not fitted) |
| `GND` | Ground (`GND`) | 51 | | 52 | `GPIO45` | `I2C_SCL` via R9 (not fitted) |

On the uPico:

- **USB port 4** (`PICO_USB_DP`/`PICO_USB_DN`) goes to the RP2040's USB, through 27 Ω resistors. That's why the Pico shows up in the kernel log as `usb 1-1.4`.
- **USB port 3** (`USB_DP`/`USB_DN`) goes to the USB-C socket through an ESD protection chip (USBLC6). Its 5 V comes from the USB power switch.
- **Speaker lines** pass straight through to the two speaker connectors.
- **Camera lanes** pass straight through to the 22-pin, 0.5 mm camera connector. On the uPico that connector is also called J4, separate from the mainboard's J4.
- **5 V** (`+5V`) feeds the USB and AUX power switches. **3.3 V** (`+3.3V`) feeds the VDD switch, the fault-line pull-ups and the camera connector.
- **Power switch names differ from `upico`'s:** the `VBUS_*` lines are the switch `upico` calls `usb`, and the `EXT_5V_*` lines are `aux`. `*_EN` is the enable and `*_FLT` the fault output.
- **Pins marked "not fitted"** reach the camera's I2C bus only if you solder that resistor.

### GPIO lines on a CM4 or CM5

| Slot pin | Slot net | uPico signal | CM connector pin | CM4/CM5 GPIO |
|---|---|---|---|---|
| 18 | GPIO28 | Camera I2C SDA, option 1 (R6, not fitted) | 49 | 18 |
| 20 | GPIO29 | Camera I2C SCL, option 1 (R7, not fitted) | 26 | 19 |
| 22 | GPIO30 | **USB_OCP**: USB switch fault | 27 | 20 |
| 24 | GPIO31 | **USB_EN**: USB switch enable | 25 | 21 |
| 26 | GPIO32 | not connected | 55 | 14 (UART0 TX) |
| 28 | GPIO33 | not connected | 51 | 15 (UART0 RX) |
| 30 | GPIO34 | not connected | 45 | 24 |
| 32 | GPIO35 | **VDD_OCP**: VDD switch fault | 41 | 25 |
| 34 | GPIO36 | **VDD_EN**: VDD switch enable | 24 | 26 |
| 36 | GPIO37 | **BOOT**: through 1 kΩ to the flash chip's CS | 48 | 27 |
| 38 | GPIO38 | **RUN**: RP2040 reset | 30 | 6 |
| 40 | GPIO39 | **AUX_OCP**: AUX switch fault | 37 | 7 |
| 42 | GPIO40 | **AUX_EN**: AUX switch enable | 29 | 16 |
| 44 | GPIO41 | not connected | 50 | 17 |
| 46 | GPIO42 | Camera enable (camera connector pin 17) | 97 (`Camera_GPIO`) | — |
| 48 | GPIO43 | Camera LED (camera connector pin 18) | 47 | 23 |
| 50 | GPIO44 | Camera I2C SDA, option 2 (R8, not fitted) | 82 (`SDA0`) | — |
| 52 | GPIO45 | Camera I2C SCL, option 2 (R9, not fitted) | 80 (`SCL0`) | — |

- **BOOT works like the BOOTSEL button.** Holding the flash chip's CS low while the RP2040 resets stops it reading the flash, so the boot ROM starts the USB bootloader.
- **Fault lines are active low**, each pulled up to 3.3 V through 10 kΩ on the uPico.
- **Camera I2C has three routes, and none is connected as shipped.** Fit one pair of resistors: R6/R7 for slot GPIO28/29, R8/R9 for slot GPIO44/45, or R12/R13 for the RP2040's GPIO18/19. The bus has 2.2 kΩ pull-ups. On a CM4, SDA0/SCL0 (option 2) is the module's camera and display I2C bus.

### Other CM GPIO on the mainboard

The uConsole has no user GPIO header. On a CM4 or CM5, the CM's GPIO0–27 go to these places:

| CM GPIO | Used for | Reachable outside the slot? |
|---|---|---|
| 0, 1 | I2C bus to the AXP228 power chip (address 0x34) | Yes, on J3 pins 27/28 (see below) |
| 2 | AXP228 interrupt | In use |
| 3, 4, 5 | AP6256 WiFi/BT module: `WL_REG_ON`, `WL_HOST_WAKE`, `BT_REG_ON` | On J3, but shared with the module |
| 8, 9 | LCD reset, backlight | In use |
| 10, 11 | Headphone detect, speaker amp enable | In use |
| 12, 13 | Audio PWM, left and right | In use |
| 22 | Mainboard net `IGPIO0`, to one pad of R124 (not fitted) | Yes, solder to the R124 pad |
| 6, 7, 14–21, 23–27 | Expansion slot `GPIO28`–`GPIO45` ([table above](#gpio-lines-on-a-cm4-or-cm5)) | Only through a slot card |

The mainboard's own WiFi lines on its GPIO6, 7 and 14–27 (UART, PCM, SDIO) aren't connected to the CM on the CM4 adapter.

**J3, the 40-pin "GPIOS" FPC socket.** It's on the module side of the board, along the edge below the module socket. The socket is fitted on a v3.14 V5 board. It's laid out like a Pi header: 3.3 V on pin 1, 5 V (`SYS_5V`) on pins 2/4, and pins named `GPIOxx`. Those names are the mainboard's nets, though, not CM GPIO numbers.

The socket is there because the same mainboard is used in the DevTerm, and in uConsoles with an A04, A06 or R01 core. On those cores all of the mainboard's GPIO0–27 reach the processor, and the DevTerm's extension board (thermal printer, extra USB) plugs into this socket. The CM4 adapter connects only the lines a CM uConsole needs, so on a CM4 or CM5 the socket is only partly live, and its live pins are already in use:

| J3 pins | On a CM4 or CM5 |
|---|---|
| 3.3 V (pin 1), 5 V (pins 2, 4) and ground | Live |
| 12 GPIO pins: mainboard GPIO0–5 and 8–13 | Connected to CM GPIO0–5 and 8–13, all already in use (table below) |
| 14 GPIO pins: mainboard GPIO6, 7 and 14–27 | Connected only to the AP6256's UART, PCM and SDIO lines; the CM can't reach them |

The pins that reach the CM:

| J3 pin | Mainboard net | CM GPIO | Use |
|---|---|---|---|
| 3 | GPIO2 | 2 | AXP228 interrupt |
| 5 | GPIO3 | 3 | AP6256 `WL_REG_ON` (input to the module) |
| 7 | GPIO4 | 4 | AP6256 `WL_HOST_WAKE` (output from the module) |
| 19, 21, 23, 24 | GPIO10, 9, 11, 8 | 10, 9, 11, 8 | Headphone detect, backlight, amp enable, LCD reset |
| 27, 28 | GPIO0, GPIO1 | 0, 1 | AXP228 I2C SDA, SCL |
| 29 | GPIO5 | 5 | AP6256 `BT_REG_ON` (input to the module) |
| 32, 33 | GPIO12, 13 | 12, 13 | Audio PWM |

**Don't treat J3 as a spare header.** A wrong connection on its live pins can disturb:
- the power chip's I2C bus (pins 27/28) or interrupt (pin 3)
- LCD reset (pin 24) or the backlight (pin 21)
- audio (pins 19, 23, 32, 33)

What is and isn't usable:

- **The AP6256 (U201) is fitted even on CM boards,** so GPIO3–5 aren't free. Driving GPIO3 or GPIO5 switches the unused module's WiFi or Bluetooth power, and the module drives GPIO4 whenever it's powered.
- **The most useful thing on J3 is the I2C bus.** An I2C GPIO expander (MCP23017 or PCA9555, with Linux's `mcp23017` or `pca953x` overlay) on a J3 breakout adds 8–16 GPIOs. Two cautions:
  - The bus also carries the AXP228, so a wiring fault can upset battery and power control.
  - Its 2.2 kΩ pull-ups (R118/R119) appear to go to the AXP228's RTC rail, not to 3.3 V. Measure the idle voltage on pins 27/28 before choosing an expander, and don't add pull-ups of your own.

**R124, a solder point for CM GPIO22.** R124 is an 0402 footprint just above the module socket, beside R104 and the AXP228 (U101).
- **What it's for:** it's meant to connect the power-button line (`PWRON`) to `IGPIO0`, which the CM4 adapter routes to CM GPIO22. With R124 fitted as a 0 Ω part, the CM could read the power button.
- **It isn't fitted,** so GPIO22 connects only to one of its pads.
- **Which pad to use:** with the power off, check each pad for continuity to the CM's GPIO22 (CM connector pin 46). Use the pad that connects. The other pad is `PWRON` and must stay unconnected.
- **It's plain 3.3 V CM GPIO** with no protection, so add a series resistor of about 330 Ω–1 kΩ for anything outside the case.

**Ruled out:**
- The AXP228's own `GPIO0`/`GPIO1` belong to the power chip, not the CM; one drives LED D102.
- The microSD slot uses the CM's dedicated SD interface, not GPIO.
- The mainboard's JTAG (`VC_TCK` etc.) and `IGPIO1` aren't connected to the CM on the adapter.

### The CM4 adapter's optional parts

The CM4 adapter ("RPI CM4 to CPI v3.14 Adapter", which also holds the CM5) has several empty footprints, all in one corner. **None of them is on a GPIO line:** every GPIO goes straight from the SO-DIMM edge to the module connectors. The back of the board has no parts.

| Parts | What they are | Fitted? |
|---|---|---|
| U1 (ETA1096), L1, C1–C3, R2–R7 | Optional power converter whose output is the module's +5 V input (`CM_VBAT`) | No. The module's +5 V comes straight from the mainboard on SO-DIMM pins 197–200. |
| SW1 (2-position switch) | Pulls `nRPIBOOT` (USB boot mode) and `EEPROM_nWP` (EEPROM write protect) to ground | No |
| Q1 (BSS138), R8, R9 | Level shifter for the HDMI hot-plug signal | Yes |
| R1 (0 Ω) | Links the mainboard's `RUN` line to the CM's `RUN_PG` pin | No |

- **SW1's `nRPIBOOT` pad is the only useful one.** Grounding it at power-on starts the CM in USB boot mode, for flashing the eMMC with `rpiboot`. Whether the CM's USB boot port is reachable inside the uConsole hasn't been checked.
- **R1 is empty,** so the mainboard's `RUN` line (driven by the AXP228's `PWROK`) doesn't reach the module. The mainboard can't reset or hold the CM through it; the CM starts when its +5 V input comes up.

### The power path

All of the uConsole's power goes through the AXP228 power chip (U101) on the mainboard. The uPico's `+5V` is the end of this chain:

```
USB-C socket (J501) ── USBVBUS ──► AXP228 ACIN/VBUS
                                       │
battery board ◄─ VBAT (J101/J102) ─► Q101 battery switch + AXP228 charger
                                       │
                                  IPS (system rail)
                                       ├─► AXP228 DCDC1 ── SYS_3V3 ── CM 3.3 V, SD card
                                       ├─► AXP228 DCDC3 ── SYS_1V8 ── CM 1.8 V, display 1.8 V
                                       ├─► AXP228 LDOs ─── audio, display 3.3 V, WiFi module, 3V3
                                       └─► U102 (SY7215) boost ── SYS_5V ─┬─ CM +5 V input (CM_VBAT)
                                                                          └─ expansion slot 5 V
                                                                             (uPico +5V: USB and AUX switches)
```

**The battery board link is just two wires.** J101 and J102 are identical 4-pin connectors wired in parallel:
- **Pins 1–2:** `VBAT`
- **Pins 3–4:** ground

There's no data line, enable or thermistor. The AXP228's battery temperature input (`TS`) is tied to a fixed 10 kΩ resistor (R103) on the mainboard. Current flows both ways on `VBAT`:
- The AXP228 charges the cells from USB-C.
- The cells feed the system when there's no USB power, or when the load is more than USB can supply.

The charger, charge LED (D101) and battery switch are on the mainboard. The battery board appears to hold only the cells, but ClockworkPi doesn't publish its schematic.

**Running without the battery board** is possible in principle, but it's untested. The AXP228 can run the system rail (`IPS`) straight from USB-C with no battery. Two things could still stop it working well:
- **Load peaks.** The CM5, display, WiFi and anything on the uPico's 5 V all draw through the AXP228's USB input limit, then the boost converter. A battery normally covers peaks above that limit. Without one, `SYS_5V` can sag and the CM5 can brown out. The input limit is a register setting, not shown in the schematic.
- **Power-up.** The AXP228's configuration decides whether it starts and stays on with no battery, and that's not in the schematic either.

Use a good USB-C supply, check `vcgencmd get_throttled` for undervoltage, and expect resets under heavy load.

**Expansion slot power budget.** The slot's 5 V pins and the CM5 share `SYS_5V`, which comes from the boost converter. On battery, a high load on the uPico's AUX or USB outputs adds to the CM5's own draw through that one converter.

### Sources and how far this is confirmed

- **uPico side:** `pcb/upico.kicad_pcb` and `pcb/upico.kicad_sch` in this repository.
- **Mainboard and adapter:** ClockworkPi's published schematics in [clockworkpi/uConsole](https://github.com/clockworkpi/uConsole): `clockwork_Mainboard_V3.14_Schematic.pdf` and `clockwork_Adapter_CM4_Schematic.pdf`. ClockworkPi publishes PDF schematics and Gerber files, but no editable CAD projects.
- **Mainboard layout:** the same repository's `PCB/CPI_3.14_Mainboard_V5_Gerber.7z` has the copper and silkscreen layers and a placement file (`smt_loc.txt`, positions in mils). J3, R124 and U201 are on the module side of the board.
- **Checked on a real v3.14 V5 mainboard (photos):** J3's socket and the AP6256 (U201) are fitted, R104 is fitted and R124 is not.
- **Checked on a real CM4 adapter (photos):** U1, L1, SW1 and their passives aren't fitted; Q1, R8 and R9 are. R1 isn't fitted.
- **Checked on a uConsole CM5:** RUN, BOOT and all three enables work through the `cm5` build. With no fault, BCM 20 and 25 read high even with the CM5's internal pull-downs on, which shows the uPico's pull-ups reach them. BCM 7 also reads high, but its internal pull-up is on, so that reading doesn't prove the connection.
- **Not confirmed:**
  - ClockworkPi publishes no separate CM5 adapter schematic. The CM5 keeps the CM4's GPIO pins in the same places, and the CM5 tests above match the CM4 adapter's routing.
  - Raspberry Pi changed some camera and display pins on the CM5. Whether the CAM1 lanes reach a working CM5 camera port hasn't been checked.
  - Whether Linux on the CM5 has claimed GPIO3–5 or 22 (`pinctrl get 0-27`), and the voltage on the AXP228 I2C bus.
  - The power path is from the mainboard schematic only. Running without the battery board hasn't been tried, and the battery board has no published schematic.

---

## Expansion header pinout

From `upico pinout -f`. Pins 1–2 are the 5 V AUX switch, `VDD` is the 3.3 V VDD switch, and `IOn` is RP2040 GPIO*n*.

| Function | Pin | Pin | Function |
|---|---|---|---|
| **AUX (5 V)** | 1 | 2 | **AUX (5 V)** |
| **VDD (3.3 V)** | 3 | 4 | **VDD (3.3 V)** |
| **GND** | 5 | 6 | **GND** |
| **IO3**: SPI0 TX, I2C1 SCL | 7 | 8 | **IO7**: SPI0 TX, I2C1 SCL |
| **IO2**: SPI0 SCK, I2C1 SDA | 9 | 10 | **IO6**: SPI0 SCK, I2C1 SDA |
| **IO1**: SPI0 CSn, I2C0 SCL, UART0 RX | 11 | 12 | **IO5**: SPI0 CSn, I2C0 SCL, UART1 RX |
| **IO0**: SPI0 RX, I2C0 SDA, UART0 TX | 13 | 14 | **IO4**: SPI0 RX, I2C0 SDA, UART1 TX |
| **IO27**: ADC1, I2C1 SCL | 15 | 16 | **IO29**: ADC3 / ADC_VREF |
| **IO26**: ADC0, I2C1 SDA | 17 | 18 | **IO28**: ADC2 |
| **IO18**: SPI0 SCK, I2C1 SDA | 19 | 20 | **IO19**: SPI0 TX, I2C1 SCL |
| **VDD (3.3 V)** | 21 | 22 | **VDD (3.3 V)** |
| **GND** | 23 | 24 | **GND** |
| **IO11**: SPI1 TX, I2C1 SCL | 25 | 26 | **IO15**: SPI1 TX, I2C1 SCL |
| **IO10**: SPI1 SCK, I2C1 SDA | 27 | 28 | **IO14**: SPI1 SCK, I2C1 SDA |
| **IO9**: SPI1 CSn, I2C0 SCL, UART1 RX | 29 | 30 | **IO13**: SPI1 CSn, I2C0 SCL, UART0 RX |
| **IO8**: SPI1 RX, I2C0 SDA, UART1 TX | 31 | 32 | **IO12**: SPI1 RX, I2C0 SDA, UART0 TX |

With the extender firmware, IO0–IO15 are digital pins (`gpio get/set`) and IO26–IO29 are analog pins (`gpio get 26..29`). IO18 and IO19 aren't exposed by the extender firmware, but your own firmware can use them.

---

## Installation files

| File | Purpose |
|---|---|
| `install.sh` | Copies `upico` to `/usr/local/bin` and `upico.service` to `/etc/systemd/system`, then runs `systemctl enable` and `systemctl start`. It also writes the udev rule and reloads udev. It doesn't restart an already-running service. |
| `upico.service` | systemd unit: `Type=simple`, `ExecStart=/usr/local/bin/upico service` |
| udev rule (`/etc/udev/rules.d/50-upico-permissions.rules`) | Makes the extender (`1209:bc07`) accessible to group `plugdev` (`MODE="0660"`), so `gpio` commands work without root |

Runtime dependencies:
- `udisksctl`, only for `-m`.
- A `gpio` utility on `PATH`, only for the shell-out builds.
- `cm5` and `cm4-gpiod` need nothing extra. Their release binaries are statically linked (musl).

---

## Building, CI and releases

**Local build**

```sh
cargo build --release                                            # default: cm4
cargo build --release --no-default-features --features cm5       # or cm4-gpiod, cm4-bookworm, r01, a06
```

The toolchain is `stable` (`rust-toolchain`). Release builds strip their symbols.

**CI** (`.github/workflows/build.yml`) runs on every push and pull request:

| Job | What it does |
|---|---|
| Lints | `cargo fmt --check`, plus `cargo clippy -D warnings` for the default, `cm5` and `cm4-gpiod` builds |
| Build (matrix) | `cross build` for each core, then packages `upico_<ref>.<core>.tar.gz` (readme, licences, `install.sh`, `upico.service`, `upico`) and uploads it as an artifact for 7 days |
| Release | Only for tag pushes: collects all the packages and attaches them to a GitHub Release |

| Core | Target |
|---|---|
| `r01` | `riscv64gc-unknown-linux-gnu` |
| `cm4`, `cm4-bookworm`, `a06` | `armv7-unknown-linux-musleabihf` |
| `cm4-gpiod`, `cm5` | `aarch64-unknown-linux-musl` |

The `cross` Docker images are pinned in `Cargo.toml` under `[package.metadata.cross.target.*]`.

---

## Repository layout

| Path | Contents |
|---|---|
| `src/main.rs` | CLI definition (clap), command dispatch and mounting |
| `src/flash.rs` | UF2 validation, chunked copy with progress, and reboot confirmation for `install` and `gpio install` |
| `src/service.rs` | Background service, socket protocol, request and response types |
| `src/gpio.rs` | Reset and power logic, plus the `cdev` and WiringPi GPIO backends |
| `src/config.rs` | Per-platform pin tables |
| `src/extender.rs` | USB client for the extender firmware |
| `src/resources/` | `extender.uf2` and the `pinout.ansi` / `pinout_full.ansi` diagrams |
| `extender/` | RP2040 GPIO extender firmware |
| `dts/r-01/uc_board.dts` | Device tree for the R-01 (Allwinner D1) core, kept for reference |
| `pcb/` | KiCad project, footprints and symbols (`jb-lib` is a git submodule) |
| `docs/` | Schematic PDF, interactive BOM, photos, the `upico.d2` design diagram and the `cover.scad`/`cover.stl` 3D-printable cover |
| `install.sh`, `upico.service` | Installation files |

---

## Behaviour notes and quirks

These come from reading the code. They're worth knowing when you're debugging.

- **Exit status.** Errors go to stderr. Runtime errors such as `Invalid LED mode` or `Pico extender not found` exit with status 1. Usage errors caught by the argument parser, such as an unknown subcommand or `power on foo`, exit with 2.
- **Service-side failures are silent.** If the service hits a GPIO error while handling `reset`, `boot` or `power on/off/cycle`, it replies `ServiceError`. The CLI ignores that reply and prints nothing.
- **Reset power-cycles the 3.3 V header pins.** `reset`, `boot`, `install` and `gpio install` turn VDD off for 200 ms. Anything powered from the header's VDD pins resets too.
- **The service turns everything on at start.** When `upico service` starts, it switches VDD, USB and AUX on, whatever state they were in before.
- **Don't run `install` with `sudo`.** The default `-p` path is built from `$USER`, so under `sudo` it becomes `/media/root/RPI-RP2`. Run it as your normal user, which only needs socket access, or pass `-p` explicitly.
- **A leftover socket blocks a manually started service.** If the systemd service (root) created `/tmp/upico.sock` and is then stopped, starting `upico service` as a normal user fails with `Service error: Permission denied`. Remove the socket with `sudo rm /tmp/upico.sock`.
- **Any local user can control power.** The socket is mode `0766`.
- **`gpio get` with a non-numeric `PIN` reads pin 0.** The argument parse falls back to 0.
- **Extender pin directions reset on reboot.** The direction mask lives only in the firmware's RAM.
- **`power status` shows `[OCP]` only on builds that read the flags.** On a CM4 with uPico PCB rev 0x02, overcurrent reporting isn't supported, so builds that read the flags there may show false `[OCP]` warnings.
