# SigmaOS-dosfstools

dosfstools(1)-compatible mkfs.fat filesystem creator

**Status:** Implemented · stability `stable` · rust · GPL-3.0-or-later

## Component Contract

- **Provides:** `dosfstools`, `mkfs-fat`, `mkfs.fat`, `sigmaos-dosfstools`
- **Depends on:** none declared
- **Test evidence:** `cargo test: FAT12/16/32 geometry, boot sector, FAT EOC markers, fsck.fat cross-validation`
- **Next milestone:** Hardware and runtime integration

## Overview

dosfstools(1)-compatible FAT filesystem creator (`mkfs-fat`).

Creates FAT12/FAT16/FAT32 filesystem images with correct boot-sector
BPB, FAT tables (EOC markers), FSInfo + backup boot sector (FAT32),
volume label, and filesystem-type strings. Geometry (sectors/cluster,
FAT size, reserved sectors, root directory) follows dosfstools
conventions; auto-detection picks the smallest FAT type that fits.

## Usage

```sh
mkfs-fat [OPTIONS] DEVICE [SECTORS|SIZE]
  -F 12|16|32   filesystem type (default: auto)
  -n LABEL      volume label
  -S N          sectors per cluster
  -f N          number of FATs (default 2)
  -r N          root directory entries (FAT12/16)
  -v            verbose
```

Size accepts `K`/`M`/`G` suffixes; with no size argument the existing
file length is used (sparse image creation via `truncate`).

## Verification

Images are cross-validated against real `fsck.fat` (dosfstools):
`fsck.fat -n` reports no errors on FAT12/16/32 images at 1M–256M.

## License

GPL-3.0-or-later — see LICENSE.

## What's next

- Declared next milestone: Hardware and runtime integration
- Harden edge cases, extend differential tests against the reference behavior, and wire the component into the ISO image / dependent suites.
- Agent entry points: `AGENTS.md` (rules), `STATUS.md` (current state + fleet connections), `COMPONENT.toml` (contract), `wiki/` (full docs).

## See Also

- [SigmaOS](https://github.com/AaryanSinghChauhan09/SigmaOS) — fleet connector & registry
- [SigmaOS-meta](https://github.com/AaryanSinghChauhan09/SigmaOS-meta) — fleet status & agent guide
- [SigmaOS-ISO](https://github.com/AaryanSinghChauhan09/SigmaOS-ISO) — bootable images + installers

## Links

- [Repository](https://github.com/AaryanSinghChauhan09/SigmaOS-dosfstools)
- [README](../README.md) · [AGENTS](../AGENTS.md) · [COMPONENT.toml](../COMPONENT.toml)
- [SigmaOS Fleet Registry](https://github.com/AaryanSinghChauhan09/SigmaOS)
- [SigmaOS Documentation](https://github.com/AaryanSinghChauhan09/SigmaOS/wiki)
