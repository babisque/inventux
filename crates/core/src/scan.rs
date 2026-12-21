use std::cmp::Ordering;
use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::fs::{self, DirEntry, Metadata};
use std::io;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

use rayon::ThreadPoolBuilder;
use rayon::iter::{IntoParallelIterator, ParallelIterator};

pub const SMALL_FILE_LIMIT: u64 = 1024 * 1024;

const MOUNTINFO_PATH: &str = "/proc/self/mountinfo";
const BLOCK_SIZE: u64 = 512;
const SNAPSHOT_FOLDERS: [&str; 2] = [".snapshots", "timeshift-btrfs"];
const DEEP_TREE_STACK_SIZE: usize = 64 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum ScanError {
    #[error("the scan was cancelled")]
    Cancelled,
    #[error("the partition is not mounted anymore")]
    NotMounted,
    #[error("could not read the mount points: {0}")]
    MountsUnreadable(io::Error),
    #[error("could not start the scan: {0}")]
    NotStarted(#[from] rayon::ThreadPoolBuildError),
}

#[derive(Debug, Default)]
pub struct Progress {
    items: AtomicU64,
    cancelled: AtomicBool,
}

#[derive(Debug)]
pub struct Scan {
    pub root: Entry,
    pub is_btrfs: bool,
    pub skipped_snapshots: Vec<PathBuf>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: OsString,
    pub size: u64,
    pub kind: EntryKind,
}

#[derive(Debug, PartialEq, Eq)]
pub enum EntryKind {
    Folder(Folder),
    File,
    SmallFiles { count: u64 },
    NoAccess,
    MountPoint,
    Snapshots,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Folder {
    pub entries: Vec<Entry>,
    pub no_access: u64,
}

#[derive(Debug)]
struct Mount {
    root: PathBuf,
    point: PathBuf,
    fstype: String,
}

struct ScanTargets<'a> {
    mounts: Vec<&'a Mount>,
    boundaries: HashSet<PathBuf>,
}

struct Walk<'a> {
    boundaries: HashSet<PathBuf>,
    is_btrfs: bool,
    progress: &'a Progress,
}

struct UnreadFolder {
    name: OsString,
    path: PathBuf,
    own_size: u64,
}

struct FoundFolder {
    name: OsString,
    own_size: u64,
    is_readable: bool,
    folders: Vec<FoundFolder>,
    files: Vec<FoundFile>,
    small_files: SmallFiles,
    skipped: Vec<Entry>,
}

struct FoundFile {
    name: OsString,
    size: u64,
    hard_link: Option<FileId>,
}

#[derive(Default)]
struct SmallFiles {
    count: u64,
    size: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct FileId {
    device: u64,
    inode: u64,
}

impl Progress {
    pub fn items(&self) -> u64 {
        self.items.load(Relaxed)
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Relaxed)
    }

    fn count_item(&self) {
        self.items.fetch_add(1, Relaxed);
    }
}

pub fn scan(mountpoints: &[PathBuf], progress: &Progress) -> Result<Scan, ScanError> {
    let mountinfo = fs::read(MOUNTINFO_PATH).map_err(ScanError::MountsUnreadable)?;
    let mounts = parse_mountinfo(&mountinfo);
    scan_mounts(mountpoints, &mounts, progress)
}

fn scan_mounts(
    mountpoints: &[PathBuf],
    mounts: &[Mount],
    progress: &Progress,
) -> Result<Scan, ScanError> {
    let targets = scan_targets(mountpoints, mounts);
    let is_btrfs = targets.mounts.iter().any(|mount| mount.fstype == "btrfs");
    let walk = Walk {
        boundaries: targets.boundaries,
        is_btrfs,
        progress,
    };

    let pool = ThreadPoolBuilder::new()
        .stack_size(DEEP_TREE_STACK_SIZE)
        .build()?;
    let root = pool.install(|| walk.read_partition(&targets.mounts))?;

    let mut skipped_snapshots = Vec::new();
    collect_snapshots(&root, Path::new(""), &mut skipped_snapshots);
    Ok(Scan {
        root,
        is_btrfs,
        skipped_snapshots,
    })
}

