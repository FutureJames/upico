//! Copying a UF2 image onto the RP2040 bootloader drive, with progress
//! and confirmation that the Pico rebooted into the new firmware.

use crate::*;
use std::io::{IsTerminal, Write};
use std::path::PathBuf;
use std::time::Duration;
pub use std::time::Instant;

const UF2_BLOCK_SIZE: usize = 512;
const UF2_MAGIC_START0: u32 = 0x0A32_4655;
const UF2_MAGIC_START1: u32 = 0x9E5D_5157;
const UF2_MAGIC_END: u32 = 0x0AB1_6F30;

/// Bytes written (and synced to the drive) between progress updates.
const CHUNK_SIZE: usize = 4 * 1024;
/// File the RP2040 bootloader drive always contains; used to tell whether
/// the drive is really mounted at a path.
const DRIVE_MARKER: &str = "INFO_UF2.TXT";
const DRIVE_TIMEOUT: Duration = Duration::from_secs(10);
const REBOOT_TIMEOUT: Duration = Duration::from_secs(10);
const POLL_INTERVAL: Duration = Duration::from_millis(100);

/// Checks that `data` is a well-formed UF2 file: a whole number of
/// 512-byte blocks, each with the UF2 start and end magic numbers.
pub fn check_uf2(data: &[u8]) -> AppResult {
    if data.is_empty() || !data.len().is_multiple_of(UF2_BLOCK_SIZE) {
        return Err(AppError::InvalidFirmware(format!(
            "size {} is not a multiple of {UF2_BLOCK_SIZE} bytes",
            data.len()
        )));
    }
    let (blocks, _) = data.as_chunks::<UF2_BLOCK_SIZE>();
    for (idx, block) in blocks.iter().enumerate() {
        let word =
            |offset: usize| u32::from_le_bytes(block[offset..offset + 4].try_into().unwrap());
        if word(0) != UF2_MAGIC_START0
            || word(4) != UF2_MAGIC_START1
            || word(UF2_BLOCK_SIZE - 4) != UF2_MAGIC_END
        {
            return Err(AppError::InvalidFirmware(format!(
                "block {idx} has no UF2 magic numbers"
            )));
        }
    }
    Ok(())
}

/// Waits for the bootloader drive to be mounted at `path`.
pub fn wait_for_drive(path: &Path) -> AppResult {
    let marker = path.join(DRIVE_MARKER);
    let started = Instant::now();
    while !marker.exists() {
        if started.elapsed() > DRIVE_TIMEOUT {
            return Err(AppError::DriveNotFound(path.display().to_string()));
        }
        thread::sleep(POLL_INTERVAL);
    }
    Ok(())
}

/// Clears the current line on stderr. ANSI "erase line" after a carriage
/// return, so the next status, the progress bar or a message replaces it.
const CLEAR_LINE: &str = "\r\x1b[2K";

fn on_terminal() -> bool {
    io::stderr().is_terminal()
}

/// Shows a one-line status message on stderr, replacing the previous one.
/// Only on a terminal, so scripts and logs see just the final result.
pub fn status(message: &str) {
    if on_terminal() {
        eprint!("{CLEAR_LINE}{message}");
        io::stderr().flush().ok();
    }
}

/// Removes the current status message, before printing a result or error.
pub fn clear_status() {
    if on_terminal() {
        eprint!("{CLEAR_LINE}");
        io::stderr().flush().ok();
    }
}

/// Writes a UF2 image to the mounted bootloader drive, showing progress on
/// a terminal, then waits for the Pico to reboot into the new firmware.
/// `command_started` is when the install began, for the total time.
pub fn flash_uf2(drive: &Path, data: &[u8], command_started: Instant) -> AppResult {
    let target: PathBuf = drive.join("fw.uf2");
    let mut file = fs::File::create(&target).map_err(AppError::IoError)?;
    let mut progress = Progress::new(data.len());
    let started = Instant::now();

    let chunks: Vec<&[u8]> = data.chunks(CHUNK_SIZE).collect();
    for (idx, chunk) in chunks.iter().enumerate() {
        file.write_all(chunk).map_err(AppError::IoError)?;
        let synced = file.sync_data();
        // Once the last block reaches the Pico it reboots and the drive
        // disappears, so a failed sync of the final chunk is expected.
        // Success is confirmed below by watching for the reboot.
        if idx + 1 < chunks.len() {
            synced.map_err(AppError::IoError)?;
        }
        progress.advance(chunk.len());
    }
    drop(file);
    progress.finish();
    status("Waiting for the Pico to restart...");

    let marker = drive.join(DRIVE_MARKER);
    let rebooting = Instant::now();
    while marker.exists() {
        if rebooting.elapsed() > REBOOT_TIMEOUT {
            return Err(AppError::FlashTimeout);
        }
        thread::sleep(POLL_INTERVAL);
    }

    clear_status();
    println!(
        "Firmware installed: {} KiB in {:.1}s ({:.1}s including reset)",
        data.len().div_ceil(1024),
        started.elapsed().as_secs_f32(),
        command_started.elapsed().as_secs_f32()
    );
    Ok(())
}

/// Progress bar on stderr, drawn only when stderr is a terminal.
struct Progress {
    total: usize,
    done: usize,
    enabled: bool,
}

impl Progress {
    const WIDTH: usize = 30;

    fn new(total: usize) -> Self {
        let progress = Self {
            total,
            done: 0,
            enabled: on_terminal(),
        };
        progress.draw();
        progress
    }

    fn advance(&mut self, bytes: usize) {
        self.done = (self.done + bytes).min(self.total);
        self.draw();
    }

    fn finish(&self) {
        if self.enabled {
            eprintln!();
        }
    }

    fn draw(&self) {
        if !self.enabled {
            return;
        }
        let filled = self.done * Self::WIDTH / self.total.max(1);
        eprint!(
            "{CLEAR_LINE}Flashing [{}{}] {:3}%  {}/{} KiB",
            "#".repeat(filled),
            ".".repeat(Self::WIDTH - filled),
            self.done * 100 / self.total.max(1),
            self.done.div_ceil(1024),
            self.total.div_ceil(1024)
        );
        io::stderr().flush().ok();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block() -> Vec<u8> {
        let mut block = vec![0u8; UF2_BLOCK_SIZE];
        block[0..4].copy_from_slice(&UF2_MAGIC_START0.to_le_bytes());
        block[4..8].copy_from_slice(&UF2_MAGIC_START1.to_le_bytes());
        block[508..512].copy_from_slice(&UF2_MAGIC_END.to_le_bytes());
        block
    }

    #[test]
    fn accepts_valid_uf2() {
        assert!(check_uf2(&[block(), block()].concat()).is_ok());
    }

    #[test]
    fn accepts_bundled_extender_firmware() {
        assert!(check_uf2(include_bytes!("resources/extender.uf2")).is_ok());
    }

    #[test]
    fn rejects_empty_and_partial_files() {
        assert!(check_uf2(&[]).is_err());
        assert!(check_uf2(&block()[..300]).is_err());
    }

    #[test]
    fn rejects_bad_magic() {
        let mut data = [block(), block()].concat();
        data[UF2_BLOCK_SIZE] = 0;
        assert!(check_uf2(&data).is_err());
    }
}
