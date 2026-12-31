use std::io::Write;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut out: Vec<u8> = Vec::new();
    let mut err: Vec<u8> = Vec::new();
    let rc = mrqc_cli::run_main(&args, &mut out, &mut err);
    let out = organ_core::cli::crlf_translate(&out);
    let err = organ_core::cli::crlf_translate(&err);
    let stdout = std::io::stdout();
    let mut lock = stdout.lock();
    let _ = lock.write_all(&out);
    let _ = lock.flush();
    let stderr = std::io::stderr();
    let mut elock = stderr.lock();
    let _ = elock.write_all(&err);
    let _ = elock.flush();
    std::process::exit(rc);
}
