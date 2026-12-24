//! Checks the texts that come on stdin and answers on stdout, one JSON object per line. See
//! openspec/changes/first-engine/design.md, "Protocol".

use corylus_grammar::{data_file::FORMAT, protocol};
use std::{
    ffi::OsString,
    io::{self, Write},
    path::Path,
    process::exit,
};

fn main() {
    // the default message can quote the text being checked
    std::panic::set_hook(Box::new(|info| {
        let place = info.location().map_or(String::new(), |at| format!(" at {}:{}", at.file(), at.line()));
        let _ = writeln!(io::stderr(), "corylus-grammar: internal error{}", place);
    }));

    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let code = match args.as_slice() {
        [flag, path] if flag == "--data" => {
            // The threads that check the sentences get 2 MB by default; an error here leaves that.
            let _ = rayon::ThreadPoolBuilder::new().stack_size(8 << 20).build_global();
            // Windows gives the main thread 1 MB of stack, macOS and Linux 8
            let path = path.clone();
            std::thread::Builder::new()
                .stack_size(8 << 20)
                .spawn(move || protocol::run(Path::new(&path), io::stdin().lock(), io::stdout().lock()) as i32)
                .ok()
                .and_then(|worker| worker.join().ok())
                .unwrap_or(3) // the exit code of an internal error
        }
        [flag] if flag == "--version" => {
            let version = env!("CARGO_PKG_VERSION");
            let line = format!("corylus-grammar {} protocol {} format {}\n", version, protocol::PROTOCOL, FORMAT);
            let mut out = io::stdout();
            i32::from(out.write_all(line.as_bytes()).and_then(|_| out.flush()).is_err())
        }
        _ => {
            let _ = writeln!(io::stderr(), "usage: corylus-grammar --data <path to a .cgd file> | --version");
            2
        }
    };
    exit(code);
}
