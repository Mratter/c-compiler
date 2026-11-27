// The independently packaged libc lives above the guest's static data and stack.
// Its allocator may grow the shared memory after the runtime's own data and stack.
pub const LIBC_BASE: usize = 16777216;
pub const LIBC_TABLE_BASE: usize = 8192;
