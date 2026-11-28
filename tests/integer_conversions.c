unsigned short low = 0x18001;
long negative = -1;
unsigned int wrap = -1U;
long long echo(long long a) { return a; }
_Bool truth(unsigned long x) { return x; }

int main(void) {
    short s = -32768;
    unsigned u = 0xffffffff;
    unsigned long long big = 0xffffffffffffffffULL;
    if (sizeof(u) != 4 || sizeof(+low) != 4 || sizeof(0xffffffffL) != sizeof(long)) return 1;
    if (sizeof(-1LL) != 8 || sizeof(s) != 2 || sizeof(s++) != 2 || s != -32768) return 2;
    if (low != 32769 || (long)s != -32768L || negative != -1) return 3;
    if (u + 1 || u / 2 != 2147483647 || wrap != u) return 4;
    /* With 32-bit long, -1L becomes unsigned against 1U and long long holds 0UL. */
    if (-1 < 1U || (sizeof(long) == 8 && (-1L >= 1U || -1LL < 0UL))) return 5;
    if (sizeof(long) == 4 && (-1L < 1U || !(-1LL < 0UL))) return 5;
    if (big % 10 != 5 || big / (1ULL << 63) != 1) return 6;
    if ((u >> 31LL) != 1 || (-8L >> 1U) != -4) return 7;
    if (!truth(1UL << (sizeof(long) * 8 - 16)) || truth(0)) return 8;
    if (echo(-2147483649) != -2147483649L || (unsigned char)-1 != 255) return 9;
    if ((low = 65538) != 2 || (s = 65535U) != -1) return 10;
    return 0;
}
