import fs from "node:fs";
import { WASI } from "node:wasi";
import { instantiate } from "../web/runtime.mjs";
// The working directory is the root preopen, so relative paths name files in it.
const wasi = new WASI({version:"preview1",args:["program"],env:{},preopens:{"/":process.cwd()}});
class Exit { constructor(code) {this.code=code;} }
const imports = {...wasi.wasiImport, proc_exit(code) {throw new Exit(code);}};
try {
  const {guest,libc} = instantiate(new WebAssembly.Module(fs.readFileSync(process.argv[2])),
    new WebAssembly.Module(fs.readFileSync(new URL("../web/dist/libc.wasm",import.meta.url))),imports);
  wasi.initialize(libc);
  // Constructors register the preopened directories with the C library.
  libc.exports.__wasm_call_ctors();
  const code = guest.main(0,0);
  libc.exports.exit(code || 0);
} catch (error) {
  if (error instanceof Exit) process.exitCode = error.code;
  else {console.error(error.message);process.exitCode=125;}
}
