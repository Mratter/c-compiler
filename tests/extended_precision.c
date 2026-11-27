#include <stdarg.h>
#include <stdio.h>
static long double exact = 1.000000000000000000108420217248550443400745280086994171142578125L;
static long double negative_zero = -0.0L;
static long double collect(int count, ...) {
    long double n=0;
    va_list ap;
    va_start(ap,count);
    while(count--) n+=va_arg(ap,long double);
    va_end(ap);
    return n;
}
int main(void) {
    long double x = (1.L+0x1p-63L) - 1;
    if (!x || x != 0x1p-63L || (double)exact != 1 || exact-1!=x) return 1;
    if (negative_zero || -negative_zero || -exact >= -1) return 2;
    if (collect(3,1.L,2.5L,3.L)!=6.5L) return 3;
    unsigned long u = ~0UL;
    if ((unsigned long)(long double)u != u || (int)(-1.75L) != -1) return 4;
    if (x++ != 0x1p-63L || x != exact || --x != 0x1p-63L) return 5;
    char buf[50];
    return snprintf(buf,sizeof(buf),"%.19Lf",exact)!=21 || buf[20]!='1';
}
