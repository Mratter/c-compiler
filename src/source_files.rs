#[cfg(not(target_arch = "wasm32"))]
pub use std::fs::{canonicalize, read_to_string};

#[cfg(not(target_arch = "wasm32"))]
pub fn exists(path: &std::path::Path) -> bool {
    path.is_file()
}

#[cfg(target_arch = "wasm32")]
mod virtual_files {
    use std::{
        cell::RefCell,
        collections::HashMap,
        io,
        path::{Component, Path, PathBuf},
    };
    thread_local! {static FILES:RefCell<HashMap<PathBuf,String>>=RefCell::new(HashMap::new());}
    fn key(path: &Path) -> PathBuf {
        let mut result = PathBuf::from("/");
        for part in path.components() {
            match part {
                Component::Normal(s) => result.push(s),
                Component::ParentDir => {
                    result.pop();
                }
                _ => (),
            }
        }
        result
    }
    pub fn put(name: &str, source: String) {
        FILES.with_borrow_mut(|f| f.insert(key(Path::new(name)), source));
    }
    pub fn exists(p: &Path) -> bool {
        FILES.with_borrow(|f| f.contains_key(&key(p)))
    }
    pub fn canonicalize(p: &Path) -> io::Result<PathBuf> {
        Ok(key(p))
    }
    pub fn read_to_string(p: &Path) -> io::Result<String> {
        FILES
            .with_borrow(|f| f.get(&key(p)).cloned())
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, p.display().to_string()))
    }
}
#[cfg(target_arch = "wasm32")]
pub use virtual_files::*;