fn collect_snapshots(entry: &Entry, parent: &Path, snapshots: &mut Vec<PathBuf>) {
    match &entry.kind {
        EntryKind::Snapshots => snapshots.push(parent.join(&entry.name)),
        EntryKind::Folder(folder) => {
            let path = parent.join(&entry.name);
            for child in &folder.entries {
                collect_snapshots(child, &path, snapshots);
            }
        }
        _ => {}
    }
}

impl Walk<'_> {
    fn read_partition(&self, mounts: &[&Mount]) -> Result<Entry, ScanError> {
        let mut partition = FoundFolder::new(OsString::new(), 0);
        let mut unread = Vec::new();
        for mount in mounts {
            let name = mount.point.clone().into_os_string();
            if self.is_snapshot_folder(&mount.point) {
                partition.skip(name, EntryKind::Snapshots);
                continue;
            }
            unread.push(UnreadFolder {
                name,
                path: mount.point.clone(),
                own_size: folder_size(&mount.point),
            });
        }
        partition.folders = self.read_folders(unread);

        if self.progress.is_cancelled() {
            return Err(ScanError::Cancelled);
        }
        let root = partition.into_entry(&mut HashSet::new());
        open_single_mount(root)
    }

    fn read_folders(&self, unread: Vec<UnreadFolder>) -> Vec<FoundFolder> {
        unread
            .into_par_iter()
            .filter_map(|folder| self.read_folder(folder))
            .collect()
    }

    fn read_folder(&self, unread: UnreadFolder) -> Option<FoundFolder> {
        let mut folder = FoundFolder::new(unread.name, unread.own_size);
        match self.read_entries(&unread.path, &mut folder) {
            Ok(subfolders) => folder.folders = self.read_folders(subfolders),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return None,
            Err(_) => folder.is_readable = false,
        }
        Some(folder)
    }

    fn read_entries(&self, path: &Path, folder: &mut FoundFolder) -> io::Result<Vec<UnreadFolder>> {
        let mut subfolders = Vec::new();
        for entry in fs::read_dir(path)? {
            if self.progress.is_cancelled() {
                break;
            }
            self.progress.count_item();
            let subfolder = self.read_entry(&entry?, folder);
            subfolders.extend(subfolder);
        }
        Ok(subfolders)
    }

    fn read_entry(&self, entry: &DirEntry, folder: &mut FoundFolder) -> Option<UnreadFolder> {
        let name = entry.file_name();
        let path = entry.path();
        if self.boundaries.contains(&path) {
            folder.skip(name, EntryKind::MountPoint);
            return None;
        }

        let metadata = match entry.metadata() {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return None,
            Err(_) => {
                folder.skip(name, EntryKind::NoAccess);
                return None;
            }
        };
        if !metadata.is_dir() {
            folder.add_file(name, &metadata);
            return None;
        }
        if self.is_snapshot_folder(&path) {
            folder.skip(name, EntryKind::Snapshots);
            return None;
        }
        Some(UnreadFolder {
            name,
            path,
            own_size: allocated_size(&metadata),
        })
    }

    fn is_snapshot_folder(&self, path: &Path) -> bool {
        let name = path.file_name().and_then(OsStr::to_str);
        self.is_btrfs && name.is_some_and(|name| SNAPSHOT_FOLDERS.contains(&name))
    }
}

impl FoundFolder {
    fn new(name: OsString, own_size: u64) -> Self {
        Self {
            name,
            own_size,
            is_readable: true,
            folders: Vec::new(),
            files: Vec::new(),
            small_files: SmallFiles::default(),
            skipped: Vec::new(),
        }
    }

    fn skip(&mut self, name: OsString, kind: EntryKind) {
        self.skipped.push(Entry {
            name,
            size: 0,
            kind,
        });
    }

    fn add_file(&mut self, name: OsString, metadata: &Metadata) {
        let size = allocated_size(metadata);
        let hard_link = hard_link_id(metadata);
        if hard_link.is_none() && is_small(size) {
            self.small_files.add(size);
            return;
        }
        self.files.push(FoundFile {
            name,
            size,
            hard_link,
        });
    }

