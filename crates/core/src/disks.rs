use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Deserializer};

const LSBLK_COLUMNS: &str = "NAME,PATH,TYPE,SIZE,FSTYPE,LABEL,MODEL,MOUNTPOINTS";

#[derive(Debug, thiserror::Error)]
pub enum DisksError {
    #[error("lsblk was not found; install util-linux")]
    NotInstalled,
    #[error("could not run lsblk: {0}")]
    NotRunnable(io::Error),
    #[error("lsblk failed (util-linux 2.37 or newer is required): {0}")]
    Failed(String),
    #[error("lsblk returned unexpected output: {0}")]
    UnexpectedOutput(#[from] serde_json::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Usage {
    pub total: u64,
    pub used: u64,
    pub available: u64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Device {
    pub name: String,
    pub path: PathBuf,
    #[serde(rename = "type")]
    pub kind: String,
    pub size: u64,
    pub fstype: Option<String>,
    pub label: Option<String>,
    pub model: Option<String>,
    #[serde(deserialize_with = "deserialize_mountpoints")]
    pub mountpoints: Vec<PathBuf>,
    #[serde(default)]
    pub children: Vec<Device>,
    #[serde(skip)]
    pub usage: Option<Usage>,
    #[serde(skip)]
    pub no_access: bool,
}

#[derive(Deserialize)]
struct LsblkOutput {
    blockdevices: Vec<Device>,
}

impl Device {
    pub fn mounted_used(&self) -> Option<u64> {
        let mut used_by_path = HashMap::new();
        self.collect_used(&mut used_by_path);
        if used_by_path.is_empty() {
            return None;
        }
        Some(used_by_path.values().sum())
    }

    fn collect_used<'a>(&'a self, used_by_path: &mut HashMap<&'a Path, u64>) {
        if let Some(usage) = self.usage {
            used_by_path.insert(&self.path, usage.used);
        }
        for child in &self.children {
            child.collect_used(used_by_path);
        }
    }

    fn is_physical_disk(&self) -> bool {
        let is_memory_backed = self.name.starts_with("ram") || self.name.starts_with("zram");
        self.kind == "disk" && !is_memory_backed
    }
}

pub fn list_disks() -> Result<Vec<Device>, DisksError> {
    let json = run_lsblk()?;
    let mut disks = parse_lsblk(&json)?;
    fill_usage(&mut disks, &filesystem_usage);
    Ok(disks)
}

pub fn used_percent(used: u64, available: u64) -> Option<u64> {
    let usable = used.checked_add(available)?;
    if usable == 0 {
        return None;
    }
    let scaled = used.checked_mul(100)?;
    Some(scaled.div_ceil(usable))
}

fn run_lsblk() -> Result<String, DisksError> {
    let output = Command::new("lsblk")
        .args(["--json", "--bytes", "-o", LSBLK_COLUMNS])
        .env("LC_ALL", "C")
        .output()
        .map_err(spawn_error)?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(DisksError::Failed(stderr.trim().to_owned()));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn spawn_error(error: io::Error) -> DisksError {
    match error.kind() {
        io::ErrorKind::NotFound => DisksError::NotInstalled,
        _ => DisksError::NotRunnable(error),
    }
}

fn parse_lsblk(json: &str) -> Result<Vec<Device>, DisksError> {
    let output: LsblkOutput = serde_json::from_str(json)?;
    let mut disks = output.blockdevices;
    disks.retain(Device::is_physical_disk);
    Ok(disks)
}

fn deserialize_mountpoints<'de, D>(deserializer: D) -> Result<Vec<PathBuf>, D::Error>
where
    D: Deserializer<'de>,
{
    let entries = Vec::<Option<String>>::deserialize(deserializer)?;
    let mountpoints = entries
        .into_iter()
        .flatten()
        .filter(|entry| entry.starts_with('/'))
        .map(PathBuf::from)
        .collect();
    Ok(mountpoints)
}

fn fill_usage(devices: &mut [Device], probe: &impl Fn(&Path) -> io::Result<Usage>) {
    for device in devices {
        measure(device, probe);
        fill_usage(&mut device.children, probe);
    }
}

fn measure(device: &mut Device, probe: &impl Fn(&Path) -> io::Result<Usage>) {
    for mountpoint in &device.mountpoints {
        match probe(mountpoint) {
            Ok(usage) => {
                device.usage = Some(usage);
                device.no_access = false;
                return;
            }
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                device.no_access = true;
            }
            Err(_) => {}
        }
    }
}

fn filesystem_usage(mountpoint: &Path) -> io::Result<Usage> {
    let stats = rustix::fs::statvfs(mountpoint)?;
    let used_blocks = stats.f_blocks.saturating_sub(stats.f_bfree);
    Ok(Usage {
        total: stats.f_blocks * stats.f_frsize,
        used: used_blocks * stats.f_frsize,
        available: stats.f_bavail * stats.f_frsize,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LUKS_BTRFS: &str = include_str!("../tests/fixtures/lsblk_luks_btrfs.json");
    const LVM_NVME: &str = include_str!("../tests/fixtures/lsblk_lvm_nvme.json");
    const RAID_USB: &str = include_str!("../tests/fixtures/lsblk_raid_usb.json");

    const SAMPLE_USAGE: Usage = Usage {
        total: 1000,
        used: 300,
        available: 600,
    };

    fn names(devices: &[Device]) -> Vec<&str> {
        devices.iter().map(|device| device.name.as_str()).collect()
    }

    fn parse_with_usage(json: &str) -> Vec<Device> {
        let mut disks = parse_lsblk(json).unwrap();
        fill_usage(&mut disks, &|_| Ok(SAMPLE_USAGE));
        disks
    }

    fn denied(_: &Path) -> io::Result<Usage> {
        Err(io::ErrorKind::PermissionDenied.into())
    }

    #[test]
    fn lists_each_physical_disk_and_hides_zram() {
        let disks = parse_lsblk(LUKS_BTRFS).unwrap();
        assert_eq!(names(&disks), ["sda", "sdb", "sdc"]);
    }

    #[test]
    fn hides_loop_and_optical_devices() {
        let disks = parse_lsblk(LVM_NVME).unwrap();
        assert_eq!(names(&disks), ["nvme0n1"]);
    }

    #[test]
    fn hides_ram_disks() {
        let json = r#"{"blockdevices": [{
            "name": "ram0", "path": "/dev/ram0", "type": "disk", "size": 1024,
            "fstype": null, "label": null, "model": null, "mountpoints": []
        }]}"#;
        assert!(parse_lsblk(json).unwrap().is_empty());
    }

