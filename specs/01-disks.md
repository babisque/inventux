# Disks and partitions

## Data
- `lsblk --json --bytes -o NAME,PATH,TYPE,SIZE,FSTYPE,LABEL,MODEL,MOUNTPOINTS`
- Used and free space: `statvfs` on a mount point.

## Behavior
- Group by physical disk (`sda`, `sdb`, `nvme0n1`), with partitions below each.
- Include LUKS and LVM children.
- Hide `loop`, `ram` and `zram` devices.
- A filesystem mounted more than once (btrfs subvolumes) is counted once.
- Unmounted partitions show size, with usage "unknown".

## Done when
Totals for mounted filesystems match `df`, verified by tests on `lsblk` JSON fixtures.
