/* The 64-bit integer type is long on LP64 targets and long long on ILP32. */
#if __SIZEOF_LONG__ == 8
typedef long wide;
#define WIDE "%ld"
#else
typedef long long wide;
#define WIDE "%lld"
#endif
#include <stdarg.h>
extern int vsnprintf(char *, unsigned long, const char *, va_list);
static wide consume(va_list ap) { return va_arg(ap, wide); }
static int format(char *buf, const char *fmt, ...) {
    va_list ap, copy;
    va_start(ap, fmt);
    va_copy(copy, ap);
    wide first = consume(copy);
    va_end(copy);
    int n = vsnprintf(buf, 32, fmt, ap);
    va_end(ap);
    return first == 12345678901LL && n == 16;
}
static wide tail(int a,int b,int c,int d,int e,int f,int g, ...) {
    va_list ap;
    va_start(ap, g);
    wide last = va_arg(ap, wide);
    va_end(ap);
    return last;
}
int main(void) {
    char buf[32];
    if (!format(buf,WIDE "%d%d%d%d%d",(wide)12345678901LL,2,3,4,5,6)) return 1;
    if (buf[10]!='1' || buf[15]!='6' || buf[16]) return 2;
    return tail(1,2,3,4,5,6,7,(wide)0x100000007LL) != 0x100000007LL;
}
