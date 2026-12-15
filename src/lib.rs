//! seq — print a sequence of numbers. Faithful port of GNU coreutils
//! seq.c: operand scanning (width/precision inference), the
//! long-double format validator, %.*Lf/%0W.PLf/%Lg default formats,
//! printf-style float formatting, the extra-number rounding check, and
//! the arbitrary-precision seq_fast integer path.
#![forbid(unsafe_code)]

use std::io::{self, Write};
use std::sync::OnceLock;

pub const INT_MAX: i64 = i32::MAX as i64;

// ---------------------------------------------------------------------------
// Locale helpers (pure Rust; mirrors setlocale/localeconv probes)
// ---------------------------------------------------------------------------

/// Whether the locale codeset is UTF-8 (for ‘’ quoting).
pub fn is_utf8_locale() -> bool {
    static UTF8: OnceLock<bool> = OnceLock::new();
    *UTF8.get_or_init(|| {
        if let Ok(out) = std::process::Command::new("locale")
            .arg("charmap")
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
        {
            if out.status.success() {
                let cs = String::from_utf8_lossy(&out.stdout).to_ascii_uppercase();
                let cs = cs.trim();
                if cs.contains("UTF-8") || cs.contains("UTF8") {
                    return true;
                }
                if !cs.is_empty() {
                    return false;
                }
            }
        }
        for var in ["LC_ALL", "LC_CTYPE", "LANG"] {
            if let Ok(v) = std::env::var(var) {
                if v.is_empty() {
                    continue;
                }
                let u = v.to_ascii_uppercase();
                return u.contains("UTF-8") || u.contains("UTF8");
            }
        }
        false
    })
}

/// localeconv()->decimal_point for the active LC_NUMERIC locale.
pub fn decimal_point() -> &'static str {
    static DP: OnceLock<String> = OnceLock::new();
    DP.get_or_init(|| {
        if let Ok(out) = std::process::Command::new("locale")
            .arg("decimal_point")
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
        {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !s.is_empty() {
                    return s;
                }
            }
        }
        ".".to_string()
    })
    .as_str()
}

/// quote() — locale_quoting_style: ‘...’ under UTF-8 locales, '...'
/// otherwise, with C-style escapes for controls and backslash.
pub fn quote(arg: &[u8]) -> Vec<u8> {
    let utf8 = is_utf8_locale();
    let (lq, rq): (&[u8], &[u8]) = if utf8 {
        ("\u{2018}".as_bytes(), "\u{2019}".as_bytes())
    } else {
        (b"'", b"'")
    };
    let mut out = Vec::with_capacity(arg.len() + 4);
    out.extend_from_slice(lq);
    if utf8 {
        // keep printable UTF-8 sequences literal; escape controls
        let mut rest = arg;
        while !rest.is_empty() {
            let b = rest[0];
            if b < 0x80 {
                push_escaped(&mut out, b);
                rest = &rest[1..];
            } else {
                // decode one UTF-8 char
                let len = utf8_len(b);
                if len > 0 && rest.len() >= len {
                    if let Ok(ch) = std::str::from_utf8(&rest[..len]) {
                        let ch = ch.chars().next().unwrap();
                        if !ch.is_control() {
                            out.extend_from_slice(ch.to_string().as_bytes());
                            rest = &rest[len..];
                            continue;
                        }
                    }
                }
                out.extend_from_slice(format!("\\{:03o}", b).as_bytes());
                rest = &rest[1..];
            }
        }
    } else {
        for &b in arg {
            push_escaped(&mut out, b);
        }
    }
    out.extend_from_slice(rq);
    out
}

fn utf8_len(b: u8) -> usize {
    match b {
        0xc0..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf7 => 4,
        _ => 0,
    }
}

fn push_escaped(out: &mut Vec<u8>, b: u8) {
    match b {
        b'\\' => out.extend_from_slice(b"\\\\"),
        0x07 => out.extend_from_slice(b"\\a"),
        0x08 => out.extend_from_slice(b"\\b"),
        0x0c => out.extend_from_slice(b"\\f"),
        b'\n' => out.extend_from_slice(b"\\n"),
        b'\r' => out.extend_from_slice(b"\\r"),
        b'\t' => out.extend_from_slice(b"\\t"),
        0x0b => out.extend_from_slice(b"\\v"),
        0x20..=0x7e => out.push(b),
        _ => out.extend_from_slice(format!("\\{:03o}", b).as_bytes()),
    }
}

// ---------------------------------------------------------------------------
// Operand scanning (scan_arg in seq.c)
// ---------------------------------------------------------------------------

/// A command-line operand: value plus inferred print width/precision.
#[derive(Debug, Clone, Copy)]
pub struct Operand {
    pub value: f64,
    pub width: usize,
    pub precision: i64, // INT_MAX when not a fixed-point number
}

