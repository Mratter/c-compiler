/* The 64-bit integer type is long on LP64 targets and long long on ILP32. */
#if __SIZEOF_LONG__ == 8
typedef long wide;
#define WIDE "%ld"
#else
typedef long long wide;
#define WIDE "%lld"
#endif
typedef wide Op(wide);
typedef Op *Callback;
wide twice(wide x) { return 2*x; }
static Callback choose(void) { return &twice; }
wide invoke(wide (*fn)(wide), wide x) { return (*fn)(x); }
long sum(long a,long b,long c,long d,long e,long f,long g,long h,long i) {
    return a+b+c+d+e+f+g+h+i;
}
extern int snprintf(char *, unsigned long, const char *, ...);
int main(void) {
    Op *ops[2] = {twice, choose()};
    wide (*(*table)[2])(wide) = &ops;
    if (invoke((*table)[1], 0x100000001LL) != 0x200000002LL) return 1;
    if (sum(1, 2, 3, invoke(twice,2), 5, 6, 7, 8, sum(1,1,1,1,1,1,1,1,1)) != 45) return 2;
    char buf[32];
    if (snprintf(buf,sizeof(buf),"%d%d%d%d" WIDE,1,2,3,4,(wide)12345678901LL)!=15) return 3;
    return buf[0]!='1' || buf[3]!='4' || buf[14]!='1' || buf[15];
}
