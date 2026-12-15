// SPDX-License-Identifier: GPL-3.0-or-later
//! Integration tests for the SigmaOS `seq` port (AAA pattern).
//!
//! Unit-level coverage of operand scanning, format validation,
//! printf-style rendering, and the seq_fast integer path; plus
//! binary-level tests that diff `sigmaos-seq` against the system
//! GNU `seq` byte-for-byte (stdout, stderr, and exit status).

use sigmaos_seq::{
    all_digits, default_format, format_value, long_double_format, parse_long_double, quote,
    scan_arg, seq_fast, Format, Operand, INT_MAX,
};
use std::process::{Command, Output, Stdio};

fn op(value: f64, width: usize, precision: i64) -> Operand {
    Operand {
        value,
        width,
        precision,
    }
}

// ---------------------------------------------------------------------------
// parse_long_double
// ---------------------------------------------------------------------------

#[test]
fn parses_decimal_forms() {
    // Arrange & Act & Assert
    assert_eq!(parse_long_double("3").unwrap(), 3.0);
    assert_eq!(parse_long_double("  +3.5").unwrap(), 3.5);
    // trailing whitespace is rejected (xstrtold requires full consumption)
    assert!(parse_long_double("3 ").is_none());
    assert_eq!(parse_long_double(".5").unwrap(), 0.5);
    assert_eq!(parse_long_double("5.").unwrap(), 5.0);
    assert_eq!(parse_long_double("1e3").unwrap(), 1000.0);
    assert_eq!(parse_long_double("-2.5e-1").unwrap(), -0.25);
}

#[test]
fn parses_hex_and_special() {
    // Arrange & Act & Assert
    assert_eq!(parse_long_double("0x10").unwrap(), 16.0);
    assert_eq!(parse_long_double("0x1.8p1").unwrap(), 3.0);
    assert_eq!(parse_long_double("inf").unwrap(), f64::INFINITY);
    assert_eq!(parse_long_double("-INF").unwrap(), f64::NEG_INFINITY);
    assert!(parse_long_double("nan").unwrap().is_nan());
    assert!(parse_long_double("bogus").is_none());
    assert!(parse_long_double("").is_none());
}

#[test]
fn rejects_long_double_overflow() {
    // strtold overflow -> HUGE_VALL + ERANGE -> invalid argument
    assert!(parse_long_double("1e99999999999999999999").is_none());
    assert!(parse_long_double("0x1p99999").is_none());
    assert!(parse_long_double("9e4932").is_none());
    // ...but finite-in-80-bit values beyond f64 range are accepted
    assert_eq!(parse_long_double("1e309").unwrap(), f64::INFINITY);
    assert_eq!(parse_long_double("1e4932").unwrap(), f64::INFINITY);
    // underflow is accepted
    assert_eq!(parse_long_double("1e-99999999999999999999").unwrap(), 0.0);
    assert_eq!(parse_long_double("0x1p-99999").unwrap(), 0.0);
}

// ---------------------------------------------------------------------------
// scan_arg
// ---------------------------------------------------------------------------

#[test]
fn scan_arg_integers_get_zero_precision() {
    // Arrange & Act & Assert
    let o = scan_arg("42").unwrap();
    assert_eq!(o.value, 42.0);
    assert_eq!(o.precision, 0);
    assert_eq!(o.width, 2);
}

#[test]
fn scan_arg_decimals_infer_precision() {
    // Arrange & Act & Assert
    let o = scan_arg("1.25").unwrap();
    assert_eq!(o.precision, 2);
    let o = scan_arg("0.001").unwrap();
    assert_eq!(o.precision, 3);
    let o = scan_arg("1e-3").unwrap();
    // no '.' and no 'p' -> precision starts 0, then += -exponent
    assert_eq!(o.precision, 3);
}

#[test]
fn scan_arg_rejects_bad_input() {
    // Arrange & Act & Assert
    assert!(scan_arg("notanumber").is_none());
    assert!(scan_arg("nan").is_none());
}

// ---------------------------------------------------------------------------
// long_double_format
// ---------------------------------------------------------------------------

#[test]
fn format_validation_accepts_valid() {
    // Arrange & Act & Assert
    let f = long_double_format("%g").unwrap();
    assert_eq!(f.prefix, "");
    assert_eq!(f.conv, 'g');
    let f = long_double_format("pre%.2fpost%%").unwrap();
    assert_eq!(f.prefix, "pre");
    assert_eq!(f.suffix, "post%");
    assert_eq!(f.prec, Some(2));
}

#[test]
fn format_validation_errors_match_gnu() {
    // Arrange & Act & Assert
    assert_eq!(
        long_double_format("%d").unwrap_err(),
        "format ‘%d’ has unknown %d directive"
    );
    assert_eq!(long_double_format("%").unwrap_err(), "format ‘%’ ends in %");
    assert_eq!(
        long_double_format("abc").unwrap_err(),
        "format ‘abc’ has no % directive"
    );
    assert_eq!(
        long_double_format("%f %f").unwrap_err(),
        "format ‘%f %f’ has too many % directives"
    );
}