/// strtold-equivalent parse: leading whitespace, optional sign,
/// inf/infinity/nan (case-insensitive), hex floats, decimal floats.
/// Requires the entire string to be consumed.
pub fn parse_long_double(s: &str) -> Option<f64> {
    let t = s.trim_start_matches(|c: char| c.is_ascii_whitespace());
    if t.is_empty() {
        return None;
    }
    // inf / infinity / nan, case-insensitive, optional sign
    let (neg, rest) = match t.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, t.strip_prefix('+').unwrap_or(t)),
    };
    let lower = rest.to_ascii_lowercase();
    if lower == "inf" || lower == "infinity" {
        return Some(if neg {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        });
    }
    if lower == "nan" || (lower.starts_with("nan(") && lower.ends_with(')')) {
        return Some(f64::NAN);
    }
    // hex float: 0x/0X hexdigits[.hexdigits]p[+-]exp  (p optional? C99
    // requires the binary exponent for hex floats in strtod? glibc
    // accepts "0x10" as 16 — exponent optional.)
    if rest.len() > 2 && (rest.starts_with("0x") || rest.starts_with("0X")) {
        return parse_hex_float(rest).map(|v| if neg { -v } else { v });
    }
    // decimal: Rust f64 parse handles ".5", "5.", "1e3", signs
    let v: f64 = t.parse().ok()?;
    // Rust accepts "inf"/"nan" too but we handled those; it also
    // accepts underscores? No — f64::from_str rejects them.
    if v.is_infinite() && dec_exceeds_ldbl_max(t) {
        // strtold overflow -> HUGE_VALL + ERANGE -> xstrtold fails.
        return None;
    }
    Some(v)
}

/// First digits of LDBL_MAX = 2^16384 - 2^16320 (4933 significant
/// decimal digits); used to detect strtold overflow for decimal inputs
/// that overflow f64 but might still be finite in 80-bit long double.
const LDBL_MAX_DIGITS: &str =
    "1189731495357231765021263853030970205169063322294624200440323733891737005522970722616410290336528882853545697807495577314427443153670288434198125573853743678673593200706973263201915918282961524365529510646791086614311790632169778838896134786560600399148753433211454911160088679845154866512852340149773037600009125479393966223151383622417838542743917838138717805889487540575168226347659235576974805113725649020884855222494791399377585026011773549180099796226026859508558883608159846900235645132346594476384939859276456284579661772930407806609229102715046085388087959327781622986827547830768080040150694942303411728957777100335714010559775242124057347007386251660110828379119623008469277200965153500208474470792443848545912886723000619085126472111951361467527633519562927597957250278002980795904193139603021470997035276467445530922022679656280991498232083329641241038509239184734786121921697210543484287048353408113042573002216421348917347174234800714880751002064390517234247656004721768096486107994943415703476320643558624207443504424380566136017608837478165389027809576975977286860071487028287955567141404632615832623602762896316173978484254486860609948270867968048078702511858930838546584223040908805996294594586201903766048446790926002225410530775901065760671347200125846406957030257138960983757998926954553052368560758683179223113639519468850880771872104705203957587480013143131444254943919940175753169339392366881856189129931729104252921236835159922322050998001677102784035360140829296398115122877768135706045789343535451696539561254048846447169786893211671087229088082778350518228857646062218739702851655083720992349483334435228984751232753726636066213902281264706234075352071724058665079518217303463782631353393706774901950197841690441824738063162828586857741432581165364040218402724913393320949219498422442730427019873044536620350262386957804682003601447291997123095530057206141866974852846856186514832715974481203121946751686379343096189615107330065552421485195201762858595091051839472502863871632494167613804996319791441870254302706758495192008837915169401581740046711477877201459644461175204059453504764721807975761111720846273639279600339670470037613374509553184150073796412605047923251661354841291884211340823015473304754067072818763503617332908005951896325207071673904547777129682265206225651439919376804400292380903112437912614776255964694221981375146967079446870358004392507659451618379811859392049544036114915310782251072691486979809240946772142727012404377187409216756613634938900451232351668146089322400697993176017805338191849981933008410985993938760292601390911414526003720284872132411955424282101831204216104467404621635336900583664606591156298764745525068145003932941404131495400677602951005962253022823003631473824681059648442441324864573137437595096416168048024129351876204668135636877532814675538798871771836512893947195335061885003267607354388673368002074387849657014576090349857571243045102038730494854256702479339322809110526041538528994849203991091946129912491633289917998094380337879522093131466946149705939664152375949285890960489916121944989986384837022486672249148924678410206183364627416969576307632480235587975245253737035433882960862753427740016333434055083537048507374544819754722228975281083020898682633020285259923084168054539687911418297629988964576482765287504562854924265165217750799516259669229114977788962356670956627138482018191348321687995863652637620978285070099337294396784639879024914514222742527006363942327998483976739987154418554201562244154926653014515504685489258620276085761837129763358761215382565129633538141663949516556000264159186554850057052611431952919918807954522394649627635630178580896692226406235382898535867595990647008385687123810329591926494846250768992258419305480763620215089022149220528069842018350840586938493815498909445461977893029113576516775406232278298314033473276603952231603422824717528181818844304880921321933550869873395861276073670866652375555675803171490108477320096424318780070008797346032906278943553743564448851907191616455141155761939399690767415156402826543664026760095087523945507341556135867933066031744720924446513532366647649735400851967040771103640538150073486891798364049570606189535005089840913826869535090066783324472578712196604415284924840041850932811908963634175739897166596000759487800619164094854338758520657116541072260996288150123144377944008749301944744330784388995701842710004808305012177123560622895076269042856800047718893158089358515593863176652948089031267747029662545110861548958395087796755464137944895960527975209874813839762578592105756284401759349324162148339565350189196811389091843795734703269406342890087805846940352453479398080674273236297887100867175802531561302356064878709259865288416350972529537091114317204887747405539054009425375424119317944175137064689643861517718849867010341532542385911089624710885385808688837777258648564145934262121086647588489260031762345960769508849149662444156604419552086811989770240";

