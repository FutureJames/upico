use clap::{builder::PossibleValue, *};
use clap_complete::{generate, Shell};
use config::*;
use extender::*;
use gpio::*;
use service::*;
use std::path::Path;
use std::time::Duration;
use std::*;

mod config;
mod extender;
mod flash;
mod gpio;
mod service;

#[derive(Debug)]
pub enum AppError {
    InvalidLine,
    InvalidGpioLine,
    InvalidAdcChannel,
    InvalidLedMode,
    MountFailed(String),
    MountNotAuthorized(String),
    DriveNotFound(String),
    InvalidFirmware(String),
    FlashTimeout,
    IoError(io::Error),
    ServiceError(io::Error),
    GpioError(io::Error),
    DecodeError(string::FromUtf8Error),
    ParseIntError(num::ParseIntError),
    ProtocolError(rmp_serde::decode::Error),
    UsbError(rusb::Error),
}

pub type AppResult = Result<(), AppError>;

fn main() {
    if let Err(err) = run() {
        flash::clear_status();
        match err {
            AppError::InvalidLine => eprintln!("Invalid power line name"),
            AppError::InvalidAdcChannel => eprintln!("Invalid ADC channel"),
            AppError::InvalidLedMode => eprintln!("Invalid LED mode"),
            AppError::InvalidGpioLine => eprintln!("Invalid GPIO number"),
            AppError::MountFailed(reason) => eprintln!("Failed to mount Pico drive: {reason}"),
            AppError::MountNotAuthorized(disk) => eprintln!(
                "Not allowed to mount {disk}.\n\
                 udisksctl only mounts without a password for the user at the uConsole's own screen, not over SSH.\n\
                 Run the command on the uConsole itself, allow mounting from SSH (see the upico docs),\n\
                 or mount the drive yourself and pass its mount point with -p <PICO_PATH>."
            ),
            AppError::DriveNotFound(path) => eprintln!(
                "Pico bootloader drive not found at {path}.\nIf it isn't mounted automatically, use -m (and -d <PICO_DEV>) or -p <PICO_PATH>."
            ),
            AppError::InvalidFirmware(reason) => {
                eprintln!("Not a valid UF2 firmware file: {reason}")
            }
            AppError::FlashTimeout => eprintln!(
                "Firmware was copied, but the Pico did not restart.\nCheck that the UF2 file is built for the RP2040."
            ),
            AppError::GpioError(err) => eprintln!("GPIO error: {}", err),
            AppError::IoError(err) => eprintln!("IO error: {}", err),
            AppError::ServiceError(err) => eprintln!("Service error: {}", err),
            AppError::DecodeError(err) => eprintln!("Decode error: {}", err),
            AppError::ProtocolError(err) => eprintln!("Protocol error: {}", err),
            AppError::UsbError(rusb::Error::NoDevice) => eprintln!("Pico extender not found.\nCommand for flashing extender firmware: \"upico gpio install\"."),
            AppError::UsbError(err) => eprintln!("USB error: {}", err),
            AppError::ParseIntError(err) => eprintln!("Parse error: {}", err),
        };
        process::exit(1);
    }
}

fn cli() -> Command {
    let mount_arg = arg!(mount: -m "Mount Pico disk");
    let dev_arg = arg!(-d <PICO_DEV> "Path to Pico disk device").default_value("/dev/sda1");
    let line_arg = arg!(<LINE> "Power line").required(true);
    let line_arg = if platform::AUX_SWITCH {
        line_arg.value_parser([
            PossibleValue::new("aux"),
            PossibleValue::new("vdd"),
            PossibleValue::new("usb"),
        ])
    } else {
        line_arg.value_parser([PossibleValue::new("vdd"), PossibleValue::new("usb")])
    };

    let mount_path: &'static str = {
        let username = env::var("USER").unwrap_or("pi".into());
        Box::leak(format!("/media/{username}/RPI-RP2").into_boxed_str())
    };

    Command::new("upico")
        .about("uPico control app")
        .version(env!("CARGO_PKG_VERSION"))
        .author(env!("CARGO_PKG_AUTHORS"))
        .subcommand_required(true)
        .arg_required_else_help(true)
        .subcommand(Command::new("service").about("Start service").hide(true))
        .subcommand(Command::new("reset").about("Reset Pico"))
        .subcommand(
            Command::new("boot")
                .arg(mount_arg.clone())
                .arg(dev_arg.clone())
                .about("Reset Pico and enter USB bootloader"),
        )
        .subcommand(
            Command::new("generate")
                .arg(
                    Arg::new("generator")
                        .required(true)
                        .value_parser(value_parser!(Shell)),
                )
                .about("Generate shell completions"),
        )
        .subcommand(
            Command::new("gpio")
                .about("GPIO utils")
                .subcommand_required(true)
                .arg_required_else_help(true)
                .subcommand(
                    Command::new("get")
                        .arg(arg!([PIN] "GPIO pin number (0-15)."))
                        .about("Print GPIO status"),
                )
                .subcommand(
                    Command::new("set")
                        .arg(
                            arg!(<CONFIG> "Comma separated GPIO config (0=1,3=0,7=i,..).")
                                .value_delimiter(',')
                                .required(true),
                        )
                        .about("Set GPIO config"),
                )
                .subcommand(
                    Command::new("led")
                        .arg(arg!(<STATUS> "LED status (on, off).").required(true))
                        .about("Set LED status"),
                )
                .subcommand(
                    Command::new("install")
                        .arg(
                            arg!(-p <PICO_PATH> "Path to mounted Pico disk")
                                .default_value(mount_path),
                        )
                        .arg(mount_arg.clone())
                        .arg(dev_arg.clone())
                        .about("Install GPIO extender firmware to Pico"),
                ),
        )
        .subcommand(
            Command::new("install")
                .about("Install firmware to Pico")
                .arg_required_else_help(true)
                .arg(arg!(<FIRMWARE> "Path to UF2 firmware file").required(true))
                .arg(arg!(-p <PICO_PATH> "Path to mounted Pico disk").default_value(mount_path))
                .arg(mount_arg)
                .arg(dev_arg),
        )
        .subcommand(
            Command::new("power")
                .about("Power management")
                .subcommand_required(true)
                .arg_required_else_help(true)
                .subcommand(Command::new("on").about("Power on").arg(line_arg.clone()))
                .subcommand(Command::new("off").about("Power off").arg(line_arg.clone()))
                .subcommand(Command::new("cycle").about("Power cycle").arg(line_arg))
                .subcommand(
                    Command::new("status")
                        .about("Print power status")
                        .hide(!platform::OCP_REPORTING),
                ),
        )
        .subcommand(
            Command::new("pinout")
                .arg(arg!(full: -f "Print pin functions"))
                .about("Print pinout diagram"),
        )
}

