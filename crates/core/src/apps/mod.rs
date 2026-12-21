mod flatpak;
mod pacman;

use std::cmp::Ordering;
use std::ffi::OsStr;
use std::io;
use std::path::PathBuf;
use std::process::{Command, Output};

pub use flatpak::Flatpak;
pub use pacman::Pacman;

#[derive(Debug, thiserror::Error)]
pub enum ProviderError {
    #[error("not installed")]
    NotInstalled,
    #[error("could not run {program}: {error}")]
    NotRunnable {
        program: &'static str,
        error: io::Error,
    },
    #[error("{program} failed: {stderr}")]
    Failed {
        program: &'static str,
        stderr: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    pub name: String,
    pub id: Option<String>,
    pub version: Option<String>,
    pub size: Option<u64>,
    pub source: Source,
    pub has_launcher: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    Pacman,
    Flatpak { installation: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortBy {
    Size,
    Name,
}

#[derive(Debug, Default)]
pub struct Listing {
    pub packages: Vec<Package>,
    pub no_access: Vec<PathBuf>,
}

#[derive(Debug, Default)]
pub struct Inventory {
    pub packages: Vec<Package>,
    pub reports: Vec<Report>,
}

#[derive(Debug)]
pub struct Report {
    pub provider: &'static str,
    pub state: ProviderState,
}

#[derive(Debug)]
pub enum ProviderState {
    Listed { no_access: Vec<PathBuf> },
    NotInstalled,
    Failed(ProviderError),
}

pub trait Provider {
    fn name(&self) -> &'static str;
    fn list(&self) -> Result<Listing, ProviderError>;
}

pub fn list() -> Inventory {
    collect(&[&Pacman, &Flatpak])
}

pub fn sort(packages: &mut [Package], by: SortBy) {
    match by {
        SortBy::Size => packages.sort_by(largest_first),
        SortBy::Name => packages.sort_by(by_name),
    }
}

fn collect(providers: &[&dyn Provider]) -> Inventory {
    let mut inventory = Inventory::default();
    for provider in providers {
        let state = match provider.list() {
            Ok(listing) => {
                inventory.packages.extend(listing.packages);
                ProviderState::Listed {
                    no_access: listing.no_access,
                }
            }
            Err(ProviderError::NotInstalled) => ProviderState::NotInstalled,
            Err(error) => ProviderState::Failed(error),
        };
        inventory.reports.push(Report {
            provider: provider.name(),
            state,
        });
    }
    inventory
}

fn largest_first(a: &Package, b: &Package) -> Ordering {
    let by_size = b.size.cmp(&a.size);
    by_size.then_with(|| by_name(a, b))
}

fn by_name(a: &Package, b: &Package) -> Ordering {
    let a_name = a.name.to_lowercase();
    let b_name = b.name.to_lowercase();
    a_name.cmp(&b_name).then_with(|| a.source.cmp(&b.source))
}

fn run<A: AsRef<OsStr>>(program: &'static str, args: &[A]) -> Result<Output, ProviderError> {
    let output = Command::new(program).args(args).env("LC_ALL", "C").output();
    output.map_err(|error| spawn_error(program, error))
}

fn spawn_error(program: &'static str, error: io::Error) -> ProviderError {
    match error.kind() {
        io::ErrorKind::NotFound => ProviderError::NotInstalled,
        _ => ProviderError::NotRunnable { program, error },
    }
}

fn successful_stdout(program: &'static str, output: Output) -> Result<String, ProviderError> {
    if !output.status.success() {
        return Err(failure(program, &output.stderr));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn failure(program: &'static str, stderr: &[u8]) -> ProviderError {
    let stderr = String::from_utf8_lossy(stderr);
    ProviderError::Failed {
        program,
        stderr: stderr.trim().to_owned(),
    }
}

fn parse_size(text: &str, units: &[&str], base: u64) -> Option<u64> {
    let mut parts = text.split_whitespace();
    let number: f64 = parts.next()?.parse().ok()?;
    let unit = parts.next()?;
    if parts.next().is_some() {
        return None;
    }

    let power = units.iter().position(|known| *known == unit)?;
    let multiplier = base.checked_pow(power as u32)?;
    let bytes = number * multiplier as f64;
    Some(bytes.round() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeProvider {
        name: &'static str,
        result: fn() -> Result<Listing, ProviderError>,
    }

    impl Provider for FakeProvider {
        fn name(&self) -> &'static str {
            self.name
        }

        fn list(&self) -> Result<Listing, ProviderError> {
            (self.result)()
        }
    }

    fn package(name: &str, size: Option<u64>, source: Source) -> Package {
        Package {
            name: name.to_owned(),
            id: None,
            version: None,
            size,
            source,
            has_launcher: false,
        }
    }

    fn flatpak_source(installation: &str) -> Source {
        Source::Flatpak {
            installation: installation.to_owned(),
        }
    }

    fn names(packages: &[Package]) -> Vec<&str> {
        let names = packages.iter().map(|package| package.name.as_str());
        names.collect()
    }

    fn one_package() -> Result<Listing, ProviderError> {
        let listing = Listing {
            packages: vec![package("btop", Some(10), Source::Pacman)],
            no_access: vec![PathBuf::from("/usr/share/applications")],
        };
        Ok(listing)
    }

    fn not_installed() -> Result<Listing, ProviderError> {
        Err(ProviderError::NotInstalled)
    }

    fn broken() -> Result<Listing, ProviderError> {
        Err(failure("flatpak", b"error: no installation\n"))
    }

    #[test]
    fn missing_provider_is_not_an_error() {
        let pacman = FakeProvider {
            name: "pacman",
            result: one_package,
        };
        let flatpak = FakeProvider {
            name: "Flatpak",
            result: not_installed,
        };
        let inventory = collect(&[&pacman, &flatpak]);

        assert_eq!(names(&inventory.packages), ["btop"]);
        assert_eq!(inventory.reports[1].provider, "Flatpak");
        assert!(matches!(
            inventory.reports[1].state,
            ProviderState::NotInstalled
        ));
    }

    #[test]
    fn failed_provider_is_reported_and_the_others_are_still_listed() {
        let flatpak = FakeProvider {
            name: "Flatpak",
            result: broken,
        };
        let pacman = FakeProvider {
            name: "pacman",
            result: one_package,
        };
        let inventory = collect(&[&flatpak, &pacman]);

        assert_eq!(names(&inventory.packages), ["btop"]);
        let ProviderState::Failed(error) = &inventory.reports[0].state else {
            panic!("the Flatpak provider should have failed");
        };
        assert_eq!(error.to_string(), "flatpak failed: error: no installation");
    }

    #[test]
    fn paths_without_access_are_kept_in_the_report() {
        let pacman = FakeProvider {
            name: "pacman",
            result: one_package,
        };
        let inventory = collect(&[&pacman]);
        let ProviderState::Listed { no_access } = &inventory.reports[0].state else {
            panic!("pacman should have listed its packages");
        };
        assert_eq!(no_access, &[PathBuf::from("/usr/share/applications")]);
    }

    #[test]
    fn sort_by_size_puts_largest_first_and_unknown_last() {
        let mut packages = vec![
            package("unknown", None, Source::Pacman),
            package("small", Some(10), Source::Pacman),
            package("large", Some(500), Source::Pacman),
            package("also small", Some(10), Source::Pacman),
        ];
        sort(&mut packages, SortBy::Size);
        assert_eq!(
            names(&packages),
            ["large", "also small", "small", "unknown"]
        );
    }

    #[test]
    fn sort_by_name_ignores_case_and_then_uses_the_source() {
        let mut packages = vec![
            package("firefox", Some(1), flatpak_source("user")),
            package("GIMP", Some(1), Source::Pacman),
            package("firefox", Some(1), Source::Pacman),
            package("btop", Some(1), Source::Pacman),
        ];
        sort(&mut packages, SortBy::Name);
        assert_eq!(names(&packages), ["btop", "firefox", "firefox", "GIMP"]);
        assert_eq!(packages[1].source, Source::Pacman);
    }

    #[test]
    fn missing_command_means_not_installed() {
        let error = spawn_error("flatpak", io::ErrorKind::NotFound.into());
        assert!(matches!(error, ProviderError::NotInstalled));

        let error = spawn_error("flatpak", io::ErrorKind::PermissionDenied.into());
        assert!(matches!(error, ProviderError::NotRunnable { .. }));
    }

    #[test]
    fn size_needs_a_number_and_a_known_unit() {
        let units = ["B", "KiB"];
        assert_eq!(parse_size("1.50 KiB", &units, 1024), Some(1536));
        assert_eq!(parse_size("1.50", &units, 1024), None);
        assert_eq!(parse_size("1.50 MiB", &units, 1024), None);
        assert_eq!(parse_size("many B", &units, 1024), None);
        assert_eq!(parse_size("1 KiB extra", &units, 1024), None);
    }
}