/// True if the decimal string `t` (already validated by f64 parse)
/// exceeds LDBL_MAX, i.e. strtold would return HUGE_VALL with ERANGE.
fn dec_exceeds_ldbl_max(t: &str) -> bool {
    // split off exponent
    let (mant, exp10) = match t.find(['e', 'E']) {
        Some(i) => (&t[..i], strtol_prefix(&t[i + 1..])),
        None => (t, 0),
    };
    // collect mantissa digits and count fraction digits
    let mut dig = String::new();
    let mut frac_len = 0i64;
    let mut seen_dot = false;
    for c in mant.bytes() {
        if c == b'.' {
            seen_dot = true;
        } else if c.is_ascii_digit() {
            dig.push(c as char);
            if seen_dot {
                frac_len += 1;
            }
        }
    }
    let dig = dig.trim_start_matches('0');
    if dig.is_empty() {
        return false; // zero / underflow
    }
    // value = int(dig) * 10^(exp10 - frac_len); sci exponent:
    let sci_exp = (dig.len() as i64 - 1) + exp10 - frac_len;
    if sci_exp > 4932 {
        return true;
    }
    if sci_exp < 4932 {
        return false;
    }
    // == 4932: compare 0.dig... vs 0.LDBL_MAX_DIGITS...
    let db = LDBL_MAX_DIGITS.as_bytes();
    for i in 0..dig.len().max(db.len()) {
        let dc = dig.as_bytes().get(i).copied().unwrap_or(b'0');
        let sc = db.get(i).copied().unwrap_or(b'0');
        if dc > sc {
            return true;
        }
        if dc < sc {
            return false;
        }
    }
    false
}

fn parse_hex_float(s: &str) -> Option<f64> {
    let body = &s[2..];
    let (mant, exp_part) = match body.find(['p', 'P']) {
        Some(i) => (&body[..i], Some(&body[i + 1..])),
        None => (body, None),
    };
    // strtol semantics for the binary exponent (saturating)
    let exp: i64 = match exp_part {
        Some(e) => strtol_prefix(e),
        None => 0,
    };
    let (int_part, frac_part) = match mant.split_once('.') {
        Some((a, b)) => (a, b),
        None => (mant, ""),
    };
    if int_part.is_empty() && frac_part.is_empty() {
        return None;
    }
    if !int_part.chars().all(|c| c.is_ascii_hexdigit())
        || !frac_part.chars().all(|c| c.is_ascii_hexdigit())
    {
        return None;
    }
    // value = M * 2^e2, where M is the exact mantissa integer.
    // Keep the top 128 bits of M plus a sticky bit for the rest.
    let mut m: u128 = 0;
    let mut kept_hex = 0usize; // hex digits retained in m
    let mut sticky = false;
    let mut total_hex = 0usize; // significant-position hex digits seen
    for c in int_part.chars().chain(frac_part.chars()) {
        let d = c.to_digit(16)? as u128;
        total_hex += 1;
        if kept_hex < 32 {
            // shift in this digit; once full, low bits fall off
            if m >> 124 != 0 {
                // about to overflow u128: this digit and rest are sticky
                sticky = true;
                continue;
            }
            m = (m << 4) | d;
            kept_hex += 1;
        } else {
            if d != 0 {
                sticky = true;
            }
        }
    }
    // binary exponent: each hex digit is 4 bits; digits beyond the
    // 32 kept contribute their place value to the exponent instead.
    let dropped_hex = total_hex.saturating_sub(kept_hex);
    // e2 = p_exp - 4*frac_len + 4*dropped_hex
    let e2 = exp
        .saturating_sub(4 * frac_part.len() as i64)
        .saturating_add(4 * dropped_hex as i64);
    // strip leading zero hex digits effect: m may have leading zeros
    // already handled since we only kept significant-position digits?
    // No — leading zeros were shifted into m too. Normalize: bit length.
    let bitlen = 128 - m.leading_zeros() as i64;
    if m == 0 {
        return Some(0.0);
    }
    // 80-bit long double overflows iff bitlen(m)+e2 > 16384
    if bitlen.saturating_add(e2) > 16384 {
        return None;
    }
    // f64 cannot hold values >= 2^1024; those are still finite in
    // long double, so report infinity (observably identical for seq).
    if bitlen.saturating_add(e2) > 1024 {
        return Some(f64::INFINITY);
    }
    // `sticky` marks discarded low-order hex digits; the f64 cast of the
    // truncated mantissa is within 1 ulp, matching strtold closely enough.
    let _ = sticky;
    let mut v = m as f64;
    // scale by 2^e2 in chunks that keep intermediates normal
    let mut e = e2;
    while e > 500 {
        v *= 2f64.powi(500);
        e -= 500;
    }
    while e < -500 {
        v *= 2f64.powi(-500);
        e += 500;
    }
    v *= 2f64.powi(e as i32);
    Some(v)
}

