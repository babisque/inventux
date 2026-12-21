use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::{Listing, Package, Provider, ProviderError, Source};

const PROGRAM: &str = "pacman";
const DESKTOP_ENTRIES: &str = "/usr/share/applications";
const UNOWNED_FILE_ERROR: &str = "error: No package owns ";
const BINARY_UNITS: [&str; 7] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB"];

pub struct Pacman;

#[derive(Debug, Default, PartialEq, Eq)]
struct DesktopFiles {
    visible: Vec<PathBuf>,
    no_access: Vec<PathBuf>,
}

impl Provider for Pacman {
    fn name(&self) -> &'static str {
        PROGRAM
    }

    fn list(&self) -> Result<Listing, ProviderError> {
        let output = super::run(PROGRAM, &["-Qi"])?;
        let text = super::successful_stdout(PROGRAM, output)?;
        let mut packages = parse_packages(&text);

        let desktop_files = desktop_files(Path::new(DESKTOP_ENTRIES));
        let owners = desktop_owners(&desktop_files.visible)?;
        mark_launchers(&mut packages, &owners);
        Ok(Listing {
            packages,
            no_access: desktop_files.no_access,
        })
    }
}

fn parse_packages(text: &str) -> Vec<Package> {
    let records = text.split("\n\n");
    records.filter_map(parse_record).collect()
}

fn parse_record(record: &str) -> Option<Package> {
    let mut name = None;
    let mut version = None;
    let mut size = None;
    for line in record.lines() {
        let Some((key, value)) = line.split_once(" : ") else {
            continue;
        };
        match key.trim_end() {
            "Name" => name = Some(value.to_owned()),
            "Version" => version = Some(value.to_owned()),
            "Installed Size" => size = parse_size(value),
            _ => {}
        }
    }

    Some(Package {
        name: name?,
        id: None,
        version,
        size,
        source: Source::Pacman,
        has_launcher: false,
    })
}

fn parse_size(text: &str) -> Option<u64> {
    super::parse_size(text, &BINARY_UNITS, 1024)
}

fn desktop_files(dir: &Path) -> DesktopFiles {
    let mut files = DesktopFiles::default();
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return files,
        Err(_) => {
            files.no_access.push(dir.to_owned());
            return files;
        }
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension() != Some(OsStr::new("desktop")) {
            continue;
        }
        match fs::read(&path) {
            Ok(bytes) if is_hidden(&String::from_utf8_lossy(&bytes)) => {}
            Ok(_) => files.visible.push(path),
            Err(_) => {
                files.no_access.push(path.clone());
                files.visible.push(path);
            }
        }
    }
    files.visible.sort();
    files.no_access.sort();
    files
}

fn is_hidden(desktop_entry: &str) -> bool {
    let mut in_main_group = false;
    for line in desktop_entry.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_main_group = line == "[Desktop Entry]";
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let hides = matches!(key.trim(), "NoDisplay" | "Hidden") && value.trim() == "true";
        if in_main_group && hides {
            return true;
        }
    }
    false
}

