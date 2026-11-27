#include "lua.h"
#include "lauxlib.h"
#include "lualib.h"
#include <stdio.h>
int run_source(const char *source) {
    lua_State *L = luaL_newstate();
    if (!L) return 1;
    luaL_openlibs(L);
    int code = luaL_dostring(L, source);
    if (code) fprintf(stderr, "%s\n", lua_tostring(L, -1));
    lua_close(L);
    return code;
}