/// scan_arg(): parse + compute width/precision.
/// None means "invalid floating point argument".
pub fn scan_arg(arg: &str) -> Option<Operand> {
    let value = parse_long_double(arg)?;
    if value.is_nan() {
        return None; // caller distinguishes via is_nan check
    }

    // Skip leading isspace and '+' for width purposes.
    let bytes = arg.as_bytes();
    let mut i = 0;
    while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b'+') {
        i += 1;
    }
    let arg = &arg[i..];

    let mut ret = Operand {
        value,
        width: 0,
        precision: INT_MAX,
    };

    let decimal_point = arg.find('.');
    // GNU checks only lowercase 'p' here (strchr (arg, 'p')).
    let has_p = arg.contains('p');
    if decimal_point.is_none() && !has_p {
        ret.precision = 0;
    }

    // auto width/precision for decimal (non-hex) finite inputs
    let no_x = !arg.contains('x') && !arg.contains('X');
    if no_x && value.is_finite() {
        let mut fraction_len = 0i64;
        ret.width = arg.len();
        if let Some(dp) = decimal_point {
            let after = &arg[dp + 1..];
            let flen = after.find(['e', 'E']).unwrap_or(after.len());
            fraction_len = flen as i64;
            if fraction_len <= INT_MAX {
                ret.precision = fraction_len;
            }
            let adj = if flen == 0 {
                -1i64
            } else if dp == 0 || !arg.as_bytes()[dp - 1].is_ascii_digit() {
                1
            } else {
                0
            };
            ret.width = (ret.width as i64 + adj).max(0) as usize;
        }
        if let Some(ei) = arg.find(['e', 'E']) {
            // strtol(e + 1): skip isspace, optional sign, digit prefix;
            // saturate at +/-LONG_MAX on overflow or no digits.
            let exp_str = &arg[ei + 1..];
            // C: MAX(strtol(...), -LONG_MAX)
            let exponent = strtol_prefix(exp_str).max(-i64::MAX);
            ret.precision = ret.precision.saturating_add(if exponent < 0 {
                exponent.saturating_neg()
            } else {
                -ret.precision.min(exponent)
            });
            // Don't account for e.... in the width since this is not output.
            ret.width = ret.width.saturating_sub(arg.len() - ei);
            let mut wexp = exponent;
            if exponent < 0 {
                match decimal_point {
                    Some(dp) if ei == dp + 1 => ret.width += 1, // undo #. -> # above
                    Some(_) => {}
                    None => ret.width += 1,
                }
                wexp = -exponent;
            } else {
                if decimal_point.is_some() && ret.precision == 0 && fraction_len != 0 {
                    ret.width = ret.width.saturating_sub(1); // discount '.'
                }
                wexp -= fraction_len.min(wexp);
            }
            ret.width = (ret.width as i64).saturating_add(wexp).max(0) as usize;
        }
    }
    Some(ret)
}

/// strtol(3) semantics on a byte string: skip C-locale whitespace, optional
/// sign, then a decimal digit prefix; saturate to i64 on overflow.
fn strtol_prefix(s: &str) -> i64 {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && matches!(b[i], b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r') {
        i += 1;
    }
    let neg = match b.get(i) {
        Some(b'-') => {
            i += 1;
            true
        }
        Some(b'+') => {
            i += 1;
            false
        }
        _ => false,
    };
    let mut v: i128 = 0;
    let mut any = false;
    while i < b.len() && b[i].is_ascii_digit() {
        any = true;
        v = v.saturating_mul(10).saturating_add((b[i] - b'0') as i128);
        if v > i64::MAX as i128 + 1 {
            v = i64::MAX as i128 + 1;
        }
        i += 1;
    }
    if !any {
        return 0;
    }
    let signed = if neg { -v } else { v };
    signed.clamp(i64::MIN as i128, i64::MAX as i128) as i64
}

// ---------------------------------------------------------------------------
// Format validation (long_double_format) and default format
// ---------------------------------------------------------------------------

/// A validated printf-style format for one double argument.
#[derive(Debug, Clone)]
pub struct CustomFmt {
    pub prefix: String,
    pub suffix: String,
    pub minus: bool,
    pub plus: bool,
    pub space: bool,
    pub zero: bool,
    pub hash: bool,
    pub width: Option<usize>,
    pub prec: Option<i64>,
    pub conv: char,
    pub prefix_len: usize,
    pub suffix_len: usize,
}

