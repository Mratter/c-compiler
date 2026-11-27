use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

mod ast;
mod condition;
mod constant;
mod integer;
mod lexer;
mod literal;
mod macros;
mod parser;
mod preprocess;
mod record;
mod x86;

fn compile(source: &str, path: &Path, includes: &[PathBuf]) -> Result<String, String> {
    let owned = preprocess::process(source, path, includes)?;
    let tokens = owned.iter().map(String::as_str).collect::<Vec<_>>();
    let unit = parser::parse(&tokens)?;
    Ok(x86::emit(&unit))
}

fn run() -> Result<(), String> {
    let mut args = env::args_os().skip(1);
    let mut includes = Vec::new();
    let mut path = None;
    while let Some(arg) = args.next() {
        if arg == "-I" {
            includes.push(PathBuf::from(
                args.next().ok_or("expected a directory after -I")?,
            ));
        } else if let Some(dir) = arg.to_str().and_then(|s| s.strip_prefix("-I")) {
            includes.push(PathBuf::from(dir));
        } else if path.replace(PathBuf::from(arg)).is_some() {
            return Err("expected one C source file".into());
        }
    }
    let path = path.ok_or("usage: compiler [-I directory] FILE.c > FILE.s")?;
    let source = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let assembly = compile(&source, &path, &includes)?;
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
            assert!(
                compile(source, std::path::Path::new("test.c"), &[]).is_err(),
                "{source}"
            );
        }
    }
}