    fn into_entry(mut self, counted: &mut HashSet<FileId>) -> Entry {
        if !self.is_readable {
            return Entry {
                name: self.name,
                size: self.own_size,
                kind: EntryKind::NoAccess,
            };
        }

        self.files.sort_by(|a, b| a.name.cmp(&b.name));
        self.folders.sort_by(|a, b| a.name.cmp(&b.name));

        let mut entries = self.skipped;
        let mut small_files = self.small_files;
        for file in self.files {
            let size = file.size_to_count(counted);
            if is_small(file.size) {
                small_files.add(size);
                continue;
            }
            entries.push(Entry {
                name: file.name,
                size,
                kind: EntryKind::File,
            });
        }
        for folder in self.folders {
            entries.push(folder.into_entry(counted));
        }
        entries.extend(small_files.into_entry());
        entries.sort_by(largest_first);

        let entries_size: u64 = entries.iter().map(|entry| entry.size).sum();
        let no_access = entries.iter().map(no_access_count).sum();
        Entry {
            name: self.name,
            size: self.own_size + entries_size,
            kind: EntryKind::Folder(Folder { entries, no_access }),
        }
    }
}

impl FoundFile {
    fn size_to_count(&self, counted: &mut HashSet<FileId>) -> u64 {
        let Some(id) = self.hard_link else {
            return self.size;
        };
        let is_first_link = counted.insert(id);
        if is_first_link { self.size } else { 0 }
    }
}

impl SmallFiles {
    fn add(&mut self, size: u64) {
        self.count += 1;
        self.size += size;
    }

    fn into_entry(self) -> Option<Entry> {
        if self.count == 0 {
            return None;
        }
        Some(Entry {
            name: OsString::new(),
            size: self.size,
            kind: EntryKind::SmallFiles { count: self.count },
        })
    }
}

fn open_single_mount(mut root: Entry) -> Result<Entry, ScanError> {
    let EntryKind::Folder(partition) = &mut root.kind else {
        return Ok(root);
    };
    if partition.entries.len() > 1 {
        return Ok(root);
    }
    partition.entries.pop().ok_or(ScanError::NotMounted)
}

fn no_access_count(entry: &Entry) -> u64 {
    match &entry.kind {
        EntryKind::NoAccess => 1,
        EntryKind::Folder(folder) => folder.no_access,
        _ => 0,
    }
}

fn largest_first(a: &Entry, b: &Entry) -> Ordering {
    let by_size = b.size.cmp(&a.size);
    by_size.then_with(|| a.name.cmp(&b.name))
}

fn folder_size(path: &Path) -> u64 {
    match fs::symlink_metadata(path) {
        Ok(metadata) => allocated_size(&metadata),
        Err(_) => 0,
    }
}

fn allocated_size(metadata: &Metadata) -> u64 {
    metadata.blocks() * BLOCK_SIZE
}

fn is_small(size: u64) -> bool {
    size < SMALL_FILE_LIMIT
}

fn hard_link_id(metadata: &Metadata) -> Option<FileId> {
    if metadata.nlink() < 2 {
        return None;
    }
    Some(FileId {
        device: metadata.dev(),
        inode: metadata.ino(),
    })
}

fn scan_targets<'a>(mountpoints: &[PathBuf], mounts: &'a [Mount]) -> ScanTargets<'a> {
    let mut boundaries = HashSet::new();
    for mount in mounts {
        boundaries.insert(mount.point.clone());
    }

    let mut kept: Vec<&Mount> = Vec::new();
    for mount in mounts {
        let is_requested = mountpoints.contains(&mount.point);
        if !is_requested || !is_visible_at(&mount.point, mount, mounts) {
            continue;
        }
        let is_repeated = kept.iter().any(|other| shows(other, mount, mounts));
        if is_repeated {
            continue;
        }
        for other in &kept {
            boundaries.extend(location_inside(mount, other));
        }
        kept.push(mount);
    }
    ScanTargets {
        mounts: kept,
        boundaries,
    }
}

fn shows(outer: &Mount, inner: &Mount, mounts: &[Mount]) -> bool {
    let location = location_inside(outer, inner);
    location.is_some_and(|location| is_visible_at(&location, outer, mounts))
}

fn is_visible_at(location: &Path, mount: &Mount, mounts: &[Mount]) -> bool {
    let visible_mount = mounts
        .iter()
        .filter(|other| location.starts_with(&other.point))
        .max_by_key(|other| other.point.as_os_str().len());
    visible_mount.is_some_and(|visible| ptr::eq(visible, mount))
}

