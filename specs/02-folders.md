# Folder sizes

## Behavior
- From a mounted partition, list folders and files sorted by size; navigate in and out.
- Size is allocated blocks, not apparent size. Hard links count once.
- Do not follow symlinks or cross into other mount points.
- Skip btrfs snapshot directories and say so on screen.
- Scan in parallel, show progress, allow cancel.
- Show that btrfs totals are approximate (compression, reflinks, snapshots).

## Done when
Tests on a temp tree cover symlinks, hard links, sparse files and unreadable folders.
