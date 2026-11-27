import fs from "node:fs";
import { WASI } from "node:wasi";
import { instantiate } from "../web/runtime.mjs";
const wasi = new WASI({version:"preview1",args:["program"],env:{},preopens:{"/work":process.cwd()}});
class Exit { constructor(code) {this.code=code;} }
const imports = {...wasi.wasiImport, proc_exit(code) {throw new Exit(code);}};
try {
  const {guest,libc} = instantiate(new WebAssembly.Module(fs.readFileSync(process.argv[2])),
    new WebAssembly.Module(fs.readFileSync(new URL("../web/dist/libc.wasm",import.meta.url))),imports);
  wasi.initialize(libc);
  const code = guest.main(0,0);
  libc.exports.exit(code || 0);
} catch (error) {
  if (error instanceof Exit) process.exitCode = error.code;
  else {console.error(error.message);process.exitCode=125;}
}
