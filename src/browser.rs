use crate::{compile, preprocess, source_files, target::Target};
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
};

thread_local! {
    static IO:RefCell<Vec<u8>>=const {RefCell::new(Vec::new())};
}

// JavaScript writes only to the returned buffer and reads it before the next call.
#[unsafe(no_mangle)]
pub extern "C" fn input_buffer(size: usize) -> *mut u8 {
    IO.with_borrow_mut(|b| {
        b.resize(size, 0);
        b.as_mut_ptr()
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn output_size() -> usize {
    IO.with_borrow(Vec::len)
}
#[unsafe(no_mangle)]
pub extern "C" fn output_buffer() -> *const u8 {
    IO.with_borrow(|b| b.as_ptr())
}
#[unsafe(no_mangle)]
pub extern "C" fn add_header(path_size: usize) -> u32 {
    IO.with_borrow(|b| {
        let Some((name, body)) = b.split_at_checked(path_size) else {
            return 1;
        };
        let (Ok(name), Ok(body)) = (std::str::from_utf8(name), std::str::from_utf8(body)) else {
            return 1;
        };
        source_files::put(name, body.into());
        0
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn compile_c() -> u32 {
    let bytes = IO.with_borrow_mut(std::mem::take);
    let result = Target::Wasm.with(|| {
        let source = String::from_utf8(bytes).map_err(|_| "C source must be UTF-8")?;
        let tokens = preprocess::process(
            &source,
            Path::new("/playground.c"),
            &[PathBuf::from("/compiler"), PathBuf::from("/wasi")],
            &[],
        )?;
        compile(&tokens, Default::default(), false, crate::ssa::Disabled::None)
    });
    let (code, data) = match result {
        Ok(bytes) => (0, bytes),
        Err(message) => (1, message.into_bytes()),
    };
    IO.with_borrow_mut(|buf| *buf = data);
    code
}
