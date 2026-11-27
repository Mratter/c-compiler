typedef long Op(long);
typedef Op *Callback;
long twice(long x) { return 2*x; }
static Callback choose(void) { return &twice; }
long invoke(long (*fn)(long), long x) { return (*fn)(x); }
long sum(long a,long b,long c,long d,long e,long f,long g,long h,long i) {
    return a+b+c+d+e+f+g+h+i;
}
extern int snprintf(char *, unsigned long, const char *, ...);
int main(void) {
    Op *ops[2] = {twice, choose()};
    long (*(*table)[2])(long) = &ops;
    if (invoke((*table)[1], 0x100000001L) != 0x200000002L) return 1;
    if (sum(1, 2, 3, invoke(twice,2), 5, 6, 7, 8, sum(1,1,1,1,1,1,1,1,1)) != 45) return 2;
    char buf[32];
    if (snprintf(buf,sizeof(buf),"%d%d%d%d%ld",1,2,3,4,12345678901L)!=15) return 3;
    return buf[0]!='1' || buf[3]!='4' || buf[14]!='1' || buf[15];
}
