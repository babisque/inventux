use super::{Listing, Package, Provider, ProviderError, Source};

const PROGRAM: &str = "flatpak";
const LIST_ARGS: [&str; 3] = [
    "list",
    "--app",
    "--columns=application,name,version,size,installation",
];
const HEADER_FIRST_COLUMN: &str = "Application ID";
const DECIMAL_UNITS: [&str; 7] = ["bytes", "kB", "MB", "GB", "TB", "PB", "EB"];

pub struct Flatpak;

impl Provider for Flatpak {
    fn name(&self) -> &'static str {
        "Flatpak"
    }

    fn list(&self) -> Result<Listing, ProviderError> {
        let output = super::run(PROGRAM, &LIST_ARGS)?;
        let text = super::successful_stdout(PROGRAM, output)?;
        Ok(Listing {
            packages: parse_apps(&text),
            no_access: Vec::new(),
        })
    }
}

fn parse_apps(text: &str) -> Vec<Package> {
    text.lines().filter_map(parse_app).collect()
}

fn parse_app(line: &str) -> Option<Package> {
    let columns: Vec<&str> = line.split('\t').map(str::trim).collect();
    let [id, name, version, size, installation] = columns[..] else {
        return None;
    };
    if id.is_empty() || id == HEADER_FIRST_COLUMN {
        return None;
    }

    let name = non_empty(name).unwrap_or(id);
    Some(Package {
        name: name.to_owned(),
        id: Some(id.to_owned()),
        version: non_empty(version).map(str::to_owned),
        size: parse_size(size),
        source: Source::Flatpak {
            installation: installation.to_owned(),
        },
        has_launcher: true,
    })
}

fn non_empty(text: &str) -> Option<&str> {
    (!text.is_empty()).then_some(text)
}

fn parse_size(text: &str) -> Option<u64> {
    super::parse_size(text, &DECIMAL_UNITS, 1000)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FLATPAK_LIST: &str = include_str!("../../tests/fixtures/flatpak_list.txt");

    fn ids(packages: &[Package]) -> Vec<&str> {
        let ids = packages.iter().filter_map(|package| package.id.as_deref());
        ids.collect()
    }

    fn installation(package: &Package) -> &str {
        match &package.source {
            Source::Flatpak { installation } => installation,
            Source::Pacman => panic!("{} should come from Flatpak", package.name),
        }
    }

    #[test]
    fn every_app_is_parsed() {
        let apps = parse_apps(FLATPAK_LIST);
        let expected = [
            "org.gimp.GIMP",
            "org.mozilla.firefox",
            "com.example.NoVersion",
            "com.example.NoName",
        ];
        assert_eq!(ids(&apps), expected);
    }

    #[test]
    fn columns_are_read() {
        let apps = parse_apps(FLATPAK_LIST);
        let gimp = &apps[0];
        assert_eq!(gimp.name, "GNU Image Manipulation Program");
        assert_eq!(gimp.version.as_deref(), Some("2.10.38"));
        assert_eq!(gimp.size, Some(1_100_000_000));
        assert_eq!(installation(gimp), "system");
    }

    #[test]
    fn installation_is_kept_as_the_source() {
        let apps = parse_apps(FLATPAK_LIST);
        let installations: Vec<&str> = apps.iter().map(installation).collect();
        assert_eq!(installations, ["system", "system", "user", "user"]);
    }

    #[test]
    fn missing_version_is_unknown() {
        let apps = parse_apps(FLATPAK_LIST);
        assert_eq!(apps[2].version, None);
    }

    #[test]
    fn missing_name_falls_back_to_the_id() {
        let apps = parse_apps(FLATPAK_LIST);
        assert_eq!(apps[3].name, "com.example.NoName");
    }

    #[test]
    fn every_flatpak_app_counts_as_an_app() {
        let apps = parse_apps(FLATPAK_LIST);
        assert!(apps.iter().all(|app| app.has_launcher));
    }

    #[test]
    fn header_and_malformed_lines_are_skipped() {
        let text = "Application ID\tName\tVersion\tSize\tInstallation\n\
                    org.gimp.GIMP\tGIMP\t2.10.38\t1.1 GB\tsystem\n\
                    org.broken.App\tBroken\n\
                    \n";
        assert_eq!(ids(&parse_apps(text)), ["org.gimp.GIMP"]);
    }

    #[test]
    fn sizes_use_decimal_units() {
        assert_eq!(parse_size("512 bytes"), Some(512));
        assert_eq!(parse_size("45.2 kB"), Some(45_200));
        assert_eq!(parse_size("312.4 MB"), Some(312_400_000));
        assert_eq!(parse_size("1.1 GB"), Some(1_100_000_000));
        assert_eq!(parse_size("1.1 GiB"), None);
        assert_eq!(parse_size(""), None);
    }

    #[test]
    fn size_with_a_no_break_space_is_read() {
        assert_eq!(parse_size("312.4\u{a0}MB"), Some(312_400_000));
    }
}