// ---------------------------------------------------------------------------
// default_format
// ---------------------------------------------------------------------------

#[test]
fn default_format_picks_precision() {
    // Arrange
    let a = op(1.0, 1, 0);
    let b = op(1.0, 1, 0);
    let c = op(5.0, 1, 0);
    // Act
    let f = default_format(&a, &b, &c, false);
    // Assert
    assert!(matches!(f, Format::Prec(0)));

    // prec comes from FIRST and STEP only; LAST.precision only
    // gates the INT_MAX -> %g fallback (seq.c get_default_format)
    let c2 = op(5.5, 3, 1);
    let f2 = default_format(&a, &b, &c2, false);
    assert!(matches!(f2, Format::Prec(0)));

    // exponent input -> %g
    let c3 = op(5.0, 1, INT_MAX);
    let f3 = default_format(&a, &b, &c3, false);
    assert!(matches!(f3, Format::G));
}

// ---------------------------------------------------------------------------
// format_value (printf semantics)
// ---------------------------------------------------------------------------

#[test]
fn fixed_precision_formatting() {
    // Arrange
    let f = Format::Prec(2);
    // Act & Assert
    assert_eq!(format_value(&f, 1.5), "1.50");
    assert_eq!(format_value(&f, -0.25), "-0.25");
}

#[test]
fn g_format_strips_fraction_zeros_only() {
    // Arrange
    let f = Format::G;
    // Act & Assert — integer trailing zeros must survive
    assert_eq!(format_value(&f, 100.0), "100");
    assert_eq!(format_value(&f, 1.5), "1.5");
    assert_eq!(format_value(&f, 1234567.0), "1.23457e+06");
    assert_eq!(format_value(&f, 0.0001), "0.0001");
    assert_eq!(format_value(&f, 0.00001), "1e-05");
}

#[test]
fn custom_format_flags() {
    // Arrange
    // two directives -> err
    assert!(long_double_format("%10.2f|%e").is_err());
    let f = Format::Custom(long_double_format("[%08.1f]").unwrap());
    // Act & Assert
    assert_eq!(format_value(&f, 3.25), "[000003.2]");
    let f2 = Format::Custom(long_double_format("%+.0f").unwrap());
    assert_eq!(format_value(&f2, 2.0), "+2");
}

#[test]
fn hex_float_format_uses_ldbl_style() {
    // Arrange — GNU seq prints %La: leading hex digit 8-F, p-exponent E-3
    let f = Format::Custom(long_double_format("%a").unwrap());
    // Act & Assert
    assert_eq!(format_value(&f, 1.0), "0x8p-3");
    assert_eq!(format_value(&f, 2.0), "0x8p-2");
    assert_eq!(format_value(&f, 3.0), "0xcp-2");
}

// ---------------------------------------------------------------------------
// seq_fast
// ---------------------------------------------------------------------------

#[test]
fn seq_fast_prints_range() {
    // Arrange
    let mut buf = Vec::new();
    // Act
    let done = seq_fast("1", "5", 1, b"\n", &mut buf).unwrap();
    // Assert
    assert!(done);
    assert_eq!(buf, b"1\n2\n3\n4\n5\n");
}

#[test]
fn seq_fast_handles_leading_zeros_and_step() {
    // Arrange
    let mut buf = Vec::new();
    // Act
    seq_fast("007", "013", 3, b",", &mut buf).unwrap();
    // Assert
    assert_eq!(buf, b"7,10,13\n");
}

#[test]
fn seq_fast_declines_when_empty() {
    // Arrange
    let mut buf = Vec::new();
    // Act
    let done = seq_fast("9", "3", 1, b"\n", &mut buf).unwrap();
    // Assert
    assert!(!done);
    assert!(buf.is_empty());
}

#[test]
fn all_digits_helper() {
    // Arrange & Act & Assert
    assert!(all_digits("123"));
    assert!(!all_digits("12a"));
    assert!(!all_digits(""));
    assert!(!all_digits("-1"));
}

// ---------------------------------------------------------------------------
// quote (locale_quoting_style)
// ---------------------------------------------------------------------------

#[test]
fn quote_wraps_in_locale_quotes() {
    // Arrange & Act & Assert — C locale uses '...'
    let q = quote(b"abc");
    assert!(q.starts_with(b"'") || q.starts_with("\u{2018}".as_bytes()));
    assert!(q.ends_with(b"'") || q.ends_with("\u{2019}".as_bytes()));
}

// ---------------------------------------------------------------------------
// Binary-level differential tests vs GNU seq
// ---------------------------------------------------------------------------

fn seq_shim_dir() -> std::path::PathBuf {
    static SHIM: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    SHIM.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("sigmaos-seq-shim-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let link = dir.join("seq");
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_seq"), &link).unwrap();
        dir
    })
    .clone()
}

