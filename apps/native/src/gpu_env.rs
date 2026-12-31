use std::ffi::OsStr;
use std::path::{Path, PathBuf};

const ALWAYS_SKIPPED: [&str; 3] = ["*lvp*", "*dzn*", "*swiftshader*"];
const MESA_VULKAN: [(&str, &[&str]); 3] = [
    ("*radeon*", &["amdgpu", "radeon"]),
    ("*nouveau*", &["nouveau"]),
    ("*intel*", &["i915", "xe"]),
];
const NVIDIA_KERNEL_DRIVER: &str = "nvidia";

pub fn trim_unused_drivers() {
    let drivers = bound_gpu_drivers();
    if std::env::var_os("VK_LOADER_DRIVERS_DISABLE").is_none() {
        let skip = vulkan_drivers_to_skip(&drivers);
        unsafe {
            std::env::set_var("VK_LOADER_DRIVERS_DISABLE", skip);
        }
    }
    if std::env::var_os("__EGL_VENDOR_LIBRARY_FILENAMES").is_none()
        && let Some(vendor) = nvidia_egl_vendor(&drivers, &egl_vendor_dirs())
    {
        unsafe {
            std::env::set_var("__EGL_VENDOR_LIBRARY_FILENAMES", vendor);
        }
    }
}

fn bound_gpu_drivers() -> Vec<String> {
    std::fs::read_dir("/sys/class/drm")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|card| std::fs::read_link(card.path().join("device/driver")).ok())
        .filter_map(|link| Some(link.file_name()?.to_string_lossy().into_owned()))
        .collect()
}

fn vulkan_drivers_to_skip(drivers: &[String]) -> String {
    let mut skip = ALWAYS_SKIPPED.to_vec();
    if !drivers.is_empty() {
        for (icd, kernel) in MESA_VULKAN {
            if !drivers
                .iter()
                .any(|driver| kernel.contains(&driver.as_str()))
            {
                skip.push(icd);
            }
        }
    }
    skip.join(",")
}

fn egl_vendor_dirs() -> Vec<PathBuf> {
    if let Some(dirs) = std::env::var_os("__EGL_VENDOR_LIBRARY_DIRS") {
        return std::env::split_paths(&dirs).collect();
    }
    vec![
        PathBuf::from("/etc/glvnd/egl_vendor.d"),
        PathBuf::from("/usr/share/glvnd/egl_vendor.d"),
        PathBuf::from(format!(
            "/usr/lib/{}-linux-gnu/GL/glvnd/egl_vendor.d",
            std::env::consts::ARCH
        )),
    ]
}

fn nvidia_egl_vendor(drivers: &[String], dirs: &[PathBuf]) -> Option<PathBuf> {
    if !drivers.iter().any(|driver| driver == NVIDIA_KERNEL_DRIVER) {
        return None;
    }
    dirs.iter()
        .flat_map(|dir| std::fs::read_dir(dir).into_iter().flatten().flatten())
        .map(|entry| entry.path())
        .find(|path| is_nvidia_vendor_file(path))
}

fn is_nvidia_vendor_file(path: &Path) -> bool {
    path.extension() == Some(OsStr::new("json"))
        && path
            .file_name()
            .is_some_and(|name| name.to_string_lossy().contains(NVIDIA_KERNEL_DRIVER))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drivers(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| name.to_string()).collect()
    }

    #[test]
    fn skips_mesa_vulkan_drivers_whose_kernel_driver_is_not_bound() {
        let nvidia = vulkan_drivers_to_skip(&drivers(&["nvidia"]));
        assert!(
            ["*lvp*", "*radeon*", "*nouveau*", "*intel*"]
                .iter()
                .all(|icd| nvidia.contains(icd))
        );
        let hybrid = vulkan_drivers_to_skip(&drivers(&["i915", "nvidia"]));
        assert!(!hybrid.contains("*intel*") && hybrid.contains("*nouveau*"));
        let amd = vulkan_drivers_to_skip(&drivers(&["amdgpu"]));
        assert!(!amd.contains("*radeon*") && amd.contains("*intel*"));
    }

    #[test]
    fn keeps_every_hardware_driver_when_sysfs_is_unreadable() {
        assert_eq!(vulkan_drivers_to_skip(&[]), ALWAYS_SKIPPED.join(","));
    }

    #[test]
    fn limits_egl_to_the_nvidia_vendor_only_on_the_nvidia_driver() {
        let dir = std::env::temp_dir().join(format!("soundscape-egl-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("50_mesa.json"), "{}").unwrap();
        std::fs::write(dir.join("10_nvidia.json"), "{}").unwrap();
        let dirs = [dir.clone()];
        assert_eq!(
            nvidia_egl_vendor(&drivers(&["nvidia"]), &dirs),
            Some(dir.join("10_nvidia.json"))
        );
        assert_eq!(nvidia_egl_vendor(&drivers(&["nouveau"]), &dirs), None);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
