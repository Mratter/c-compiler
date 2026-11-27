#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "sqlite3.h"

static void check(sqlite3 *db, int status, int expected) {
    if (status != expected) {
        fprintf(stderr, "SQLite returned %d (expected %d): %s\n",
                status, expected, sqlite3_errmsg(db));
        exit(1);
    }
}

static void sql(sqlite3 *db, const char *text) {
    check(db, sqlite3_exec(db, text, 0, 0, 0), SQLITE_OK);
}

static void query(sqlite3 *db, const char *name, const char *text) {
    sqlite3_stmt *s;
    int rc;
    printf("[%s]\n", name);
    check(db, sqlite3_prepare_v2(db, text, -1, &s, 0), SQLITE_OK);
    while ((rc=sqlite3_step(s)) == SQLITE_ROW) {
        for (int i=0; i<sqlite3_column_count(s); ++i) {
            int type = sqlite3_column_type(s,i);
            const unsigned char *bytes = sqlite3_column_text(s,i);
            int n = sqlite3_column_bytes(s,i);
            printf("%d/%d:", type, n);
            for (int j=0; j<n; ++j) printf("%02x", (unsigned)bytes[j]);
            putchar(' ');
        }
        putchar('\n');
    }
    check(db, rc, SQLITE_DONE);
    check(db, sqlite3_finalize(s), SQLITE_OK);
}

int main(void) {
    sqlite3 *db;
    sqlite3_stmt *s;
    if (sqlite3_open("workload.db",&db) != SQLITE_OK) return 1;
    sql(db,"PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON;"
           "CREATE TABLE account(id INTEGER PRIMARY KEY, region TEXT NOT NULL);"
           "CREATE TABLE event(id INTEGER PRIMARY KEY, owner REFERENCES account,"
           " amount INTEGER NOT NULL, payload BLOB, tax INTEGER AS (amount / 8) STORED);"
           "CREATE UNIQUE INDEX ix ON event(owner,amount) WHERE amount>0;"
           "CREATE TABLE audit(id INTEGER PRIMARY KEY, changed INTEGER);"
           "CREATE TRIGGER au AFTER UPDATE ON event BEGIN INSERT INTO audit VALUES(NEW.id,NEW.amount-OLD.amount); END;"
           "WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<64)"
           " INSERT INTO account SELECT x,printf('region-%d',x%7) FROM n; BEGIN;");
    check(db,sqlite3_prepare_v2(db,"INSERT INTO event VALUES(?,?,?,?)",-1,&s,0),SQLITE_OK);
    for (int i=1; i<=4096; ++i) {
        unsigned char payload[3] = {0,0,0};
        payload[0]=i%251; payload[2]=i/256;
        check(db,sqlite3_bind_int(s,1,i),SQLITE_OK);
        check(db,sqlite3_bind_int(s,2,1+i%64),SQLITE_OK);
        check(db,sqlite3_bind_int(s,3,i*3),SQLITE_OK);
        check(db,sqlite3_bind_blob(s,4,payload,3,SQLITE_TRANSIENT),SQLITE_OK);
        check(db,sqlite3_step(s),SQLITE_DONE);
        check(db,sqlite3_reset(s),SQLITE_OK);
    }
    check(db,sqlite3_finalize(s),SQLITE_OK);
    sql(db,"COMMIT; SAVEPOINT cut; DELETE FROM event WHERE id%2=0; ROLLBACK TO cut; RELEASE cut;"
           "UPDATE event SET amount=-amount WHERE id%97=0;");
    check(db,sqlite3_exec(db,"INSERT INTO event(id,owner,amount) VALUES(5000,999,-1)",0,0,0),SQLITE_CONSTRAINT);
    query(db,"join","SELECT region,count(*),sum(tax),min(amount),max(amount) FROM account JOIN event"
          " ON account.id=event.owner GROUP BY region ORDER BY region");
    query(db,"window","SELECT owner,id,amount,lag(amount) OVER(PARTITION BY owner ORDER BY id),"
          " sum(tax) OVER(PARTITION BY owner ORDER BY id ROWS BETWEEN 2 PRECEDING AND CURRENT ROW)"
          " FROM event WHERE id%19=0 ORDER BY owner,id");
    query(db,"blob","SELECT id,hex(payload),typeof(payload),NULL FROM event WHERE id%61=0 ORDER BY id");
    query(db,"index","SELECT id,owner,amount FROM event INDEXED BY ix WHERE amount>0 AND owner=17"
          " AND amount BETWEEN 400 AND 5000 ORDER BY amount");
    check(db,sqlite3_close(db),SQLITE_OK);
    if (sqlite3_open("workload.db",&db)!=SQLITE_OK) return 2;
    query(db,"reopen","SELECT (SELECT count(*) FROM event),count(*),sum(changed) FROM audit");
    query(db,"integrity","PRAGMA integrity_check");
    check(db,sqlite3_close(db),SQLITE_OK);
    return 0;
}
