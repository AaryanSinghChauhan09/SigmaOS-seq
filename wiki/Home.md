# SigmaOS-seq

seq(1)-compatible checksum/sequence tool

**Status:** Implemented · stability `stable` · rust · GPL-3.0-or-later

## Component Contract

- **Provides:** `seq`
- **Depends on:** none declared
- **Test evidence:** `seq integration tests green`
- **Next milestone:** Maintained

## Overview

seq(1)-compatible sequence printer — SigmaOS-native `seq`.

## Features

- `-f/--format`, `-s/--separator`, `-w/--equal-width` (getopt_long `+f:s:w`,
  no permutation, negative-number operand lookahead)
- `scan_arg` width/precision inference, `long_double_format` validation
  with GNU-exact diagnostics
- printf-style rendering for `%f %e %g %a` (incl. flags, width, precision,
  `#`, `0`, `-`, `+`, space) with locale decimal-point localization
- `%La`-style 80-bit hex-float formatting (`0x8p-3`)
- Arbitrary-precision `seq_fast` integer path (leading-zero trim,
  `inf` end value, buffered output)
- 80-bit `strtold` overflow/underflow semantics (`LDBL_MAX` boundary)
- Locale-conditional `--help` translation-bugs line

## Fidelity

Byte-identical observable behaviour vs GNU seq 9.4 is the target;
`tests/integration_test.rs` diffs stdout/stderr/exit status against the
system `seq` across a broad option matrix.

## Build & Test

```sh
cargo build
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

## License

GPL-3.0-or-later — see [LICENSE](../LICENSE).

## What's next

- Harden edge cases, extend differential tests against the reference behavior, and wire the component into the ISO image / dependent suites.
- Agent entry points: `AGENTS.md` (rules), `STATUS.md` (current state + fleet connections), `COMPONENT.toml` (contract), `wiki/` (full docs).

## See Also

- [SigmaOS](https://github.com/AaryanSinghChauhan09/SigmaOS) — fleet connector & registry
- [SigmaOS-meta](https://github.com/AaryanSinghChauhan09/SigmaOS-meta) — fleet status & agent guide
- [SigmaOS-ISO](https://github.com/AaryanSinghChauhan09/SigmaOS-ISO) — bootable images + installers

## Links

- [Repository](https://github.com/AaryanSinghChauhan09/SigmaOS-seq)
- [README](../README.md) · [AGENTS](../AGENTS.md) · [COMPONENT.toml](../COMPONENT.toml)
- [SigmaOS Fleet Registry](https://github.com/AaryanSinghChauhan09/SigmaOS)
- [SigmaOS Documentation](https://github.com/AaryanSinghChauhan09/SigmaOS/wiki)