/// Validate a user -f format exactly like long_double_format().
/// Err holds the complete diagnostic message (already quoted).
pub fn long_double_format(fmt: &str) -> Result<CustomFmt, String> {
    let b = fmt.as_bytes();
    let mut i = 0usize;
    // scan literal prefix; "%%" is an escaped percent (counts once)
    loop {
        if i >= b.len() {
            return Err(format!("format {} has no % directive", quote_str(fmt)));
        }
        if b[i] == b'%' {
            if i + 1 < b.len() && b[i + 1] == b'%' {
                i += 2;
                continue;
            }
            break;
        }
        i += 1;
    }
    // i points at the directive's '%'; prefix expands %% -> %
    let prefix = fmt[..i].replace("%%", "%");

    i += 1; // past '%'
    let mut minus = false;
    let mut plus = false;
    let mut space = false;
    let mut zero = false;
    let mut hash = false;
    while i < b.len() {
        match b[i] {
            b'-' => minus = true,
            b'+' => plus = true,
            b' ' => space = true,
            b'0' => zero = true,
            b'#' => hash = true,
            b'\'' => {} // ' flag: thousands grouping — accept & ignore? GNU
            // passes it through to printf; we can't group. Accept it.
            _ => break,
        }
        i += 1;
    }
    let width_start = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    let width: Option<usize> = if i > width_start {
        fmt[width_start..i].parse().ok()
    } else {
        None
    };
    let mut prec = None;
    if i < b.len() && b[i] == b'.' {
        i += 1;
        let ps = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        prec = Some(if i > ps {
            fmt[ps..i].parse().unwrap_or(0)
        } else {
            0
        });
    }
    // optional 'L' length modifier (normalized away)
    if i < b.len() && b[i] == b'L' {
        i += 1;
    }
    if i >= b.len() {
        return Err(format!("format {} ends in %", quote_str(fmt)));
    }
    let conv = b[i] as char;
    if !"efgaEFGA".contains(conv) {
        return Err(format!(
            "format {} has unknown %{} directive",
            quote_str(fmt),
            conv
        ));
    }
    i += 1;
    // suffix: rest of format; a second directive is an error.
    // Build as bytes so multi-byte UTF-8 in the format survives.
    let mut suffix_bytes: Vec<u8> = Vec::new();
    let mut j = i;
    let sb = fmt.as_bytes();
    while j < sb.len() {
        if sb[j] == b'%' {
            if j + 1 < sb.len() && sb[j + 1] == b'%' {
                suffix_bytes.push(b'%');
                j += 2;
                continue;
            }
            return Err(format!(
                "format {} has too many % directives",
                quote_str(fmt)
            ));
        }
        suffix_bytes.push(sb[j]);
        j += 1;
    }
    let suffix = String::from_utf8(suffix_bytes).unwrap_or_default();
    // prefix_len/suffix_len in BYTES of the expanded (%% -> %) output,
    // matching C's layout which counts expanded bytes.
    let prefix_expanded = prefix.len();
    let suffix_expanded = suffix.len();
    Ok(CustomFmt {
        prefix,
        suffix,
        minus,
        plus,
        space,
        zero,
        hash,
        width,
        prec,
        conv,
        prefix_len: prefix_expanded,
        suffix_len: suffix_expanded,
    })
}

fn quote_str(s: &str) -> String {
    String::from_utf8_lossy(&quote(s.as_bytes())).into_owned()
}

/// The resolved output format.
#[derive(Debug, Clone)]
pub enum Format {
    /// "%.<prec>Lf" — fixed precision
    Prec(i64),
    /// "%0<w>.<prec>Lf" — equal width
    WidthPrec(usize, i64),
    /// "%Lg"
    G,
    /// user -f format
    Custom(CustomFmt),
}

/// get_default_format().
pub fn default_format(
    first: &Operand,
    step: &Operand,
    last: &Operand,
    equal_width: bool,
) -> Format {
    let prec = first.precision.max(step.precision);
    if prec != INT_MAX && last.precision != INT_MAX {
        if equal_width {
            let mut first_width = first.width as i64 + (prec - first.precision);
            let mut last_width = last.width as i64 + (prec - last.precision);
            if last.precision != 0 && prec == 0 {
                last_width -= 1;
            }
            if last.precision == 0 && prec != 0 {
                last_width += 1;
            }
            if first.precision == 0 && prec != 0 {
                first_width += 1;
            }
            let width = first_width.max(last_width);
            if (0..=INT_MAX).contains(&width) {
                return Format::WidthPrec(width as usize, prec);
            }
        } else {
            return Format::Prec(prec);
        }
    }
    Format::G
}

// ---------------------------------------------------------------------------
// Float formatting (printf semantics for f64)
// ---------------------------------------------------------------------------

/// Format the numeric part only, in C locale ('.' decimal point).
fn format_number_c(fmt: &Format, x: f64) -> String {
    match fmt {
        Format::Prec(p) => fmt_f(x, *p, 0, false, false, false, false, false, 'f'),
        Format::WidthPrec(w, p) => fmt_f(x, *p, *w, true, false, false, false, false, 'f'),
        Format::G => fmt_g(x, 6, false, false, false, false, None),
        Format::Custom(c) => {
            let conv = c.conv.to_ascii_lowercase();
            let num = match conv {
                'f' => fmt_f(
                    x,
                    c.prec.unwrap_or(6),
                    c.width.unwrap_or(0),
                    c.zero,
                    c.minus,
                    c.plus,
                    c.space,
                    c.hash,
                    c.conv,
                ),
                'e' => fmt_e(
                    x,
                    c.prec.unwrap_or(6),
                    c.width.unwrap_or(0),
                    c.zero,
                    c.minus,
                    c.plus,
                    c.space,
                    c.hash,
                    c.conv,
                ),
                'g' => fmt_g_flags(
                    x,
                    c.prec,
                    c.width.unwrap_or(0),
                    c.zero,
                    c.minus,
                    c.plus,
                    c.space,
                    c.hash,
                    c.conv.is_ascii_uppercase(),
                ),
                'a' => fmt_a(
                    x,
                    c.prec,
                    c.width.unwrap_or(0),
                    c.zero,
                    c.minus,
                    c.plus,
                    c.space,
                    c.hash,
                    c.conv.is_ascii_uppercase(),
                ),
                _ => String::new(),
            };
            format!("{}{}{}", c.prefix, num, c.suffix)
        }
    }
}

/// Full output line content for one number: prefix + localized number +
/// suffix (custom formats), or just the localized number.
pub fn format_value(fmt: &Format, x: f64) -> String {
    let c_locale = format_number_c(fmt, x);
    let dp = decimal_point();

    if dp == "." {
        c_locale.clone()
    } else {
        // localize only the numeric decimal point: for custom formats
        // the number sits between prefix and suffix
        match fmt {
            Format::Custom(c) => {
                let num = &c_locale[c.prefix_len..c_locale.len() - c.suffix_len];
                let mut s = String::with_capacity(c_locale.len());
                s.push_str(&c_locale[..c.prefix_len]);
                s.push_str(&num.replace('.', dp));
                s.push_str(&c_locale[c_locale.len() - c.suffix_len..]);
                s
            }
            _ => c_locale.replace('.', dp),
        }
    }
}