fn location_inside(outer: &Mount, inner: &Mount) -> Option<PathBuf> {
    let relative = inner.root.strip_prefix(&outer.root).ok()?;
    let is_same_folder = relative.as_os_str().is_empty();
    if is_same_folder {
        return Some(outer.point.clone());
    }
    Some(outer.point.join(relative))
}

fn parse_mountinfo(mountinfo: &[u8]) -> Vec<Mount> {
    let lines = mountinfo.split(|byte| *byte == b'\n');
    lines.filter_map(parse_mount).collect()
}

fn parse_mount(line: &[u8]) -> Option<Mount> {
    let mut fields = line.split(|byte| *byte == b' ');
    let root = fields.nth(3)?;
    let point = fields.next()?;
    fields.find(|field| *field == b"-")?;
    let fstype = fields.next()?;
    Some(Mount {
        root: unescape_path(root),
        point: unescape_path(point),
        fstype: String::from_utf8_lossy(fstype).into_owned(),
    })
}

fn unescape_path(field: &[u8]) -> PathBuf {
    let mut bytes = Vec::new();
    let mut rest = field;
    while let Some((first, after_first)) = rest.split_first() {
        if let Some((byte, after_escape)) = split_escape(rest) {
            bytes.push(byte);
            rest = after_escape;
        } else {
            bytes.push(*first);
            rest = after_first;
        }
    }
    PathBuf::from(OsString::from_vec(bytes))
}

fn split_escape(text: &[u8]) -> Option<(u8, &[u8])> {
    let after_backslash = text.strip_prefix(b"\\")?;
    let (digits, rest) = after_backslash.split_at_checked(3)?;
    let digits = str::from_utf8(digits).ok()?;
    let byte = u8::from_str_radix(digits, 8).ok()?;
    Some((byte, rest))
}

#[cfg(test)]
mod tests {
    use std::fs::{File, Permissions};
    use std::os::unix::fs::{PermissionsExt, symlink};

    use tempfile::TempDir;

    use super::*;

    const MIB: usize = 1024 * 1024;

    const BTRFS_MOUNTINFO: &[u8] = b"\
34 2 0:31 /@ / rw,noatime shared:1 - btrfs /dev/mapper/root rw,subvol=/@
28 34 0:26 / /proc rw,nosuid shared:5 - proc proc rw
64 34 0:31 /@home /home rw,noatime shared:157 master:2 - btrfs /dev/mapper/root rw
68 34 8:21 / /mnt/My\\040Disk rw,relatime - vfat /dev/sdb5 rw
";

    fn mount(root: &str, point: impl Into<PathBuf>) -> Mount {
        Mount {
            root: PathBuf::from(root),
            point: point.into(),
            fstype: "ext4".to_owned(),
        }
    }

    fn btrfs_mount(root: &str, point: impl Into<PathBuf>) -> Mount {
        Mount {
            fstype: "btrfs".to_owned(),
            ..mount(root, point)
        }
    }

    fn scan_only(mount: Mount) -> Scan {
        let mountpoints = [mount.point.clone()];
        scan_mounts(&mountpoints, &[mount], &Progress::default()).unwrap()
    }

    fn scan_dir(dir: &TempDir) -> Scan {
        scan_only(mount("/", dir.path()))
    }

    fn write_file(path: PathBuf, size: usize) {
        fs::write(path, vec![1; size]).unwrap();
    }