    #[test]
    fn includes_luks_children() {
        let disks = parse_lsblk(LUKS_BTRFS).unwrap();
        let luks_partition = &disks[1].children[5];
        assert_eq!(luks_partition.fstype.as_deref(), Some("crypto_LUKS"));
        assert_eq!(names(&luks_partition.children), ["omarchy_root"]);
        assert_eq!(luks_partition.children[0].mountpoints.len(), 4);
    }

    #[test]
    fn includes_lvm_children() {
        let disks = parse_lsblk(LVM_NVME).unwrap();
        let physical_volume = &disks[0].children[1];
        assert_eq!(names(&physical_volume.children), ["vg0-root", "vg0-swap"]);
    }

    #[test]
    fn swap_is_not_a_mountpoint() {
        let disks = parse_with_usage(LVM_NVME);
        let swap = &disks[0].children[1].children[1];
        assert!(swap.mountpoints.is_empty());
        assert_eq!(swap.usage, None);
    }

    #[test]
    fn null_mountpoints_are_dropped() {
        let disks = parse_lsblk(RAID_USB).unwrap();
        assert!(disks[0].mountpoints.is_empty());
    }

    #[test]
    fn filesystem_with_many_mountpoints_counts_once() {
        let disks = parse_with_usage(LUKS_BTRFS);
        let boot_and_root = 2 * SAMPLE_USAGE.used;
        assert_eq!(disks[1].mounted_used(), Some(boot_and_root));
    }

    #[test]
    fn device_reached_through_two_partitions_counts_once() {
        let mut disks = parse_with_usage(RAID_USB);
        let second_member = disks[1].children.remove(0);
        disks[0].children.push(second_member);
        assert_eq!(disks[0].mounted_used(), Some(SAMPLE_USAGE.used));
    }

    #[test]
    fn raid_is_listed_under_each_member_disk() {
        let disks = parse_with_usage(RAID_USB);
        assert_eq!(names(&disks[0].children[0].children), ["md0"]);
        assert_eq!(names(&disks[1].children[0].children), ["md0"]);
    }

    #[test]
    fn disk_without_partition_table_has_usage() {
        let disks = parse_with_usage(RAID_USB);
        assert_eq!(disks[2].usage, Some(SAMPLE_USAGE));
    }

    #[test]
    fn unmounted_partitions_have_unknown_usage() {
        let disks = parse_with_usage(LUKS_BTRFS);
        let windows_partition = &disks[1].children[1];
        assert_eq!(windows_partition.usage, None);
        assert!(!windows_partition.no_access);
        assert_eq!(disks[2].mounted_used(), None);
    }

    #[test]
    fn permission_denied_is_reported_as_no_access() {
        let mut disks = parse_lsblk(LUKS_BTRFS).unwrap();
        fill_usage(&mut disks, &denied);
        let partition = &disks[0].children[0];
        assert!(partition.no_access);
        assert_eq!(partition.usage, None);
    }

    #[test]
    fn next_mountpoint_is_tried_after_a_failure() {
        let only_root_is_readable = |path: &Path| {
            if path == Path::new("/") {
                return Ok(SAMPLE_USAGE);
            }
            denied(path)
        };
        let mut disks = parse_lsblk(LUKS_BTRFS).unwrap();
        fill_usage(&mut disks, &only_root_is_readable);
        let root = &disks[1].children[5].children[0];
        assert_eq!(root.usage, Some(SAMPLE_USAGE));
        assert!(!root.no_access);
    }

    #[test]
    fn percent_matches_df() {
        assert_eq!(used_percent(95450664960, 12565131264), Some(89));
        assert_eq!(used_percent(494354432, 1648918528), Some(24));
        assert_eq!(used_percent(135587311616, 344514740224), Some(29));
    }

    #[test]
    fn percent_does_not_round_up_exact_values() {
        assert_eq!(used_percent(7, 93), Some(7));
        assert_eq!(used_percent(0, 100), Some(0));
        assert_eq!(used_percent(100, 0), Some(100));
    }

    #[test]
    fn percent_of_an_empty_filesystem_is_unknown() {
        assert_eq!(used_percent(0, 0), None);
    }

    #[test]
    fn invalid_json_is_an_error() {
        let result = parse_lsblk("not json");
        assert!(matches!(result, Err(DisksError::UnexpectedOutput(_))));
    }

    #[test]
    fn missing_lsblk_has_its_own_error() {
        let error = spawn_error(io::ErrorKind::NotFound.into());
        assert!(matches!(error, DisksError::NotInstalled));
    }
}