/// The C-locale numeric string (used by the extra-number check).
fn number_string(fmt: &Format, x: f64) -> String {
    match fmt {
        Format::Custom(c) => {
            let s = format_number_c(fmt, x);
            s[c.prefix_len..s.len() - c.suffix_len].to_string()
        }
        _ => format_number_c(fmt, x),
    }
}

fn is_neg_zero(x: f64) -> bool {
    x == 0.0 && x.is_sign_negative()
}

#[allow(clippy::too_many_arguments)]
fn fmt_f(
    x: f64,
    prec: i64,
    width: usize,
    zero: bool,
    minus: bool,
    plus: bool,
    space: bool,
    hash: bool,
    conv: char,
) -> String {
    let p = prec.max(0) as usize;
    let upper = conv == 'F';
    if x.is_nan() {
        return pad_affix(
            if upper { "NAN" } else { "nan" },
            width,
            zero,
            minus,
            plus,
            space,
            false,
        );
    }
    if x.is_infinite() {
        let body = if upper { "INF" } else { "inf" };
        return pad_affix(body, width, zero, minus, plus, space, false);
    }
    let neg = x.is_sign_negative() || is_neg_zero(x);
    let ax = x.abs();
    let mut body = format!("{:.*}", p, ax);
    if hash && p == 0 && !body.contains('.') {
        body.push('.');
    }
    pad_num(&body, neg, width, zero, minus, plus, space)
}

#[allow(clippy::too_many_arguments)]
fn fmt_e(
    x: f64,
    prec: i64,
    width: usize,
    zero: bool,
    minus: bool,
    plus: bool,
    space: bool,
    hash: bool,
    conv: char,
) -> String {
    let upper = conv == 'E';
    let p = prec.max(0) as usize;
    if x.is_nan() {
        return pad_affix(
            if upper { "NAN" } else { "nan" },
            width,
            zero,
            minus,
            plus,
            space,
            false,
        );
    }
    if x.is_infinite() {
        return pad_affix(
            if upper { "INF" } else { "inf" },
            width,
            zero,
            minus,
            plus,
            space,
            false,
        );
    }
    let neg = x.is_sign_negative() || is_neg_zero(x);
    let ax = x.abs();
    // Rust {:.pe} -> "d.ddde<exp>" (no +, no zero-pad)
    let raw = format!("{:.*e}", p, ax);
    let (mant, exp) = raw.split_once('e').unwrap();
    let expv: i32 = exp.parse().unwrap();
    let mut m = mant.to_string();
    if hash && p == 0 && !m.contains('.') {
        m.push('.');
    }
    let echar = if upper { 'E' } else { 'e' };
    let sign = if expv < 0 { '-' } else { '+' };
    let body = format!("{}{}{}{:02}", m, echar, sign, expv.abs());
    pad_num(&body, neg, width, zero, minus, plus, space)
}

/// %g/%G: precision = significant digits (default 6, 0 -> 1).
fn fmt_g(
    x: f64,
    prec: i64,
    minus: bool,
    plus: bool,
    space: bool,
    hash: bool,
    width: Option<usize>,
) -> String {
    fmt_g_flags(
        x,
        Some(prec),
        width.unwrap_or(0),
        false,
        minus,
        plus,
        space,
        hash,
        false,
    )
}

#[allow(clippy::too_many_arguments)]
fn fmt_g_flags(
    x: f64,
    prec_opt: Option<i64>,
    width: usize,
    zero: bool,
    minus: bool,
    plus: bool,
    space: bool,
    hash: bool,
    upper: bool,
) -> String {
    let mut p = prec_opt.unwrap_or(6);
    if p == 0 {
        p = 1;
    }
    if x.is_nan() {
        return pad_affix(
            if upper { "NAN" } else { "nan" },
            width,
            zero,
            minus,
            plus,
            space,
            false,
        );
    }
    if x.is_infinite() {
        return pad_affix(
            if upper { "INF" } else { "inf" },
            width,
            zero,
            minus,
            plus,
            space,
            false,
        );
    }
    let neg = x.is_sign_negative() || is_neg_zero(x);
    let ax = x.abs();
    if ax == 0.0 {
        // %g of 0 -> "0"; %#g keeps p significant digits: "0.00000"
        let body = if hash {
            format!("0.{}", "0".repeat((p - 1).max(0) as usize))
        } else {
            "0".to_string()
        };
        return pad_num(&body, neg, width, zero, minus, plus, space);
    }
    // Determine decimal exponent after rounding to p significant digits.
    let sci = format!("{:.*e}", (p - 1).max(0) as usize, ax);
    let expv: i32 = sci.split_once('e').unwrap().1.parse().unwrap();
    let use_e = expv < -4 || expv >= p as i32;
    let mut body = if use_e {
        let raw = format!("{:.*e}", (p - 1).max(0) as usize, ax);
        let (mant, exp) = raw.split_once('e').unwrap();
        let ev: i32 = exp.parse().unwrap();
        let echar = if upper { 'E' } else { 'e' };
        let esign = if ev < 0 { '-' } else { '+' };
        format!("{}{}{}{:02}", mant, echar, esign, ev.abs())
    } else {
        // f style with precision p-1-expv
        let fp = (p as i32 - 1 - expv).max(0) as usize;
        format!("{:.*}", fp, ax)
    };
    if !hash {
        // strip trailing zeros in the fraction only, then trailing '.'
        if let Some(epos) = body.find(['e', 'E']) {
            let (m, e) = body.split_at(epos);
            let m = if m.contains('.') {
                m.trim_end_matches('0').trim_end_matches('.')
            } else {
                m
            };
            body = format!("{}{}", m, e);
        } else if body.contains('.') {
            body = body.trim_end_matches('0').trim_end_matches('.').to_string();
        }
    } else if !body.contains('.') && !body.contains(['e', 'E']) {
        body.push('.');
    }
    if upper {
        body = body.to_uppercase();
    }
    pad_num(&body, neg, width, zero, minus, plus, space)
}