    fn make_dir(path: PathBuf) -> PathBuf {
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn size_on_disk(path: &Path) -> u64 {
        fs::symlink_metadata(path).unwrap().blocks() * 512
    }

    fn entries(entry: &Entry) -> &[Entry] {
        match &entry.kind {
            EntryKind::Folder(folder) => &folder.entries,
            other => panic!("{:?} is not a folder: {other:?}", entry.name),
        }
    }

    fn child<'a>(entry: &'a Entry, name: &str) -> &'a Entry {
        let mut children = entries(entry).iter();
        children.find(|child| child.name == name).unwrap()
    }

    fn names(entry: &Entry) -> Vec<&str> {
        let children = entries(entry).iter();
        children.map(|child| child.name.to_str().unwrap()).collect()
    }

    fn kept_points(targets: &ScanTargets) -> Vec<PathBuf> {
        let mounts = targets.mounts.iter();
        mounts.map(|mount| mount.point.clone()).collect()
    }

    #[test]
    fn largest_entries_come_first() {
        let dir = TempDir::new().unwrap();
        let big = make_dir(dir.path().join("big"));
        write_file(big.join("movie"), 4 * MIB);
        write_file(dir.path().join("photo"), 2 * MIB);
        write_file(dir.path().join("archive"), 3 * MIB);

        let scan = scan_dir(&dir);
        assert_eq!(names(&scan.root), ["big", "archive", "photo"]);
    }

    #[test]
    fn folder_size_includes_everything_inside() {
        let dir = TempDir::new().unwrap();
        let outer = make_dir(dir.path().join("outer"));
        let inner = make_dir(outer.join("inner"));
        write_file(inner.join("file"), 2 * MIB);

        let scan = scan_dir(&dir);
        let folders = size_on_disk(dir.path()) + size_on_disk(&outer) + size_on_disk(&inner);
        let file = size_on_disk(&inner.join("file"));
        assert_eq!(scan.root.size, folders + file);
        assert_eq!(scan.root.name, dir.path().as_os_str());
    }

    #[test]
    fn small_files_are_grouped() {
        let dir = TempDir::new().unwrap();
        write_file(dir.path().join("a"), 5000);
        write_file(dir.path().join("b"), 9000);
        write_file(dir.path().join("large"), MIB);

        let scan = scan_dir(&dir);
        let small_size = size_on_disk(&dir.path().join("a")) + size_on_disk(&dir.path().join("b"));
        let small_files = Entry {
            name: OsString::new(),
            size: small_size,
            kind: EntryKind::SmallFiles { count: 2 },
        };
        assert_eq!(names(&scan.root), ["large", ""]);
        assert_eq!(entries(&scan.root)[1], small_files);
    }

    #[test]
    fn sparse_files_count_allocated_blocks() {
        let dir = TempDir::new().unwrap();
        let sparse = File::create(dir.path().join("sparse")).unwrap();
        sparse.set_len(100 * MIB as u64).unwrap();

        let scan = scan_dir(&dir);
        assert!(scan.root.size < SMALL_FILE_LIMIT);
    }

    #[test]
    fn symlinks_are_not_followed() {
        let outside = TempDir::new().unwrap();
        write_file(outside.path().join("file"), 2 * MIB);
        let dir = TempDir::new().unwrap();
        symlink(outside.path(), dir.path().join("outside")).unwrap();
        symlink(dir.path(), dir.path().join("loop")).unwrap();

        let scan = scan_dir(&dir);
        assert!(scan.root.size < SMALL_FILE_LIMIT);
        assert_eq!(
            entries(&scan.root)[0].kind,
            EntryKind::SmallFiles { count: 2 }
        );
    }

    #[test]
    fn hard_links_count_once_in_the_first_folder_by_name() {
        let dir = TempDir::new().unwrap();
        let first = make_dir(dir.path().join("a"));
        let second = make_dir(dir.path().join("b"));
        write_file(second.join("large"), 2 * MIB);
        write_file(second.join("small"), 5000);
        fs::hard_link(second.join("large"), first.join("large")).unwrap();
        fs::hard_link(second.join("small"), first.join("small")).unwrap();

        for _ in 0..20 {
            let scan = scan_dir(&dir);
            let large = size_on_disk(&first.join("large"));
            let small = size_on_disk(&first.join("small"));
            let first_size = size_on_disk(&first) + large + small;
            assert_eq!(child(&scan.root, "a").size, first_size);
            assert_eq!(child(&scan.root, "b").size, size_on_disk(&second));
            assert_eq!(child(child(&scan.root, "b"), "large").size, 0);
        }
    }

    #[test]
    fn unreadable_folders_are_reported_as_no_access() {
        let dir = TempDir::new().unwrap();
        let outer = make_dir(dir.path().join("outer"));
        let private = make_dir(outer.join("private"));
        write_file(private.join("file"), 2 * MIB);

        fs::set_permissions(&private, Permissions::from_mode(0o000)).unwrap();
        let scan = scan_dir(&dir);
        fs::set_permissions(&private, Permissions::from_mode(0o700)).unwrap();

        let private = child(child(&scan.root, "outer"), "private");
        assert_eq!(private.kind, EntryKind::NoAccess);
        assert_eq!(no_access_count(&scan.root), 1);
    }

    #[test]
    fn files_that_cannot_be_measured_are_reported_as_no_access() {
        let dir = TempDir::new().unwrap();
        let listable = make_dir(dir.path().join("listable"));
        write_file(listable.join("file"), 2 * MIB);

        fs::set_permissions(&listable, Permissions::from_mode(0o400)).unwrap();
        let scan = scan_dir(&dir);
        fs::set_permissions(&listable, Permissions::from_mode(0o700)).unwrap();

        let file = child(child(&scan.root, "listable"), "file");
        assert_eq!(file.kind, EntryKind::NoAccess);
    }

    #[test]
    fn unreadable_mount_point_is_reported_as_no_access() {
        let dir = TempDir::new().unwrap();
        let private = make_dir(dir.path().join("private"));

        fs::set_permissions(&private, Permissions::from_mode(0o000)).unwrap();
        let scan = scan_only(mount("/", &private));
        fs::set_permissions(&private, Permissions::from_mode(0o700)).unwrap();

        assert_eq!(scan.root.kind, EntryKind::NoAccess);
    }

    #[test]
    fn other_mount_points_are_not_entered() {
        let dir = TempDir::new().unwrap();
        let other = make_dir(dir.path().join("other"));
        write_file(other.join("file"), 2 * MIB);

        let mounts = [mount("/", dir.path()), mount("/", &other)];
        let mountpoints = [dir.path().to_owned()];
        let scan = scan_mounts(&mountpoints, &mounts, &Progress::default()).unwrap();

        assert_eq!(child(&scan.root, "other").kind, EntryKind::MountPoint);
        assert_eq!(scan.root.size, size_on_disk(dir.path()));
    }

    #[test]
    fn every_mount_point_of_a_partition_is_listed() {
        let dir = TempDir::new().unwrap();
        let home = make_dir(dir.path().join("home"));
        write_file(home.join("file"), 2 * MIB);

        let mounts = [btrfs_mount("/@", dir.path()), btrfs_mount("/@home", &home)];
        let mountpoints = [home.clone(), dir.path().to_owned()];
        let scan = scan_mounts(&mountpoints, &mounts, &Progress::default()).unwrap();

        let expected = [home.to_str().unwrap(), dir.path().to_str().unwrap()];
        assert_eq!(names(&scan.root), expected);
        let root_mount = &entries(&scan.root)[1];
        assert_eq!(child(root_mount, "home").kind, EntryKind::MountPoint);
    }

    #[test]
    fn btrfs_snapshot_folders_are_skipped_and_reported() {
        let dir = TempDir::new().unwrap();
        let snapshots = make_dir(dir.path().join("data/.snapshots"));
        write_file(snapshots.join("file"), 2 * MIB);

        let scan = scan_only(btrfs_mount("/", dir.path()));
        let skipped = child(child(&scan.root, "data"), ".snapshots");
        assert_eq!(skipped.kind, EntryKind::Snapshots);
        assert_eq!(scan.skipped_snapshots, [snapshots]);
        assert!(scan.is_btrfs);
        assert!(scan.root.size < SMALL_FILE_LIMIT);
    }

    #[test]
    fn mounted_snapshot_folder_is_skipped() {
        let dir = TempDir::new().unwrap();
        let snapshots = make_dir(dir.path().join(".snapshots"));

        let scan = scan_only(btrfs_mount("/@snapshots", &snapshots));
        assert_eq!(scan.root.kind, EntryKind::Snapshots);
        assert_eq!(scan.skipped_snapshots, [snapshots]);
    }

    #[test]
    fn snapshot_folder_names_are_normal_outside_btrfs() {
        let dir = TempDir::new().unwrap();
        let folder = make_dir(dir.path().join(".snapshots"));
        write_file(folder.join("file"), 2 * MIB);

        let scan = scan_dir(&dir);
        assert_eq!(names(child(&scan.root, ".snapshots")), ["file"]);
        assert!(scan.skipped_snapshots.is_empty());
        assert!(!scan.is_btrfs);
    }

    #[test]
    fn very_deep_trees_are_scanned() {
        let dir = TempDir::new().unwrap();
        let deepest = make_dir(dir.path().join("d/".repeat(1900)));
        write_file(deepest.join("file"), 2 * MIB);

        let scan = scan_dir(&dir);
        assert!(scan.root.size >= 2 * MIB as u64);
        assert_eq!(no_access_count(&scan.root), 0);
    }

    #[test]
    fn progress_counts_every_item() {
        let dir = TempDir::new().unwrap();
        let folder = make_dir(dir.path().join("folder"));
        write_file(folder.join("a"), 10);
        write_file(folder.join("b"), 10);

        let progress = Progress::default();
        let mountpoints = [dir.path().to_owned()];
        scan_mounts(&mountpoints, &[mount("/", dir.path())], &progress).unwrap();
        assert_eq!(progress.items(), 3);
    }

    #[test]
    fn cancelled_scan_stops_and_returns_no_result() {
        let dir = TempDir::new().unwrap();
        write_file(dir.path().join("file"), 10);

        let progress = Progress::default();
        progress.cancel();
        let mountpoints = [dir.path().to_owned()];
        let result = scan_mounts(&mountpoints, &[mount("/", dir.path())], &progress);
        assert!(matches!(result, Err(ScanError::Cancelled)));
        assert_eq!(progress.items(), 0);
    }

    #[test]
    fn unmounted_partition_is_an_error() {
        let dir = TempDir::new().unwrap();
        let mountpoints = [dir.path().to_owned()];
        let result = scan_mounts(&mountpoints, &[], &Progress::default());
        assert!(matches!(result, Err(ScanError::NotMounted)));
    }

    #[test]
    fn mountinfo_is_parsed_with_escaped_spaces() {
        let mounts = parse_mountinfo(BTRFS_MOUNTINFO);
        let mut parsed = Vec::new();
        for mount in &mounts {
            let root = mount.root.to_str().unwrap();
            let point = mount.point.to_str().unwrap();
            parsed.push((root, point, mount.fstype.as_str()));
        }
        let expected = [
            ("/@", "/", "btrfs"),
            ("/", "/proc", "proc"),
            ("/@home", "/home", "btrfs"),
            ("/", "/mnt/My Disk", "vfat"),
        ];
        assert_eq!(parsed, expected);
    }

    #[test]
    fn btrfs_subvolumes_are_all_kept() {
        let mounts = parse_mountinfo(BTRFS_MOUNTINFO);
        let mountpoints = ["/home", "/"].map(PathBuf::from);
        let targets = scan_targets(&mountpoints, &mounts);
        assert_eq!(kept_points(&targets), ["/", "/home"].map(PathBuf::from));
    }

    #[test]
    fn bind_mount_of_a_visible_folder_is_dropped() {
        let mounts = [mount("/", "/data"), mount("/sub", "/srv")];
        let mountpoints = ["/data", "/srv"].map(PathBuf::from);
        let targets = scan_targets(&mountpoints, &mounts);
        assert_eq!(kept_points(&targets), [PathBuf::from("/data")]);
    }

    #[test]
    fn bind_mount_of_a_hidden_folder_is_kept() {
        let mounts = [
            mount("/", "/data"),
            mount("/", "/data/sub"),
            mount("/sub", "/srv"),
        ];
        let mountpoints = ["/data", "/srv"].map(PathBuf::from);
        let targets = scan_targets(&mountpoints, &mounts);
        assert_eq!(kept_points(&targets), mountpoints);
    }

    #[test]
    fn later_mount_does_not_repeat_what_earlier_ones_show() {
        let mounts = [
            btrfs_mount("/@", "/"),
            btrfs_mount("/@home", "/home"),
            btrfs_mount("/", "/mnt/top"),
        ];
        let mountpoints = ["/", "/home", "/mnt/top"].map(PathBuf::from);
        let targets = scan_targets(&mountpoints, &mounts);
        assert_eq!(kept_points(&targets), mountpoints);
        assert!(targets.boundaries.contains(Path::new("/mnt/top/@")));
        assert!(targets.boundaries.contains(Path::new("/mnt/top/@home")));
    }

    #[test]
    fn only_the_top_mount_of_a_mount_point_is_kept() {
        let mounts = [mount("/", "/data"), mount("/", "/data")];
        let mountpoints = [PathBuf::from("/data")];
        let targets = scan_targets(&mountpoints, &mounts);
        assert_eq!(kept_points(&targets), mountpoints);
    }
}
