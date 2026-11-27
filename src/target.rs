use std::cell::Cell;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Target {
    X86,
    Wasm,
}

thread_local! { static ACTIVE: Cell<Target> = const {Cell::new(Target::X86)}; }

impl Target {
    pub fn current() -> Self {
        ACTIVE.get()
    }
    pub fn word(self) -> usize {
        match self {
            Self::X86 => 8,
            Self::Wasm => 4,
        }
    }
    // Type queries during a translation all use the same C data model, including
    // queries made by constant evaluation and by nested record layout.
    pub fn with<R>(self, f: impl FnOnce() -> R) -> R {
        struct Restore(Target);
        impl Drop for Restore {
            fn drop(&mut self) {
                ACTIVE.set(self.0);
            }
        }
        let _restore = Restore(ACTIVE.replace(self));
        f()
    }
}
