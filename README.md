# SigmaOS-patch

Patch application for SigmaOS — applies unified-diff patches to a
file tree with configurable root, strip depth, and dry-run checks.

- **Category:** Base / POSIX tools
- **Language:** Rust
- **Provides:** `sigmaos-patch`

## CLI

```
sigmaos-patch [options] <patchfile>
  -d DIR        apply under DIR (default: current directory)
  -p N         strip N leading path components (default 1, a/ b/)
  --dry-run    check applicability without writing
  -R           reverse the patch
```

`--help` prints usage to stdout. `-R` is accepted by the parser but
currently reports "not yet supported" and exits — reverse application
is a documented gap.

## Build & Test

```sh
cargo build
cargo test
cargo clippy -- -D warnings
cargo fmt --check
```

Part of the SigmaOS multi-repository component ecosystem.

## See Also

- [SigmaOS](https://github.com/AaryanSinghChauhan09/SigmaOS) — fleet connector & registry
- [SigmaOS-coreutils](https://github.com/AaryanSinghChauhan09/SigmaOS-coreutils) — core text/file tools
- [SigmaOS-ISO](https://github.com/AaryanSinghChauhan09/SigmaOS-ISO) — bootable images + installers
