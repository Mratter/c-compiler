// Guest functions and the permitted prebuilt libc share one memory and an
// indirect function table. Each call to instantiate creates fresh C process state.
export function instantiate(guestModule, libcModule, wasi) {
  let guest, libc;
  const calls = Object.create(null);
  for (const {name} of WebAssembly.Module.imports(guestModule)) {
    calls[name] = (...args) => {
      if (name.startsWith("&")) return libc.exports[name.slice(1)].value;
      return libc.exports[name](...args);
    };
  }
  guest = new WebAssembly.Instance(guestModule, {env: calls});
  const env = {
    memory: guest.exports.memory,
    __indirect_function_table: guest.exports.__indirect_function_table,
    main: (...args) => guest.exports.main(...args),
    __multc3() {throw new Error("complex long double runtime is unavailable");},
  };
  libc = new WebAssembly.Instance(libcModule, {env, wasi_snapshot_preview1: wasi});
  for (const name of Object.keys(calls)) {
    const symbol = name.startsWith("&") ? name.slice(1) : name;
    if (!(symbol in libc.exports)) throw new Error("unresolved C symbol "+symbol);
  }
  return {guest: guest.exports, libc};
}