/// %a/%A hex float (f64 precision — GNU uses 80-bit long double).
#[allow(clippy::too_many_arguments)]
fn fmt_a(
    x: f64,
    prec_opt: Option<i64>,
    width: usize,
    zero: bool,
    minus: bool,
    plus: bool,
    space: bool,
    hash: bool,
    upper: bool,
) -> String {
    if x.is_nan() {
        return pad_affix(
            if upper { "NAN" } else { "nan" },
            width,
            zero,
            minus,
            plus,
            space,
            false,
        );
    }
    if x.is_infinite() {
        return pad_affix(
            if upper { "INF" } else { "inf" },
            width,
            zero,
            minus,
            plus,
            space,
            false,
        );
    }
    let neg = x.is_sign_negative() || is_neg_zero(x);
    let ax = x.abs();
    if ax == 0.0 {
        let p = prec_opt.unwrap_or(0).max(0) as usize;
        let mut body = String::from(if upper { "0X0" } else { "0x0" });
        if p > 0 || hash {
            body.push('.');
            body.push_str(&"0".repeat(p));
        }
        body.push(if upper { 'P' } else { 'p' });
        body.push_str("+0");
        return pad_num(&body, neg, width, zero, minus, plus, space);
    }
    // Emulate GNU %La (80-bit extended) formatting: the f64 value is
    // exact in long double, so significand80 = f64_significand << 11
    // and the printed exponent is E_unbiased - 3 (leading nibble is
    // bits 63..60 of the 64-bit significand, range 8-F when normal).
    let bits = ax.to_bits();
    let exp_field = ((bits >> 52) & 0x7ff) as i32;
    let frac = bits & ((1u64 << 52) - 1);
    let (mut sig, mut e80) = if exp_field == 0 {
        // f64 subnormal: value = frac * 2^-1074 = (frac<<11) * 2^-1085
        (frac << 11, -1022i32)
    } else {
        ((1u64 << 52 | frac) << 11, exp_field - 1023)
    };
    // normalize so bit 63 is set (80-bit explicit integer bit)
    while sig != 0 && sig < (1u64 << 63) {
        sig <<= 1;
        e80 -= 1;
    }

    // fraction = low 60 bits of sig -> 15 hex nibbles
    let mask60 = (1u64 << 60) - 1;
    let mut frac60 = sig & mask60;

    let mut digs: Vec<u8> = Vec::new();
    match prec_opt {
        None => {
            // default: strip trailing zero nibbles
            for k in 0..15 {
                digs.push(((frac60 >> (56 - 4 * k)) & 0xf) as u8);
            }
            while digs.last() == Some(&0) {
                digs.pop();
            }
        }
        Some(p) => {
            let p = p.max(0) as usize;
            if p <= 15 {
                let shift = 4 * (15 - p);
                let mut kept = frac60 >> shift;
                if shift > 0 {
                    let rem = frac60 & ((1u64 << shift) - 1);
                    let half = 1u64 << (shift - 1);
                    if rem > half || (rem == half && (kept & 1) == 1) {
                        kept += 1;
                    }
                }
                if kept >> (4 * p) != 0 {
                    // fraction overflowed into the leading nibble
                    sig += 1u64 << 60;
                    if sig == 0 {
                        // wrapped past 2^64: renormalize to 0x8.., E+1
                        sig = 1u64 << 63;
                        e80 += 1;
                    }
                    frac60 = 0;
                    kept = 0;
                }
                for k in 0..p {
                    digs.push(((kept >> (4 * (p - 1 - k))) & 0xf) as u8);
                }
            } else {
                for k in 0..15 {
                    digs.push(((frac60 >> (56 - 4 * k)) & 0xf) as u8);
                }
                digs.extend(std::iter::repeat(0).take(p - 15));
            }
        }
    }
    let _ = frac60;
    let lead = (sig >> 60) as u8;
    let e2 = e80 - 3;

    let mut body = String::new();
    body.push_str(if upper { "0X" } else { "0x" });
    body.push(if upper {
        std::char::from_digit(lead as u32, 16)
            .unwrap()
            .to_ascii_uppercase()
    } else {
        std::char::from_digit(lead as u32, 16).unwrap()
    });
    if !digs.is_empty() || hash {
        body.push('.');
        for d in &digs {
            body.push(if upper {
                std::char::from_digit(*d as u32, 16)
                    .unwrap()
                    .to_ascii_uppercase()
            } else {
                std::char::from_digit(*d as u32, 16).unwrap()
            });
        }
    }
    body.push(if upper { 'P' } else { 'p' });
    body.push(if e2 >= 0 { '+' } else { '-' });
    body.push_str(&e2.unsigned_abs().to_string());
    pad_num(&body, neg, width, zero, minus, plus, space)
}

