# Low space alert

## Behavior
- `inventux check`: exit 0 when fine, 1 when any filesystem is low, 2 on error.
- Low means over 90% used or under 10 GiB free. Both are configurable by flags.
- `--notify` sends a desktop notification with `notify-send`, once per crossing.
- `inventux alert enable|disable` manages a systemd user timer (hourly).
- Without systemd or `notify-send`, explain what is missing; `check` still works.

## Allowed writes
Only the two units in `~/.config/systemd/user/` and a state file in `$XDG_STATE_HOME/inventux/`.