fn desktop_owners(files: &[PathBuf]) -> Result<HashSet<String>, ProviderError> {
    if files.is_empty() {
        return Ok(HashSet::new());
    }
    let mut args = vec![OsString::from("-Qqo")];
    args.extend(files.iter().map(OsString::from));
    let output = super::run(PROGRAM, &args)?;

    let stderr = String::from_utf8_lossy(&output.stderr);
    if !output.status.success() && !is_only_unowned_files(&stderr) {
        return Err(super::failure(PROGRAM, &output.stderr));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    Ok(parse_owners(&stdout))
}

fn is_only_unowned_files(stderr: &str) -> bool {
    if stderr.trim().is_empty() {
        return false;
    }
    let mut lines = stderr.lines();
    lines.all(|line| line.starts_with(UNOWNED_FILE_ERROR))
}

fn parse_owners(text: &str) -> HashSet<String> {
    let names = text.lines().map(str::trim);
    let names = names.filter(|name| !name.is_empty());
    names.map(str::to_owned).collect()
}

fn mark_launchers(packages: &mut [Package], owners: &HashSet<String>) {
    for package in packages {
        package.has_launcher = owners.contains(&package.name);
    }
}

#[cfg(test)]
mod tests {
    use std::fs::Permissions;
    use std::os::unix::fs::PermissionsExt;

    use tempfile::TempDir;

    use super::*;

    const PACMAN_QI: &str = include_str!("../../tests/fixtures/pacman_qi.txt");

    fn names(packages: &[Package]) -> Vec<&str> {
        let names = packages.iter().map(|package| package.name.as_str());
        names.collect()
    }

    fn file_names(paths: &[PathBuf]) -> Vec<&str> {
        let names = paths.iter().filter_map(|path| path.file_name());
        names.filter_map(OsStr::to_str).collect()
    }

    fn write_entry(dir: &TempDir, name: &str, text: &str) -> PathBuf {
        let path = dir.path().join(name);
        fs::write(&path, text).unwrap();
        path
    }

    #[test]
    fn every_package_is_parsed() {
        let packages = parse_packages(PACMAN_QI);
        let expected = ["alsa-plugins", "base", "btop", "pacman", "teams-for-linux"];
        assert_eq!(names(&packages), expected);
    }

    #[test]
    fn name_version_and_size_are_read() {
        let packages = parse_packages(PACMAN_QI);
        let btop = &packages[2];
        assert_eq!(btop.version.as_deref(), Some("1.4.8-1"));
        assert_eq!(btop.size, Some(1788989));
        assert_eq!(btop.source, Source::Pacman);
        assert_eq!(btop.id, None);
        assert!(!btop.has_launcher);
    }

    #[test]
    fn version_with_an_epoch_keeps_its_colon() {
        let packages = parse_packages(PACMAN_QI);
        assert_eq!(packages[0].version.as_deref(), Some("1:1.2.12-6"));
    }

    #[test]
    fn continuation_lines_do_not_break_records() {
        let packages = parse_packages(PACMAN_QI);
        let alsa_plugins = &packages[0];
        assert_eq!(alsa_plugins.size, Some(406241));
        assert_eq!(packages[1].name, "base");
    }

    #[test]
    fn meta_package_size_is_zero_not_unknown() {
        let packages = parse_packages(PACMAN_QI);
        assert_eq!(packages[1].size, Some(0));
    }

    #[test]
    fn foreign_packages_are_listed_too() {
        let packages = parse_packages(PACMAN_QI);
        let teams = &packages[4];
        assert_eq!(teams.name, "teams-for-linux");
        assert_eq!(teams.size, Some(318022615));
    }

    #[test]
    fn missing_fields_are_unknown() {
        let text = "Name            : mystery\nInstalled Size  : a lot\n\n";
        let packages = parse_packages(text);
        assert_eq!(names(&packages), ["mystery"]);
        assert_eq!(packages[0].version, None);
        assert_eq!(packages[0].size, None);
    }

    #[test]
    fn record_without_a_name_is_skipped() {
        let text = "Version         : 1.0-1\n\nName            : real\n";
        assert_eq!(names(&parse_packages(text)), ["real"]);
    }

    #[test]
    fn sizes_use_binary_units() {
        assert_eq!(parse_size("0.00 B"), Some(0));
        assert_eq!(parse_size("725.00 B"), Some(725));
        assert_eq!(parse_size("2005.00 KiB"), Some(2053120));
        assert_eq!(parse_size("5.04 MiB"), Some(5284823));
        assert_eq!(parse_size("1.50 GiB"), Some(1610612736));
        assert_eq!(parse_size("2.00 TiB"), Some(2 * 1024_u64.pow(4)));
        assert_eq!(parse_size("5.04 MB"), None);
    }

    #[test]
    fn owners_are_a_set_of_names() {
        let owners = parse_owners("btop\nkguiaddons\nkguiaddons\n\n");
        let expected = HashSet::from(["btop".to_owned(), "kguiaddons".to_owned()]);
        assert_eq!(owners, expected);
    }

    #[test]
    fn unowned_files_are_not_a_failure() {
        let stderr = "error: No package owns /usr/share/applications/a.desktop\n\
                      error: No package owns /usr/share/applications/b.desktop\n";
        assert!(is_only_unowned_files(stderr));
        assert!(!is_only_unowned_files("error: could not open database\n"));
        assert!(!is_only_unowned_files(""));
    }

    #[test]
    fn packages_with_a_desktop_entry_are_apps() {
        let mut packages = parse_packages(PACMAN_QI);
        let owners = HashSet::from(["btop".to_owned(), "teams-for-linux".to_owned()]);
        mark_launchers(&mut packages, &owners);

        let apps = packages.iter().filter(|package| package.has_launcher);
        let apps: Vec<&str> = apps.map(|package| package.name.as_str()).collect();
        assert_eq!(apps, ["btop", "teams-for-linux"]);
    }

    #[test]
    fn hidden_desktop_entries_are_detected() {
        let no_display = "[Desktop Entry]\nName=Helper\nNoDisplay=true\n";
        let hidden = "[Desktop Entry]\nHidden = true\n";
        let shown = "[Desktop Entry]\nName=Btop\nNoDisplay=false\n";
        assert!(is_hidden(no_display));
        assert!(is_hidden(hidden));
        assert!(!is_hidden(shown));
    }

    #[test]
    fn only_the_main_group_can_hide_an_entry() {
        let entry = "[Desktop Entry]\nName=Editor\n\n[Desktop Action new]\nNoDisplay=true\n";
        assert!(!is_hidden(entry));
    }

    #[test]
    fn desktop_files_skip_hidden_entries_and_other_files() {
        let dir = TempDir::new().unwrap();
        write_entry(&dir, "btop.desktop", "[Desktop Entry]\nName=btop\n");
        write_entry(
            &dir,
            "pinentry.desktop",
            "[Desktop Entry]\nNoDisplay=true\n",
        );
        write_entry(&dir, "mimeinfo.cache", "[MIME Cache]\n");
        let nested = dir.path().join("kde4");
        fs::create_dir(&nested).unwrap();
        fs::write(nested.join("old.desktop"), "[Desktop Entry]\n").unwrap();

        let files = desktop_files(dir.path());
        assert_eq!(file_names(&files.visible), ["btop.desktop"]);
        assert!(files.no_access.is_empty());
    }

    #[test]
    fn unreadable_desktop_file_is_reported_and_kept() {
        let dir = TempDir::new().unwrap();
        let private = write_entry(&dir, "private.desktop", "[Desktop Entry]\n");

        fs::set_permissions(&private, Permissions::from_mode(0o000)).unwrap();
        let files = desktop_files(dir.path());
        fs::set_permissions(&private, Permissions::from_mode(0o600)).unwrap();

        assert_eq!(files.no_access, [private]);
        assert_eq!(files.visible, files.no_access);
    }

    #[test]
    fn unreadable_desktop_folder_is_reported() {
        let dir = TempDir::new().unwrap();
        write_entry(&dir, "btop.desktop", "[Desktop Entry]\n");

        fs::set_permissions(dir.path(), Permissions::from_mode(0o000)).unwrap();
        let files = desktop_files(dir.path());
        fs::set_permissions(dir.path(), Permissions::from_mode(0o700)).unwrap();

        assert!(files.visible.is_empty());
        assert_eq!(files.no_access, [dir.path().to_owned()]);
    }

    #[test]
    fn missing_desktop_folder_is_not_an_error() {
        let dir = TempDir::new().unwrap();
        let files = desktop_files(&dir.path().join("applications"));
        assert_eq!(files, DesktopFiles::default());
    }
}
