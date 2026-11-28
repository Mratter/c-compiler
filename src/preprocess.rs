use crate::{
    lexer,
    macros::{self, Definition},
};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

pub fn process(
    source: &str,
    path: &Path,
    includes: &[PathBuf],
    defines: &[String],
) -> Result<Vec<String>, String> {
    let mut pp = Preprocessor {
        names: HashMap::new(),
        once: HashSet::new(),
        saved_names: HashMap::new(),
        pack: 0,
        pack_stack: Vec::new(),
        includes,
        budget: 2_000_000,
        next_id: 0,
    };
    let wasm = crate::target::Target::current() == crate::target::Target::Wasm;
    let platform = if wasm {
        ["__wasm__", "__wasm32__", "__wasi__"]
    } else {
        ["__x86_64__", "__linux__", "__LP64__"]
    };
    for name in platform.into_iter().chain(["__STDC__", "__STDC_HOSTED__"]) {
        macros::define(&mut pp.names, name, &["1"], pp.next_id)?;
        pp.next_id += 1;
    }
    for (name, body) in [
        ("__STDC_VERSION__", "199901L"),
        ("__INT8_TYPE__", "signed char"),
        ("__UINT8_TYPE__", "unsigned char"),
        ("__INT16_TYPE__", "short int"),
        ("__UINT16_TYPE__", "short unsigned int"),
        ("__INT32_TYPE__", "int"),
        ("__UINT32_TYPE__", "unsigned int"),
        (
            "__INT64_TYPE__",
            if wasm { "long long int" } else { "long int" },
        ),
        (
            "__UINT64_TYPE__",
            if wasm {
                "long long unsigned int"
            } else {
                "long unsigned int"
            },
        ),
        ("__INTPTR_TYPE__", "long int"),
        ("__UINTPTR_TYPE__", "long unsigned int"),
        ("__SIZE_TYPE__", "long unsigned int"),
        ("__PTRDIFF_TYPE__", "long int"),
        ("__WCHAR_TYPE__", "int"),
        ("__WINT_TYPE__", "unsigned int"),
        ("__FLT_MANT_DIG__", "24"),
        ("__FLT_MAX__", "0x1.fffffep127F"),
        ("__FLT_MIN__", "0x1p-126F"),
        ("__DBL_MIN__", "0x1p-1022"),
        ("__FLT_EPSILON__", "0x1p-23F"),
        ("__DBL_EPSILON__", "0x1p-52"),
        ("__DBL_MANT_DIG__", "53"),
        ("__LDBL_MANT_DIG__", if wasm { "113" } else { "64" }),
        ("__DBL_MAX_EXP__", "1024"),
        ("__DBL_MAX_10_EXP__", "308"),
        ("__FLT_RADIX__", "2"),
        ("__DBL_MAX__", "1.7976931348623157e308"),
        ("__CHAR_BIT__", "8"),
        ("__ORDER_LITTLE_ENDIAN__", "1234"),
        ("__ORDER_BIG_ENDIAN__", "4321"),
        ("__BYTE_ORDER__", "__ORDER_LITTLE_ENDIAN__"),
        ("__SCHAR_MAX__", "127"),
        ("__SHRT_MAX__", "32767"),
        ("__INT_MAX__", "2147483647"),
        (
            "__LONG_MAX__",
            if wasm {
                "2147483647L"
            } else {
                "9223372036854775807L"
            },
        ),
        ("__LONG_LONG_MAX__", "9223372036854775807LL"),
        ("__SIZEOF_POINTER__", if wasm { "4" } else { "8" }),
        ("__SIZEOF_LONG__", if wasm { "4" } else { "8" }),
        ("__SIZEOF_INT__", "4"),
        ("__SIZEOF_SHORT__", "2"),
        ("__SIZEOF_LONG_LONG__", "8"),
        ("__SIZEOF_FLOAT__", "4"),
        ("__SIZEOF_DOUBLE__", "8"),
        ("__SIZEOF_LONG_DOUBLE__", "16"),
        ("__SIZEOF_SIZE_T__", if wasm { "4" } else { "8" }),
        ("__SIZEOF_PTRDIFF_T__", if wasm { "4" } else { "8" }),
        ("__SIZEOF_WCHAR_T__", "4"),
        ("__SIZEOF_WINT_T__", "4"),
        ("__BIGGEST_ALIGNMENT__", "16"),
        ("__INTMAX_TYPE__", if wasm { "long long int" } else { "long int" }),
        (
            "__UINTMAX_TYPE__",
            if wasm {
                "long long unsigned int"
            } else {
                "long unsigned int"
            },
        ),
        ("__INTMAX_MAX__", if wasm { "9223372036854775807LL" } else { "9223372036854775807L" }),
        (
            "__UINTMAX_MAX__",
            if wasm {
                "18446744073709551615ULL"
            } else {
                "18446744073709551615UL"
            },
        ),
        ("__SIZE_MAX__", if wasm { "4294967295UL" } else { "18446744073709551615UL" }),
        ("__PTRDIFF_MAX__", if wasm { "2147483647L" } else { "9223372036854775807L" }),
        ("__INTPTR_MAX__", if wasm { "2147483647L" } else { "9223372036854775807L" }),
        ("__UINTPTR_MAX__", if wasm { "4294967295UL" } else { "18446744073709551615UL" }),
        ("__WCHAR_MAX__", "2147483647"),
        ("__WCHAR_MIN__", " ( - 2147483647 - 1 )"),
        ("__SCHAR_WIDTH__", "8"),
        ("__SHRT_WIDTH__", "16"),
        ("__INT_WIDTH__", "32"),
        ("__LONG_WIDTH__", if wasm { "32" } else { "64" }),
        ("__LONG_LONG_WIDTH__", "64"),
        ("__PTRDIFF_WIDTH__", if wasm { "32" } else { "64" }),
        ("__SIZE_WIDTH__", if wasm { "32" } else { "64" }),
        ("__INT_LEAST8_TYPE__", "signed char"),
        ("__UINT_LEAST8_TYPE__", "unsigned char"),
        ("__INT_LEAST16_TYPE__", "short int"),
        ("__UINT_LEAST16_TYPE__", "short unsigned int"),
        ("__INT_LEAST32_TYPE__", "int"),
        ("__UINT_LEAST32_TYPE__", "unsigned int"),
        ("__INT_LEAST64_TYPE__", if wasm { "long long int" } else { "long int" }),
        (
            "__UINT_LEAST64_TYPE__",
            if wasm {
                "long long unsigned int"
            } else {
                "long unsigned int"
            },
        ),
        ("__INT_FAST8_TYPE__", "signed char"),
        ("__UINT_FAST8_TYPE__", "unsigned char"),
        ("__INT_FAST16_TYPE__", if wasm { "int" } else { "long int" }),
        ("__UINT_FAST16_TYPE__", if wasm { "unsigned int" } else { "long unsigned int" }),
        ("__INT_FAST32_TYPE__", if wasm { "int" } else { "long int" }),
        ("__UINT_FAST32_TYPE__", if wasm { "unsigned int" } else { "long unsigned int" }),
        ("__INT_FAST64_TYPE__", if wasm { "long long int" } else { "long int" }),
        (
            "__UINT_FAST64_TYPE__",
            if wasm {
                "long long unsigned int"
            } else {
                "long unsigned int"
            },
        ),
        ("__CHAR16_TYPE__", "short unsigned int"),
        ("__CHAR32_TYPE__", "unsigned int"),
        ("__SIG_ATOMIC_TYPE__", "int"),
        ("__FLT_DIG__", "6"),
        ("__DBL_DIG__", "15"),
        // A leading space keeps a parenthesized body from reading as parameters.
        ("__FLT_MIN_EXP__", " ( - 125 )"),
        ("__DBL_MIN_EXP__", " ( - 1021 )"),
        ("__FLT_MAX_EXP__", "128"),
        ("__FLT_MIN_10_EXP__", " ( - 37 )"),
        ("__DBL_MIN_10_EXP__", " ( - 307 )"),
        ("__FLT_MAX_10_EXP__", "38"),
        ("__DBL_DENORM_MIN__", "4.9406564584124654e-324"),
        ("__FLT_DENORM_MIN__", "1.40129846432481707092e-45F"),
        ("__LDBL_MAX_EXP__", "16384"),
        ("__LDBL_MIN_EXP__", " ( - 16381 )"),
        ("__LDBL_DIG__", if wasm { "33" } else { "18" }),
        (
            "__LDBL_MAX__",
            if wasm {
                "1.18973149535723176508575932662800702e4932L"
            } else {
                "1.18973149535723176502e+4932L"
            },
        ),
        (
            "__LDBL_MIN__",
            if wasm {
                "3.36210314311209350626267781732175260e-4932L"
            } else {
                "3.36210314311209350626e-4932L"
            },
        ),
        (
            "__LDBL_EPSILON__",
            if wasm {
                "1.92592994438723585305597794258492732e-34L"
            } else {
                "1.08420217248550443401e-19L"
            },
        ),
    ] {
        macros::define(
            &mut pp.names,
            name,
            &body.split_whitespace().collect::<Vec<_>>(),
            pp.next_id,
        )?;
        pp.next_id += 1;
    }
    if wasm {
        macros::define(&mut pp.names, "__ILP32__", &["1"], pp.next_id)?;
        pp.next_id += 1;
    }
    for option in defines {
        let (name, body) = option.split_once('=').unwrap_or((option, "1"));
        if !macros::identifier(name) {
            return Err(format!("invalid macro name in -D: {name}"));
        }
        macros::define(&mut pp.names, name, &lexer::tokenize(body)?, pp.next_id)?;
        pp.next_id += 1;
    }
    let mut output = Vec::new();
    pp.file(source, path, 0, 0, &mut output)?;
    Ok(output)
}

