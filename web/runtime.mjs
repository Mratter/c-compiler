// Guest functions and the permitted prebuilt libc share one memory and an
// indirect function table. Each call to instantiate creates fresh C process state.
export function instantiate(guestModule, libcModule, wasi) {
  let guest, libc;
  function unsupported(result) {
    new DataView(guest.exports.memory.buffer).setInt32(libc.exports.errno.value, 52, true);
    return result;
  }
  const host = {
    host_random(pointer, length) {
      const bytes = new Uint8Array(guest.exports.memory.buffer, pointer, length);
      for (let offset = 0; offset < length; offset += 65536) {
        crypto.getRandomValues(bytes.subarray(offset, offset + 65536));
      }
      return length;
    },
    host_julian_day: () => Date.now() / 86400000 + 2440587.5,
    tmpfile: () => unsupported(0),
    system: command => command ? unsupported(-1) : 0,
    clock: () => -1n,
  };
  const calls = Object.create(null);
  for (const {name} of WebAssembly.Module.imports(guestModule)) {
    calls[name] = Object.hasOwn(host, name) ? host[name] : (...args) => {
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
    if (!(symbol in libc.exports) && !Object.hasOwn(host, name)) throw new Error("unresolved C symbol "+symbol);
  }
  return {guest: guest.exports, libc};
}
