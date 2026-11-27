use std::{
    env, fs,
    io::{self, Write},
    path::PathBuf,
    process::ExitCode,
};

mod ast;
#[cfg(target_arch = "wasm32")]
mod browser;
mod condition;
mod constant;
mod float;
mod flow;
mod integer;
mod ir;
mod lexer;
mod literal;
mod macros;
mod parser;
mod preprocess;
mod real_literal;
mod record;
mod source_files;
mod ssa;
mod target;
mod wasm;
mod x86;

fn parse_unit(owned: &[String], permissive: bool) -> Result<parser::Unit, String> {
    let tokens = owned
        .iter()
        .map(|s| match s.as_str() {
            "__inline" | "__inline__" => "inline",
            "__signed" | "__signed__" => "signed",
            w => w,
        })
        .collect::<Vec<_>>();
    parser::parse(&tokens, permissive)
}

fn compile(
    owned: &[String],
    permissive: bool,
    optimize: bool,
    disabled: ssa::Disabled,
) -> Result<Vec<u8>, String> {
    let unit = parse_unit(owned, permissive)?;
    if target::Target::current() == target::Target::Wasm {
        wasm::emit(&[unit], optimize, disabled)
    } else {
        x86::emit(&unit, optimize, disabled).map(String::into_bytes)
    }
}

fn run() -> Result<(), String> {
    let mut args = env::args_os().skip(1);
    let mut includes = Vec::new();
    let mut paths = Vec::new();
    let mut target = target::Target::X86;
    let mut optimize = false;
    let mut disabled = ssa::Disabled::None;
    let mut permissive = false;
    let mut preprocess_only = false;
    let mut dump_ssa = false;
    let mut dump_ast = false;
    let mut defines = Vec::new();
    while let Some(arg) = args.next() {
        if let Some(pass) = arg.to_str().and_then(|s| s.strip_prefix("--disable-ssa=")) {
            disabled = match pass {
                "constants" => ssa::Disabled::Constants,
                "copies" => ssa::Disabled::Copies,
                "numbering" => ssa::Disabled::Numbering,
                "dead" => ssa::Disabled::Dead,
                "registers" => ssa::Disabled::Registers,
                _ => return Err(format!("unknown SSA pass '{pass}'")),
            };
        } else if arg == "--target=wasm32" {
            target = target::Target::Wasm;
        } else if arg == "-O0" || arg == "-O2" {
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
        } else if arg == "--dump-ast" {
            dump_ast = true;
        } else if arg == "--dump-ssa" {
            dump_ssa = true;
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
        } else {
            paths.push(PathBuf::from(arg));
        }
    }
    if paths.is_empty()
        || paths.len() > 1
            && (target != target::Target::Wasm || preprocess_only || dump_ssa || dump_ast)
    {
        return Err("expected a C source file (multiple files require --target=wasm32)".into());
    }
    if optimize {
        defines.insert(0, "__OPTIMIZE__=1".into());
    }
    let bytes = target.with(|| {
        let mut units = Vec::new();
        for path in &paths {
            let source =
                fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
            let tokens = preprocess::process(&source, path, &includes, &defines)
                .map_err(|e| format!("{}: {e}", path.display()))?;
            if preprocess_only {
                return Ok(format!("{}\n", tokens.join(" ")).into_bytes());
            }
            if dump_ast {
                let unit = parse_unit(&tokens, permissive)?;
                return Ok(unit
                    .functions
                    .iter()
                    .map(|f| format!("{} {:#?}\n", f.name, f.body))
                    .collect::<String>()
                    .into_bytes());
            }
            if dump_ssa {
                let unit = parse_unit(&tokens, permissive)?;
                return Ok(ssa::describe(&unit.functions, disabled).into_bytes());
            }
            if paths.len() == 1 {
                return compile(&tokens, permissive, optimize, disabled);
            }
            units.push(
                parse_unit(&tokens, permissive).map_err(|e| format!("{}: {e}", path.display()))?,
            );
        }
        wasm::emit(&units, optimize, disabled)
    })?;
    io::stdout()
        .lock()
        .write_all(&bytes)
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
                    .and_then(|tokens| compile(&tokens, false, false, crate::ssa::Disabled::None))
                    .is_err(),
                "{source}"
            );
        }
    }
}
