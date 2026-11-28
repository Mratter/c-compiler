/* Bit, overflow and floating builtins against straightforward reference code. */
#include <limits.h>

void abort(void);

static int ref_popcount(unsigned long long x) {
    int n = 0;
    for (; x; x >>= 1) n += x & 1;
    return n;
}
static int ref_clz(unsigned long long x, int width) {
    int n = 0;
    for (int i = width - 1; i >= 0 && !((x >> i) & 1); i--) n++;
    return n;
}
static int ref_ctz(unsigned long long x) {
    int n = 0;
    while (!(x & 1)) { x >>= 1; n++; }
    return n;
}

static unsigned long long values[] = {
    1, 2, 3, 0x80, 0xff, 0x1234, 0x80000000u, 0xffffffffu, 0x100000000ull,
    0x8000000000000000ull, 0xffffffffffffffffull, 0x0123456789abcdefull,
};

int main(void) {
    for (unsigned i = 0; i < sizeof values / sizeof values[0]; i++) {
        unsigned long long v = values[i];
        unsigned u = (unsigned)v;
        if (__builtin_popcountll(v) != ref_popcount(v)) abort();
        if (__builtin_popcount(u) != ref_popcount(u)) abort();
        if (__builtin_parityll(v) != (ref_popcount(v) & 1)) abort();
        if (__builtin_clzll(v) != ref_clz(v, 64)) abort();
        if (u && __builtin_clz(u) != ref_clz(u, 32)) abort();
        if (__builtin_ctzll(v) != ref_ctz(v)) abort();
        if (__builtin_ffsll((long long)v) != ref_ctz(v) + 1) abort();
    }
    if (__builtin_ffs(0) != 0) abort();
    if (__builtin_clrsb(0) != 31 || __builtin_clrsb(-1) != 31 || __builtin_clrsb(1) != 30) abort();
    if (__builtin_bswap32(0x11223344u) != 0x44332211u) abort();
    if (__builtin_bswap16(0x1122) != 0x2211) abort();
    if (__builtin_bswap64(0x0102030405060708ull) != 0x0807060504030201ull) abort();

    int r;
    long long ll;
    unsigned long long ull;
    if (__builtin_add_overflow(INT_MAX, 1, &r) != 1 || r != INT_MIN) abort();
    if (__builtin_add_overflow(INT_MAX - 1, 1, &r) != 0 || r != INT_MAX) abort();
    if (__builtin_sub_overflow(0u, 1u, &r) != 0 || r != -1) abort();
    if (__builtin_sub_overflow(0u, 1u, &ull) != 1) abort();
    if (__builtin_mul_overflow(65536, 65536, &r) != 1 || r != 0) abort();
    if (__builtin_mul_overflow(-3, 7, &r) != 0 || r != -21) abort();
    if (__builtin_mul_overflow(LLONG_MAX, 2LL, &ll) != 1 || ll != -2) abort();
    if (__builtin_mul_overflow(LLONG_MIN, -1LL, &ll) != 1) abort();
    if (__builtin_mul_overflow(-1LL, -1LL, &ull) != 0 || ull != 1) abort();
    if (__builtin_mul_overflow(0xffffffffffffffffull, 0xffffffffffffffffull, &ull) != 1) abort();
    if (__builtin_add_overflow(ULLONG_MAX, 1ull, &ull) != 1 || ull != 0) abort();
    if (__builtin_add_overflow(-1LL, 1ull, &ll) != 0 || ll != 0) abort();
    if (__builtin_mul_overflow_p(1000, 1000, (short)0) != 1) abort();
    if (__builtin_smul_overflow(46341, 46341, &r) != 1) abort();
    if (__builtin_uadd_overflow(1u, 2u, (unsigned *)&r) != 0 || r != 3) abort();

    double d = __builtin_inf();
    double n = __builtin_nan("");
    if (!__builtin_isinf(d) || __builtin_isinf(1.0) || !__builtin_isnan(n)) abort();
    if (__builtin_isfinite(d) || !__builtin_isfinite(2.5)) abort();
    if (!__builtin_isunordered(n, 1.0) || __builtin_isunordered(2.0, 1.0)) abort();
    if (!__builtin_isgreater(2.0, 1.0) || __builtin_isgreater(n, 1.0)) abort();
    if (!__builtin_signbit(-0.0) || __builtin_signbit(0.0) || !__builtin_signbit(-2.0f)) abort();
    if (!__builtin_signbit(-1.0L) || __builtin_signbit(1.0L)) abort();
    if (__builtin_constant_p(r) || !__builtin_constant_p(3 * 4)) abort();
    if (!__builtin_types_compatible_p(int, const int) || __builtin_types_compatible_p(int, long)) abort();

    /* Empty asm templates only constrain their operands. */
    int x = 5, y;
    __asm__ volatile("" : "+r"(x));
    __asm__("" : "=r"(y) : "0"(x + 1));
    __asm__ __volatile__("" : : : "memory");
    if (x != 5 || y != 6) abort();
    return 0;
}