struct Preprocessor<'a> {
    names: HashMap<String, Definition>,
    once: HashSet<PathBuf>,
    saved_names: HashMap<String, Vec<Option<Definition>>>,
    pack: usize,
    pack_stack: Vec<usize>,
    includes: &'a [PathBuf],
    budget: usize,
    next_id: usize,
}

impl Preprocessor<'_> {
    fn file(
        &mut self,
        source: &str,
        path: &Path,
        depth: usize,
        next_include: usize,
        output: &mut Vec<String>,
    ) -> Result<(), String> {
        if depth >= 64 {
            return Err("include nesting limit exceeded".into());
        }
        let normalized = source.replace("\r\n", "\n");
        let mut source = String::new();
        let mut starts = vec![0];
        for line in normalized.split_inclusive('\n') {
            if let Some(part) = line.strip_suffix("\\\n") {
                source.push_str(part);
            } else {
                source.push_str(line);
            }
            if line.ends_with('\n') {
                starts.push(source.len());
            }
        }
        let previous_file = self.names.remove("__FILE__");
        let previous_line = self.names.remove("__LINE__");
        self.location_macro("__FILE__", &quote_file(&path.to_string_lossy()))?;
        self.location_macro("__LINE__", "1")?;
        let mut adjust = 0i64;
        let mut pending_lines = Vec::new();
        let tokens = lexer::tokenize(&source)?;
        let mut pending = Vec::new();
        let mut enabled = true;
        let mut conditions = Vec::new();
        for line in tokens.split(|t| *t == "\n") {
            let Some(directive) = line.strip_prefix(&["#"]) else {
                if enabled {
                    for word in line {
                        let offset = word.as_ptr() as usize - source.as_ptr() as usize;
                        let physical = starts.partition_point(|start| *start <= offset);
                        pending_lines.push((physical as i64 + adjust) as u32);
                    }
                    pending.extend_from_slice(line);
                }
                continue;
            };
            output.extend(macros::expand_lines(
                &pending,
                &pending_lines,
                &self.names,
                &mut self.budget,
            )?);
            pending.clear();
            pending_lines.clear();
            let offset = line[0].as_ptr() as usize - source.as_ptr() as usize;
            let physical = starts.partition_point(|start| *start <= offset) as i64;
            self.location_macro("__LINE__", &(physical + adjust).to_string())?;
            match directive {
                [kind @ ("if" | "ifdef" | "ifndef"), words @ ..] => {
                    let selected = if !enabled {
                        false
                    } else if *kind == "if" {
                        crate::condition::evaluate(words, &self.names, &mut self.budget)?
                    } else {
                        let [name] = words else {
                            return Err(format!("invalid #{kind}"));
                        };
                        if !macros::identifier(name) {
                            return Err(format!("invalid #{kind} macro name"));
                        }
                        self.names.contains_key(*name) == (*kind == "ifdef")
                    };
                    conditions.push((enabled, selected, false));
                    enabled = selected;
                }
                ["elif", words @ ..] => {
                    let (parent, taken, seen_else) =
                        conditions.last_mut().ok_or("unmatched #elif")?;
                    if *seen_else {
                        return Err("#elif after #else".into());
                    }
                    enabled = *parent
                        && !*taken
                        && crate::condition::evaluate(words, &self.names, &mut self.budget)?;
                    *taken |= enabled;
                }
                ["else"] => {
                    let (parent, taken, seen_else) =
                        conditions.last_mut().ok_or("unmatched #else")?;
                    if *seen_else {
                        return Err("duplicate #else".into());
                    }
                    *seen_else = true;
                    enabled = *parent && !*taken;
                }
                ["endif"] => {
                    enabled = conditions.pop().ok_or("unmatched #endif")?.0;
                }
                ["else" | "endif", ..] => {
                    return Err(format!(
                        "unsupported conditional directive #{}",
                        directive[0]
                    ));
                }
                _ if !enabled => (),
                ["pragma", "pack", "(", args @ .., ")"] => {
                    let n = match args {
                        [] => 0,
                        ["push"] => {
                            self.pack_stack.push(self.pack);
                            self.pack
                        }
                        ["pop"] => self.pack_stack.pop().ok_or("unmatched #pragma pack(pop)")?,
                        ["push", ",", n] | [n] => {
                            let n = n
                                .parse::<usize>()
                                .ok()
                                .filter(|v| matches!(v, 1 | 2 | 4 | 8 | 16))
                                .ok_or("unsupported #pragma pack alignment")?;
                            if args.len() > 1 {
                                self.pack_stack.push(self.pack);
                            }
                            n
                        }
                        _ => return Err("unsupported #pragma pack arguments".into()),
                    };
                    self.pack = n;
                    output.push(format!("\n#pragma pack({n})\n"));
                }
                ["pragma", op @ ("push_macro" | "pop_macro"), "(", name, ")"] => {
                    let name = name
                        .strip_prefix('"')
                        .and_then(|s| s.strip_suffix('"'))
                        .filter(|s| macros::identifier(s))
                        .ok_or("expected quoted macro name")?;
                    let stack = self.saved_names.entry(name.into()).or_default();
                    if *op == "push_macro" {
                        stack.push(self.names.get(name).cloned());
                    } else if let Some(old) = stack.pop() {
                        self.names.remove(name);
                        if let Some(definition) = old {
                            self.names.insert(name.into(), definition);
                        }
                    }
                }
                ["pragma", "once"] => {
                    self.once.insert(
                        crate::source_files::canonicalize(path).map_err(|e| e.to_string())?,
                    );
                }
                ["pragma", "GCC", "diagnostic" | "system_header", ..] => (),
                ["error", words @ ..] => return Err(format!("#error {}", words.join(" "))),
                ["define", name, body @ ..] if macros::identifier(name) => {
                    macros::define(&mut self.names, name, body, self.next_id)?;
                    self.next_id += 1;
                }
                ["line", words @ ..] => {
                    let args = macros::expand(words, &self.names, &mut self.budget)?;
                    let n = args
                        .first()
                        .and_then(|s| s.parse::<u32>().ok())
                        .filter(|n| *n > 0 && *n <= i32::MAX as u32)
                        .ok_or("invalid #line number")?;
                    if let Some(name) = args.get(1) {
                        if args.len() != 2 || !name.starts_with('"') {
                            return Err("invalid #line filename".into());
                        }
                        self.location_macro("__FILE__", name)?;
                    }
                    adjust = i64::from(n) - physical - 1;
                }
                ["undef", name] if macros::identifier(name) => {
                    self.names.remove(*name);
                }
                [kind @ ("include" | "include_next"), words @ ..] => {
                    let literal =
                        matches!(words, [t] if t.starts_with('"')) || words.first() == Some(&"<");
                    let expanded;
                    let operand = if literal {
                        words.to_vec()
                    } else {
                        expanded = macros::expand(words, &self.names, &mut self.budget)?;
                        expanded.iter().map(String::as_str).collect()
                    };
                    let (quoted, name) = match operand.as_slice() {
                        [t] if t.starts_with('"') && t.ends_with('"') => {
                            (true, t[1..t.len() - 1].to_owned())
                        }
                        ["<", parts @ .., ">"] if !parts.is_empty() => (false, parts.concat()),
                        _ => return Err("expected a header name after #include".into()),
                    };
                    let next = *kind == "include_next";
                    let local = path
                        .parent()
                        .filter(|_| quoted && !next)
                        .map(|dir| (dir.join(&name), next_include));
                    let search = self
                        .includes
                        .iter()
                        .enumerate()
                        .skip(if next { next_include } else { 0 })
                        .map(|(i, dir)| (dir.join(&name), i + 1));
                    let (header, resume) = local
                        .into_iter()
                        .chain(search)
                        .find(|(p, _)| crate::source_files::exists(p))
                        .ok_or_else(|| format!("header '{name}' not found"))?;
                    if !self.once.is_empty()
                        && self.once.contains(
                            &crate::source_files::canonicalize(&header)
                                .map_err(|e| e.to_string())?,
                        )
                    {
                        continue;
                    }
                    let contents = crate::source_files::read_to_string(&header)
                        .map_err(|e| format!("reading '{name}': {e}"))?;
                    self.file(&contents, &header, depth + 1, resume, output)
                        .map_err(|e| format!("{name}: {e}"))?;
                }
                [] => (),
                [kind, ..] => {
                    return Err(format!(
                        "unsupported preprocessing directive #{kind} {}",
                        directive[1..].join(" ")
                    ));
                }
            }
        }
        if !conditions.is_empty() {
            return Err("missing #endif".into());
        }
        output.extend(macros::expand_lines(
            &pending,
            &pending_lines,
            &self.names,
            &mut self.budget,
        )?);
        self.names.remove("__FILE__");
        self.names.remove("__LINE__");
        if let Some(old) = previous_file {
            self.names.insert("__FILE__".into(), old);
        }
        if let Some(old) = previous_line {
            self.names.insert("__LINE__".into(), old);
        }
        Ok(())
    }
    fn location_macro(&mut self, name: &str, value: &str) -> Result<(), String> {
        self.names.remove(name);
        macros::define(&mut self.names, name, &[value], self.next_id)?;
        self.next_id += 1;
        Ok(())
    }
}
fn quote_file(name: &str) -> String {
    format!("\"{}\"", name.replace('\\', "\\\\").replace('"', "\\\""))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pp(source: &str) -> Result<Vec<String>, String> {
        process(source, Path::new("test.c"), &[], &[])
    }

    #[test]
    fn expands_at_use_and_leaves_recursive_reference_unexpanded() {
        assert_eq!(
            pp("#define N K\n#define K (3)\nN\n#undef K\n#define K N\nN").unwrap(),
            ["(", "3", ")", "N"]
        );
    }

    #[test]
    fn ignores_inactive_text_and_detects_unbalanced_conditionals() {
        assert_eq!(
            pp("#ifdef NEVER\n#bogus\n#ifndef ALSO\nno\n#endif\n#else\nyes\n#endif").unwrap(),
            ["yes"]
        );
        assert!(pp("#ifndef N").is_err());
    }

    #[test]
    fn conditions_preserve_signedness_and_skip_unevaluated_arithmetic() {
        let source = "#define G(x) (2*(x))\n#if defined G && G(3)==6 && (-1 < 1U)\nno\n#elif (1 ? -1 : 0U) > 1 && (1 || 1/0) && (-8 >> 1) == -4\nyes\n#elif 1/0\nno\n#endif";
        assert_eq!(pp(source).unwrap(), ["yes"]);
        assert_eq!(
            pp("#if 0\n#if invalid(\n#endif\n#else\nyes\n#endif").unwrap(),
            ["yes"]
        );
        assert!(pp("#if 1/0\n#endif").is_err());
        assert!(pp("#if (1\n#endif").is_err());
    }

    #[test]
    fn rescans_function_macros_across_newlines_and_argument_boundaries() {
        assert_eq!(
            pp("#define A F\n#define F(x) (x)\nA\n(F(2))").unwrap(),
            ["(", "(", "2", ")", ")"]
        );
        assert_eq!(pp("#define F(x) F(x)\nF(1)").unwrap(), ["F", "(", "1", ")"]);
        assert_eq!(
            pp("#define skip(x) 1\n#define two(x,y) x y\nskip(two(1))").unwrap(),
            ["1"]
        );
        assert!(pp("#define G(a,b) a\nG(1)").is_err());
    }
}
