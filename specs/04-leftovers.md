# Cache and leftovers (read-only)

## Cache and temporary files
- pacman cache (`/var/cache/pacman/pkg`), system journal, `~/.cache`, `/tmp`
- Orphan packages: `pacman -Qdtq`

## Possible leftovers
Look in `~/.config`, `~/.local/share`, `~/.local/state`, `~/.cache` and `~/.var/app`.

| Confidence | Rule |
|---|---|
| High | `~/.var/app/<id>` whose Flatpak is not installed |
| Medium | Name matches no installed package, `.desktop` entry or binary in `PATH` |
| Unknown | Anything ambiguous |

## Behavior
- Show size, path, last modified date, confidence and the reason.
- Never call an item "safe to delete".
- Maintain an ignore list in code for desktop, shell and system folders.
- Apps installed outside package managers (AppImage, cargo, npm) can cause false positives.

## Done when
Tests with a fake home and a fake package list cover every confidence level.
