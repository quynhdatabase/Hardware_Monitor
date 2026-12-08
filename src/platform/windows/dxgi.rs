//! Enumerates GPU adapters through DXGI to get their names, memory sizes
//! and LUIDs (the LUID links an adapter to its PDH counter instances).

use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};

#[derive(Clone, Debug)]
pub struct Adapter {
    /// LUID formatted like PDH instance names: `0x00000000_0x0000d1b5` (lowercase).
    pub luid: String,
    pub name: String,
    pub dedicated_memory: u64,
    pub shared_memory: u64,
}

const DXGI_ADAPTER_FLAG_SOFTWARE: u32 = 2;

pub fn format_luid(high: i32, low: u32) -> String {
    format!("0x{:08x}_0x{:08x}", high as u32, low)
}

pub fn adapters() -> Vec<Adapter> {
    let mut out = Vec::new();
    // SAFETY: standard DXGI enumeration; COM objects are released on drop.
    unsafe {
        let factory: IDXGIFactory1 = match CreateDXGIFactory1() {
            Ok(f) => f,
            Err(_) => return out,
        };
        let mut i = 0;
        while let Ok(adapter) = factory.EnumAdapters1(i) {
            i += 1;
            let Ok(desc) = adapter.GetDesc1() else { continue };
            if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE != 0 {
                continue; // "Microsoft Basic Render Driver"
            }
            let len = desc
                .Description
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(desc.Description.len());
            let luid = format_luid(desc.AdapterLuid.HighPart, desc.AdapterLuid.LowPart);
            // The same physical GPU may be listed once per output; dedupe by LUID.
            if out.iter().any(|a: &Adapter| a.luid == luid) {
                continue;
            }
            out.push(Adapter {
                luid,
                name: String::from_utf16_lossy(&desc.Description[..len]).trim().to_string(),
                dedicated_memory: desc.DedicatedVideoMemory as u64,
                shared_memory: desc.SharedSystemMemory as u64,
            });
        }
    }
    out
}