fn gnu_shim_dir() -> std::path::PathBuf {
    static SHIM: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    SHIM.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("sigmaos-gnu-seq-shim-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let link = dir.join("seq");
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink("/usr/bin/seq", &link).unwrap();
        dir
    })
    .clone()
}

fn shimmed_path(first: &std::path::Path) -> String {
    format!("{}:/usr/bin:/bin", first.display())
}

fn sys_seq(args: &[&str]) -> Output {
    let shim = gnu_shim_dir();
    Command::new("seq")
        .args(args)
        .env("PATH", shimmed_path(&shim))
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .unwrap()
}

fn our_seq(args: &[&str]) -> Output {
    let shim = seq_shim_dir();
    Command::new("seq")
        .args(args)
        .env("PATH", shimmed_path(&shim))
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .unwrap()
}

fn assert_same(args: &[&str]) {
    let gnu = sys_seq(args);
    let ours = our_seq(args);
    assert_eq!(
        gnu.status.code(),
        ours.status.code(),
        "exit code differs for {args:?}: gnu={:?} ours={:?}",
        gnu.status.code(),
        ours.status.code()
    );
    assert_eq!(
        gnu.stdout,
        ours.stdout,
        "stdout differs for {args:?}\ngnu: {:?}\nours: {:?}",
        String::from_utf8_lossy(&gnu.stdout),
        String::from_utf8_lossy(&ours.stdout)
    );
    assert_eq!(
        gnu.stderr,
        ours.stderr,
        "stderr differs for {args:?}\ngnu: {:?}\nours: {:?}",
        String::from_utf8_lossy(&gnu.stderr),
        String::from_utf8_lossy(&ours.stderr)
    );
}

#[test]
fn differential_basic_sequences() {
    for args in [
        vec!["5"],
        vec!["1", "5"],
        vec!["1", "2", "10"],
        vec!["0.5", "0.25", "2"],
        vec!["-5", "-1"],
        vec!["2", "-1", "0"],
        vec!["1", "10", "100"],
        vec!["-1", "1"],
        vec!["1000000"],
        vec!["0.1", "0.1", "0.5"],
        vec!["1e-3", "1e-3", "3e-3"],
        vec!["0.000001", "0.000001", "0.000003"],
        vec!["3", "-1", "-3"],
        vec!["0x10"],
        vec!["1e2"],
        vec!["1E2"],
        vec!["5."],
        vec!["+3"],
        vec!["007", "013"],
        vec!["-w", "8", "3"],
        vec!["-w", "8", "10"],
        vec!["-w", "1", "0.5", "2"],
        vec!["-s,", "3"],
        vec!["-s", "", "3"],
        vec!["-s", "::", "1", "0.5", "2"],
        vec!["--separator=|", "3"],
        vec!["--equal-width", "5"],
        vec!["-f", "%g", "3"],
        vec!["-f", "%.2f", "3"],
        vec!["-f", "%e", "3"],
        vec!["-f", "%10.3g", "20"],
        vec!["-f", "%a", "3"],
        vec!["-f", "%A", "2"],
        vec!["-f", "%.3a", "2"],
        vec!["-f", "%#a", "2"],
        vec!["-f", "%+.1f", "3"],
        vec!["-f", "% d", "3"],
        vec!["-f", "%#g", "3"],
        vec!["-f", "%010.2f", "3"],
        vec!["-f", "[%8.1f]", "3"],
        vec!["-f", "%.0e", "300"],
        vec!["-f", "%-8.2e", "2"],
        vec!["--format=%g", "2"],
        vec!["--", "-3"],
        vec!["-", "2"],
    ] {
        assert_same(&args);
    }
}

#[test]
fn differential_error_paths() {
    for args in [
        vec![],
        vec!["1", "2", "3", "4"],
        vec!["x"],
        vec!["nan", "3"],
        vec!["1", "0", "3"],
        vec!["1", "-0.0", "3"],
        vec!["-f", "%d", "3"],
        vec!["-f", "%", "3"],
        vec!["-f", "abc", "3"],
        vec!["-f", "%f %f", "3"],
        vec!["-f", "%g", "-w", "3"],
        vec!["--bogus", "3"],
        vec!["-z", "3"],
        vec!["-f"],
        vec!["--format"],
        vec!["--separator"],
        vec!["1e99999999999999999999"],
        vec!["0x1p99999"],
        vec!["-f", "%10.3g", "-w", "5"],
    ] {
        assert_same(&args);
    }
}

#[test]
fn differential_help_version() {
    // --help/--version must match GNU byte-for-byte under C locale
    for args in [vec!["--help"], vec!["--version"], vec!["-w", "--help"]] {
        assert_same(&args);
    }
}

#[test]
fn differential_out_of_range_and_empty() {
    for args in [
        vec!["5", "1"],
        vec!["1", "-1", "5"],
        vec!["0", "1", "-1"],
        vec!["-w", "-3", "-9"],
    ] {
        assert_same(&args);
    }
}
