use clap::Parser;
use fs_err as fs;
use corylus_grammar::compile::{compile, write_then_rename, Error};
use std::path::PathBuf;

#[derive(Parser)]
#[clap(
    version = env!("CARGO_PKG_VERSION"),
    author = "Benjamin Minixhofer <bminixhofer@gmail.com>"
)]
pub struct BuildOptions {
    #[clap(long, parse(from_os_str))]
    pub build_dir: PathBuf,
    #[clap(long, parse(from_os_str))]
    pub tokenizer_out: PathBuf,
    #[clap(long, parse(from_os_str))]
    pub rules_out: PathBuf,
}

fn main() -> Result<(), Error> {
    env_logger::init();
    let opts = BuildOptions::parse();

    write_then_rename(
        [&opts.rules_out, &opts.tokenizer_out],
        |rules_sink, tokenizer_sink| compile(&opts.build_dir, rules_sink, tokenizer_sink),
    )?;

    // `Rules::with_lang` reads the speller options from a file next to the rules binary
    let meta = opts.build_dir.join("filters/speller_meta.txt");
    if meta.exists() {
        let lang = fs::read_to_string(opts.build_dir.join("lang_code.txt"))?;
        let name = format!("{}_speller_meta.txt", lang.trim());
        fs::copy(meta, opts.rules_out.with_file_name(name))?;
    }
    Ok(())
}
