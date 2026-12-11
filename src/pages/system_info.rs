// SPDX-FileCopyrightText: 2026 Pascal Klose
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::{AppWindow, DiskInfo, SystemInfoState, units::byte_unit_converter::ByteUnitConverter};
use slint::{ComponentHandle, Model, ToSharedString, VecModel};
use std::rc::Rc;
use sysinfo::{Disks, System};

fn get_desktop_environment() -> String {
    std::env::var("XDG_CURRENT_DESKTOP")
        .or_else(|_| std::env::var("DESKTOP_SESSION"))
        .unwrap_or_else(|_| "Unknown".to_string())
}

/// Names of all graphics adapters, via `lspci` on Linux.
#[cfg(not(windows))]
fn get_gpu_name() -> String {
    let output = std::process::Command::new("lspci")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok());

    let Some(output) = output else {
        return "Unknown".to_string();
    };

    let names: Vec<String> = output
        .lines()
        .filter(|l| {
            l.contains("VGA") || l.contains("3D controller") || l.contains("Display controller")
        })
        // "00:02.0 VGA compatible controller: Intel ..." - everything after the second colon.
        .filter_map(|l| l.splitn(3, ':').nth(2))
        .map(|s| s.trim().to_string())
        .collect();

    if names.is_empty() {
        "Unknown".to_string()
    } else {
        names.join(", ")
    }
}

/// Names of all graphics adapters (integrated and dedicated), via PowerShell on Windows.
#[cfg(windows)]
fn get_gpu_name() -> String {
    use std::os::windows::process::CommandExt;

    // CREATE_NO_WINDOW: no console flashing up behind the GUI.
    let output = std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            "(Get-CimInstance Win32_VideoController).Name",
        ])
        .creation_flags(0x0800_0000)
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok());

    let names: Vec<&str> = output
        .as_deref()
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .collect();

    if names.is_empty() {
        "Unknown".to_string()
    } else {
        names.join(", ")
    }
}

/// Everything the page shows, gathered off the UI thread.
struct Snapshot {
    os_name: String,
    os_version: String,
    kernel_version: String,
    desktop_environment: String,
    cpu_name: String,
    gpu_name: String,
    ram_total: String,
    ram_used: String,
    disks: Vec<DiskInfo>,
}

/// `refresh_all()` and `lspci` (`powershell` on Windows) take a noticeable moment - before this
/// ran in the background, the window waited for them before it opened.
fn snapshot() -> Snapshot {
    let mut sys = System::new_all();
    sys.refresh_all();

    let cpu_name = sys
        .cpus()
        .first()
        .map(|c| c.brand().to_string())
        .unwrap_or_else(|| "Unknown".to_string());
    let cpu_cores = sys.cpus().len();

    let disks = Disks::new_with_refreshed_list();
    let disks = disks
        .iter()
        .map(|d| DiskInfo {
            mount: d.mount_point().to_string_lossy().to_shared_string(),
            device: d.name().to_string_lossy().to_shared_string(),
            total: ByteUnitConverter::new(d.total_space()).to_shared_string(),
            used: ByteUnitConverter::new(d.total_space() - d.available_space()).to_shared_string(),
            free: ByteUnitConverter::new(d.available_space()).to_shared_string(),
        })
        .collect();

    Snapshot {
        os_name: System::name().unwrap_or_else(|| "Unknown".to_string()),
        os_version: System::os_version().unwrap_or_else(|| "Unknown".to_string()),
        kernel_version: System::kernel_version().unwrap_or_else(|| "Unknown".to_string()),
        desktop_environment: get_desktop_environment(),
        cpu_name: format!("{} ({} cores)", cpu_name, cpu_cores),
        gpu_name: get_gpu_name(),
        ram_total: ByteUnitConverter::new(sys.total_memory()).to_string(),
        ram_used: ByteUnitConverter::new(sys.used_memory()).to_string(),
        disks,
    }
}

pub fn register(app: &AppWindow) {
    let handle = app.as_weak();
    crate::background::run(snapshot, move |info| {
        let Some(ui) = handle.upgrade() else {
            return;
        };
        let state = ui.global::<SystemInfoState>();
        state.set_os_name(info.os_name.to_shared_string());
        state.set_os_version(info.os_version.to_shared_string());
        state.set_kernel_version(info.kernel_version.to_shared_string());
        state.set_desktop_environment(info.desktop_environment.to_shared_string());
        state.set_cpu_name(info.cpu_name.to_shared_string());
        state.set_gpu_name(info.gpu_name.to_shared_string());
        state.set_ram_total(info.ram_total.to_shared_string());
        state.set_ram_used(info.ram_used.to_shared_string());
        state.set_disks(Rc::new(VecModel::from(info.disks)).into());
    });

    let ui_handle = app.as_weak();
    app.global::<SystemInfoState>().on_copy_all(move || {
        let ui = ui_handle.unwrap();
        let s = ui.global::<SystemInfoState>();

        let disk_count = s.get_disks().row_count();
        let disks_str: String = (0..disk_count)
            .map(|i| {
                let d = s.get_disks().row_data(i).unwrap();
                format!("  - {} ({}): {} total, {} used, {} free\n", d.mount, d.device, d.total, d.used, d.free)
            })
            .collect();

        let text = format!(
            "OS: {} {}\nKernel: {}\nDesktop: {}\nCPU: {}\nGPU: {}\nRAM: {} used / {} total\nDisks:\n{}",
            s.get_os_name(), s.get_os_version(),
            s.get_kernel_version(),
            s.get_desktop_environment(),
            s.get_cpu_name(),
            s.get_gpu_name(),
            s.get_ram_used(), s.get_ram_total(),
            disks_str,
        );

        let mut clipboard = arboard::Clipboard::new().unwrap();
        if let Err(e) = clipboard.set_text(text) {
            eprintln!("Clipboard error: {e}");
        }
    });
}
