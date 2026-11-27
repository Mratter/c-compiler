#include <stdarg.h>
extern int vsnprintf(char *, unsigned long, const char *, va_list);
static long consume(va_list ap) { return va_arg(ap, long); }
static int format(char *buf, const char *fmt, ...) {
    va_list ap, copy;
    va_start(ap, fmt);
    va_copy(copy, ap);
    long first = consume(copy);
    va_end(copy);
    int n = vsnprintf(buf, 32, fmt, ap);
    va_end(ap);
    return first == 12345678901L && n == 16;
}
static long tail(int a,int b,int c,int d,int e,int f,int g, ...) {
    va_list ap;
    va_start(ap, g);
    long last = va_arg(ap, long);
    va_end(ap);
    return last;
}
int main(void) {
    char buf[32];
    if (!format(buf,"%ld%d%d%d%d%d",12345678901L,2,3,4,5,6)) return 1;
    if (buf[10]!='1' || buf[15]!='6' || buf[16]) return 2;
    return tail(1,2,3,4,5,6,7,0x100000007L) != 0x100000007L;
}
