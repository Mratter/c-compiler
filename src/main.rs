use std::{
    env, fs,
    io::{self, Write},
    process::ExitCode,
};

fn compile(_source: &str) -> Result<String, String> {
    Err("C translation units are not implemented".into())
}

fn run() -> Result<(), String> {
    let mut args = env::args_os().skip(1);
    let path = args.next().ok_or("usage: compiler FILE.c > FILE.s")?;
    if args.next().is_some() {
        return Err("expected one C source file".into());
    }
    let source = fs::read_to_string(path).map_err(|e| e.to_string())?;
    let assembly = compile(&source)?;
    io::stdout()
        .lock()
        .write_all(assembly.as_bytes())
        .map_err(|e| e.to_string())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
