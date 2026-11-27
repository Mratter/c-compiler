#include <stdio.h>
#include <stdarg.h>
static double pi = 3.125;
static float delta = .5f;
static double tenth(int n, double a, double b, double c, double d, double e,
                    double f, double g, double h, double i, double j) {
    return (a+b+c+d+e+f+g+h+i+j)/n;
}
static double total(double seed, int n, ...) {
    va_list ap;
    va_start(ap,n);
    while (n--) seed = seed + va_arg(ap,double);
    va_end(ap);
    return seed;
}
int main(void) {
    float x = 1.25f;
    double zero = 0.;
    double nan = zero / zero;
    if (nan == nan || nan < zero || nan >= zero || !nan || !((nan != zero))) return 1;
    if (-zero || (_Bool)-zero || !(_Bool)delta) return 2;
    if (pi - delta != 2.625 || x++ != 1.25f || x != 2.25f) return 3;
    if (tenth(10,1,2,3,4,5,6,7,8,9,10) != 5.5) return 4;
    if (total(1.,9,1.f,2.,3.,4.,5.,6.,7.,8.,9.) != 46.) return 5;
    unsigned long u = (1UL<<63) + (1UL<<40);
    if ((unsigned long)(double)u != u || (float)u != (float)(double)u) return 6;
    if ((int)2147483520.f != 2147483520 || (int)-2147483648.f != (-2147483647-1)) return 7;
    char buf[20];
    return snprintf(buf,sizeof(buf),"%.2f",x)!=4 || buf[0]!='2' || buf[3]!='5';
}
