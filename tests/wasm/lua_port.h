/* WASI provides no named temporary-file service. Report that failure through
   Lua's normal os.tmpname error path. */
#define LUA_TMPNAMBUFSIZE 1
#define lua_tmpnam(buffer,error) ((void)(buffer),(error)=1)
