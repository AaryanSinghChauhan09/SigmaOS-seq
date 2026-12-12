//! seq — print a sequence of numbers.
#![forbid(unsafe_code)]

/// Options.
#[derive(Debug, Default, Clone)]
pub struct SeqOpts {
    pub sep: String,
    pub equal_width: bool,
    pub format: Option<String>,
}

fn fmt_num(v: f64, opts: &SeqOpts, width: usize) -> String {
    if let Some(f) = &opts.format {
        return sigmaos_format_float(f, v);
    }
    // integer-valued -> no decimals
    if v.fract() == 0.0 && v.abs() < 1e15 {
        let i = v as i64;
        let s = i.to_string();
        if opts.equal_width {
            let neg = s.starts_with('-');
            let digits = if neg { &s[1..] } else { &s[..] };
            if digits.len() < width {
                let pad = "0".repeat(width - digits.len());
                return if neg {
                    format!("-{pad}{digits}")
                } else {
                    format!("{pad}{digits}")
                };
            }
        }
        return s;
    }
    // %g-ish: 6 significant digits
    let mut s = format!("{:.6}", v);
    while s.contains('.') && s.ends_with('0') {
        s.pop();
    }
    if s.ends_with('.') {
        s.pop();
    }
    s
}

/// Compute the sequence values.
pub fn sequence(first: f64, inc: f64, last: f64) -> Vec<f64> {
    let mut out = Vec::new();
    if inc == 0.0 || (inc > 0.0 && first > last) || (inc < 0.0 && first < last) {
        return out;
    }
    let mut v = first;
    let mut guard = 0usize;
    loop {
        if inc > 0.0 && v > last + inc.abs() * 1e-9 {
            break;
        }
        if inc < 0.0 && v < last - inc.abs() * 1e-9 {
            break;
        }
        out.push(v);
        v += inc;
        guard += 1;
        if guard > 10_000_000 {
            break;
        }
    }
    out
}

/// Render full output string.
pub fn render(first: f64, inc: f64, last: f64, opts: &SeqOpts) -> String {
    let vals = sequence(first, inc, last);
    if vals.is_empty() {
        return String::new();
    }
    // width for -w: max formatted length
    let width = if opts.equal_width {
        vals.iter()
            .map(|v| fmt_num(*v, opts, 0).len())
            .max()
            .unwrap_or(0)
    } else {
        0
    };
    let mut out = String::new();
    for (i, v) in vals.iter().enumerate() {
        if i > 0 {
            out.push_str(&opts.sep);
        }
        out.push_str(&fmt_num(*v, opts, width));
    }
    out.push('\n');
    out
}

/// Minimal printf-style formatter supporting %f %e %g %% with optional width/precision.
fn sigmaos_format_float(f: &str, v: f64) -> String {
    // Support the common subset: %[flags][width][.prec]f/e/g
    let bytes = f.as_bytes();
    let mut i = 0;
    let mut out = String::new();
    while i < bytes.len() {
        if bytes[i] != b'%' {
            out.push(bytes[i] as char);
            i += 1;
            continue;
        }
        i += 1;
        if i < bytes.len() && bytes[i] == b'%' {
            out.push('%');
            i += 1;
            continue;
        }
        // parse spec
        let start = i;
        while i < bytes.len() && matches!(bytes[i], b'-' | b'+' | b' ' | b'#' | b'0') {
            i += 1;
        }
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        let mut prec = None;
        if i < bytes.len() && bytes[i] == b'.' {
            i += 1;
            let ps = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            prec = f[ps..i].parse::<usize>().ok();
        }
        if i >= bytes.len() {
            out.push_str(&f[start - 1..]);
            break;
        }
        let conv = bytes[i] as char;
        i += 1;
        let p = prec.unwrap_or(6);
        let s = match conv {
            'f' | 'F' => format!("{:.*}", p, v),
            'e' | 'E' => format!("{:.*e}", p, v),
            'g' | 'G' => {
                // %g: shortest of %e/%f with precision significant digits
                let s = format!("{:.*e}", p.saturating_sub(1), v);
                if let Some(epos) = s.find('e') {
                    let exp: i32 = s[epos + 1..].parse().unwrap_or(0);
                    if exp >= -4 && exp < p as i32 {
                        let fp = (p as i32 - 1 - exp).max(0) as usize;
                        format!("{:.*}", fp, v)
                    } else {
                        s
                    }
                } else {
                    s
                }
            }
            _ => format!("%{}", conv),
        };
        out.push_str(&s);
    }
    out
}
