export class Exit {constructor(code){this.code=code;}}
export function wasiHost(getMemory,write) {
  const view=()=>new DataView(getMemory().buffer);
  const bytes=()=>new Uint8Array(getMemory().buffer);
  const sizes=(_,a,b)=>{const v=view();v.setUint32(a,0,true);v.setUint32(b,0,true);return 0;};
  const api={
    args_sizes_get:(a,b)=>sizes(null,a,b), environ_sizes_get:(a,b)=>sizes(null,a,b),
    args_get:()=>0,environ_get:()=>0,
    fd_write(fd,iovs,n,written){
      if(fd!==1&&fd!==2)return 8;
      const v=view(), data=bytes();let total=0;
      for(let i=0;i<n;++i){const p=v.getUint32(iovs+8*i,true),len=v.getUint32(iovs+8*i+4,true);write(data.slice(p,p+len));total+=len;}
      v.setUint32(written,total,true);return 0;
    },
    fd_read(fd,_i,_n,count){if(fd!==0)return 8;view().setUint32(count,0,true);return 0;},
    fd_fdstat_get(fd,p){if(fd>2)return 8;bytes().fill(0,p,p+24);view().setUint8(p,2);return 0;},
    fd_prestat_get:()=>8,fd_prestat_dir_name:()=>8,fd_seek:()=>70,
    clock_time_get(id,_precision,p){const ns=id===1?BigInt(Math.round(performance.now()*1e6)):BigInt(Date.now())*1000000n;view().setBigUint64(p,ns,true);return 0;},
    clock_res_get(_id,p){view().setBigUint64(p,1000n,true);return 0;},
    random_get(p,n){for(let i=0;i<n;i+=65536)crypto.getRandomValues(bytes().subarray(p+i,p+Math.min(n,i+65536)));return 0;},
    proc_exit(code){throw new Exit(code);}
  };
  return new Proxy(api,{get:(obj,name)=>obj[name]??(()=>52)});
}
