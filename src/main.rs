// SPDX-License-Identifier: GPL-3.0-or-later
//! CLI for the SigmaOS `seq` port — faithful to GNU coreutils seq:
//! "+f:s:w" getopt (no permutation), negative-number operand lookahead,
//! scan_arg width/precision inference, seq_fast bignum path.
#![forbid(unsafe_code)]

use sigmaos_seq::{
    all_digits, default_format, long_double_format, print_numbers, quote, scan_arg, seq_fast,
    Format, Operand,
};
use std::env;
use std::io::{self, Write};
use std::os::unix::ffi::OsStrExt;
use std::process::ExitCode;

fn prog() -> Vec<u8> {
    env::args_os()
        .next()
        .map(|s| {
            let b = s.as_bytes();
            match b.iter().rposition(|&c| c == b'/') {
                Some(i) => b[i + 1..].to_vec(),
                None => b.to_vec(),
            }
        })
        .unwrap_or_else(|| b"seq".to_vec())
}

const HELP_BODY: &str = r#"Print numbers from FIRST to LAST, in steps of INCREMENT.

Mandatory arguments to long options are mandatory for short options too.
  -f, --format=FORMAT      use printf style floating-point FORMAT
  -s, --separator=STRING   use STRING to separate numbers (default: \n)
  -w, --equal-width        equalize width by padding with leading zeroes
      --help        display this help and exit
      --version     output version information and exit

If FIRST or INCREMENT is omitted, it defaults to 1.  That is, an
omitted INCREMENT defaults to 1 even when LAST is smaller than FIRST.
The sequence of numbers ends when the sum of the current number and
INCREMENT would become greater than LAST.
FIRST, INCREMENT, and LAST are interpreted as floating point values.
INCREMENT is usually positive if FIRST is smaller than LAST, and
INCREMENT is usually negative if FIRST is greater than LAST.
INCREMENT must not be 0; none of FIRST, INCREMENT and LAST may be NaN.
FORMAT must be suitable for printing one argument of type 'double';
it defaults to %.PRECf if FIRST, INCREMENT, and LAST are all fixed point
decimal numbers with maximum precision PREC, and to %g otherwise.

GNU coreutils online help: <https://www.gnu.org/software/coreutils/>
Full documentation <https://www.gnu.org/software/coreutils/seq>
or available locally via: info '(coreutils) seq invocation'
"#;

fn help_text() -> String {
    let p = prog();
    let p = String::from_utf8_lossy(&p);
    with_translation_line(&format!(
        "Usage: {p} [OPTION]... LAST\n  or:  {p} [OPTION]... FIRST LAST\n  or:  {p} [OPTION]... FIRST INCREMENT LAST\n{HELP_BODY}"
    ))
}

fn version() -> &'static str {
    "seq (GNU coreutils) 9.4\n\
Copyright (C) 2023 Free Software Foundation, Inc.\n\
License GPLv3+: GNU GPL version 3 or later <https://gnu.org/licenses/gpl.html>.\n\
This is free software: you are free to change and redistribute it.\n\
There is NO WARRANTY, to the extent permitted by law.\n\
\n\
Written by Ulrich Drepper.\n"
}

fn try_help_bytes() -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"Try '");
    out.extend_from_slice(&prog());
    out.extend_from_slice(b" --help' for more information.\n");
    out
}

/// usage(EXIT_FAILURE): optional "prog: msg" line then Try-help.
fn usage_fail(msg: Option<&[u8]>) -> ExitCode {
    let mut err = io::stderr().lock();
    let p = prog();
    if let Some(m) = msg {
        let _ = err.write_all(&p);
        let _ = err.write_all(b": ");
        let _ = err.write_all(m);
        let _ = err.write_all(b"\n");
    }
    let _ = err.write_all(&try_help_bytes());
    ExitCode::FAILURE
}

/// error(EXIT_FAILURE,...) for format errors: message only, no try-help.
fn format_fail(msg: &[u8]) -> ExitCode {
    let mut err = io::stderr().lock();
    let p = prog();
    let _ = err.write_all(&p);
    let _ = err.write_all(b": ");
    let _ = err.write_all(msg);
    let _ = err.write_all(b"\n");
    ExitCode::FAILURE
}