fn print_power_state(line: &str, state: PowerState) {
    println!(
        "{line}:  {} {}",
        if state.on { "ON " } else { "OFF" },
        if platform::OCP_REPORTING && state.ocp {
            "[OCP]"
        } else {
            ""
        }
    );
}

fn parse_power_line(args: &ArgMatches) -> Result<PowerLine, AppError> {
    args.get_one::<String>("LINE")
        .unwrap()
        .try_into()
        .map_err(|_| AppError::InvalidLine)
}

fn sleep(millis: u64) {
    thread::sleep(Duration::from_millis(millis));
}

fn wait_for_path(path: &Path) {
    for _ in 0..100 {
        if path.exists() {
            sleep(200);
            break;
        }
        sleep(100);
    }
}

fn mount_pico(disk: &str) -> Result<String, AppError> {
    wait_for_path(Path::new(disk));
    let mut last_error = String::from("udisksctl gave no reason");
    for _ in 0..50 {
        let output = process::Command::new("udisksctl")
            .args(["mount", "-b", disk])
            .output()
            .map_err(|err| match err.kind() {
                io::ErrorKind::NotFound => {
                    AppError::MountFailed("udisksctl not found (install udisks2)".into())
                }
                _ => AppError::IoError(err),
            })?;
        if output.status.success() {
            // "Mounted /dev/sda1 at /media/user/RPI-RP2"
            let res = String::from_utf8(output.stdout).map_err(AppError::DecodeError)?;
            return res
                .split(" at ")
                .last()
                .map(|s| s.trim().trim_end_matches('.').to_owned())
                .ok_or_else(|| AppError::MountFailed(res.trim().to_owned()));
        }
        let stderr = String::from_utf8_lossy(&output.stderr);
        if stderr.contains("NotAuthorized") {
            return Err(AppError::MountNotAuthorized(disk.to_owned()));
        }
        // "... AlreadyMounted: Device /dev/sda1 is already mounted at `/media/user/RPI-RP2'."
        if stderr.contains("AlreadyMounted") {
            if let Some(path) = stderr.split('`').nth(1).and_then(|s| s.split('\'').next()) {
                return Ok(path.to_owned());
            }
        }
        if let Some(line) = stderr.lines().rev().find(|l| !l.trim().is_empty()) {
            last_error = line.trim().to_owned();
        }
        sleep(100);
    }
    Err(AppError::MountFailed(last_error))
}

/// Checks the UF2 image, resets the Pico into its bootloader, then copies
/// the image to the bootloader drive with progress.
fn install_firmware(args: &ArgMatches, firmware: &[u8]) -> AppResult {
    let started = flash::Instant::now();
    flash::check_uf2(firmware)?;
    flash::status("Resetting the Pico into its bootloader...");
    Service::send(Request::EnterBootloader)?;
    let drive = if args.get_flag("mount") {
        let disk = args.get_one::<String>("PICO_DEV").unwrap();
        flash::status(&format!("Mounting {disk}..."));
        mount_pico(disk)?
    } else {
        args.get_one::<String>("PICO_PATH").unwrap().to_string()
    };
    flash::status(&format!("Waiting for the RPI-RP2 drive at {drive}..."));
    let drive = Path::new(&drive);
    flash::wait_for_drive(drive)?;
    flash::flash_uf2(drive, firmware, started)
}

