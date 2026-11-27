import {instantiate} from "./runtime.mjs";
import {Exit,wasiHost} from "./wasi.mjs";
const encoder=new TextEncoder(), decoder=new TextDecoder();
const modules=new Map();
async function asset(name) {
  if(!modules.has(name)) modules.set(name,(async()=>{
    const file=await fetch("./dist/"+name+".wasm");
    if(!file.ok)throw new Error("Could not load "+name+" ("+file.status+")");
    return WebAssembly.compile(await file.arrayBuffer());
  })());
  return modules.get(name);
}
let compiler;
async function compile(source){
  if(!compiler){
    compiler=new WebAssembly.Instance(await asset("compiler")).exports;
    const response=await fetch("./dist/headers.json");
    if(!response.ok)throw new Error("Missing C headers");
    for(const [path,contents] of Object.entries(await response.json())){
      const name=encoder.encode(path),body=encoder.encode(contents);
      const p=compiler.input_buffer(name.length+body.length);
      const mem=new Uint8Array(compiler.memory.buffer);mem.set(name,p);mem.set(body,p+name.length);
      if(compiler.add_header(name.length))throw new Error("Failed to install "+path);
    }
  }
  const input=encoder.encode(source),p=compiler.input_buffer(input.length);
  new Uint8Array(compiler.memory.buffer).set(input,p);
  const failed=compiler.compile_c();
  const result=new Uint8Array(compiler.memory.buffer,compiler.output_buffer(),compiler.output_size()).slice();
  if(failed)throw new Error(decoder.decode(result));
  return [await WebAssembly.compile(result),result.length];
}
self.onmessage=async({data:{mode,source}})=>{
  const chunks=[];let count=0,program;
  const output=()=>{const data=new Uint8Array(count);let p=0;for(const c of chunks){data.set(c,p);p+=c.length;}return decoder.decode(data);};
  try {
    const [module,size]=mode==="c"?await compile(source):[await asset(mode),0];
    self.postMessage({state:"Running"});
    const wasi=wasiHost(()=>program.guest.memory,chunk=>{if(count+chunk.length>1048576)throw new Error("Output exceeds 1 MiB");chunks.push(chunk);count+=chunk.length;});
    program=instantiate(module,await asset("libc"),wasi);
    let code=0;
    try{
      if(mode==="c")code=program.guest.main(0,0)??0;
      else {
        const bytes=encoder.encode(source),p=program.libc.exports.malloc(bytes.length+1);
        new Uint8Array(program.guest.memory.buffer).set(bytes,p);
        new Uint8Array(program.guest.memory.buffer)[p+bytes.length]=0;
        code=program.guest.run_source(p);
      }
      program.libc.exports.exit(code);
    }catch(error){if(!(error instanceof Exit))throw error;code=error.code;}
    self.postMessage({output:output(),details:(size?size.toLocaleString()+" byte module · ":"")+"Exit "+code,error:code!==0});
  }catch(error){self.postMessage({error:true,output:output()+error.message});}
};