/// getopt-style option failure.
fn opt_fail(msg: &[u8]) -> ExitCode {
    let mut err = io::stderr().lock();
    let p = prog();
    let _ = err.write_all(&p);
    let _ = err.write_all(b": ");
    let _ = err.write_all(msg);
    let _ = err.write_all(b"\n");
    let _ = err.write_all(&try_help_bytes());
    ExitCode::FAILURE
}

// ---- locale helpers for the conditional --help line ----

fn lc_messages_is_en() -> bool {
    let candidate = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(std::env::var_os)
        .find(|v| !v.is_empty())
        .map(|v| v.to_string_lossy().into_owned())
        .unwrap_or_else(|| "C".to_string());
    candidate.starts_with("en_") && locale_installed(&candidate)
}

fn locale_installed(name: &str) -> bool {
    use std::sync::OnceLock;
    static LIST: OnceLock<Vec<String>> = OnceLock::new();
    let list = LIST.get_or_init(|| {
        std::process::Command::new("locale")
            .arg("-a")
            .output()
            .map(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default()
    });
    let want = split_locale(name);
    list.iter()
        .map(|e| split_locale(e.trim()))
        .any(|(l, c)| l == want.0 && c == want.1)
}

fn split_locale(name: &str) -> (String, String) {
    match name.split_once('.') {
        Some((l, c)) => (l.to_string(), normalize_codeset(c)),
        None => (name.to_string(), String::new()),
    }
}

fn normalize_codeset(codeset: &str) -> String {
    codeset
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn with_translation_line(help: &str) -> String {
    if lc_messages_is_en() {
        return help.to_string();
    }
    const ANCHOR: &str = "GNU coreutils online help: <https://www.gnu.org/software/coreutils/>\n";
    help.replacen(
        ANCHOR,
        &format!("{ANCHOR}Report any translation bugs to <https://translationproject.org/team/>\n"),
        1,
    )
}

// ---- option parsing ----

const LONG_OPTS: &[(&str, bool)] = &[
    ("equal-width", false),
    ("format", true),
    ("separator", true),
    ("help", false),
    ("version", false),
];

struct Opts {
    format_str: Option<Vec<u8>>,
    separator: Vec<u8>,
    equal_width: bool,
    operands: Vec<Vec<u8>>,
}

/// Parse "+f:s:w" getopt_long. Returns Err(ExitCode) on error/early exit.
fn parse_opts(args: &[Vec<u8>]) -> Result<Opts, ExitCode> {
    let mut format_str = None;
    let mut separator = b"\n".to_vec();
    let mut equal_width = false;
    let mut operands: Vec<Vec<u8>> = Vec::new();
    let mut i = 0usize;
    let n = args.len();

    while i < n {
        let a = &args[i];
        // negative-number lookahead: '-' + '.' or digit => operand
        if a.len() >= 2 && a[0] == b'-' && (a[1] == b'.' || a[1].is_ascii_digit()) {
            break;
        }
        if a == b"--" {
            i += 1;
            break;
        }
        if a.len() > 2 && a[0] == b'-' && a[1] == b'-' {
            // long option with unique-prefix matching
            let body = &a[2..];
            let eq = body.iter().position(|&c| c == b'=');
            let name = match eq {
                Some(p) => &body[..p],
                None => body,
            };
            let attached = eq.map(|p| body[p + 1..].to_vec());
            let matches: Vec<&'static str> = LONG_OPTS
                .iter()
                .map(|(l, _)| *l)
                .filter(|l| l.as_bytes().starts_with(name))
                .collect();
            if matches.is_empty() {
                let mut m = Vec::new();
                m.extend_from_slice(b"unrecognized option '--");
                m.extend_from_slice(name);
                m.push(b'\'');
                return Err(opt_fail(&m));
            }
            if matches.len() > 1 {
                let mut m = Vec::new();
                m.extend_from_slice(b"option '--");
                m.extend_from_slice(name);
                m.extend_from_slice(b"' is ambiguous");
                for mm in &matches {
                    m.extend_from_slice(b"; possibilities: '--");
                    m.extend_from_slice(mm.as_bytes());
                    m.push(b'\'');
                }
                return Err(opt_fail(&m));
            }
            let lname = matches[0];
            let takes_arg = LONG_OPTS
                .iter()
                .find(|(l, _)| *l == lname)
                .map(|(_, r)| *r)
                .unwrap_or(false);
            match lname {
                "help" | "version" | "equal-width" if !takes_arg => {
                    if attached.is_some() {
                        let mut m = Vec::new();
                        m.extend_from_slice(
                            format!("option '--{}' doesn't allow an argument", lname).as_bytes(),
                        );
                        return Err(opt_fail(&m));
                    }
                    match lname {
                        "help" => {
                            print!("{}", help_text());
                            return Err(ExitCode::SUCCESS);
                        }
                        "version" => {
                            print!("{}", version());
                            return Err(ExitCode::SUCCESS);
                        }
                        _ => equal_width = true,
                    }
                    i += 1;
                }
                _ => {
                    // format / separator: required argument
                    let val = match attached {
                        Some(v) => v,
                        None => {
                            i += 1;
                            if i >= n {
                                let mut m = Vec::new();
                                m.extend_from_slice(
                                    format!("option '--{}' requires an argument", lname).as_bytes(),
                                );
                                return Err(opt_fail(&m));
                            }
                            args[i].clone()
                        }
                    };
                    if lname == "format" {
                        format_str = Some(val);
                    } else {
                        separator = val;
                    }
                    i += 1;
                }
            }
            continue;
        }
        if a.len() >= 2 && a[0] == b'-' {
            // short option bundle: f/s take args, w is a flag
            let mut j = 1usize;
            while j < a.len() {
                let c = a[j];
                match c {
                    b'w' => equal_width = true,
                    b'f' | b's' => {
                        let val = if j + 1 < a.len() {
                            a[j + 1..].to_vec()
                        } else {
                            i += 1;
                            if i >= n {
                                let mut m = Vec::new();
                                m.extend_from_slice(
                                    format!("option requires an argument -- '{}'", c as char)
                                        .as_bytes(),
                                );
                                return Err(opt_fail(&m));
                            }
                            args[i].clone()
                        };
                        if c == b'f' {
                            format_str = Some(val);
                        } else {
                            separator = val;
                        }
                        j = a.len();
                    }
                    _ => {
                        let mut m = Vec::new();
                        m.extend_from_slice(
                            format!("invalid option -- '{}'", c as char).as_bytes(),
                        );
                        return Err(opt_fail(&m));
                    }
                }
                j += 1;
            }
            i += 1;
            continue;
        }
        // non-option: '+' mode stops option processing
        break;
    }
    operands.extend(args[i..].iter().cloned());
    Ok(Opts {
        format_str,
        separator,
        equal_width,
        operands,
    })
}

// ---- operand scanning ----

fn do_scan(bytes: &[u8]) -> Result<Operand, ExitCode> {
    let s = std::str::from_utf8(bytes).unwrap_or("");
    match scan_arg(s) {
        Some(o) => Ok(o),
        None => {
            if sigmaos_seq::parse_long_double(s).is_some_and(|v| v.is_nan()) {
                let mut m = Vec::new();
                m.extend_from_slice(b"invalid ");
                m.extend_from_slice(&quote(b"not-a-number"));
                m.extend_from_slice(b" argument: ");
                m.extend_from_slice(&quote(bytes));
                Err(usage_fail(Some(&m)))
            } else {
                let mut m = Vec::new();
                m.extend_from_slice(b"invalid floating point argument: ");
                m.extend_from_slice(&quote(bytes));
                Err(usage_fail(Some(&m)))
            }
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<Vec<u8>> = env::args_os()
        .skip(1)
        .map(|a| a.as_bytes().to_vec())
        .collect();
    let opts = match parse_opts(&args) {
        Ok(o) => o,
        Err(code) => return code,
    };

    let operands = &opts.operands;
    let n_args = operands.len();
    if n_args < 1 {
        return usage_fail(Some(b"missing operand"));
    }
    if n_args > 3 {
        let mut m = Vec::new();
        m.extend_from_slice(b"extra operand ");
        m.extend_from_slice(&quote(&operands[3]));
        return usage_fail(Some(&m));
    }

    // format validation (format errors exit without try-help)
    let custom_fmt: Option<Format> = match &opts.format_str {
        Some(fs) => {
            let s = String::from_utf8_lossy(fs);
            match long_double_format(&s) {
                Ok(cf) => Some(Format::Custom(cf)),
                Err(msg) => return format_fail(msg.as_bytes()),
            }
        }
        None => None,
    };

    if custom_fmt.is_some() && opts.equal_width {
        return usage_fail(Some(
            b"format string may not be specified when printing equal width strings",
        ));
    }

    let stdout = io::stdout();
    let mut out = io::BufWriter::new(stdout.lock());

    let argstr = |i: usize| -> &str { std::str::from_utf8(&operands[i]).unwrap_or("") };

    // ---- fast path 1: all-digit operands ----
    let fast_step_ok = n_args != 3
        || (all_digits(argstr(1))
            && sigmaos_seq::parse_long_double(argstr(1))
                .map(|v| v > 0.0 && v <= 200.0)
                .unwrap_or(false));
    if all_digits(argstr(0))
        && (n_args == 1 || all_digits(argstr(1)))
        && (n_args < 3 || (fast_step_ok && all_digits(argstr(2))))
        && !opts.equal_width
        && opts.format_str.is_none()
        && opts.separator.len() == 1
    {
        let s1: &str = if n_args == 1 { "1" } else { argstr(0) };
        let s2: &str = argstr(n_args - 1);
        let step_v = if n_args == 3 {
            sigmaos_seq::parse_long_double(argstr(1)).unwrap_or(1.0)
        } else {
            1.0
        };
        if seq_fast(s1, s2, step_v as u64, &opts.separator, &mut out).unwrap_or(false) {
            let _ = out.flush();
            return ExitCode::SUCCESS;
        }
    }

    // ---- operand scan: LAST first, then FIRST/STEP per argc ----
    let mut first = Operand {
        value: 1.0,
        width: 1,
        precision: 0,
    };
    let mut step = Operand {
        value: 1.0,
        width: 1,
        precision: 0,
    };

    let mut last = match do_scan(&operands[0]) {
        Ok(o) => o,
        Err(c) => return c,
    };
    let mut idx = 1usize;
    if idx < n_args {
        first = last;
        last = match do_scan(&operands[idx]) {
            Ok(o) => o,
            Err(c) => return c,
        };
        idx += 1;
        if idx < n_args {
            step = last;
            if step.value == 0.0 {
                let mut m = Vec::new();
                m.extend_from_slice(b"invalid Zero increment value: ");
                m.extend_from_slice(&quote(&operands[idx - 1]));
                return usage_fail(Some(&m));
            }
            last = match do_scan(&operands[idx]) {
                Ok(o) => o,
                Err(c) => return c,
            };
        }
    }

    // ---- fast path 2: integer-valued operands ----
    if first.precision == 0
        && step.precision == 0
        && last.precision == 0
        && first.value.is_finite()
        && 0.0 <= first.value
        && 0.0 <= last.value
        && 0.0 < step.value
        && step.value <= 200.0
        && !opts.equal_width
        && opts.format_str.is_none()
        && opts.separator.len() == 1
    {
        let s1 = format!("{:.0}", first.value);
        let s2 = if !last.value.is_finite() {
            "inf".to_string()
        } else {
            format!("{:.0}", last.value)
        };
        if !s1.starts_with('-')
            && !s2.starts_with('-')
            && seq_fast(&s1, &s2, step.value as u64, &opts.separator, &mut out).unwrap_or(false)
        {
            let _ = out.flush();
            return ExitCode::SUCCESS;
        }
    }

    let fmt = custom_fmt.unwrap_or_else(|| default_format(&first, &step, &last, opts.equal_width));

    match print_numbers(
        &fmt,
        first.value,
        step.value,
        last.value,
        &opts.separator,
        &mut out,
    ) {
        Ok(()) => {
            let _ = out.flush();
            ExitCode::SUCCESS
        }
        Err(e) => {
            let _ = out.flush();
            if e.kind() == io::ErrorKind::BrokenPipe {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
    }
}