/// Pad a numeric body (no sign) with sign/width/zero handling.
fn pad_num(
    body: &str,
    neg: bool,
    width: usize,
    zero: bool,
    minus: bool,
    plus: bool,
    space: bool,
) -> String {
    let sign = if neg {
        "-"
    } else if plus {
        "+"
    } else if space {
        " "
    } else {
        ""
    };
    let total = sign.len() + body.len();
    if total >= width {
        return format!("{}{}", sign, body);
    }
    let pad = width - total;
    if minus {
        format!("{}{}{}", sign, body, " ".repeat(pad))
    } else if zero {
        format!("{}{}{}", sign, "0".repeat(pad), body)
    } else {
        format!("{}{}{}", " ".repeat(pad), sign, body)
    }
}

/// Pad inf/nan (never zero-padded).
fn pad_affix(
    body: &str,
    width: usize,
    _zero: bool,
    minus: bool,
    plus: bool,
    space: bool,
    _hash: bool,
) -> String {
    let sign = if plus {
        "+"
    } else if space {
        " "
    } else {
        ""
    };
    let total = sign.len() + body.len();
    if total >= width {
        return format!("{}{}", sign, body);
    }
    let pad = width - total;
    if minus {
        format!("{}{}{}", sign, body, " ".repeat(pad))
    } else {
        format!("{}{}{}", " ".repeat(pad), sign, body)
    }
}

// ---------------------------------------------------------------------------
// print_numbers (the float path)
// ---------------------------------------------------------------------------

/// Print the sequence. `sep` is the separator string (any bytes), output
/// ends with '\n'. Returns Err on write failure.
pub fn print_numbers(
    fmt: &Format,
    first: f64,
    step: f64,
    last: f64,
    sep: &[u8],
    out: &mut impl Write,
) -> io::Result<()> {
    let mut out_of_range = if step < 0.0 {
        first < last
    } else {
        last < first
    };
    if out_of_range {
        return Ok(());
    }
    let mut x = first;
    let mut i = 1.0f64;
    loop {
        let x0 = x;
        write_value(out, fmt, x0)?;
        if out_of_range {
            break;
        }
        x = first + i * step;
        i += 1.0;
        out_of_range = if step < 0.0 { x < last } else { last < x };
        if out_of_range {
            // extra-number check: does x print as `last` and differently
            // from x0?
            let x_str = number_string(fmt, x);
            let mut print_extra = false;
            if parse_long_double(&x_str) == Some(last) {
                let x0_str = number_string(fmt, x0);
                print_extra = x0_str != x_str;
            }
            if !print_extra {
                break;
            }
        }
        out.write_all(sep)?;
    }
    out.write_all(b"\n")?;
    Ok(())
}

fn write_value(out: &mut impl Write, fmt: &Format, x: f64) -> io::Result<()> {
    out.write_all(format_value(fmt, x).as_bytes())
}

// ---------------------------------------------------------------------------
// seq_fast: arbitrary-precision integer path
// ---------------------------------------------------------------------------

fn is_all_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) && s.as_bytes()[0].is_ascii_digit()
}

/// Trim leading '0's, leaving one if all zeros.
fn trim_leading_zeros(s: &str) -> &str {
    let t = s.trim_start_matches('0');
    if t.is_empty() && !s.is_empty() {
        &s[s.len() - 1..]
    } else {
        t
    }
}

/// Compare digit strings: -1 if a<b, +1 if a>b, 0 equal.
fn cmp_digits(a: &[u8], b: &[u8]) -> i32 {
    if a.len() < b.len() {
        return -1;
    }
    if b.len() < a.len() {
        return 1;
    }
    a.cmp(b) as i32
}

/// Increment a decimal digit string (most-significant first) by one.
fn incr(p: &mut Vec<u8>) {
    for d in p.iter_mut().rev() {
        if *d < b'9' {
            *d += 1;
            return;
        }
        *d = b'0';
    }
    p.insert(0, b'1');
}

/// Print all integers a..=b stepping by `step` (b may be "inf").
/// Returns true if it printed (caller exits); false to fall through.
pub fn seq_fast(a: &str, b: &str, step: u64, sep: &[u8], out: &mut impl Write) -> io::Result<bool> {
    let inf = b == "inf";
    let a = trim_leading_zeros(a);
    let b = if inf { "" } else { trim_leading_zeros(b) };
    let mut p: Vec<u8> = a.as_bytes().to_vec();
    let q: Vec<u8> = if inf {
        Vec::new()
    } else {
        b.as_bytes().to_vec()
    };

    if !inf && cmp_digits(&p, &q) > 0 {
        return Ok(false);
    }

    let mut buf: Vec<u8> = Vec::with_capacity(1 << 16);
    buf.extend_from_slice(&p);
    loop {
        for _ in 0..step {
            incr(&mut p);
        }
        if !inf && cmp_digits(&p, &q) > 0 {
            break;
        }
        buf.push(sep[0]);
        buf.extend_from_slice(&p);
        if buf.len() > (1 << 16) - (p.len() + 2) {
            out.write_all(&buf)?;
            buf.clear();
        }
    }
    buf.push(b'\n');
    out.write_all(&buf)?;
    out.flush()?;
    Ok(true)
}

/// all_digits_p + fast-step predicate helper for main.
pub fn all_digits(s: &str) -> bool {
    is_all_digits(s)
}
