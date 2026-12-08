# Hardware Monitor

Ứng dụng Rust (egui) theo dõi hiệu năng phần cứng theo thời gian thực, cập nhật 1 giây/lần, lưu 60 giây lịch sử.

| Thành phần | Dữ liệu | Nguồn (Windows) |
|---|---|---|
| CPU | % tổng, % từng nhân, xung nhịp, số tiến trình, uptime | `sysinfo` |
| Memory | đã dùng / còn trống / tổng, swap | `sysinfo` |
| Disk | % active time, tốc độ đọc/ghi, thời gian phản hồi, phân vùng | PDH `\PhysicalDisk(*)` |
| Network | gửi/nhận (bps), tổng, MAC, IP | `sysinfo` |
| GPU | % tổng + từng engine (3D, Copy, Video…), VRAM dedicated/shared | PDH `\GPU Engine(*)`, DXGI |

Nút **Save chart** (hoặc `Ctrl+S`) lưu vùng biểu đồ đang hiển thị thành
`hw_cap_YYYYMMDD_HHMMSS.png` (PNG nén nhanh) vào `Pictures\Hardware Monitor`.

## Chạy

```powershell
cargo run --release
```

`cargo run --example probe` in dữ liệu ra console (không có GUI) để debug collector.

## Cấu trúc

- `src/metrics.rs` – mô hình dữ liệu + `Collector` (phần dùng chung mọi OS)
- `src/platform/windows/` – PDH (disk, GPU) và DXGI (tên GPU)
- `src/platform/generic.rs` – backend tạm cho Linux (chưa có disk I/O, GPU)
- `src/sampler.rs` – thread lấy mẫu 1 s/lần
- `src/app.rs`, `src/widgets.rs` – giao diện, biểu đồ

## Hỗ trợ Linux (kế hoạch)

Thêm `src/platform/linux.rs` cùng interface `Backend`: disk I/O từ `/proc/diskstats`,
GPU từ NVML (NVIDIA) hoặc `/sys/class/drm` (AMD/Intel).
