#include "sqlite3.h"
#include <stdio.h>
#include <string.h>

/* This host accepts :memory: databases. Requests to open disk files get an
   SQLite error. The pager uses its normal in-memory journal and page cache. */
static int no_open(sqlite3_vfs *v,const char *n,sqlite3_file *f,int flags,int *out) {
    f->pMethods = 0;
    return SQLITE_CANTOPEN;
}
static int no_delete(sqlite3_vfs *v,const char *n,int sync){return SQLITE_IOERR_DELETE;}
static int access_path(sqlite3_vfs *v,const char *n,int mode,int *present){*present=0;return SQLITE_OK;}
static int full_path(sqlite3_vfs *v,const char *n,int len,char *out){sqlite3_snprintf(len,out,"%s",n);return SQLITE_OK;}
extern int host_random(void *,int);
extern double host_julian_day(void);
static int randomness(sqlite3_vfs *v,int n,char *p){return host_random(p,n);}
static int current_time(sqlite3_vfs *v,double *out){*out=host_julian_day();return SQLITE_OK;}
static sqlite3_vfs memory_host={
    .iVersion=1,.szOsFile=sizeof(sqlite3_file),.mxPathname=256,.zName="browser",
    .xOpen=no_open,.xDelete=no_delete,.xAccess=access_path,.xFullPathname=full_path,
    .xRandomness=randomness,.xCurrentTime=current_time
};
int sqlite3_os_init(void){return sqlite3_vfs_register(&memory_host,1);}
int sqlite3_os_end(void){return SQLITE_OK;}
int run_source(const char *source) {
    sqlite3 *db=0;
    int rc=sqlite3_open(":memory:",&db);
    while(rc==SQLITE_OK && *source) {
        sqlite3_stmt *stmt=0;
        const char *tail;
        rc=sqlite3_prepare_v2(db,source,-1,&stmt,&tail);
        if(rc!=SQLITE_OK) break;
        source=tail;
        if(!stmt) continue;
        int cols=sqlite3_column_count(stmt);
        for(int i=0;i<cols;i++)printf("%s%s",i?"\t":"",sqlite3_column_name(stmt,i));
        if(cols)putchar('\n');
        while((rc=sqlite3_step(stmt))==SQLITE_ROW) {
            for(int i=0;i<cols;i++) {
                const unsigned char *s=sqlite3_column_text(stmt,i);
                printf("%s%s",i?"\t":"",s?(const char*)s:"NULL");
            }
            putchar('\n');
        }
        int final=sqlite3_finalize(stmt);
        if(rc==SQLITE_DONE)rc=final;
    }
    if(rc!=SQLITE_OK)fprintf(stderr,"%s\n",sqlite3_errmsg(db));
    sqlite3_close(db);
    return rc;
}
