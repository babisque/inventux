# Installed apps

## Providers
- pacman: `LC_ALL=C pacman -Qi`
- Flatpak: `flatpak list --app --columns=application,name,size,installation`

## Behavior
- List name, version, installed size and source; sort by size or name.
- Default view shows apps with a `.desktop` entry; a toggle shows all packages.
- If no supported package manager is found, say which data is missing.

## Done when
Each provider parses fixture output in tests.