fn run() -> AppResult {
    match cli().get_matches().subcommand() {
        Some(("service", _)) => Service::start()?,
        Some(("generate", args)) => {
            if let Some(generator) = args.get_one::<Shell>("generator") {
                generate(*generator, &mut cli(), "upico", &mut io::stdout());
            }
        }
        Some(("pinout", args)) => {
            if args.get_flag("full") {
                println!("{}", include_str!("resources/pinout_full.ansi"));
            } else {
                println!("{}", include_str!("resources/pinout.ansi"));
            }
        }
        Some(("reset", _)) => {
            Service::send(Request::Reset)?;
        }
        Some(("boot", args)) => {
            Service::send(Request::EnterBootloader)?;
            if args.get_flag("mount") {
                let disk = args.get_one::<String>("PICO_DEV").unwrap();
                mount_pico(disk)?;
            }
        }
        Some(("install", args)) => {
            let firmware = args.get_one::<String>("FIRMWARE").unwrap();
            let firmware = fs::read(firmware).map_err(AppError::IoError)?;
            install_firmware(args, &firmware)?;
        }
        Some(("power", args)) => match args.subcommand() {
            Some(("on", args)) => {
                let line = parse_power_line(args)?;
                Service::send(Request::PowerOn(line))?;
            }
            Some(("off", args)) => {
                let line = parse_power_line(args)?;
                Service::send(Request::PowerOff(line))?;
            }
            Some(("cycle", args)) => {
                let line = parse_power_line(args)?;
                Service::send(Request::PowerCycle(line))?;
            }
            Some(("status", _)) => {
                if let Response::PowerReport(report) = Service::send(Request::PowerStatus)? {
                    if platform::AUX_SWITCH {
                        print_power_state("AUX", report.aux);
                    }
                    print_power_state("VDD", report.vdd);
                    print_power_state("USB", report.usb);
                }
            }
            _ => {}
        },
        Some(("gpio", args)) => match args.subcommand() {
            Some(("set", args)) => {
                let mut gpio_state = Extender::read_digital().map_err(AppError::UsbError)?;
                if let Some(configs) = args.get_many::<String>("CONFIG") {
                    for pin_config in configs {
                        if let Some((pin, mode)) = pin_config.split_once('=') {
                            let pin: u8 = pin.parse().map_err(AppError::ParseIntError)?;
                            if pin >= 16 {
                                return Err(AppError::InvalidGpioLine);
                            }
                            match mode {
                                "i" => gpio_state.set_mode(pin, false),
                                "0" => {
                                    gpio_state.set_mode(pin, true);
                                    gpio_state.set_level(pin, false);
                                }
                                "1" => {
                                    gpio_state.set_mode(pin, true);
                                    gpio_state.set_level(pin, true);
                                }
                                _ => {}
                            }
                        }
                    }
                }
                Extender::write_digital(gpio_state).map_err(AppError::UsbError)?;
            }
            Some(("get", args)) => {
                if let Some(pin) = args
                    .get_one::<String>("PIN")
                    .map(|s| s.parse::<u8>().unwrap_or_default())
                {
                    match pin {
                        0..=15 => {
                            let gpio_state =
                                Extender::read_digital().map_err(AppError::UsbError)?;
                            let level = if gpio_state.get_level(pin) { "1" } else { "0" };
                            println!("{}", level);
                        }
                        26..=29 => {
                            let values = Extender::read_analog().map_err(AppError::UsbError)?;
                            println!("{}", values[pin as usize - 26]);
                        }
                        _ => return Err(AppError::InvalidGpioLine),
                    }
                } else {
                    let gpio_state = Extender::read_digital().map_err(AppError::UsbError)?;
                    for pin in 0..16 {
                        let level = if gpio_state.get_level(pin) { "1" } else { "0" };
                        let mode = if gpio_state.get_mode(pin) {
                            "Output"
                        } else {
                            "Input"
                        };
                        println!("GPIO{}\t{}\t{}", pin, mode, level);
                    }
                    let values = Extender::read_analog().map_err(AppError::UsbError)?;
                    for (idx, val) in values.iter().enumerate() {
                        println!("GPIO{}\tAnalog\t{}", idx + 26, val);
                    }
                }
            }
            Some(("led", args)) => match args.get_one::<String>("STATUS") {
                Some(status) => match status.as_str() {
                    "on" => Extender::set_led(true).map_err(AppError::UsbError)?,
                    "off" => Extender::set_led(false).map_err(AppError::UsbError)?,
                    _ => return Err(AppError::InvalidLedMode),
                },
                _ => return Err(AppError::InvalidLedMode),
            },

            Some(("install", args)) => {
                install_firmware(args, include_bytes!("resources/extender.uf2"))?;
            }
            _ => {}
        },
        _ => {}
    }

    Ok(())
}
