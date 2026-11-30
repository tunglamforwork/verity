//! Helper spawned by the process runner's integration tests. Not shipped.
//!
//! Usage: `verity-test-child <mode> [args...]`.

use std::io::Write;
use std::process::{Command, Stdio};
use std::time::Duration;

#[allow(clippy::zombie_processes)] // The grandchild must outlive us; that is the test.
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = args.first().map(String::as_str).unwrap_or("");
    let rest = &args[args.len().min(1)..];
    let mut out = std::io::stdout().lock();
    match mode {
        // print <stdout|stderr> <text>
        "print" => {
            let text = rest[1..].join(" ");
            if rest[0] == "stderr" {
                eprintln!("{text}");
            } else {
                writeln!(out, "{text}").unwrap();
            }
        }
        // both: one line on each stream
        "both" => {
            writeln!(out, "to stdout").unwrap();
            eprintln!("to stderr");
        }
        // args: every argument on its own line, verbatim
        "args" => {
            for a in rest {
                writeln!(out, "{a}").unwrap();
            }
        }
        // env <NAME>
        "env" => writeln!(out, "{}", std::env::var(&rest[0]).unwrap_or_default()).unwrap(),
        // flood <bytes>: write that many bytes in 80-byte lines
        "flood" => {
            let total: usize = rest[0].parse().unwrap();
            let line = format!("{}\n", "x".repeat(79));
            let mut written = 0;
            while written < total {
                let n = line.len().min(total - written);
                out.write_all(&line.as_bytes()[..n]).unwrap();
                written += n;
            }
        }
        // tick <count> <ms>: a numbered line every <ms>
        "tick" => {
            let count: u32 = rest[0].parse().unwrap();
            let ms: u64 = rest[1].parse().unwrap();
            for i in 0..count {
                writeln!(out, "tick {i}").unwrap();
                out.flush().unwrap();
                std::thread::sleep(Duration::from_millis(ms));
            }
        }
        // invalid-utf8: bytes that are not UTF-8, and a character split across writes
        "invalid-utf8" => {
            out.write_all(b"bad \xff\xfe bytes\n").unwrap();
            out.flush().unwrap();
            let e_acute = "é".as_bytes();
            out.write_all(&e_acute[..1]).unwrap();
            out.flush().unwrap();
            std::thread::sleep(Duration::from_millis(50));
            out.write_all(&e_acute[1..]).unwrap();
            out.write_all(b"\n").unwrap();
        }
        "sleep" => std::thread::sleep(Duration::from_millis(rest[0].parse().unwrap())),
        "exit" => std::process::exit(rest[0].parse().unwrap()),
        // grandchild <pidfile> <then>: start `sleep 60000` as a child that
        // inherits our output pipes, write its pid, then `exit` or `sleep`.
        "grandchild" => {
            let child = Command::new(std::env::current_exe().unwrap())
                .args(["sleep", "60000"])
                .stdin(Stdio::null())
                .spawn()
                .unwrap();
            std::fs::write(&rest[0], child.id().to_string()).unwrap();
            writeln!(out, "started {}", child.id()).unwrap();
            out.flush().unwrap();
            if rest[1] == "sleep" {
                std::thread::sleep(Duration::from_secs(60));
            }
        }
        other => {
            eprintln!("unknown mode {other:?}");
            std::process::exit(2);
        }
    }
}
