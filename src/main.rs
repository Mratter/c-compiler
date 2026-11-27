use std::{
    env, fs,
    io::{self, Write},
    process::ExitCode,
};

mod ast;
mod lexer;
mod literal;
mod parser;
mod preprocess;
mod x86;

fn compile(source: &str) -> Result<String, String> {
    let source = source.replace("\r\n", "\n").replace("\\\n", "");
    let tokens = lexer::tokenize(&source)?;
    let tokens = preprocess::process(&tokens)?;
    let unit = parser::parse(&tokens)?;
    Ok(x86::emit(&unit))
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

#[cfg(test)]
mod tests {
    use super::compile;

    #[test]
    fn rejects_invalid_scope_lvalues_and_calls() {
        for source in [
            "int f(int x) { int x; return 0; }",
            "int f(void) { {int x;} return x; }",
            "int f(void) { (3+2)=1; }",
            "int f(int x) { return f(); }",
            "int f(int); int f(int x,int y){return x;}",
            "int f(void) { return 0; } trailing",
            "int f(void) { int *p; p=4; return 0; }",
            "int f(void) { int a[3]; a++; return 0; }",
            "int f(void) { int x; return *x; }",
        ] {
            assert!(compile(source).is_err(), "{source}");
        }
    }
}
