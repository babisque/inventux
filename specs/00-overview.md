# Overview

## Goal
Help an average Linux user understand what is using disk space and why.

## MVP (in order)
1. [Disks and partitions](01-disks.md)
2. [Folder sizes](02-folders.md)
3. [Installed apps](03-apps.md)
4. [Cache and leftovers](04-leftovers.md)
5. [Low space alert](05-low-space-alert.md)

## Out of scope for the MVP
Cleanup and trash, disk health (SMART), GUI, apt/dnf/Snap providers, translations.

## Constraints
- Single binary, no daemon, runs without root.
- UI stays responsive while scanning; scans can be cancelled.
- License: MIT.
