//! OS-specific collectors for data that `sysinfo` does not provide
//! (disk I/O activity and GPU usage).
//!
//! Each platform exposes a `Backend` type with:
//! - `fn new() -> Self`
//! - `fn sample_disks(&mut self, volumes: &[Volume]) -> Vec<DiskSample>`
//! - `fn sample_gpus(&mut self) -> Vec<GpuSample>`

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use self::windows::Backend;

#[cfg(not(windows))]
mod generic;
#[cfg(not(windows))]
pub use self::generic::Backend;
