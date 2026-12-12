#![forbid(unsafe_code)]
use sigmaos_seq::{render, SeqOpts};
use std::env;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "--version") {
        println!("Usage: seq [OPTION]... LAST\n  or:  seq [OPTION]... FIRST INC LAST\n\nPrint numbers from FIRST to LAST, in steps of INC.\n\n  -f, --format=FORMAT  use printf FORMAT for floating-point numbers\n  -s, --separator=SEP  use SEP instead of newline as separator\n  -w, --equal-width    equalize width by padding with leading zeroes\n      --help        display this help and exit\n      --version     output version information and exit");
        return ExitCode::SUCCESS;
    }
    let mut o = SeqOpts {
        sep: "\n".into(),
        ..Default::default()
    };
    let mut nums: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        match a.as_str() {
            "-s" | "--separator" => {
                i += 1;
                if i < args.len() {
                    o.sep = args[i].clone();
                }
            }
            "-f" | "--format" => {
                i += 1;
                if i < args.len() {
                    o.format = Some(args[i].clone());
                }
            }
            "-w" | "--equal-width" => o.equal_width = true,
            s if s.starts_with("--separator=") => o.sep = s[12..].to_string(),
            s if s.starts_with("--format=") => o.format = Some(s[9..].to_string()),
            s if s.starts_with('-') && s.len() > 1 => {
                eprintln!("seq: invalid option -- '{}'", &s[1..2]);
                eprintln!("Try 'seq --help' for more information.");
                return ExitCode::from(1);
            }
            _ => nums.push(a.clone()),
        }
        i += 1;
    }
    let parse = |s: &str| -> Result<f64, ()> {
        if let Ok(i) = s.parse::<i64>() {
            Ok(i as f64)
        } else {
            s.parse::<f64>().map_err(|_| ())
        }
    };
    let (first, inc, last) = match nums.len() {
        1 => match parse(&nums[0]) {
            Ok(l) => (1.0, 1.0, l),
            Err(_) => {
                eprintln!("seq: invalid floating point argument: '{}'", nums[0]);
                return ExitCode::from(1);
            }
        },
        2 => match (parse(&nums[0]), parse(&nums[1])) {
            (Ok(f), Ok(l)) => (f, if f <= l { 1.0 } else { -1.0 }, l),
            _ => {
                eprintln!("seq: invalid floating point argument");
                return ExitCode::from(1);
            }
        },
        3 => match (parse(&nums[0]), parse(&nums[1]), parse(&nums[2])) {
            (Ok(f), Ok(i), Ok(l)) => (f, i, l),
            _ => {
                eprintln!("seq: invalid floating point argument");
                return ExitCode::from(1);
            }
        },
        _ => {
            eprintln!("seq: missing operand");
            eprintln!("Try 'seq --help' for more information.");
            return ExitCode::from(1);
        }
    };
    print!("{}", render(first, inc, last, &o));
    ExitCode::SUCCESS
}
