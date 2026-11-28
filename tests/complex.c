/* C99 complex arithmetic, GNU extensions and passing complex values. */
#include <complex.h>
void abort(void);

static double _Complex global = 1.0 + 2.0i;
static float _Complex single = 3.0f - 4.0if;

static double _Complex twice(double _Complex z) { return z * 2; }
static double _Complex swap(double _Complex z) { return __imag__ z + __real__ z * 1.0i; }

int main(void) {
    double _Complex a = 1.0 + 1.0i, b = -2.0 + 2.0i;
    __complex__ double c = a + b;
    if (c != -1.0 + 3.0i || creal(c) != -1.0 || cimag(c) != 3.0) abort();
    c = a * b;
    if (__real__ c != -4.0 || __imag__ c != 0.0) abort();
    c = b / a;
    if (creal(c) != 0.0 || cimag(c) != 2.0) abort();
    if (conj(a) != 1.0 - 1.0i || ~a != conj(a)) abort();
    if (twice(global) != 2.0 + 4.0i || swap(global) != 2.0 + 1.0i) abort();
    if (__real__ single != 3.0f || __imag__ single != -4.0f) abort();
    double _Complex r = 5;
    if (r != 5.0 || (double)r != 5.0) abort();
    __real__ r = 7;
    __imag__ r += 1;
    r += a;
    if (r != 8.0 + 2.0i) abort();
    if (!a || !(r - r == 0)) abort();
    if (cabs(3.0 + 4.0i) != 5.0) abort();
    return 0;
}
