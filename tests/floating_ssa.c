/* Floating values in SSA form: arithmetic, conversions, calls, branches and signed zero. */
#include <math.h>
#include <stdio.h>
#include <string.h>

void abort(void);

static double poly(double x, int n) {
    double s = 0;
    for (int i = 0; i < n; i++) s = s * x + i;
    return s;
}
static float half(float f) { return f / 2; }
static double pick(double a, double b, int c) { return c ? a : b; }

int main(void) {
    double d = poly(1.5, 10);
    float f = half(3.0f);
    int i = (int)d;
    unsigned u = (unsigned)(d * 1000);
    long long l = -d;
    double z = 0.0, nz = -z;
    if (d < 206.66 || d > 206.661 || f != 1.5f) abort();
    if (i != 206 || u != 206660 || l != -206) abort();
    if (!(d > 100) || !(!z) || signbit(nz) == 0 || signbit(z)) abort();
    if (sqrt(d) + nz < 14.37 || sqrt(d) > 14.38) abort();
    int count = 0;
    for (double x = 0; x < 3; x++)
        if (x) count++;
    if (count != 2 || (int)(f * 4) + (f != 1.5f) != 6) abort();
    double nan = 0.0 / z;
    if (nan == nan || !(nan != nan) || nan < 1 || nan >= 1) abort();
    if (!nan) abort();
    char buffer[64];
    snprintf(buffer, sizeof buffer, "%.3f %.1f %g", d, (double)f, pick(2.5, 4.0, i > 0));
    if (strcmp(buffer, "206.660 1.5 2.5")) abort();
    unsigned long long big = 18446744073709551615ull;
    double fb = (double)big;
    if (fb < 1.8e19 || (unsigned long long)(fb / 2) != 9223372036854775808ull) abort();
    float ff = (float)d;
    d = ff;
    if (d < 206.66 || d > 206.661) abort();
    return 0;
}
