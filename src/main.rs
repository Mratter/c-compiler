use std::{
    env, fs,
    io::{self, Write},
    path::PathBuf,
    process::ExitCode,
};

mod ast;
mod condition;
mod constant;
mod float;
mod integer;
mod ir;
mod lexer;
mod literal;
mod macros;
mod parser;
mod preprocess;
mod real_literal;
mod record;
mod x86;

fn compile(owned: &[String], permissive: bool, optimize: bool) -> Result<String, String> {
    let tokens = owned
        .iter()
        .map(|s| match s.as_str() {
            "__inline" | "__inline__" => "inline",
            "__signed" | "__signed__" => "signed",
            w => w,
        })
        .collect::<Vec<_>>();
    let unit = parser::parse(&tokens, permissive)?;
    x86::emit(&unit, optimize)
}

fn run() -> Result<(), String> {
    let mut args = env::args_os().skip(1);
    let mut includes = Vec::new();
    let mut path = None;
    let mut optimize = false;
    let mut permissive = false;
    let mut preprocess_only = false;
    let mut defines = Vec::new();
    while let Some(arg) = args.next() {
        if arg == "-O0" || arg == "-O2" {
            optimize = arg == "-O2";
        } else if arg.to_str().is_some_and(|flag| {
            matches!(
                flag,
                "-std=c99"
                    | "-fwrapv"
                    | "-fno-inline"
                    | "-fno-inline-functions"
                    | "-fno-tree-dse"
                    | "-fno-tree-loop-distribute-patterns"
                    | "-fno-tracer"
                    | "-fno-ipa-ra"
                    | "-Wno-psabi"
            )
        }) {
            // The current pipeline has none of these optional transformations.
            // Integer code generation already wraps on overflow.
        } else if arg == "-fpermissive" {
            permissive = true;
        } else if arg == "-E" {
            preprocess_only = true;
        } else if arg == "-D" {
            defines.push(
                args.next()
                    .and_then(|a| a.into_string().ok())
                    .ok_or("expected macro after -D")?,
            );
        } else if let Some(word) = arg.to_str().and_then(|s| s.strip_prefix("-D")) {
            defines.push(word.to_owned());
        } else if arg == "-I" {
            includes.push(PathBuf::from(
                args.next().ok_or("expected a directory after -I")?,
            ));
        } else if let Some(dir) = arg.to_str().and_then(|s| s.strip_prefix("-I")) {
            includes.push(PathBuf::from(dir));
        } else if arg.to_string_lossy().starts_with('-') {
            return Err(format!("unknown option: {}", arg.to_string_lossy()));
        } else if path.replace(PathBuf::from(arg)).is_some() {
            return Err("expected one C source file".into());
        }
    }
    let path = path.ok_or("usage: compiler [-I directory] FILE.c > FILE.s")?;
    let source = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    if optimize {
        defines.insert(0, "__OPTIMIZE__=1".into());
    }
    let tokens = preprocess::process(&source, &path, &includes, &defines)?;
    let assembly = if preprocess_only {
        format!("{}\n", tokens.join(" "))
    } else {
        compile(&tokens, permissive, optimize)?
    };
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
    use super::{compile, preprocess};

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
            "int f(void) { const int x=1; return ++x; }",
            "int f(const int *x) { int *p=x; return *p; }",
            "int f(const int **x) { int **p=x; return **p; }",
            "void f(void) { struct S {const int x;} a={0},b={1}; a=b; }",
            "int f(void) { int *const p=0; p=0; return 0; }",
        ] {
            assert!(
                preprocess::process(source, std::path::Path::new("test.c"), &[], &[])
                    .and_then(|tokens| compile(&tokens, false, false))
                    .is_err(),
                "{source}"
            );
        }
    }
}
